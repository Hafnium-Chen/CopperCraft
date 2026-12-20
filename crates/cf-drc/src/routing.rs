//! Checks of the board's state against its electrical and routing rules: pours whose fill is
//! out of date (UnpouredPolygon), pads on a net that nothing connects to (UnConnectedPin) and
//! routing on a layer the net may not use (RoutingLayers).

use super::*;

/// Altium names layers in RoutingLayers keys without the case and spacing it shows
/// ("TOP LAYER", "TOPLAYER", "Mid-Layer 1"): compare letters and digits only.
fn layer_key(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

impl Ctx<'_> {
    pub(crate) fn routing(&mut self, board: &Board) {
        self.unpoured(board);
        self.unconnected_pins();
        self.routing_layers();
    }

    /// Pours whose stored fill differs from a fresh pour (the copper around them changed, or they
    /// were never poured). Altium's rule may allow modified pours (ALLOWMODIFIED).
    fn unpoured(&mut self, board: &Board) {
        if of_kind(self.rules, &RuleKind::ModifiedPolygon).is_empty() {
            return;
        }
        for id in cf_pour::stale(board) {
            let Some(item) = board.items.iter().find(|i| i.id == id) else { continue };
            let pcb::Kind::Pour(p) = &item.kind else { continue };
            let info = self.info(item, Xf(None), None);
            let Some(rule) = applicable(self.rules, &RuleKind::ModifiedPolygon, &info, None) else { continue };
            if rule.get("ALLOWMODIFIED").is_some_and(|v| v.eq_ignore_ascii_case("true")) {
                continue;
            }
            let what = if p.fill.is_empty() { "has not been poured" } else { "is out of date: the copper around it changed since it was poured" };
            let message = format!("{}: pour {} {what}; repour it (pcb.pour.repour)", label(rule, ""), if p.name.is_empty() { id.0.to_string() } else { format!("{:?}", p.name) });
            let at = p.outline.first().copied().unwrap_or_default();
            self.out.push(Violation { kind: Kind::UnpouredPolygon, message, at, items: vec![ItemRef::Item(id)] });
        }
    }

    /// Pads on a net with no other copper touching them, on any of their layers.
    fn unconnected_pins(&mut self) {
        if of_kind(self.rules, &RuleKind::UnConnectedPin).is_empty() {
            return;
        }
        let mut idx: Vec<usize> = (0..self.objs.len()).filter(|&i| self.objs[i].net.is_some()).collect();
        idx.sort_by_key(|&i| (self.objs[i].layer, self.objs[i].geo.bbox.min.x));
        let mut touched: HashSet<usize> = HashSet::new();
        for (a, &i) in idx.iter().enumerate() {
            let oi = &self.objs[i];
            for &j in &idx[a + 1..] {
                let oj = &self.objs[j];
                if oj.layer != oi.layer || oj.geo.bbox.min.x > oi.geo.bbox.max.x + TOUCH as Coord {
                    break;
                }
                if oi.owner == oj.owner || !(oi.is_pad || oj.is_pad) || !oi.geo.bbox.inflate(1).intersects(&oj.geo.bbox) {
                    continue;
                }
                if distance(&oi.geo, &oj.geo).0 <= TOUCH {
                    touched.extend([oi.owner, oj.owner]);
                }
            }
        }
        let mut seen: HashSet<usize> = HashSet::new();
        let mut found = vec![];
        for o in &self.objs {
            if !o.is_pad || o.net.is_none() || touched.contains(&o.owner) || !seen.insert(o.owner) {
                continue;
            }
            let Some(rule) = applicable(self.rules, &RuleKind::UnConnectedPin, &self.infos[o.info], None) else { continue };
            let net = self.infos[o.info].net.clone().unwrap_or_default();
            let message = format!("{}: {} is on {net} but no track, via or pour reaches it; route it (pcb.route) or take it off the net", label(rule, ""), o.key);
            let c = o.geo.core;
            found.push(Violation { kind: Kind::UnconnectedPin, message, at: pt((c.min.x + c.max.x) / 2, (c.min.y + c.max.y) / 2), items: vec![o.key.clone()] });
        }
        self.out.extend(found);
    }

    /// Tracks and arcs on a copper layer their RoutingLayers rule turns off. Layers the rule does
    /// not name stay allowed.
    fn routing_layers(&mut self) {
        if of_kind(self.rules, &RuleKind::RoutingLayers).is_empty() {
            return;
        }
        let mut seen: HashSet<(usize, usize)> = HashSet::new();
        let mut found = vec![];
        for o in &self.objs {
            let info = &self.infos[o.info];
            if !matches!(info.kind, ObjectKind::Track | ObjectKind::Arc) || !seen.insert((o.owner, o.layer)) {
                continue;
            }
            let Some(rule) = applicable(self.rules, &RuleKind::RoutingLayers, info, None) else { continue };
            let RuleValues::RoutingLayers(rl) = rule.values() else { continue };
            let name = self.layer_label(o.layer);
            let key = layer_key(&name);
            if !rl.layers.iter().any(|(l, on)| !on && layer_key(l) == key) {
                continue;
            }
            let message = format!("{}: {} is routed on {name}, which this rule does not allow; move it to an allowed layer or allow {name} in the rule", label(rule, ""), o.key);
            let at = o.geo.segs.first().map_or(o.geo.core.min, |s| s.0);
            found.push(Violation { kind: Kind::RoutingLayer, message, at, items: vec![o.key.clone()] });
        }
        self.out.extend(found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(rule: Rule) -> Board {
        let c = [pt(0, 0), pt(mm(20.0), 0), pt(mm(20.0), mm(20.0)), pt(0, mm(20.0))];
        let outline = (0..4).map(|i| Edge::Line { a: c[i], b: c[(i + 1) % 4] }).collect();
        Board { outline, nets: vec![Net { name: "A".into() }], rules: vec![rule], ..Default::default() }
    }

    fn track(id: u64, layer: Layer, a: Point, b: Point) -> Item {
        Item { id: Id(id), origin: None, net: Some(NetId(0)), kind: pcb::Kind::Track { layer, a, b, width: mm(0.25) } }
    }

    fn kinds(b: &Board) -> Vec<Kind> {
        check(b).into_iter().map(|v| v.kind).collect()
    }

    #[test]
    fn a_pour_never_poured_or_out_of_date_is_unpoured() {
        let mut b = board(Rule::new(RuleKind::ModifiedPolygon, "UnpouredPolygon", 1));
        let outline = vec![pt(mm(2.0), mm(2.0)), pt(mm(18.0), mm(2.0)), pt(mm(18.0), mm(18.0)), pt(mm(2.0), mm(18.0))];
        let pour = Pour { name: "GND".into(), layer: Layer::Copper(0), outline, net: Some(NetId(0)), order: 0, remove_islands: false, settings: Default::default(), fill: vec![] };
        b.items.push(Item { id: Id(1), origin: None, net: Some(NetId(0)), kind: pcb::Kind::Pour(pour) });
        let v = check(&b);
        assert_eq!(v.iter().map(|v| v.kind).collect::<Vec<_>>(), vec![Kind::UnpouredPolygon]);
        assert!(v[0].message.contains("has not been poured"), "{}", v[0].message);
        cf_pour::repour_all(&mut b).unwrap();
        assert!(kinds(&b).is_empty(), "{:?}", check(&b));
        // A rule that allows modified pours lets it pass.
        let pcb::Kind::Pour(p) = &mut b.items[0].kind else { unreachable!() };
        p.fill.clear();
        b.rules[0].set("ALLOWMODIFIED", "TRUE");
        assert!(kinds(&b).is_empty());
    }

    #[test]
    fn a_pad_on_a_net_with_nothing_reaching_it_is_unconnected() {
        let mut b = board(Rule::new(RuleKind::UnConnectedPin, "UnConnectedPin", 1));
        let pad = Pad { name: "1".into(), at: pt(mm(5.0), mm(5.0)), angle: 0.0, layer: Layer::Copper(0), shape: PadShape::Round, size: pt(mm(1.0), mm(1.0)), bottom: None, expansion: Default::default(), hole: None, net: Some(NetId(0)) };
        b.items.push(Item { id: Id(1), origin: None, net: Some(NetId(0)), kind: pcb::Kind::Pad(pad) });
        assert_eq!(kinds(&b), vec![Kind::UnconnectedPin]);
        b.items.push(track(2, Layer::Copper(0), pt(mm(5.0), mm(5.0)), pt(mm(9.0), mm(5.0))));
        assert!(kinds(&b).is_empty());
    }

    #[test]
    fn routing_on_a_layer_the_rule_turns_off() {
        let mut r = Rule::new(RuleKind::RoutingLayers, "RoutingLayers", 1);
        r.set_values(&RuleValues::RoutingLayers(cf_rules::values::RoutingLayers { layers: vec![("TOP LAYER".into(), true), ("BOTTOM LAYER".into(), false)] }));
        let mut b = board(r);
        b.items.push(track(1, Layer::Copper(0), pt(mm(5.0), mm(5.0)), pt(mm(9.0), mm(5.0))));
        assert!(kinds(&b).is_empty());
        b.items.push(track(2, Layer::Copper(1), pt(mm(9.0), mm(5.0)), pt(mm(9.0), mm(9.0))));
        assert_eq!(kinds(&b), vec![Kind::RoutingLayer]);
    }
}
