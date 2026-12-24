//! Length tuning: lengthen a net with accordion meanders (square bumps to one side) in its free
//! straight tracks, keeping the clearance rules, until it reaches a target length.

use crate::index::{Field, Index, Ob};
use coppercraft_drc::net_length;
use coppercraft_drc::world::{Shape, distance};
use coppercraft_geom::{Coord, Point, Rect, pt};
use coppercraft_model::Id;
use coppercraft_model::pcb::{self, Board, NetId};
use coppercraft_model::rules::ObjectKind;
use serde::Serialize;

#[derive(Debug, Clone, Default)]
pub struct TuneOptions {
    /// The length to reach.
    pub target: Coord,
    /// Most a bump stands out from its track (centreline); default four track widths (ten for a
    /// trombone).
    pub amplitude: Option<Coord>,
    /// Edge to edge space between a bump's legs and the next; default three track widths.
    pub spacing: Option<Coord>,
    /// The shape of the bumps.
    pub style: Style,
    /// Interactive tuning: put the bumps on this one track only, see [`Along`].
    pub along: Option<Along>,
}

/// The shape of a meander, as Altium's tuning patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Square bumps side by side.
    #[default]
    Accordion,
    /// One wide U, as long as the run from the click to the cursor, as high as it needs to be.
    Trombone,
    /// Triangular teeth.
    Sawtooth,
}

impl Style {
    pub const ALL: [Style; 3] = [Style::Accordion, Style::Trombone, Style::Sawtooth];

    pub fn parse(s: &str) -> Option<Style> {
        Style::ALL.into_iter().find(|x| x.name().eq_ignore_ascii_case(s.trim()))
    }

    pub fn name(self) -> &'static str {
        match self {
            Style::Accordion => "accordion",
            Style::Trombone => "trombone",
            Style::Sawtooth => "sawtooth",
        }
    }

    /// A bump's height when none is given, for a track `w` wide.
    pub fn default_amplitude(self, w: f64) -> f64 {
        if self == Style::Trombone { 10.0 * w } else { 4.0 * w }
    }

    /// Length one bump of height `h` adds, legs `u` apart.
    fn gain(self, h: f64, u: f64) -> f64 {
        match self {
            Style::Accordion | Style::Trombone => 2.0 * h,
            Style::Sawtooth => 2.0 * (u.hypot(h) - u),
        }
    }

    /// The height at which one bump adds `g`.
    fn height(self, g: f64, u: f64) -> f64 {
        match self {
            Style::Accordion | Style::Trombone => g / 2.0,
            Style::Sawtooth => ((u + g / 2.0).powi(2) - u * u).max(0.0).sqrt(),
        }
    }

    /// How much track `k` bumps take; a trombone takes all of `span`.
    fn run(self, k: usize, u: f64, span: f64) -> f64 {
        match self {
            Style::Accordion => (2 * k - 1) as f64 * u,
            Style::Sawtooth => 2.0 * k as f64 * u,
            Style::Trombone => span,
        }
    }

    /// How many bumps fit in `span`.
    fn fit(self, span: f64, u: f64) -> usize {
        match self {
            Style::Accordion => ((span + u) / (2.0 * u)).floor() as usize,
            Style::Sawtooth => (span / (2.0 * u)).floor() as usize,
            Style::Trombone => usize::from(span >= u),
        }
    }

    /// The bumps as (along, out) points from (0, 0) to (run, 0).
    fn shape(self, k: usize, h: f64, u: f64, run: f64) -> Vec<(f64, f64)> {
        let mut v = vec![(0.0, 0.0)];
        match self {
            Style::Accordion => {
                for i in 0..k {
                    let x = 2.0 * i as f64 * u;
                    v.extend([(x, 0.0), (x, h), (x + u, h), (x + u, 0.0)]);
                }
            }
            Style::Sawtooth => {
                for i in 0..k {
                    let x = 2.0 * i as f64 * u;
                    v.extend([(x + u, h), (x + 2.0 * u, 0.0)]);
                }
            }
            Style::Trombone => v.extend([(0.0, h), (run, h), (run, 0.0)]),
        }
        v.dedup();
        v
    }
}

/// Bumps on one track, starting where it was clicked and growing towards a second point (the
/// mouse), as many as fit between the two and no more than reach the target. Too little room for
/// all of them is not an error here: the result is simply short of the target.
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
                board.items.push(pcb::Item { id: nid, origin: None, net, kind: pcb::Kind::Track { layer, a: w[0], b: w[1], width } }.into());
            }
        }
        out
    }
}

struct Seg {
    id: Id,
    /// Index in `board.items`.
    at: usize,
    layer: usize,
    a: Point,
    b: Point,
    width: Coord,
}

fn segs(board: &Board, ix: &Index, net: NetId) -> Vec<Seg> {
    let mut v: Vec<Seg> = board
        .items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.net == Some(net))
        .filter_map(|(at, i)| match i.kind {
            pcb::Kind::Track { layer, a, b, width } if a != b => Some(Seg { id: i.id, at, layer: ix.world.layer_pos(layer)?, a, b, width }),
            _ => None,
        })
        .collect();
    v.sort_by(|x, y| y.a.distance(y.b).total_cmp(&x.a.distance(x.b)));
    v
}

/// Own-net copper other than track `s` itself: branches, pads, vias, its other tracks.
fn own<'a>(s: &Seg, net: NetId) -> impl Fn(&Ob) -> bool + 'a {
    let at = s.at;
    move |o| o.info.is_some() && o.net == Some(net) && o.src != Some(at)
}

/// The own-net copper touching the straight track `s`.
fn touching<'a>(ix: &'a Index, s: &Seg, net: NetId) -> impl Iterator<Item = &'a Ob> {
    let cap = Shape::capsule(s.a, s.b, s.width);
    let (mine, layer) = (own(s, net), s.layer);
    ix.near(layer, Rect::new(s.a, s.b).inflate(s.width)).map(|i| &ix.obs[i]).filter(move |o| mine(o) && distance(&cap, &o.shape).0 < 0.5)
}

/// Where something joins a track part-way along: the stretch of it (from `a`) the joint covers.
struct Joint {
    lo: f64,
    hi: f64,
    what: String,
}

fn joints(board: &Board, ix: &Index, s: &Seg, net: NetId) -> Vec<Joint> {
    let l = s.a.distance(s.b);
    let step = (s.width as f64 / 2.0).max(1.0);
    let mm = |v: Coord| format!("{:.3}mm", v as f64 / 1e6);
    touching(ix, s, net)
        .filter_map(|o| {
            let hit: Vec<f64> = (0..=(l / step).ceil() as usize)
                .map(|i| (i as f64 * step).min(l))
                .filter(|x| {
                    let p = on(s, *x);
                    distance(&Shape::capsule(p, p, s.width), &o.shape).0 < 0.5
                })
                .collect();
            let (lo, hi) = (hit.first()? - step, hit.last()? + step);
            // What reaches an end is that end's connection, not a joint part-way.
            (lo > 0.0 && hi < l).then(|| {
                let at = on(s, (lo + hi) / 2.0);
                let name = o.key.as_ref().map_or_else(|| "copper".into(), |k| coppercraft_drc::names::describe(board, k));
                Joint { lo, hi, what: format!("{name} joins it at ({}, {}), and bumps keep clear of that", mm(at.x), mm(at.y)) }
            })
        })
        .collect()
}

/// The point `x` along `s` from `a`.
fn on(s: &Seg, x: f64) -> Point {
    let k = x / s.a.distance(s.b);
    pt(s.a.x + ((s.b.x - s.a.x) as f64 * k).round() as Coord, s.a.y + ((s.b.y - s.a.y) as f64 * k).round() as Coord)
}

/// The stretches of `lo..hi` no joint covers.
fn free(lo: f64, hi: f64, joints: &[Joint]) -> Vec<(f64, f64)> {
    let mut taken: Vec<(f64, f64)> = joints.iter().map(|j| (j.lo, j.hi)).collect();
    taken.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = vec![];
    let mut x = lo;
    for (a, b) in taken {
        if a.min(hi) > x {
            out.push((x, a.min(hi)));
        }
        x = x.max(b);
    }
    if hi > x {
        out.push((x, hi));
    }
    out
}

/// Whether `p` is off the line of track `s`.
fn off_line(s: &Seg, p: Point) -> bool {
    (((s.b.x - s.a.x) as f64 * (p.y - s.a.y) as f64 - (s.b.y - s.a.y) as f64 * (p.x - s.a.x) as f64) / s.a.distance(s.b)).abs() > 10.0
}

/// The pieces of `path` that are off the line of track `s`: its bumps.
fn bumps_of<'a>(s: &'a Seg, path: &'a [Point]) -> impl Iterator<Item = (Point, Point)> + 'a {
    path.windows(2).filter(move |w| off_line(s, w[0]) || off_line(s, w[1])).map(|w| (w[0], w[1]))
}

/// A bump already chosen for another stretch: its layer, ends and width.
type Planned = (usize, Point, Point, Coord);

/// The bumps of `path` keep the clearance from those already planned (which the index, made from
/// the board as it was, does not have; on one net the DRC would say nothing if they touched).
fn apart(board: &Board, ix: &Index, s: &Seg, net: NetId, path: &[Point], planned: &[Planned]) -> bool {
    let info = ix.world.info(board, ObjectKind::Track, Some(net), Some(s.layer), None);
    let gap = ix.world.clearance(&info, &info).max(1) as f64;
    bumps_of(s, path).all(|(a, b)| {
        let new = Shape::capsule(a, b, s.width);
        planned.iter().filter(|q| q.0 == s.layer).all(|&(_, c, d, w)| distance(&new, &Shape::capsule(c, d, w)).0 >= gap)
    })
}

/// The path keeps clear of everything but its own net (and the track `skip`, which moves too).
/// Its bumps (the parts off the track's line) keep clear of the net's own copper too, and whatever
/// touched the track still touches what is left of the straight line.
fn clear(board: &Board, ix: &Index, s: &Seg, net: NetId, skip: Option<usize>, path: &[Point]) -> bool {
    let info = ix.world.info(board, ObjectKind::Track, Some(net), Some(s.layer), None);
    let moving = |o: &Ob| skip.is_some() && o.src == skip;
    let f = Field::new(ix, s.layer, s.width, &info, Some(net), &moving, &[]);
    let mine = own(s, net);
    let mut bumps = Field::new(ix, s.layer, s.width, &info, Some(net), &moving, &[]);
    bumps.own = Some(&mine);
    let straight = |w: &[Point]| !off_line(s, w[0]) && !off_line(s, w[1]);
    path.windows(2).all(|w| if straight(w) { f.clear(w[0], w[1]) } else { bumps.clear(w[0], w[1]) })
        && touching(ix, s, net).all(|o| path.windows(2).any(|w| straight(w) && distance(&Shape::capsule(w[0], w[1], s.width), &o.shape).0 < 0.5))
}

/// The track from `a` to `b` with `k` bumps of height `h` to `side` (+1 left, -1 right), legs `u`
/// apart (centre to centre), centred along it; a trombone spans `run`.
fn meander(a: Point, b: Point, style: Style, k: usize, h: f64, u: f64, run: f64, side: f64) -> Vec<Point> {
    let l = a.distance(b);
    let t = ((b.x - a.x) as f64 / l, (b.y - a.y) as f64 / l);
    let n = (-t.1 * side, t.0 * side);
    let at = |x: f64, y: f64| pt(a.x + (t.0 * x + n.0 * y).round() as Coord, a.y + (t.1 * x + n.1 * y).round() as Coord);
    let run = style.run(k, u, run);
    let x0 = (l - run) / 2.0;
    let mut out = vec![a];
    out.extend(style.shape(k, h, u, run).into_iter().map(|(x, y)| at(x0 + x, y)));
    out.push(b);
    out.dedup();
    out
}

/// `p` moved `off` to the left of the polyline at each point (mitred corners), so a track beside
/// the line follows it at the same gap. The ends move square to their segments.
fn offset(p: &[(f64, f64)], off: f64) -> Vec<(f64, f64)> {
    let n = |a: (f64, f64), b: (f64, f64)| {
        let l = (b.0 - a.0).hypot(b.1 - a.1);
        (-(b.1 - a.1) / l, (b.0 - a.0) / l)
    };
    (0..p.len())
        .map(|i| {
            let m = match (i.checked_sub(1).map(|j| n(p[j], p[i])), p.get(i + 1).map(|q| n(p[i], *q))) {
                (Some(x), Some(y)) => {
                    let d = 1.0 + x.0 * y.0 + x.1 * y.1;
                    ((x.0 + y.0) / d, (x.1 + y.1) / d)
                }
                (Some(x), None) | (None, Some(x)) => x,
                (None, None) => (0.0, 0.0),
            };
            (p[i].0 + off * m.0, p[i].1 + off * m.1)
        })
        .collect()
}

fn length(p: &[Point]) -> f64 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Bumps on track `s`, and with a `partner` (the other net of a pair, beside it) on both, the
/// pair's gap kept: the bumps are drawn on the pair's centreline and each track follows it at half
/// the pitch. Returns the bump count and each track's new path.
fn along(board: &Board, ix: &Index, s: &Seg, net: NetId, partner: Option<(&Seg, NetId)>, need: f64, opts: &TuneOptions, al: Along) -> Result<(usize, Vec<(Id, Vec<Point>)>), String> {
    let mm = |v: f64| format!("{:.3}mm", v / 1e6);
    let style = opts.style;
    let w = s.width as f64;
    let l = s.a.distance(s.b);
    let dir = ((s.b.x - s.a.x) as f64 / l, (s.b.y - s.a.y) as f64 / l);
    let left = (-dir.1, dir.0);
    let local = |p: Point| {
        let (dx, dy) = ((p.x - s.a.x) as f64, (p.y - s.a.y) as f64);
        (dx * dir.0 + dy * dir.1, dx * left.0 + dy * left.1)
    };
    let world = |(x, y): (f64, f64)| pt(s.a.x + (dir.0 * x + left.0 * y).round() as Coord, s.a.y + (dir.1 * x + left.1 * y).round() as Coord);
    // The pair's centreline is half way to the partner; the bumps go where both tracks run.
    let (e, lo, hi) = match partner {
        Some((q, _)) => {
            let ((ta, ea), (tb, _)) = (local(q.a), local(q.b));
            (ea, ta.min(tb).max(0.0), ta.max(tb).min(l))
        }
        None => (0.0, 0.0, l),
    };
    let d = e.abs();
    let amp = opts.amplitude.map_or(style.default_amplitude(w), |a| a as f64);
    let u = opts.spacing.map_or(3.0 * w, |g| g as f64) + w + d;
    let margin = u.max(if style == Style::Trombone { u } else { amp }) + w + d / 2.0;
    // Bumps stay between joints: in the stretch where they were started.
    let mut taken = joints(board, ix, s, net);
    if let Some((q, qn)) = partner {
        taken.extend(joints(board, ix, q, qn).into_iter().map(|j| {
            let (x, y) = (local(on(q, j.lo)).0, local(on(q, j.hi)).0);
            Joint { lo: x.min(y), hi: x.max(y), what: j.what }
        }));
    }
    let start = local(al.from).0.clamp(lo, hi);
    let away = |r: &(f64, f64)| (r.0 - start).max(start - r.1).max(0.0);
    let (lo, hi) = free(lo, hi, &taken).into_iter().min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or((lo, lo));
    let why = taken.first().map_or(String::new(), |j| format!(" (on track {}, {})", al.track.0, j.what));
    let short = || format!("track {} is too short for bumps {} apart (pick a longer track, or lower the gap){why}", al.track.0, mm(u));
    if hi - lo - 2.0 * margin < u {
        return Err(short());
    }
    let clamp = |p: Point| local(p).0.clamp(lo + margin, hi - margin);
    let (t0, t1) = (clamp(al.from), clamp(al.to));
    let span = (t1 - t0).abs();
    let fit = style.fit(span, u);
    if fit == 0 {
        return Err(format!("move further along track {} to make room for a bump (each takes {} of track){why}", al.track.0, mm(2.0 * u)));
    }
    let want = (need / style.gain(amp, u)).ceil().max(1.0) as usize;
    let want = if style == Style::Trombone { 1 } else { want };
    // The last bump that reaches the target lands on it: all bumps a little lower.
    let height = |k: usize| if k >= want { style.height(need / k as f64, u).min(if style == Style::Trombone { amp } else { f64::MAX }) } else { amp };
    let lanes: Vec<(&Seg, NetId, f64, Option<usize>)> = match partner {
        Some((q, qn)) => vec![(s, net, -e / 2.0, Some(q.at)), (q, qn, e / 2.0, Some(s.at))],
        None => vec![(s, net, 0.0, None)],
    };
    let paths = |k: usize, h: f64, side: f64| -> Vec<(Id, Vec<Point>)> {
        let run = style.run(k, u, span);
        let p = if t1 >= t0 { t0 } else { t0 - run };
        let mut c = vec![(lo, e / 2.0)];
        c.extend(style.shape(k, h, u, run).into_iter().map(|(x, y)| (p + x, e / 2.0 + side * y)));
        c.push((hi, e / 2.0));
        lanes
            .iter()
            .map(|(t, _, off, _)| {
                let o = offset(&c, *off);
                let mut mid: Vec<Point> = o[1..o.len() - 1].iter().map(|q| world(*q)).collect();
                if local(t.a).0 > local(t.b).0 {
                    mid.reverse();
                }
                let mut v = vec![t.a];
                v.extend(mid);
                v.push(t.b);
                v.dedup();
                (t.id, v)
            })
            .collect()
    };
    let ok = |v: &[(Id, Vec<Point>)]| lanes.iter().zip(v).all(|((t, n, _, skip), (_, p))| clear(board, ix, t, *n, *skip, p));
    let sides: &[f64] = match al.side {
        Some(x) if x < 0 => &[-1.0],
        Some(_) => &[1.0],
        None => &[1.0, -1.0],
    };
    let mut best = (0, 1.0);
    for &side in sides {
        let mut k = fit.min(want);
        while k > best.0 && !ok(&paths(k, height(k), side)) {
            k -= 1;
        }
        if k > best.0 {
            best = (k, side);
        }
    }
    let (k, side) = best;
    if k == 0 {
        let where_ = if sides.len() == 1 { "on that side (try the other side" } else { "on either side (move the neighbours" };
        return Err(format!("no room beside track {} for a {} bump {where_}, or lower the amplitude){why}", al.track.0, mm(height(1).min(amp))));
    }
    Ok((k, paths(k, height(k), side)))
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
    let segs = segs(board, &ix, net);
    let style = opts.style;
    if let Some(al) = opts.along {
        let s = segs.iter().find(|s| s.id == al.track).ok_or_else(|| format!("item {} is not a straight track of {name} (click a track of the net)", al.track.0))?;
        let (k, paths) = along(board, &ix, s, net, None, need, opts, al)?;
        for (_, p) in paths {
            gained_into(&mut out, s, p, k);
        }
        return Ok(out);
    }
    // Each track is tuned in its stretches between joints.
    let mut joint = None;
    let mut parts: Vec<Seg> = vec![];
    for s in &segs {
        let taken = joints(board, &ix, s, net);
        if let Some(j) = taken.first() {
            joint.get_or_insert_with(|| format!("; on track {}, {}", s.id.0, j.what));
        }
        parts.extend(free(0.0, s.a.distance(s.b), &taken).into_iter().map(|(x, y)| Seg { id: s.id, at: s.at, layer: s.layer, a: on(s, x), b: on(s, y), width: s.width }));
    }
    parts.sort_by(|x, y| y.a.distance(y.b).total_cmp(&x.a.distance(x.b)));
    // Room at full amplitude: (segment, bumps, side, run), longest stretches first.
    let mut slots: Vec<(usize, usize, f64, f64)> = vec![];
    let mut have = 0.0;
    let mut planned: Vec<Planned> = vec![];
    for (i, s) in parts.iter().enumerate() {
        if have >= need {
            break;
        }
        let w = s.width as f64;
        let amp = opts.amplitude.map_or(style.default_amplitude(w), |a| a as f64);
        let u = opts.spacing.map_or(3.0 * w, |g| g as f64) + w;
        let margin = u.max(amp) + w;
        let usable = s.a.distance(s.b) - 2.0 * margin;
        if usable < u {
            continue;
        }
        let kmax = style.fit(usable, u);
        let mut best = (0, 1.0);
        for side in [1.0, -1.0] {
            let mut k = kmax;
            while k > best.0 && {
                let path = meander(s.a, s.b, style, k, amp, u, usable, side);
                !clear(board, &ix, s, net, None, &path) || !apart(board, &ix, s, net, &path, &planned)
            } {
                k -= 1;
            }
            if k > best.0 {
                best = (k, side);
            }
        }
        if best.0 > 0 {
            slots.push((i, best.0, best.1, usable));
            planned.extend(bumps_of(s, &meander(s.a, s.b, style, best.0, amp, u, usable, best.1)).map(|(a, b)| (s.layer, a, b, s.width)));
            have += best.0 as f64 * style.gain(amp, u);
        }
    }
    if have < need {
        return Err(format!(
            "only room for {} more on {name}, it needs {} more to reach {} (give a larger amplitude or smaller spacing, or reroute {name} with longer straight runs clear of other copper){}",
            mm(have.round() as Coord),
            mm(need.round() as Coord),
            mm(opts.target),
            joint.unwrap_or_default()
        ));
    }
    // As few bumps as reach the target at full amplitude, each slot's bumps a little lower so the
    // last one lands on it.
    let mut left = need;
    // Lower and fewer bumps sit elsewhere, so check the final ones against each other again.
    planned.clear();
    for (i, k, side, usable) in slots {
        if left < 1.0 {
            break;
        }
        let s = &parts[i];
        let w = s.width as f64;
        let amp = opts.amplitude.map_or(style.default_amplitude(w), |a| a as f64);
        let u = opts.spacing.map_or(3.0 * w, |g| g as f64) + w;
        let take = ((left / style.gain(amp, u)).ceil() as usize).clamp(1, k);
        let h = style.height(left.min(take as f64 * style.gain(amp, u)) / take as f64, u).min(amp);
        let path = meander(s.a, s.b, style, take, h, u, usable, side);
        if !clear(board, &ix, s, net, None, &path) || !apart(board, &ix, s, net, &path, &planned) {
            return Err(format!("the meanders on {name} would break a clearance rule (give a smaller amplitude)"));
        }
        left -= length(&path) - s.a.distance(s.b);
        planned.extend(bumps_of(s, &path).map(|(a, b)| (s.layer, a, b, s.width)));
        gained_into(&mut out, s, path, take);
    }
    stitch(&mut out, &segs);
    Ok(out)
}

/// One path per track: its tuned stretches in order, with the straight copper between them.
fn stitch(out: &mut Tuned, segs: &[Seg]) {
    let mut tracks: Vec<(Id, Vec<Vec<Point>>)> = vec![];
    for (id, path) in out.replace.drain(..) {
        match tracks.iter_mut().find(|t| t.0 == id) {
            Some(t) => t.1.push(path),
            None => tracks.push((id, vec![path])),
        }
    }
    for (id, mut paths) in tracks {
        let Some(s) = segs.iter().find(|s| s.id == id) else { continue };
        paths.sort_by(|x, y| s.a.distance(x[0]).total_cmp(&s.a.distance(y[0])));
        let mut path = vec![s.a];
        path.extend(paths.into_iter().flatten());
        path.push(s.b);
        path.dedup();
        out.replace.push((id, path));
    }
}

/// Lengthen both nets of a pair together with bumps on track `al.track` and the partner's track
/// beside it, keeping the gap, until the longer of the two reaches `opts.target` (the shorter
/// stays short by the skew it had: tune that with skew tuning).
pub fn tune_pair(board: &Board, pos: NetId, neg: NetId, opts: &TuneOptions) -> Result<Vec<Tuned>, String> {
    let mm = |c: Coord| format!("{:.3}mm", c as f64 / 1e6);
    let al = opts.along.ok_or("pair tuning works on one track: give the `item`")?;
    let ix = Index::new(board);
    let (sp, sn) = (segs(board, &ix, pos), segs(board, &ix, neg));
    let (s, net, others, other) = match (sp.iter().find(|s| s.id == al.track), sn.iter().find(|s| s.id == al.track)) {
        (Some(s), _) => (s, pos, &sn, neg),
        (_, Some(s)) => (s, neg, &sp, pos),
        _ => return Err(format!("item {} is not a straight track of {} or {} (click a track of the pair)", al.track.0, board.net_name(pos).unwrap_or("?"), board.net_name(neg).unwrap_or("?"))),
    };
    let (name, oname) = (board.net_name(net).unwrap_or("?"), board.net_name(other).unwrap_or("?"));
    // The partner's track beside this one: parallel, on the same layer, overlapping, nearest.
    let l = s.a.distance(s.b);
    let dir = ((s.b.x - s.a.x) as f64 / l, (s.b.y - s.a.y) as f64 / l);
    let near = |q: &Seg| {
        let ql = q.a.distance(q.b);
        let qd = ((q.b.x - q.a.x) as f64 / ql, (q.b.y - q.a.y) as f64 / ql);
        if q.layer != s.layer || (dir.0 * qd.1 - dir.1 * qd.0).abs() > 1e-3 {
            return None;
        }
        let at = |p: Point| ((p.x - s.a.x) as f64 * dir.0 + (p.y - s.a.y) as f64 * dir.1, -(p.x - s.a.x) as f64 * dir.1 + (p.y - s.a.y) as f64 * dir.0);
        let ((ta, e), (tb, _)) = (at(q.a), at(q.b));
        let overlap = ta.max(tb).min(l) - ta.min(tb).max(0.0);
        (overlap > 0.0 && e.abs() < 10.0 * (s.width + q.width) as f64).then_some(e.abs())
    };
    let q = others
        .iter()
        .filter_map(|q| near(q).map(|e| (e, q)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
        .ok_or_else(|| format!("no track of {oname} runs beside track {} (pair tuning needs the pair routed side by side: route it with pcb.route.diff_pair)", al.track.0))?;
    let (lb, ob) = (net_length(board, net), net_length(board, other));
    let longest = lb.max(ob);
    let need = (opts.target - longest) as f64;
    if need < 1.0 {
        return Err(format!(
            "{name} and {oname} are {} and {}, already at the {} target (pair tuning lengthens both; give a longer target, or even the two with skew tuning)",
            mm(lb),
            mm(ob),
            mm(opts.target)
        ));
    }
    let (k, paths) = along(board, &ix, s, net, Some((q, other)), need, opts, al)?;
    let mut out = vec![];
    for ((n, seg, before), (_, p)) in [(net, s, lb), (other, q, ob)].into_iter().zip(paths) {
        let mut t = Tuned { net: n, before, after: before, target: opts.target, bumps: 0, replace: vec![] };
        gained_into(&mut t, seg, p, k);
        out.push(t);
    }
    Ok(out)
}

fn gained_into(out: &mut Tuned, s: &Seg, path: Vec<Point>, k: usize) {
    out.after += (length(&path) - s.a.distance(s.b)).round() as Coord;
    out.bumps += k;
    out.replace.push((s.id, path));
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_geom::mm;

    fn track(b: &mut Board, id: u64, net: u32, a: Point, e: Point) {
        b.items.push(pcb::Item { id: Id(id), origin: None, net: Some(NetId(net)), kind: pcb::Kind::Track { layer: pcb::Layer::Copper(0), a, b: e, width: mm(0.2) } }.into());
    }

    fn seg_dist(p: Point, a: Point, b: Point) -> f64 {
        let (dx, dy, px, py) = ((b.x - a.x) as f64, (b.y - a.y) as f64, (p.x - a.x) as f64, (p.y - a.y) as f64);
        let t = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
        (px - t * dx).hypot(py - t * dy)
    }

    fn board() -> Board {
        let mut b = Board { nets: vec![pcb::Net { name: "D+".into() }, pcb::Net { name: "D-".into() }], ..Default::default() };
        track(&mut b, 1, 0, pt(0, 0), pt(mm(20.0), 0));
        track(&mut b, 2, 1, pt(0, mm(0.4)), pt(mm(20.0), mm(0.4)));
        b
    }

    #[test]
    fn every_style_lands_on_the_target_along_a_track() {
        let b = board();
        for style in Style::ALL {
            let opts = TuneOptions { target: mm(21.0), style, along: Some(Along { track: Id(1), from: pt(mm(3.0), 0), to: pt(mm(17.0), 0), side: Some(-1) }), ..Default::default() };
            let t = tune_length(&b, NetId(0), &opts).unwrap_or_else(|e| panic!("{style:?}: {e}"));
            assert!((t.after - mm(21.0)).abs() < 1000, "{style:?}: {}", t.after);
            assert_eq!(Style::parse(style.name()), Some(style));
        }
    }

    #[test]
    fn a_pair_tuned_together_keeps_its_gap_and_its_skew() {
        let b = board();
        let opts = TuneOptions { target: mm(22.0), along: Some(Along { track: Id(1), from: pt(mm(3.0), 0), to: pt(mm(17.0), 0), side: None }), ..Default::default() };
        let t = tune_pair(&b, NetId(0), NetId(1), &opts).unwrap();
        assert_eq!(t.len(), 2);
        assert!((t[0].after - t[1].after).abs() < 1000, "{} vs {}", t[0].after, t[1].after);
        assert!((t[0].after - mm(22.0)).abs() < 1000, "{}", t[0].after);
        // Every piece of one track stays 0.4mm (centre to centre) from the other, where they run side by side.
        let (p, n) = (&t[0].replace[0].1, &t[1].replace[0].1);
        for w in p.windows(2) {
            let m = pt((w[0].x + w[1].x) / 2, (w[0].y + w[1].y) / 2);
            let d = n.windows(2).map(|v| seg_dist(m, v[0], v[1])).fold(f64::MAX, f64::min);
            assert!(d >= mm(0.4) as f64 - 2.0, "{m:?} is {d} from D-");
        }
        let e = tune_pair(&b, NetId(0), NetId(1), &TuneOptions { target: mm(20.0), ..opts.clone() }).unwrap_err();
        assert!(e.contains("skew tuning"), "{e}");
    }

    #[test]
    fn bumps_on_a_net_that_doubles_back_do_not_touch_each_other() {
        // Two runs of one net 1.5 mm apart: 0.8 mm bumps facing each other would meet.
        let mut b = Board { nets: vec![pcb::Net { name: "A".into() }], ..Default::default() };
        track(&mut b, 1, 0, pt(0, 0), pt(mm(20.0), 0));
        track(&mut b, 2, 0, pt(mm(20.0), 0), pt(mm(20.0), mm(1.5)));
        track(&mut b, 3, 0, pt(mm(20.0), mm(1.5)), pt(0, mm(1.5)));
        let t = tune_length(&b, NetId(0), &TuneOptions { target: mm(70.0), ..Default::default() }).unwrap();
        assert!(t.replace.len() >= 2, "both runs are needed");
        let pieces: Vec<(Id, Point, Point)> = t.replace.iter().flat_map(|(id, p)| p.windows(2).map(|w| (*id, w[0], w[1]))).collect();
        for (i, a) in pieces.iter().enumerate() {
            for c in pieces[i + 1..].iter().filter(|c| c.0 != a.0) {
                let d = [seg_dist(a.1, c.1, c.2), seg_dist(a.2, c.1, c.2), seg_dist(c.1, a.1, a.2), seg_dist(c.2, a.1, a.2)].into_iter().fold(f64::MAX, f64::min);
                let crosses = |p: Point, q: Point, r: Point| ((q.x - p.x) as f64 * (r.y - p.y) as f64 - (q.y - p.y) as f64 * (r.x - p.x) as f64).signum();
                let cross = crosses(a.1, a.2, c.1) * crosses(a.1, a.2, c.2) < 0.0 && crosses(c.1, c.2, a.1) * crosses(c.1, c.2, a.2) < 0.0;
                assert!(!cross && d > mm(0.2) as f64, "bumps touch: {a:?} and {c:?}");
            }
        }
    }
}
