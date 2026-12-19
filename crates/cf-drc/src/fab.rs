//! Placement and fabrication checks: copper inside keepout regions, overlapping component
//! courtyards (Altium's ComponentClearance) and silkscreen on exposed copper
//! (SilkToSolderMaskClearance).

use super::*;

/// Solder mask opening growth when the board has no SolderMaskExpansion rule (matches cf-gerber).
const MASK_EXPANSION: Coord = 50_000;

impl Ctx<'_> {
    pub(crate) fn fab(&mut self, board: &Board) {
        self.keepouts(board);
        if !self.switched_off(&RuleKind::ComponentClearance) {
            self.courtyards(board);
        }
        if !self.switched_off(&RuleKind::SilkToSolderMaskClearance) {
            self.silk_to_mask(board);
        }
        self.off_board(board);
    }

    /// Courtyards that leave the board outline, partly or wholly. Parts whose footprint marks the
    /// board edge (a [`Layer::BOARD_EDGE`] line, or a "PCB Edge" note as in KiCad's connectors)
    /// are meant to overhang it and are skipped.
    fn off_board(&mut self, board: &Board) {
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
        if ring.len() < 3 {
            return;
        }
        for c in &board.components {
            let marked = c.footprint.items.iter().any(|i| match &i.kind {
                pcb::Kind::Track { layer, .. } => *layer == Layer::BOARD_EDGE,
                pcb::Kind::Text(t) => t.text.to_ascii_lowercase().contains("pcb edge"),
                _ => false,
            });
            let Some(yard) = courtyard(c).filter(|_| !marked) else { continue };
            let out: Vec<Point> = yard.iter().copied().filter(|p| !cf_geom::ring_contains(&ring, *p)).collect();
            // A notch in the outline can bite into a courtyard whose corners are all on the board.
            let notch = ring.iter().find(|p| cf_geom::ring_contains(&yard, **p) && !yard.iter().any(|q| q.distance(**p) < 2.0));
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
    fn switched_off(&self, kind: &RuleKind) -> bool {
        let mut of = self.rules.iter().filter(|r| r.kind() == *kind).peekable();
        of.peek().is_some() && of.all(|r| !r.enabled())
    }

    /// Copper of any kind inside a keepout region of its layer (or of the all-layer KeepOut layer).
    fn keepouts(&mut self, board: &Board) {
        let mut zones: Vec<(Vec<usize>, Geo, ItemRef, Option<String>)> = vec![];
        let mut add = |cx: &Self, item: &Item, xf: Xf, comp: Option<&Component>| {
            let pcb::Kind::Region { layer, polygon, kind: RegionKind::KeepOut } = &item.kind else { return };
            let layers = if *layer == Layer::KeepOut { (0..cx.n()).collect() } else { cx.targets(*layer, xf.mirror()) };
            let ring: Vec<Point> = polygon.outline.iter().map(|p| xf.p(*p)).collect();
            let key = comp.map_or(ItemRef::Item(item.id), |c| ItemRef::Part { designator: c.designator.clone(), id: item.id });
            zones.push((layers, Geo::polygon(vec![ring]), key, comp.map(|c| c.designator.clone())));
        };
        for item in &board.items {
            add(self, item, Xf(None), None);
        }
        for comp in &board.components {
            for item in &comp.footprint.items {
                add(self, item, Xf(Some(comp.placement)), Some(comp));
            }
        }
        let mut seen: HashSet<(ItemRef, ItemRef)> = HashSet::new();
        for (layers, geo, key, designator) in &zones {
            for o in self.objs.iter().filter(|o| layers.contains(&o.layer)) {
                // A footprint's own keepout does not apply to its own copper.
                let own = matches!((&o.key, designator), (ItemRef::Pad { designator: d, .. } | ItemRef::Part { designator: d, .. }, Some(k)) if d == k);
                if own || !o.geo.bbox.intersects(&geo.bbox) {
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

    fn layer_label(&self, p: usize) -> String {
        if p == 0 {
            "Top Layer".into()
        } else if p + 1 == self.n() {
            "Bottom Layer".into()
        } else {
            format!("Mid-Layer {p}")
        }
    }

    /// Courtyards of parts on the same side must not overlap (or come closer than the
    /// ComponentClearance rule's gap, default 0).
    fn courtyards(&mut self, board: &Board) {
        let yards: Vec<(usize, Geo, Info)> = board
            .components
            .iter()
            .filter_map(|c| {
                let ring = courtyard(c)?;
                let info = Info { kind: ObjectKind::Component, net: None, classes: vec![], component: Some(c.designator.clone()), footprint: Some(c.footprint.name.clone()), layer: Some(if c.placement.mirror { "Bottom Layer" } else { "Top Layer" }.into()), polygon: None, name: None, hole: None };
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

    /// Silkscreen strokes closer to a solder mask opening than SilkToSolderMaskClearance's
    /// MINSILKSCREENTOMASKGAP (0, touching, when no rule applies). Fabs clip such silk, so the marking is lost.
    fn silk_to_mask(&mut self, board: &Board) {
        let expansion = cf_model::rules::board_wide(&board.rules, &RuleKind::SolderMaskExpansion).and_then(|r| r.length("EXPANSION")).map_or(MASK_EXPANSION, |l| l.0);
        let mut openings: [Vec<(Geo, ItemRef, Info)>; 2] = [vec![], vec![]];
        let mut silk: [Vec<(Geo, ItemRef, Info)>; 2] = [vec![], vec![]];
        let n = self.n();
        let mut visit = |cx: &Self, item: &Item, xf: Xf, comp: Option<&Component>| {
            let key = match (&item.kind, comp) {
                (pcb::Kind::Pad(p), Some(c)) => ItemRef::Pad { designator: c.designator.clone(), pad: p.name.clone() },
                (_, Some(c)) => ItemRef::Part { designator: c.designator.clone(), id: item.id },
                (_, None) => ItemRef::Item(item.id),
            };
            let side = |l: Layer| match l {
                Layer::TopOverlay => Some(usize::from(xf.mirror())),
                Layer::BottomOverlay => Some(usize::from(!xf.mirror())),
                _ => None,
            };
            match &item.kind {
                pcb::Kind::Pad(p) => {
                    let sides: Vec<usize> = match p.layer {
                        Layer::MultiLayer => vec![0, 1],
                        l => cx.cu_pos(l).map(|q| if xf.mirror() { n - 1 - q } else { q }).filter(|q| *q == 0 || *q + 1 == n).map(|q| usize::from(q != 0)).into_iter().collect(),
                    };
                    let size = p.size + pt(2 * expansion, 2 * expansion);
                    if let Some(g) = pad_geo(xf.p(p.at), xf.angle(p.angle), p.shape, size) {
                        let info = cx.info(item, xf, comp);
                        for s in sides {
                            openings[s].push((g.clone(), key.clone(), info.clone()));
                        }
                    }
                }
                pcb::Kind::Track { layer, a, b, width } => {
                    if let Some(s) = side(*layer) {
                        silk[s].push((Geo::capsule(xf.p(*a), xf.p(*b), *width), key, cx.info(item, xf, comp)));
                    }
                }
                pcb::Kind::Arc { layer, arc, width } => {
                    if let Some(s) = side(*layer) {
                        let info = cx.info(item, xf, comp);
                        for w in xf.arc(arc).flatten(2000).windows(2) {
                            silk[s].push((Geo::capsule(w[0], w[1], *width), key.clone(), info.clone()));
                        }
                    }
                }
                _ => {}
            }
        };
        for item in &board.items {
            visit(self, item, Xf(None), None);
        }
        for comp in &board.components {
            for item in &comp.footprint.items {
                visit(self, item, Xf(Some(comp.placement)), Some(comp));
            }
        }
        let mut seen: HashSet<(ItemRef, ItemRef)> = HashSet::new();
        for s in 0..2 {
            for (g, key, info) in &silk[s] {
                for (o, pad, pad_info) in &openings[s] {
                    // Altium's default rule scopes the pad first (IsPad) and the silk second.
                    let rule = applicable(self.rules, &RuleKind::SilkToSolderMaskClearance, pad_info, Some(info));
                    let gap = rule.and_then(|r| r.length("MINSILKSCREENTOMASKGAP")).map_or(0, |l| l.0);
                    if !g.bbox.inflate(gap).intersects(&o.bbox) {
                        continue;
                    }
                    let (d, at) = distance(g, o);
                    if (d > 0.0 && d + SLACK >= gap as f64) || !seen.insert((key.clone(), pad.clone())) {
                        continue;
                    }
                    let name = rule.map_or_else(|| format!("SilkToSolderMaskClearance {}", mm_str(gap)), |r| label(r, &mm_str(gap)));
                    let what = if d <= 0.0 { "runs onto".to_string() } else { format!("is {:.3} mm from", to_mm(d.round() as Coord)) };
                    let message = format!("{name}: silkscreen {key} {what} the mask opening of {pad}; fabs clip it, so move the silk away from the pad");
                    self.out.push(Violation { kind: Kind::SilkToSolderMask, message, at, items: vec![key.clone(), pad.clone()] });
                }
            }
        }
    }
}

/// A component's courtyard in world coordinates, shrunk by 1 um so touching courtyards do not
/// count as overlapping: the bounding box of its Mechanical 15 lines, or of its pads plus 0.25 mm
/// when it has none.
fn courtyard(c: &Component) -> Option<Vec<Point>> {
    let mut r = Rect::EMPTY;
    for i in &c.footprint.items {
        if let pcb::Kind::Track { layer, a, b, .. } = &i.kind
            && *layer == Layer::COURTYARD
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(name: &str, at: Point) -> Item {
        let pad = Pad { name: name.into(), at, angle: 0.0, layer: Layer::Copper(0), shape: PadShape::Rect, size: pt(mm(1.0), mm(1.0)), bottom: None, expansion: Default::default(), hole: None, net: None };
        Item { id: Id(1), origin: None, net: None, kind: pcb::Kind::Pad(pad) }
    }

    fn part(designator: &str, at: Point, items: Vec<Item>) -> Component {
        let footprint = Footprint { name: "X".into(), description: String::new(), items, bodies: vec![] };
        Component { id: Id(0), origin: None, designator: designator.into(), placement: Placement { at, rotation: 0.0, mirror: false }, footprint, params: vec![], unique_id: String::new(), locked: false }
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
        let polygon = cf_geom::Polygon { outline: square(pt(0, 0), mm(2.0)), holes: vec![] };
        b.items.push(Item { id: Id(5), origin: None, net: None, kind: pcb::Kind::Region { layer: Layer::KeepOut, polygon, kind: RegionKind::KeepOut } });
        b.components.push(part("R1", pt(mm(1.0), 0), vec![pad("1", pt(0, 0))]));
        assert_eq!(kinds(&b), vec![Kind::KeepOut]);
        b.components[0].placement.at = pt(mm(5.0), 0);
        assert!(kinds(&b).is_empty());
    }

    #[test]
    fn overlapping_courtyards_are_flagged_but_touching_ones_are_not() {
        let yard = |c: Point| -> Vec<Item> {
            let s = square(c, mm(1.0));
            (0..4).map(|i| Item { id: Id(9), origin: None, net: None, kind: pcb::Kind::Track { layer: Layer::COURTYARD, a: s[i], b: s[(i + 1) % 4], width: 50_000 } }).collect()
        };
        let mut b = Board { components: vec![part("U1", pt(0, 0), yard(pt(0, 0))), part("U2", pt(mm(1.5), 0), yard(pt(0, 0)))], ..Default::default() };
        assert_eq!(kinds(&b), vec![Kind::ComponentClearance]);
        b.components[1].placement.at = pt(mm(2.0), 0);
        assert!(kinds(&b).is_empty());
        // Bottom-side parts do not collide with top-side ones.
        b.components[1].placement = Placement { at: pt(mm(1.0), 0), rotation: 0.0, mirror: true };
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
        let mut b = Board { outline, components: vec![part("U1", pt(0, 0), yard())], ..Default::default() };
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
        b.components.push(part("R1", pt(0, 0), vec![pad("1", pt(0, 0)), silk(mm(0.6))]));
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
