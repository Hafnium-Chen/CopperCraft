//! Placement and fabrication checks: copper inside keepout regions, overlapping component
//! courtyards (Altium's ComponentClearance) and parts off the board.

use super::*;

impl Ctx<'_> {
    pub(crate) fn fab(&mut self, board: &Board) {
        self.keepouts(board);
        if !self.switched_off(&RuleKind::ComponentClearance) {
            self.courtyards(board);
        }
        self.off_board(board);
    }

    /// Courtyards that leave the board outline, partly or wholly. Parts whose footprint marks the
    /// board edge (a [`Layer::BOARD_EDGE`] line, or a "PCB Edge" note as in KiCad's connectors)
    /// are meant to overhang it and are skipped.
    fn off_board(&mut self, board: &Board) {
        let ring = outline_ring(board);
        if ring.len() < 3 {
            return;
        }
        for c in &board.components {
            let Some(yard) = courtyard(c).filter(|_| !at_edge(c)) else { continue };
            let out: Vec<Point> = yard.iter().copied().filter(|p| !coppercraft_geom::ring_contains(&ring, *p)).collect();
            // A notch in the outline can bite into a courtyard whose corners are all on the board.
            let notch = ring.iter().find(|p| coppercraft_geom::ring_contains(&yard, **p) && !yard.iter().any(|q| q.distance(**p) < 2.0));
            let at = match (out.first(), notch) {
                (Some(p), _) => *p,
                (None, Some(p)) => *p,
                (None, None) => continue,
            };
            let what = if out.len() == yard.len() { "is outside the board outline" } else { "overhangs the board edge" };
            let message = format!("{} {what}: move it onto the board (pcb.component.place), or grow the outline", c.designator);
            self.out.push(Violation { kind: Kind::ComponentOffBoard, message, at, items: vec![ItemRef::Part { designator: c.designator.clone(), id: Id(0) }] });
        }
    }

    /// The board has rules of `kind` but all are disabled: the designer turned the check off,
    /// so its default must not run either.
    pub(crate) fn switched_off(&self, kind: &RuleKind) -> bool {
        let mut of = self.rules.iter().filter(|r| r.kind() == *kind).peekable();
        of.peek().is_some() && of.all(|r| !r.enabled())
    }

    /// Copper of any kind inside a keepout region of its layer (or of the all-layer KeepOut layer).
    /// Copper that only meets the edge is outside it: Altium pours right up to a keepout. A
    /// keepout on a net (Altium files have them) lets that net's own copper in, and one for some
    /// kinds of object only ([`Board::keepout_kinds`]) lets the others in. A pad no bigger than its
    /// hole has no copper to keep out.
    fn keepouts(&mut self, board: &Board) {
        let some: HashMap<Id, &[KeptOut]> = board.keepout_kinds.iter().map(|k| (k.id, &k.kinds[..])).collect();
        let mut zones: Vec<Zone> = vec![];
        let mut add = |cx: &Self, item: &Item, xf: Place, comp: Option<&Component>| {
            let pcb::Kind::Region { layer, polygon, kind: RegionKind::KeepOut } = &item.kind else { return };
            let layers = if *layer == Layer::KeepOut { (0..cx.copper.count()).collect() } else { cx.copper.targets(*layer, xf.mirror()) };
            let ring: Vec<Point> = polygon.outline.iter().map(|p| xf.p(*p)).collect();
            let key = comp.map_or(ItemRef::Item(item.id), |c| ItemRef::Part { designator: c.designator.clone(), id: item.id });
            zones.push(Zone { layers, geo: Geo::polygon(vec![inset(&ring)]), key, part: comp.map(|c| c.designator.clone()), net: item.net.and_then(|n| board.net_name(n)), only: some.get(&item.id).copied() });
        };
        for item in &board.items {
            add(self, item, Place::FREE, None);
        }
        for comp in &board.components {
            for item in &comp.footprint.items {
                add(self, item, Place::of(comp), Some(comp));
            }
        }
        let mut seen: HashSet<(ItemRef, ItemRef)> = HashSet::new();
        for Zone { layers, geo, key, part, net, only } in &zones {
            for o in self.objs.iter().filter(|o| layers.contains(&o.layer)) {
                // A footprint's own keepout does not apply to its own copper.
                let own = matches!((&o.key, part), (ItemRef::Pad { designator: d, .. } | ItemRef::Part { designator: d, .. }, Some(k)) if d == k);
                if own || only.is_some_and(|kinds| !kinds.contains(&kept_out(&self.infos[o.info]))) || self.ringless.contains(&o.owner) || net.is_some() && *net == self.infos[o.info].net.as_deref() || !o.geo.bbox.intersects(&geo.bbox) {
                    continue;
                }
                let (d, at) = distance(geo, &o.geo);
                if d > TOUCH || !seen.insert((key.clone(), o.key.clone())) {
                    continue;
                }
                let message = format!("{} is inside keepout {key} on {}: move it out of the keepout or delete the keepout", o.key, self.layer_label(o.layer));
                self.out.push(Violation { kind: Kind::KeepOut, message, at, items: vec![key.clone(), o.key.clone()] });
            }
        }
    }

    pub(crate) fn layer_label(&self, p: usize) -> String {
        if p == 0 {
            "Top Layer".into()
        } else if p + 1 == self.copper.count() {
            "Bottom Layer".into()
        } else {
            format!("Mid-Layer {p}")
        }
    }

    /// Courtyards of parts on the same side must not overlap (or come closer than the
    /// ComponentClearance rule's gap, default 0). A negative gap switches the check off for the
    /// parts the rule names, as in Altium.
    fn courtyards(&mut self, board: &Board) {
        let yards: Vec<(usize, Geo, Info)> = board
            .components
            .iter()
            .filter_map(|c| {
                let ring = courtyard(c)?;
                let info = Info::part(board, c);
                Some((usize::from(c.placement.mirror), Geo::polygon(vec![ring]), info))
            })
            .collect();
        for (i, (side_a, a, ia)) in yards.iter().enumerate() {
            for (side_b, b, ib) in &yards[i + 1..] {
                if side_a != side_b {
                    continue;
                }
                let rule = applicable(self.rules, &RuleKind::ComponentClearance, ia, Some(ib));
                let gap = rule.and_then(|r| r.length("GAP")).map_or(0, |l| l.0);
                if gap < 0 {
                    continue;
                }
                if !a.bbox.inflate(gap).intersects(&b.bbox) {
                    continue;
                }
                let (d, at) = distance(a, b);
                // Courtyards were shrunk by 1 um, so touching ones are fine at a 0 gap.
                if d + SLACK >= gap as f64 && d > 0.0 {
                    continue;
                }
                let (da, db) = (ia.component.clone().unwrap_or_default(), ib.component.clone().unwrap_or_default());
                let what = if d <= 0.0 { "courtyards overlap".to_string() } else { format!("courtyards are {:.3} mm apart", to_mm(d.round() as Coord)) };
                let name = rule.map_or_else(|| format!("ComponentClearance {}", mm_str(gap)), |r| label(r, &mm_str(gap)));
                let message = format!("{name}: {da} and {db} {what}: move one of them (pcb.component.place)");
                let items = vec![ItemRef::Part { designator: da, id: Id(0) }, ItemRef::Part { designator: db, id: Id(0) }];
                self.out.push(Violation { kind: Kind::ComponentClearance, message, at, items });
            }
        }
    }
}

/// The board outline as one ring of points (arcs flattened).
pub(crate) fn outline_ring(board: &Board) -> Vec<Point> {
    let mut ring: Vec<Point> = vec![];
    for e in &board.outline {
        match e {
            Edge::Line { a, .. } => ring.push(*a),
            Edge::Arc { arc } => {
                let pts = arc.flatten(2000);
                ring.extend(&pts[..pts.len().saturating_sub(1)]);
            }
        }
    }
    ring
}

/// The footprint marks the board edge (a [`Layer::BOARD_EDGE`] line, or a "PCB Edge" note as in
/// KiCad's connectors): the part is meant to overhang it.
pub(crate) fn at_edge(c: &Component) -> bool {
    c.footprint.items.iter().any(|i| match &i.kind {
        pcb::Kind::Track { layer, .. } => *layer == Layer::BOARD_EDGE,
        pcb::Kind::Text(t) => t.text.to_ascii_lowercase().contains("pcb edge"),
        _ => false,
    })
}

/// A component's courtyard in world coordinates, shrunk by 1 um so touching courtyards do not
/// count as overlapping: the bounding box of its courtyard lines, or of its pads plus 0.25 mm
/// when it has none.
pub(crate) fn courtyard(c: &Component) -> Option<Vec<Point>> {
    let mut r = Rect::EMPTY;
    for i in &c.footprint.items {
        if let pcb::Kind::Track { layer, a, b, .. } = &i.kind
            && layer.is_courtyard()
        {
            r.add(*a);
            r.add(*b);
        }
    }
    if r.is_empty() {
        for i in &c.footprint.items {
            if let pcb::Kind::Pad(p) = &i.kind {
                let (hw, hh) = (p.size.x / 2, p.size.y / 2);
                for q in [pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)] {
                    r.add(q.rotated(p.angle) + p.at);
                }
            }
        }
        if r.is_empty() {
            return None;
        }
        r = r.inflate(mm(0.25));
    }
    let r = r.inflate(-1000);
    Some([r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)].into_iter().map(|p| c.placement.apply(p)).collect())
}

/// What a keepout for some kinds of object only takes this one for. An arc is track, and all other
/// copper that is no via or pad is copper.
fn kept_out(info: &Info) -> KeptOut {
    match info.kind {
        ObjectKind::Via => KeptOut::Via,
        ObjectKind::Track | ObjectKind::Arc => KeptOut::Track,
        ObjectKind::Pad if info.hole.is_some() => KeptOut::ThroughPad,
        ObjectKind::Pad => KeptOut::SmdPad,
        _ => KeptOut::Copper,
    }
}

/// A keepout: the copper layers it covers, the footprint it belongs to, the net it is on and the
/// kinds of object it keeps out, when not all.
struct Zone<'a> {
    layers: Vec<usize>,
    geo: Geo,
    key: ItemRef,
    part: Option<String>,
    net: Option<&'a str>,
    only: Option<&'a [KeptOut]>,
}

/// `ring` with every edge moved in by the 1 um that still counts as meeting it.
fn inset(ring: &[Point]) -> Vec<Point> {
    const EDGE: f64 = 1_000.0;
    let mut ring = ring.to_vec();
    ring.dedup();
    while ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    let n = ring.len();
    let area: f64 = (0..n).map(|i| (ring[i], ring[(i + 1) % n])).map(|(a, b)| a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64).sum();
    // The unit normal of the edge from `a` to `b`, pointing into the ring.
    let normal = |a: Point, b: Point| {
        let len = a.distance(b) * area.signum();
        ((a.y - b.y) as f64 / len, (b.x - a.x) as f64 / len)
    };
    (0..n).map(|i| {
        let (u, v) = (normal(ring[(i + n - 1) % n], ring[i]), normal(ring[i], ring[(i + 1) % n]));
        // Both edges move by EDGE where the corner moves by this; a needle's tip moves less.
        let k = EDGE / (1.0 + u.0 * v.0 + u.1 * v.1).max(0.25);
        pt(ring[i].x + ((u.0 + v.0) * k).round() as i64, ring[i].y + ((u.1 + v.1) * k).round() as i64)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(name: &str, at: Point) -> Item {
        let pad = Pad { name: name.into(), at, angle: 0.0, layer: Layer::Copper(0), shape: PadShape::Rect, size: pt(mm(1.0), mm(1.0)), bottom: None, mid: None, expansion: Default::default(), hole: None, net: None };
        Item { id: Id(1), origin: None, net: None, kind: pcb::Kind::Pad(pad) }
    }

    fn part(designator: &str, at: Point, items: Vec<Item>) -> Component {
        let footprint = Footprint { name: "X".into(), description: String::new(), items, bodies: vec![] };
        Component { part: Default::default(), id: Id(0), origin: None, designator: designator.into(), placement: coppercraft_model::geom::BoardPlacement { at, rotation: 0.0, mirror: false }, footprint, params: vec![], unique_id: String::new(), locked: false }
    }

    fn square(c: Point, half: Coord) -> Vec<Point> {
        vec![c + pt(-half, -half), c + pt(half, -half), c + pt(half, half), c + pt(-half, half)]
    }

    fn kinds(b: &Board) -> Vec<Kind> {
        check(b).into_iter().map(|v| v.kind).collect()
    }

    #[test]
    fn copper_in_a_keepout_is_flagged() {
        let mut b = Board::default();
        let polygon = coppercraft_geom::Polygon { outline: square(pt(0, 0), mm(2.0)), holes: vec![] };
        b.items.push(Item { id: Id(5), origin: None, net: None, kind: pcb::Kind::Region { layer: Layer::KeepOut, polygon, kind: RegionKind::KeepOut } }.into());
        b.components.push(part("R1", pt(mm(1.0), 0), vec![pad("1", pt(0, 0))]).into());
        assert_eq!(kinds(&b), vec![Kind::KeepOut]);
        b.components[0].placement.at = pt(mm(5.0), 0);
        assert!(kinds(&b).is_empty());
        // Copper up to the edge is outside; a little further in is not.
        let fill = |x: Coord| pcb::Kind::Fill { layer: Layer::Copper(0), a: pt(x, 0), b: pt(mm(4.0), mm(1.0)), angle: 0.0 };
        b.components.clear();
        b.nets.push(coppercraft_model::pcb::Net { name: "GND".into() });
        b.items.push(Item { id: Id(6), origin: None, net: Some(NetId(0)), kind: fill(mm(2.0) - 1) }.into());
        assert!(kinds(&b).is_empty(), "{:?}", check(&b));
        b.items[1].kind = fill(mm(1.99));
        assert_eq!(kinds(&b), vec![Kind::KeepOut]);
        // A keepout on GND lets GND in, and nothing else.
        b.items[0].net = Some(NetId(0));
        assert!(kinds(&b).is_empty(), "{:?}", check(&b));
        let mut mount = pad("1", pt(mm(1.0), 0));
        let pcb::Kind::Pad(p) = &mut mount.kind else { unreachable!() };
        (p.net, p.layer) = (Some(NetId(0)), Layer::MultiLayer);
        p.hole = Some(pcb::Hole { diameter: p.size.x, slot: None, plated: false });
        b.items.push(mount.into());
        assert!(kinds(&b).is_empty(), "{:?}", check(&b));
        b.items.pop();
        b.items[1].net = None;
        assert_eq!(kinds(&b), vec![Kind::NoNet, Kind::KeepOut]);
    }

    #[test]
    fn a_keepout_for_some_kinds_of_object_lets_the_others_in() {
        let mut b = Board::default();
        let polygon = coppercraft_geom::Polygon { outline: square(pt(0, 0), mm(9.0)), holes: vec![] };
        let mut add = |id, kind| b.items.push(Item { id: Id(id), origin: None, net: None, kind }.into());
        add(5, pcb::Kind::Region { layer: Layer::Copper(0), polygon, kind: RegionKind::KeepOut });
        let (top, at) = (Layer::Copper(0), |x: f64| pt(mm(x), 0));
        add(1, pcb::Kind::Via(Via { at: at(-6.0), diameter: mm(0.6), hole: mm(0.3), from: top, to: Layer::Copper(1), mask: Default::default() }));
        add(2, pcb::Kind::Track { layer: top, a: at(-4.0), b: at(-3.0), width: mm(0.2) });
        add(3, pcb::Kind::Arc { layer: top, arc: coppercraft_geom::Arc { centre: at(-1.5), radius: mm(0.5), start: 0.0, sweep: 90.0 }, width: mm(0.2) });
        add(4, pcb::Kind::Fill { layer: top, a: at(0.0), b: pt(mm(1.0), mm(1.0)), angle: 0.0 });
        let (smd, mut through) = (pad("1", at(3.0)), pad("2", at(6.0)));
        let pcb::Kind::Pad(p) = &mut through.kind else { unreachable!() };
        (p.layer, p.hole) = (Layer::MultiLayer, Some(pcb::Hole { diameter: mm(0.5), slot: None, plated: true }));
        for (id, i) in [(6, smd), (7, through)] {
            add(id, i.kind);
        }
        let inside = |b: &Board| {
            let mut ids: Vec<u64> = check(b).iter().filter(|v| v.kind == Kind::KeepOut).map(|v| match v.items[1] { ItemRef::Item(id) => id.0, _ => 0 }).collect();
            ids.sort_unstable();
            ids
        };
        assert_eq!(inside(&b), [1, 2, 3, 4, 6, 7]);
        for (kind, ids) in [(KeptOut::Via, &[1][..]), (KeptOut::Track, &[2, 3]), (KeptOut::Copper, &[4]), (KeptOut::SmdPad, &[6]), (KeptOut::ThroughPad, &[7])] {
            b.keepout_kinds = vec![KeepOutKinds { id: Id(5), kinds: vec![kind] }];
            assert_eq!(inside(&b), ids, "{kind:?}");
        }
        // What another keepout keeps out changes nothing here.
        b.keepout_kinds[0].id = Id(99);
        assert_eq!(inside(&b).len(), 6);
    }

    #[test]
    fn a_pad_with_no_copper_round_its_hole_may_stand_in_a_keepout() {
        let mut b = Board::default();
        let polygon = coppercraft_geom::Polygon { outline: square(pt(0, 0), mm(3.0)), holes: vec![] };
        b.items.push(Item { id: Id(5), origin: None, net: None, kind: pcb::Kind::Region { layer: Layer::KeepOut, polygon, kind: RegionKind::KeepOut } }.into());
        let mount = |hole: Coord| {
            let mut i = pad("1", pt(0, 0));
            let pcb::Kind::Pad(p) = &mut i.kind else { unreachable!() };
            p.layer = Layer::MultiLayer;
            p.hole = Some(pcb::Hole { diameter: hole, slot: None, plated: false });
            let ring = p.size.x > hole;
            (i, ring)
        };
        let in_keepout = |b: &Board| check(b).iter().any(|v| v.kind == Kind::KeepOut);
        for hole in [mm(0.3), mm(20.0)] {
            let (i, ring) = mount(hole);
            b.components = vec![part("H1", pt(0, 0), vec![i]).into()];
            assert_eq!(in_keepout(&b), ring, "hole of {hole}");
        }
    }

    #[test]
    fn a_negative_component_clearance_switches_the_check_off_for_its_parts() {
        let at = |x: f64| pt(mm(x), 0);
        let mut b = Board { components: ["U1", "U2", "U3"].iter().zip([0.0, 0.5, 1.0]).map(|(d, x)| part(d, at(x), vec![pad("1", pt(0, 0))]).into()).collect(), ..Default::default() };
        let mut r = Rule::new(RuleKind::ComponentClearance, "Pair", 1);
        r.set("GAP", "-1mm");
        r.set("SCOPE1EXPRESSION", "InComponent('U1')");
        r.set("SCOPE2EXPRESSION", "InComponent('U2')");
        b.rules.push(r);
        let pairs: Vec<String> = check(&b).iter().filter(|v| v.kind == Kind::ComponentClearance).map(|v| v.message.clone()).collect();
        assert!(!pairs.is_empty() && pairs.iter().all(|m| m.contains("U3")), "{pairs:?}");
    }

    #[test]
    fn overlapping_courtyards_are_flagged_but_touching_ones_are_not() {
        let yard = |c: Point| -> Vec<Item> {
            let s = square(c, mm(1.0));
            (0..4).map(|i| Item { id: Id(9), origin: None, net: None, kind: pcb::Kind::Track { layer: Layer::COURTYARD, a: s[i], b: s[(i + 1) % 4], width: 50_000 } }).collect()
        };
        let mut b = Board { components: vec![part("U1", pt(0, 0), yard(pt(0, 0))), part("U2", pt(mm(1.5), 0), yard(pt(0, 0)))].into_iter().map(Into::into).collect(), ..Default::default() };
        assert_eq!(kinds(&b), vec![Kind::ComponentClearance]);
        // Touching courtyards are closer than Altium's default 10 mil Component Clearance.
        b.components[1].placement.at = pt(mm(2.0), 0);
        assert_eq!(kinds(&b), vec![Kind::ComponentClearance]);
        b.components[1].placement.at = pt(mm(2.3), 0);
        assert!(kinds(&b).is_empty());
        // Bottom-side parts do not collide with top-side ones.
        b.components[1].placement = coppercraft_model::geom::BoardPlacement { at: pt(mm(1.0), 0), rotation: 180.0, mirror: true };
        assert!(kinds(&b).is_empty());
    }

    #[test]
    fn parts_off_or_over_the_board_edge_are_flagged_unless_marked() {
        let yard = || -> Vec<Item> {
            let s = square(pt(0, 0), mm(1.0));
            (0..4).map(|i| Item { id: Id(9), origin: None, net: None, kind: pcb::Kind::Track { layer: Layer::COURTYARD, a: s[i], b: s[(i + 1) % 4], width: 50_000 } }).collect()
        };
        let o = square(pt(0, 0), mm(10.0));
        let outline = (0..4).map(|i| Edge::Line { a: o[i], b: o[(i + 1) % 4] }).collect();
        let mut b = Board { outline, components: vec![part("U1", pt(0, 0), yard())].into_iter().map(Into::into).collect(), ..Default::default() };
        assert!(kinds(&b).is_empty());
        // Touching the edge from inside is fine, poking 0.5 mm past it is not.
        b.components[0].placement.at = pt(mm(9.0), 0);
        assert!(kinds(&b).is_empty());
        b.components[0].placement.at = pt(mm(9.5), 0);
        let v = check(&b);
        assert_eq!(v.iter().map(|v| v.kind).collect::<Vec<_>>(), vec![Kind::ComponentOffBoard]);
        assert_eq!(v[0].kind.severity(), "warning", "Altium has no such rule, so it never blocks");
        assert!(v[0].message.contains("U1 overhangs the board edge"), "{}", v[0].message);
        b.components[0].placement.at = pt(mm(30.0), 0);
        assert!(check(&b)[0].message.contains("U1 is outside the board outline"));
        // An edge connector marks where the board edge goes and may overhang it.
        b.components[0].placement.at = pt(mm(9.5), 0);
        b.components[0].footprint.items.push(Item { id: Id(10), origin: None, net: None, kind: pcb::Kind::Track { layer: Layer::BOARD_EDGE, a: pt(mm(0.5), mm(-1.0)), b: pt(mm(0.5), mm(1.0)), width: 100_000 } });
        assert!(kinds(&b).is_empty());
    }

    #[test]
    fn silk_on_a_pad_is_flagged() {
        let silk = |y: Coord| Item { id: Id(2), origin: None, net: None, kind: pcb::Kind::Track { layer: Layer::TopOverlay, a: pt(mm(-2.0), y), b: pt(mm(2.0), y), width: mm(0.15) } };
        let mut b = Board::default();
        b.components.push(part("R1", pt(0, 0), vec![pad("1", pt(0, 0)), silk(mm(0.6))]).into());
        assert_eq!(kinds(&b), vec![Kind::SilkToSolderMask]);
        // A disabled rule of the kind turns the check off, and so does DRCCHECK=FALSE.
        let mut r = Rule::new(RuleKind::SilkToSolderMaskClearance, "Silk", 1);
        r.set_enabled(false);
        b.rules.push(r);
        assert!(kinds(&b).is_empty());
        b.rules[0].set_enabled(true);
        assert_eq!(kinds(&b), vec![Kind::SilkToSolderMask]);
        b.rules[0].set("DRCCHECK", "FALSE");
        assert!(kinds(&b).is_empty());
        b.rules.clear();
        b.components[0].footprint.items[1] = silk(mm(0.7));
        assert!(kinds(&b).is_empty());
    }
}
