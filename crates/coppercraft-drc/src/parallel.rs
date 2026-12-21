//! ParallelSegment: two tracks on different nets, on one layer, that run side by side closer than
//! the rule's gap for longer than its limit (crosstalk).

use super::*;

impl Ctx<'_> {
    pub(crate) fn parallel(&mut self) {
        if of_kind(self.rules, &RuleKind::ParallelSegment).is_empty() {
            return;
        }
        let mut found = vec![];
        let tracks: Vec<usize> = (0..self.objs.len()).filter(|&i| self.infos[self.objs[i].info].kind == ObjectKind::Track).collect();
        for (n, &i) in tracks.iter().enumerate() {
            for &j in &tracks[n + 1..] {
                let (a, b) = (&self.objs[i], &self.objs[j]);
                if a.layer != b.layer || a.net == b.net || a.owner == b.owner {
                    continue;
                }
                // unverified key: no corpus sample
                let Some(rule) = applicable(self.rules, &RuleKind::ParallelSegment, &self.infos[a.info], Some(&self.infos[b.info])) else { continue };
                let (Some(gap), Some(limit)) = (rule.length("PARALLELGAP").map(|l| l.0), rule.length("PARALLELLIMIT").map(|l| l.0)) else { continue };
                let ((p, q), (r, s)) = (a.geo.segs[0], b.geo.segs[0]);
                let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
                let len = dx.hypot(dy);
                if len == 0.0 {
                    continue;
                }
                let (ux, uy) = (dx / len, dy / len);
                let along = |t: Point| (t.x - p.x) as f64 * ux + (t.y - p.y) as f64 * uy;
                let across = |t: Point| -(t.x - p.x) as f64 * uy + (t.y - p.y) as f64 * ux;
                // Parallel to within a hair: both ends of the other track sit at one offset.
                let (o1, o2) = (across(r), across(s));
                if (o1 - o2).abs() > 2000.0 {
                    continue;
                }
                let overlap = len.min(along(r).max(along(s))) - 0.0_f64.max(along(r).min(along(s)));
                let edge = (o1 + o2) / 2.0;
                let space = edge.abs() - a.geo.r - b.geo.r;
                if overlap > limit as f64 && space < gap as f64 {
                    let message = format!(
                        "{}: tracks run parallel for {} with {} between them, the rule allows {} over {}; space them out or shorten the run",
                        label(rule, ""),
                        mm_str(overlap.round() as Coord),
                        mm_str(space.max(0.0).round() as Coord),
                        mm_str(limit),
                        mm_str(gap)
                    );
                    found.push(Violation { kind: Kind::ParallelSegment, message, at: pt((p.x + q.x) / 2, (p.y + q.y) / 2), items: vec![a.key.clone(), b.key.clone()] });
                }
            }
        }
        self.out.extend(found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64, net: u32, a: (f64, f64), b: (f64, f64)) -> Item {
        Item { id: Id(id), origin: None, net: Some(NetId(net)), kind: pcb::Kind::Track { layer: Layer::Copper(0), a: pt(mm(a.0), mm(a.1)), b: pt(mm(b.0), mm(b.1)), width: mm(0.2) } }
    }

    fn board(second: Item) -> Board {
        let c = [pt(0, 0), pt(mm(40.0), 0), pt(mm(40.0), mm(20.0)), pt(0, mm(20.0))];
        let outline = (0..4).map(|i| Edge::Line { a: c[i], b: c[(i + 1) % 4] }).collect();
        let mut rule = Rule::new(RuleKind::ParallelSegment, "Parallel", 1);
        rule.set("PARALLELGAP", coppercraft_rules::format_length(mm(1.0)));
        rule.set("PARALLELLIMIT", coppercraft_rules::format_length(mm(10.0)));
        Board { outline, nets: vec![Net { name: "A".into() }, Net { name: "B".into() }], rules: vec![rule], items: vec![track(1, 0, (5.0, 10.0), (30.0, 10.0)), second], ..Default::default() }
    }

    fn found(b: &Board) -> Vec<String> {
        check(b).into_iter().filter(|v| v.kind == Kind::ParallelSegment).map(|v| v.message).collect()
    }

    #[test]
    fn long_close_parallel_runs_are_flagged_and_short_or_wide_ones_are_not() {
        let v = found(&board(track(2, 1, (5.0, 10.5), (30.0, 10.5))));
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("run parallel for 25mm"), "{}", v[0]);
        // Wide apart.
        assert!(found(&board(track(2, 1, (5.0, 13.0), (30.0, 13.0)))).is_empty());
        // Close, but only 5 mm alongside.
        assert!(found(&board(track(2, 1, (25.0, 10.5), (40.0, 10.5)))).is_empty());
        // Same net is not crosstalk.
        assert!(found(&board(track(2, 0, (5.0, 10.5), (30.0, 10.5)))).is_empty());
    }
}
