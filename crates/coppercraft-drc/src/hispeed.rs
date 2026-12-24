//! Differential pairs and matched lengths: the widths of a pair's tracks, the gap where its two
//! nets run side by side and how far they run apart (DiffPairsRouting), and nets that must be the
//! same length within a tolerance (MatchedLengths). Only free routing counts: tracks and arcs.

use super::*;
use crate::routing::layer_key;

/// A differential pair by its two nets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pair {
    pub name: String,
    pub pos: NetId,
    pub neg: NetId,
}

const SUFFIXES: [(&str, &str); 3] = [("+", "-"), ("_P", "_N"), ("P", "N")];

/// The pairs defined in the Differential Pairs Editor (`board.pairs`), then every other pair of
/// nets named like a differential pair: `D+`/`D-`, `USB_P`/`USB_N`, `DP`/`DN`.
pub fn diff_pairs(board: &Board) -> Vec<Pair> {
    let mut out: Vec<Pair> = board.pairs.iter().filter_map(|d| Some(Pair { name: d.name.clone(), pos: board.net(&d.positive)?, neg: board.net(&d.negative)? })).collect();
    for (i, n) in board.nets.iter().enumerate() {
        if out.iter().any(|q| q.pos.0 as usize == i || q.neg.0 as usize == i) {
            continue;
        }
        for (p, m) in SUFFIXES {
            let Some(stem) = n.name.strip_suffix(p).filter(|s| !s.is_empty()) else { continue };
            if let Some(neg) = board.net(&format!("{stem}{m}")) {
                let name = stem.trim_end_matches('_');
                out.push(Pair { name: if name.is_empty() { stem } else { name }.to_string(), pos: NetId(i as u32), neg });
                break;
            }
        }
    }
    out
}

/// The name of the pair each net of a differential pair is in.
pub(crate) fn pair_names(board: &Board) -> HashMap<NetId, String> {
    diff_pairs(board).into_iter().flat_map(|p| [(p.pos, p.name.clone()), (p.neg, p.name)]).collect()
}

/// The routed nets one MatchedLengths rule holds to the same length.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LengthGroup {
    pub rule: String,
    /// A "within each pair" rule's pair: its group is that pair's two nets.
    pub pair: Option<String>,
    pub tolerance: Option<Coord>,
    /// Each net with its routed length (tracks and arcs).
    pub nets: Vec<(NetId, Coord)>,
}

impl LengthGroup {
    /// The length every net must reach: the longest of them.
    pub fn target(&self) -> Coord {
        self.nets.iter().map(|n| n.1).max().unwrap_or(0)
    }
}

/// Every enabled MatchedLengths rule with the routed nets it covers (a net counts under the
/// first rule by priority that matches it, as in DRC). A "within each pair" rule gives one group
/// per pair; a net may be under one of those and one group rule at once, and both are checked.
/// Group rules come first.
pub fn length_groups(board: &Board) -> Vec<LengthGroup> {
    let rules: Vec<Rule> = effective_rules(board);
    if of_kind(&rules, &RuleKind::MatchedLengths).is_empty() {
        return vec![];
    }
    let cx = Ctx::flatten(board, &rules);
    let pairs = diff_pairs(board);
    let mut out = cx
        .length_groups(board, &pairs)
        .into_iter()
        .map(|(rule, pair, list)| {
            let tolerance = match rule.values() {
                RuleValues::MatchedLengths(m) => m.tolerance.map(|t| t.0),
                _ => None,
            };
            LengthGroup { rule: rule.name().to_string(), pair: pair.map(str::to_string), tolerance, nets: list.iter().map(|e| (e.0, e.1.round() as Coord)).collect() }
        })
        .collect::<Vec<_>>();
    // Group rules first: a net's length target is its group's longest, not its partner's.
    out.sort_by_key(|g| g.pair.is_some());
    out
}

/// Whether a MatchedLengths rule checks each differential pair's two nets against each other.
pub fn within_pair(rule: &Rule) -> bool {
    matches!(rule.values(), RuleValues::MatchedLengths(m) if m.within_pair == Some(true))
}

/// What the rules see of a track in a pair: the track, plus the pair's name.
struct InPair<'a> {
    info: &'a Info,
    pair: Option<&'a str>,
}

impl ObjectInfo for InPair<'_> {
    fn kind(&self) -> ObjectKind {
        self.info.kind()
    }
    fn net(&self) -> Option<&str> {
        self.info.net()
    }
    fn net_classes(&self) -> &[String] {
        self.info.net_classes()
    }
    fn component(&self) -> Option<&str> {
        self.info.component()
    }
    fn component_classes(&self) -> &[String] {
        self.info.component_classes()
    }
    fn layer(&self) -> Option<&str> {
        self.info.layer()
    }
    fn diff_pair(&self) -> Option<&str> {
        self.pair
    }
}

/// One track or arc of a net.
struct Run {
    id: Id,
    layer: Layer,
    a: Point,
    b: Point,
    arc: Option<coppercraft_geom::Arc>,
    width: Coord,
    len: f64,
}

impl Run {
    fn mid(&self) -> Point {
        match &self.arc {
            Some(c) => {
                let t = (c.start + c.sweep / 2.0).to_radians();
                pt(c.centre.x + (c.radius as f64 * t.cos()).round() as Coord, c.centre.y + (c.radius as f64 * t.sin()).round() as Coord)
            }
            None => pt((self.a.x + self.b.x) / 2, (self.a.y + self.b.y) / 2),
        }
    }

    /// How much of this run lies beside `others` at an edge-to-edge gap of at most `max_gap`, and
    /// the smallest such gap with where it is.
    fn coupled(&self, others: &[Run], max_gap: f64) -> (f64, Option<(f64, Point, Id)>) {
        let mut spans: Vec<(f64, f64)> = vec![];
        let mut least: Option<(f64, Point, Id)> = None;
        for t in others.iter().filter(|t| t.layer == self.layer) {
            let half = (self.width + t.width) as f64 / 2.0;
            match (&self.arc, &t.arc) {
                (None, None) if self.len > 0.0 && t.len > 0.0 => {
                    let (ux, uy) = ((self.b.x - self.a.x) as f64 / self.len, (self.b.y - self.a.y) as f64 / self.len);
                    let (vx, vy) = ((t.b.x - t.a.x) as f64 / t.len, (t.b.y - t.a.y) as f64 / t.len);
                    if (ux * vy - uy * vx).abs() > 0.02 {
                        continue;
                    }
                    let (dx, dy) = ((t.a.x - self.a.x) as f64, (t.a.y - self.a.y) as f64);
                    let gap = (ux * dy - uy * dx).abs() - half;
                    if gap > max_gap + SLACK {
                        continue;
                    }
                    let p0 = ux * dx + uy * dy;
                    let p1 = ux * (t.b.x - self.a.x) as f64 + uy * (t.b.y - self.a.y) as f64;
                    let (lo, hi) = (p0.min(p1).max(0.0), p0.max(p1).min(self.len));
                    if hi > lo {
                        spans.push((lo, hi));
                        let m = (lo + hi) / 2.0;
                        let at = pt(self.a.x + (ux * m).round() as Coord, self.a.y + (uy * m).round() as Coord);
                        if least.is_none_or(|(g, _, _)| gap < g) {
                            least = Some((gap, at, t.id));
                        }
                    }
                }
                (Some(s), Some(o)) => {
                    let (dx, dy) = ((o.centre.x - s.centre.x) as f64, (o.centre.y - s.centre.y) as f64);
                    if dx.hypot(dy) > SLACK {
                        continue;
                    }
                    let gap = (s.radius - o.radius).abs() as f64 - half;
                    if gap > max_gap + SLACK {
                        continue;
                    }
                    let (s0, s1) = (s.start.min(s.start + s.sweep), s.start.max(s.start + s.sweep));
                    let (o0, o1) = (o.start.min(o.start + o.sweep), o.start.max(o.start + o.sweep));
                    for k in [-360.0, 0.0, 360.0] {
                        let (lo, hi) = (s0.max(o0 + k), s1.min(o1 + k));
                        if hi > lo {
                            let r = s.radius as f64;
                            spans.push(((lo - s0).to_radians() * r, (hi - s0).to_radians() * r));
                            if least.is_none_or(|(g, _, _)| gap < g) {
                                least = Some((gap, self.mid(), t.id));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut total, mut end) = (0.0, f64::MIN);
        for (lo, hi) in spans {
            let lo = lo.max(end);
            if hi > lo {
                total += hi - lo;
                end = hi;
            }
        }
        (total.min(self.len), least)
    }
}

fn runs(board: &Board, net: NetId) -> Vec<Run> {
    board
        .items
        .iter()
        .filter(|i| i.net == Some(net))
        .filter_map(|i| match &i.kind {
            pcb::Kind::Track { layer, a, b, width } => Some(Run { id: i.id, layer: *layer, a: *a, b: *b, arc: None, width: *width, len: ((b.x - a.x) as f64).hypot((b.y - a.y) as f64) }),
            pcb::Kind::Arc { layer, arc, width } => Some(Run { id: i.id, layer: *layer, a: arc.centre, b: arc.centre, arc: Some(*arc), width: *width, len: arc.radius as f64 * arc.sweep.abs().to_radians() }),
            _ => None,
        })
        .collect()
}

fn mm3(v: f64) -> String {
    format!("{:.3} mm", v / 1e6)
}

impl<'a> Ctx<'a> {
    pub(crate) fn hispeed(&mut self, board: &Board) {
        let pairs = diff_pairs(board);
        if !of_kind(self.rules, &RuleKind::DiffPairsRouting).is_empty() {
            for p in &pairs {
                self.diff_pair(board, p);
            }
        }
        if !of_kind(self.rules, &RuleKind::MatchedLengths).is_empty() {
            self.matched_lengths(board, &pairs);
        }
        if !of_kind(self.rules, &RuleKind::Length).is_empty() {
            self.net_lengths(board);
        }
    }

    /// Each routed net's length against its Length rule's MINLIMIT and MAXLIMIT (tracks and arcs,
    /// as MatchedLengths measures). A net with nothing routed has no length to judge.
    fn net_lengths(&mut self, board: &Board) {
        for n in 0..board.nets.len() {
            let net = NetId(n as u32);
            let rs = runs(board, net);
            let Some(longest) = rs.iter().max_by(|a, b| a.len.total_cmp(&b.len)) else { continue };
            let info = self.run_info(board, longest);
            let Some(rule) = applicable(self.rules, &RuleKind::Length, &info, None) else { continue };
            let len: f64 = rs.iter().map(|r| r.len).sum();
            // unverified key: no corpus sample
            let (min, max) = (rule.length("MINLIMIT").map(|l| l.0 as f64), rule.length("MAXLIMIT").map(|l| l.0 as f64));
            let name = board.net_name(net).unwrap_or("?");
            let msg = match (min, max) {
                (Some(lo), _) if lo > 0.0 && len + SLACK < lo => Some(format!("net {name} is {} long, {} under the {} minimum; lengthen it", mm3(len), mm3(lo - len), mm3(lo))),
                (_, Some(hi)) if hi > 0.0 && len > hi + SLACK => Some(format!("net {name} is {} long, {} over the {} maximum; shorten it", mm3(len), mm3(len - hi), mm3(hi))),
                _ => None,
            };
            if let Some(m) = msg {
                self.out.push(Violation { kind: Kind::NetLength, message: format!("{}: {m}", label(rule, "")), at: longest.mid(), items: vec![ItemRef::Item(longest.id)] });
            }
        }
    }

    fn run_info(&self, board: &Board, r: &Run) -> Info {
        let item = board.items.iter().find(|i| i.id == r.id).expect("run comes from the board");
        self.info(item, Place::FREE, None)
    }

    /// Assign layers to the rule that routes them. A rule may cover multiple layers and
    /// its uncoupled length limit then applies to those layers together.
    fn diff_pair(&mut self, board: &Board, p: &Pair) {
        let (pos, neg) = (runs(board, p.pos), runs(board, p.neg));
        let mut seen = HashSet::new();
        let mut groups: Vec<(&Rule, HashMap<Layer, Coord>)> = vec![];
        for run in pos.iter().chain(&neg) {
            if !seen.insert(run.layer) {
                continue;
            }
            let Some(layer) = self.layer_name(run.layer, false) else { continue };
            let positive = world::free_copper_info(board, &self.pairs, ObjectKind::Track, Some(p.pos), layer.clone(), None);
            let negative = world::free_copper_info(board, &self.pairs, ObjectKind::Track, Some(p.neg), layer, None);
            let Some(rule) = applicable(self.rules, &RuleKind::DiffPairsRouting, &InPair { info: &positive, pair: Some(&p.name) }, None) else { continue };
            let clearance = world::copper_clearance(self.rules, &positive, &negative);
            if let Some((_, layers)) = groups.iter_mut().find(|(r, _)| std::ptr::eq(*r, rule)) {
                layers.insert(run.layer, clearance);
            } else {
                groups.push((rule, HashMap::from([(run.layer, clearance)])));
            }
        }
        for (rule, layers) in groups {
            self.check_pair_rule(board, p, rule, &layers, (&pos, &neg));
        }
    }

    fn check_pair_rule(&mut self, board: &Board, p: &Pair, rule: &Rule, layers: &HashMap<Layer, Coord>, (pos, neg): (&[Run], &[Run])) {
        let RuleValues::DiffPairsRouting(d) = rule.values() else { return };
        let tag = label(rule, "");
        let name = |n: NetId| board.net_name(n).unwrap_or("?").to_string();
        // A rule that names an impedance profile asks for the width and gap that profile solves
        // to on each layer (Altium's impedance-driven rule), not its own numbers.
        let solutions: Vec<_> = rule.get("IMPEDANCEPROFILE")
            .and_then(|name| board.impedance.iter().find(|profile| profile.name.eq_ignore_ascii_case(name)))
            .map(|profile| coppercraft_model::impedance::solve(&board.stack, profile).into_iter().flatten().collect())
            .unwrap_or_default();
        let profile = |layer: Layer| solutions.iter().find(|solution| solution.layer == layer);
        let mut found = vec![];
        for r in pos.iter().chain(neg).filter(|r| layers.contains_key(&r.layer)) {
            let Some(lname) = self.layer_name(r.layer, false) else { continue };
            let solved = profile(r.layer);
            let (min, max) = match solved {
                Some(solution) => (Some(solution.width), Some(solution.width)),
                None => {
                    let Some((_, w)) = d.layers.iter().find(|(k, _)| layer_key(k) == layer_key(&lname)) else { continue };
                    (w.min.map(|l| l.0), w.max.map(|l| l.0))
                }
            };
            // Interactive routing rounds widths to 10 nm; imported profile widths allow the DRC measurement tolerance.
            let slack = if solved.is_some() { SLACK as Coord } else { 5 };
            if min.is_some_and(|m| r.width < m.saturating_sub(slack)) || max.is_some_and(|m| r.width > m.saturating_add(slack)) {
                let want = match (solved, min, max) {
                    (Some(solution), _, _) => format!("{} (its impedance profile {})", mm_str(solution.width), rule.get("IMPEDANCEPROFILE").unwrap_or("")),
                    (_, Some(a), Some(b)) if a == b => mm_str(a),
                    (_, a, b) => format!("{}..{}", a.map_or("0".into(), mm_str), b.map_or("any".into(), mm_str)),
                };
                let message = format!("{tag}: pair {}: item {} on {lname} is {:.3} mm wide; the pair's tracks there must be {want}", p.name, r.id.0, to_mm(r.width));
                found.push(Violation { kind: Kind::DiffPair, message, at: r.mid(), items: vec![ItemRef::Item(r.id)] });
            }
        }
        let gaps = &d.gaps;
        let rule_max = gaps.max_gap.or(gaps.preferred_gap).or(gaps.min_gap).map_or(0.0, |l| l.0 as f64);
        let mut shortfall: Option<(f64, Violation)> = None;
        for (mine, other, net) in [(pos, neg, p.pos), (neg, pos, p.neg)] {
            let mut apart: Option<(f64, &Run, f64)> = None;
            let mut total = 0.0;
            for r in mine {
                let Some(&clearance) = layers.get(&r.layer) else { continue };
                let profile_gap = profile(r.layer).and_then(|solution| solution.gap);
                let preferred = profile_gap.or(gaps.preferred_gap.or(gaps.min_gap).map(|length| length.0)).unwrap_or(0);
                let max_gap = profile_gap.map_or(rule_max, |gap| gaps.max_gap.map_or(gap, |max| max.0.max(gap)) as f64)
                    .max(preferred as f64).max(clearance as f64);
                let min_gap = profile_gap.or(gaps.min_gap.map(|min| min.0)).map(|min| min as f64);
                let (coupled, least) = r.coupled(other, max_gap);
                if let (Some(min), Some((gap, at, other_id))) = (min_gap, least)
                    && min - gap > SLACK
                    && shortfall.as_ref().is_none_or(|(worst, _)| min - gap > *worst)
                {
                    let message = format!("{tag}: pair {}: {} and {} are {} apart; the gap must be at least {}", p.name, name(p.pos), name(p.neg), mm3(gap.max(0.0)), mm3(min));
                    let items = vec![ItemRef::Item(r.id), ItemRef::Item(other_id)];
                    shortfall = Some((min - gap, Violation { kind: Kind::DiffPair, message, at, items }));
                }
                total += r.len - coupled;
                if apart.is_none_or(|(length, _, _)| r.len - coupled > length) {
                    apart = Some((r.len - coupled, r, max_gap));
                }
            }
            if let (Some(limit), Some((_, r, max_gap))) = (gaps.max_uncoupled_length.map(|l| l.0 as f64), apart)
                && total > limit + SLACK
            {
                let message = format!("{tag}: pair {}: {} runs {} apart from {} (more than {} from it); route the two side by side (pcb.route.diff_pair); at most {} may be uncoupled", p.name, name(net), mm3(total), name(if net == p.pos { p.neg } else { p.pos }), mm3(max_gap), mm3(limit));
                found.push(Violation { kind: Kind::DiffPair, message, at: r.mid(), items: vec![ItemRef::Item(r.id)] });
            }
        }
        if let Some((_, violation)) = shortfall {
            found.push(violation);
        }
        self.out.extend(found);
    }

    /// The routed nets under each MatchedLengths rule: (net, length, middle of its longest run,
    /// that run). A within-pair rule's groups are per pair (the second field names it).
    #[allow(clippy::type_complexity)]
    fn length_groups<'p>(&self, board: &Board, pairs: &'p [Pair]) -> Vec<(&'a Rule, Option<&'p str>, Vec<(NetId, f64, Point, Id)>)> {
        let mut groups: Vec<(&Rule, Option<&str>, Vec<(NetId, f64, Point, Id)>)> = vec![];
        let rules = of_kind(self.rules, &RuleKind::MatchedLengths);
        for n in 0..board.nets.len() {
            let net = NetId(n as u32);
            let rs = runs(board, net);
            let Some(longest) = rs.iter().max_by(|a, b| a.len.total_cmp(&b.len)) else { continue };
            let info = self.run_info(board, longest);
            let pair = pairs.iter().find(|p| p.pos == net || p.neg == net).map(|p| p.name.as_str());
            let q = InPair { info: &info, pair };
            let entry = (net, rs.iter().map(|r| r.len).sum(), longest.mid(), longest.id);
            // The best within-pair rule (for a net in a pair) and the best group rule, each.
            for within in [true, false] {
                let key = if within { pair } else { None };
                if within && key.is_none() {
                    continue;
                }
                let Some(&rule) = rules.iter().find(|r| within_pair(r) == within && r.applies(&q, None)) else { continue };
                match groups.iter_mut().find(|(r, p, _)| std::ptr::eq(*r, rule) && *p == key) {
                    Some((_, _, list)) => list.push(entry),
                    None => groups.push((rule, key, vec![entry])),
                }
            }
        }
        groups
    }

    /// Nets under one MatchedLengths rule must be within its tolerance of the longest of them.
    fn matched_lengths(&mut self, board: &Board, pairs: &[Pair]) {
        for (rule, pair, list) in self.length_groups(board, pairs) {
            let RuleValues::MatchedLengths(m) = rule.values() else { continue };
            let Some(tol) = m.tolerance.map(|t| t.0 as f64) else { continue };
            let Some(&(top, top_len, _, _)) = list.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
            let tag = label(rule, &mm_str(tol as Coord));
            let name = |n: NetId| board.net_name(n).unwrap_or("?").to_string();
            for &(net, len, at, id) in &list {
                if top_len - len > tol + SLACK {
                    let within = pair.map(|p| format!("pair {p}: ")).unwrap_or_default();
                    let message = format!("{tag}: {within}net {} is {} long, {} shorter than {} ({}); lengthen it to within the tolerance", name(net), mm3(len), mm3(top_len - len), name(top), mm3(top_len));
                    self.out.push(Violation { kind: Kind::MatchedLength, message, at, items: vec![ItemRef::Item(id)] });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_rules::values::{DiffPairGaps, DiffPairsRouting, LayerWidths, MatchedLengths};
    use coppercraft_rules::Length;

    fn board(rule: Rule) -> Board {
        let c = [pt(0, 0), pt(mm(40.0), 0), pt(mm(40.0), mm(20.0)), pt(0, mm(20.0))];
        let outline = (0..4).map(|i| Edge::Line { a: c[i], b: c[(i + 1) % 4] }).collect();
        let nets = ["USB_P", "USB_N", "CLK"].iter().map(|n| Net { name: n.to_string() }).collect();
        Board { outline, nets, rules: vec![rule], ..Default::default() }
    }

    fn track(b: &mut Board, net: u32, a: Point, e: Point, width: Coord) {
        let id = Id(b.items.len() as u64 + 1);
        b.items.push(Item { id, origin: None, net: Some(NetId(net)), kind: pcb::Kind::Track { layer: Layer::Copper(0), a, b: e, width } }.into());
    }

    fn kinds(b: &Board) -> Vec<Kind> {
        check(b).into_iter().map(|v| v.kind).filter(|k| matches!(k, Kind::DiffPair | Kind::MatchedLength)).collect()
    }

    #[test]
    fn a_pair_must_keep_its_width_and_gap_and_stay_coupled() {
        let mut r = Rule::new(RuleKind::DiffPairsRouting, "DiffPairsRouting", 1);
        let w = LayerWidths { min: Some(Length(mm(0.2))), preferred: Some(Length(mm(0.2))), max: Some(Length(mm(0.2))) };
        let gaps = DiffPairGaps { min_gap: Some(Length(mm(0.15))), max_gap: Some(Length(mm(0.2))), preferred_gap: Some(Length(mm(0.15))), max_uncoupled_length: Some(Length(mm(5.0))) };
        r.set_values(&RuleValues::DiffPairsRouting(DiffPairsRouting { gaps, layers: vec![("TOPLAYER".into(), w)] }));
        // 20 mm side by side at 0.15 mm edge to edge (0.35 mm centres), then 3 mm apart: clean.
        let mut b = board(r);
        track(&mut b, 0, pt(mm(5.0), mm(10.0)), pt(mm(25.0), mm(10.0)), mm(0.2));
        track(&mut b, 1, pt(mm(5.0), mm(10.35)), pt(mm(25.0), mm(10.35)), mm(0.2));
        track(&mut b, 0, pt(mm(25.0), mm(10.0)), pt(mm(28.0), mm(7.0)), mm(0.2));
        assert!(kinds(&b).is_empty(), "{:?}", check(&b));
        // Too wide on the top layer.
        let mut wide = b.clone();
        let pcb::Kind::Track { width, .. } = &mut wide.items[0].kind else { unreachable!() };
        *width = mm(0.3);
        assert!(check(&wide).iter().any(|v| v.kind == Kind::DiffPair && v.message.contains("0.300 mm wide")), "{:?}", check(&wide));
        // Too close: 0.1 mm edge to edge.
        let mut close = b.clone();
        let pcb::Kind::Track { a, b: e, .. } = &mut close.items[1].kind else { unreachable!() };
        (a.y, e.y) = (mm(10.3), mm(10.3));
        assert!(check(&close).iter().any(|v| v.kind == Kind::DiffPair && v.message.contains("at least")), "{:?}", check(&close));
        // A long run apart: USB_P wanders 8 mm off on its own.
        track(&mut b, 0, pt(mm(28.0), mm(7.0)), pt(mm(36.0), mm(7.0)), mm(0.2));
        let v: Vec<_> = check(&b).into_iter().filter(|v| v.kind == Kind::DiffPair).collect();
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].message.contains("USB_P runs"), "{}", v[0].message);
    }

    #[test]
    fn a_net_outside_its_length_rules_limits_is_flagged() {
        let mut r = Rule::new(RuleKind::Length, "Length", 1);
        r.set_scope1("InNet('CLK')");
        r.set("MINLIMIT", coppercraft_rules::format_length(mm(10.0)));
        r.set("MAXLIMIT", coppercraft_rules::format_length(mm(30.0)));
        let mut b = board(r);
        track(&mut b, 2, pt(mm(5.0), mm(15.0)), pt(mm(20.0), mm(15.0)), mm(0.2));
        // USB_P is outside the rule's scope however long it is.
        track(&mut b, 0, pt(mm(1.0), mm(5.0)), pt(mm(2.0), mm(5.0)), mm(0.2));
        let lens = |b: &Board| check(b).into_iter().filter(|v| v.kind == Kind::NetLength).map(|v| v.message).collect::<Vec<_>>();
        assert!(lens(&b).is_empty(), "{:?}", lens(&b));
        let end = |b: &mut Board, x: f64| {
            let pcb::Kind::Track { b: e, .. } = &mut b.items[0].kind else { unreachable!() };
            e.x = mm(x);
        };
        end(&mut b, 8.0);
        let v = lens(&b);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("net CLK is 3.000 mm long") && v[0].contains("7.000 mm under the 10.000 mm minimum"), "{}", v[0]);
        end(&mut b, 40.0);
        let v = lens(&b);
        assert!(v[0].contains("over the 30.000 mm maximum"), "{v:?}");
    }

    #[test]
    fn a_rule_naming_an_impedance_profile_takes_its_width_and_gap() {
        use coppercraft_model::impedance::{resolve, ImpedanceProfile};
        use coppercraft_model::pcb::{LayerStack, StackKind, StackLayer};
        let cu = |n: u8, kind| StackLayer { layer: Some(Layer::Copper(n)), name: format!("L{}", n + 1), kind, thickness: 35_000, material: "Copper".into(), dielectric_constant: None, ply: None };
        let diel = StackLayer { layer: None, name: "Diel".into(), kind: StackKind::Dielectric, thickness: 200_000, material: "FR-4".into(), dielectric_constant: Some(4.3), ply: None };
        let stack = LayerStack { layers: vec![cu(0, StackKind::Signal), diel, cu(1, StackKind::Plane)] };
        let profile = ImpedanceProfile { name: "90R".into(), differential: true, target: 90.0, gap: Some(mm(0.2)), ..Default::default() };
        let (pw, pg) = resolve(&stack, std::slice::from_ref(&profile), "90R", Layer::Copper(0)).expect("solves on the top layer");
        assert_eq!(pg, Some(mm(0.2)));
        // The rule's own numbers (0.5 mm wide, 0.1 mm gap) give way to the profile's.
        let mut r = Rule::new(RuleKind::DiffPairsRouting, "DiffPairsRouting", 1);
        let w = LayerWidths { min: Some(Length(mm(0.5))), preferred: Some(Length(mm(0.5))), max: Some(Length(mm(0.5))) };
        let gaps = DiffPairGaps { min_gap: Some(Length(mm(0.1))), max_gap: None, preferred_gap: Some(Length(mm(0.1))), max_uncoupled_length: Some(Length(mm(1.0))) };
        r.set_values(&RuleValues::DiffPairsRouting(DiffPairsRouting { gaps, layers: vec![("TOPLAYER".into(), w)] }));
        r.set_scope1("OnLayer('Top Layer')");
        r.set("IMPEDANCEPROFILE", "90R");
        let mut b = board(r);
        (b.stack, b.impedance) = (stack, vec![profile]);
        let pitch = pw + mm(0.2);
        track(&mut b, 0, pt(mm(5.0), mm(10.0)), pt(mm(25.0), mm(10.0)), pw);
        track(&mut b, 1, pt(mm(5.0), mm(10.0) + pitch), pt(mm(25.0), mm(10.0) + pitch), pw);
        assert!(kinds(&b).is_empty(), "{:?}", check(&b));
        // The second layer has no profile solution and uses its raw 0.1 mm gap.
        assert!(resolve(&b.stack, &b.impedance, "90R", Layer::Copper(1)).is_none());
        let mut bottom = Rule::new(RuleKind::DiffPairsRouting, "Bottom pair", 2);
        bottom.set_scope1("OnLayer('Bottom Layer')");
        bottom.set_values(&RuleValues::DiffPairsRouting(DiffPairsRouting {
            gaps: DiffPairGaps { min_gap: Some(Length(mm(0.1))), max_gap: None, preferred_gap: Some(Length(mm(0.1))), max_uncoupled_length: Some(Length(mm(1.0))) },
            layers: vec![("BOTTOMLAYER".into(), LayerWidths { min: Some(Length(mm(0.5))), preferred: Some(Length(mm(0.5))), max: Some(Length(mm(0.5))) })],
        }));
        b.rules.push(bottom);
        let mut bottom_clearance = Rule::new(RuleKind::Clearance, "Bottom clearance", 1);
        bottom_clearance.set_scope1("OnLayer('Bottom Layer')");
        bottom_clearance.set("GAP", "0.1mm");
        b.rules.push(bottom_clearance);
        let base = b.items.len();
        track(&mut b, 0, pt(mm(5.0), mm(5.0)), pt(mm(15.0), mm(5.0)), mm(0.5));
        track(&mut b, 1, pt(mm(5.0), mm(5.6)), pt(mm(15.0), mm(5.6)), mm(0.5));
        for item in &mut b.items[base..] {
            let pcb::Kind::Track { layer, .. } = &mut item.kind else { unreachable!() };
            *layer = Layer::Copper(1);
        }
        assert!(kinds(&b).is_empty(), "{:?}", check(&b));
        let mut reversed = b.clone();
        reversed.items.reverse();
        assert!(kinds(&reversed).is_empty(), "{:?}", check(&reversed));
        // At the rule's own 0.5 mm the pair is now the wrong width, named after the profile.
        let mut wide = b.clone();
        let pcb::Kind::Track { width, .. } = &mut wide.items[0].kind else { unreachable!() };
        *width = mm(0.5);
        assert!(check(&wide).iter().any(|v| v.kind == Kind::DiffPair && v.message.contains("impedance profile 90R")), "{:?}", check(&wide));
        // 0.15 mm apart passes the rule's 0.1 mm but not the profile's 0.2 mm.
        let mut close = b.clone();
        let pcb::Kind::Track { a, b: e, .. } = &mut close.items[1].kind else { unreachable!() };
        (a.y, e.y) = (mm(10.0) + pw + mm(0.15), mm(10.0) + pw + mm(0.15));
        assert!(check(&close).iter().any(|v| v.kind == Kind::DiffPair && v.message.contains("at least 0.200")), "{:?}", check(&close));
        // Generic clearance can make the router widen the gap and it still counts as coupled.
        let mut clear = b.clone();
        let mut clearance = Rule::new(RuleKind::Clearance, "Top clearance", 1);
        clearance.set_scope1("OnLayer('Top Layer')");
        clearance.set("GAP", "0.23mm");
        clear.rules.push(clearance);
        let pcb::Kind::Track { a, b: e, .. } = &mut clear.items[1].kind else { unreachable!() };
        (a.y, e.y) = (mm(10.0) + pw + mm(0.23), mm(10.0) + pw + mm(0.23));
        assert!(kinds(&clear).is_empty(), "{:?}", check(&clear));
        // New track under a Width rule naming the profile starts at the solved width.
        let mut wr = Rule::new(RuleKind::Width, "Width", 1);
        wr.set("IMPEDANCEPROFILE", "90R");
        wr.set("MINLIMIT", "0.5mm");
        wr.set("MAXLIMIT", "0.5mm");
        b.rules.push(wr);
        assert!(!check(&b).iter().any(|violation| violation.kind == Kind::Width), "{:?}", check(&b));
        let world = crate::world::World::new(&b);
        let info = world.info(&b, ObjectKind::Track, Some(NetId(0)), Some(0), None);
        assert_eq!(world.width_on(&info, 0), Some((pw + 5).div_euclid(10) * 10));
    }

    #[test]
    fn nets_under_a_matched_lengths_rule_stay_within_its_tolerance() {
        let mut r = Rule::new(RuleKind::MatchedLengths, "MatchedLengths", 1);
        r.set_scope1("InDifferentialPair('USB')");
        r.set_values(&RuleValues::MatchedLengths(MatchedLengths { tolerance: Some(Length(mm(0.5))), within_pair: None }));
        let mut b = board(r);
        track(&mut b, 0, pt(mm(5.0), mm(10.0)), pt(mm(25.0), mm(10.0)), mm(0.2));
        track(&mut b, 1, pt(mm(5.0), mm(11.0)), pt(mm(24.7), mm(11.0)), mm(0.2));
        // CLK is not in a pair, so the rule does not reach it however short it is.
        track(&mut b, 2, pt(mm(5.0), mm(15.0)), pt(mm(6.0), mm(15.0)), mm(0.2));
        assert!(kinds(&b).is_empty(), "{:?}", check(&b));
        let pcb::Kind::Track { b: e, .. } = &mut b.items[1].kind else { unreachable!() };
        e.x = mm(24.0);
        let v: Vec<_> = check(&b).into_iter().filter(|v| v.kind == Kind::MatchedLength).collect();
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].message.contains("USB_N") && v[0].message.contains("1.000 mm shorter"), "{}", v[0].message);
    }

    #[test]
    fn one_within_pair_rule_checks_every_pairs_skew_beside_a_group_rule() {
        let ml = |name: &str, priority, tol: f64, within| {
            let mut r = Rule::new(RuleKind::MatchedLengths, name, priority);
            r.set_scope1("All");
            r.set_values(&RuleValues::MatchedLengths(MatchedLengths { tolerance: Some(Length(mm(tol))), within_pair: Some(within) }));
            r
        };
        let mut b = board(ml("Skew", 1, 0.1, true));
        b.rules.push(ml("Bus", 2, 6.0, false));
        b.nets = ["USB_P", "USB_N", "ETH_P", "ETH_N"].iter().map(|n| Net { name: n.to_string() }).collect();
        // USB is 0.5 mm out within its pair; ETH is 0.05 mm out, inside the skew tolerance.
        track(&mut b, 0, pt(mm(5.0), mm(2.0)), pt(mm(25.0), mm(2.0)), mm(0.2));
        track(&mut b, 1, pt(mm(5.0), mm(3.0)), pt(mm(24.5), mm(3.0)), mm(0.2));
        track(&mut b, 2, pt(mm(5.0), mm(8.0)), pt(mm(20.0), mm(8.0)), mm(0.2));
        track(&mut b, 3, pt(mm(5.0), mm(9.0)), pt(mm(19.95), mm(9.0)), mm(0.2));
        let v: Vec<_> = check(&b).into_iter().filter(|v| v.kind == Kind::MatchedLength).collect();
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].message.contains("pair USB: net USB_N") && v[0].message.contains("0.500 mm shorter"), "{}", v[0].message);
        // The same nets also answer to the group rule: tighten it and ETH falls short of USB_P too.
        b.rules[1] = ml("Bus", 2, 4.0, false);
        let v: Vec<_> = check(&b).into_iter().filter(|v| v.kind == Kind::MatchedLength).map(|v| v.message).collect();
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v.iter().any(|m| m.contains("pair USB: net USB_N")), "{v:?}");
        assert!(v.iter().filter(|m| !m.contains("pair ") && m.contains("than USB_P")).count() == 2, "{v:?}");
        let groups = length_groups(&b);
        assert_eq!(groups.iter().filter(|g| g.pair.is_some()).count(), 2, "one skew group per pair");
        assert_eq!(groups.iter().filter(|g| g.pair.is_none()).map(|g| g.nets.len()).sum::<usize>(), 4);
    }
}
