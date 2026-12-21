//! Fabrication checks on the outer layers and the drills: silkscreen near solder mask openings
//! (SilkToSolderMaskClearance) and near other silkscreen (SilkToSilkClearance), thin solder mask
//! webs between openings (MinimumSolderMaskSliver), holes too close together
//! (HoleToHoleClearance), track ends that connect to nothing (NetAntennae) and parts taller than
//! allowed (Height).

use super::*;

/// Solder mask opening growth when the board has no SolderMaskExpansion rule (matches coppercraft-gerber).
const MASK_EXPANSION: Coord = 50_000;

/// A shape on the silk or solder mask layer of one side. Shapes of one `group` are one object
/// (a footprint's silk, a pad) and are not checked against each other.
struct Shape {
    geo: Geo,
    key: ItemRef,
    info: Info,
    group: usize,
}

/// Silk and mask shapes by side (0 top, 1 bottom, as seen in the world).
#[derive(Default)]
struct Outer {
    silk: [Vec<Shape>; 2],
    mask: [Vec<Shape>; 2],
}

/// Every pair of shapes (by index) whose bounding boxes come within `margin` of each other.
fn near_pairs(shapes: &[&Shape], margin: Coord, mut f: impl FnMut(usize, usize)) {
    let mut idx: Vec<usize> = (0..shapes.len()).collect();
    idx.sort_by_key(|&i| shapes[i].geo.bbox.min.x);
    for (a, &i) in idx.iter().enumerate() {
        let bi = shapes[i].geo.bbox.inflate(margin);
        for &j in &idx[a + 1..] {
            let bj = shapes[j].geo.bbox;
            if bj.min.x > bi.max.x {
                break;
            }
            if bi.intersects(&bj) {
                f(i, j);
            }
        }
    }
}

/// The largest length `key` of any rule of `kind`, so a sweep can skip pairs further apart.
fn widest(rules: &[Rule], kind: &RuleKind, key: &str) -> Coord {
    of_kind(rules, kind).iter().filter_map(|r| r.length(key)).map(|l| l.0).max().unwrap_or(0).max(0)
}

/// Pairs are reported once whichever way round they were found.
fn ordered(a: &ItemRef, b: &ItemRef) -> (ItemRef, ItemRef) {
    if a <= b { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) }
}

/// The box a text's strokes (or TrueType outlines) fill, grown by half the stroke, in the world.
/// Altium checks text by its rectangle too, and the box does not change when upside down text is
/// turned to read.
fn text_box(t: &Text, xf: Xf) -> Option<Vec<Point>> {
    let r: Rect = match &t.font {
        coppercraft_model::pcb::TextFont::Stroke => coppercraft_gerber::font::strokes(&t.text, t.height, t.mirror).iter().flat_map(|(a, b)| [*a, *b]).collect(),
        coppercraft_model::pcb::TextFont::TrueType { family, bold, italic } => {
            coppercraft_gerber::ttf::outlines(&t.text, family, *bold, *italic, t.height, t.mirror).iter().flat_map(|p| p.outline.iter().copied()).collect()
        }
    };
    if r.is_empty() {
        return None;
    }
    let r = if t.font.is_stroke() { r.inflate(t.stroke / 2) } else { r };
    Some([r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)].iter().map(|p| xf.p(t.at + p.rotated(t.angle))).collect())
}

impl Ctx<'_> {
    pub(crate) fn mfg(&mut self, board: &Board) {
        let outer = self.outer(board);
        if !self.switched_off(&RuleKind::SilkToSolderMaskClearance) {
            self.silk_to_mask(&outer);
        }
        self.silk_to_silk(&outer);
        self.slivers(&outer);
        self.hole_to_hole(board);
        self.antennae();
        self.heights(board);
    }

    /// The silk and solder mask shapes of both sides, as the Gerbers draw them: pad openings
    /// grow by the pad's mask expansion (else the board's SolderMaskExpansion), vias are tented.
    fn outer(&self, board: &Board) -> Outer {
        let expansion = coppercraft_model::rules::board_wide(&board.rules, &RuleKind::SolderMaskExpansion).and_then(|r| r.length("EXPANSION")).map_or(MASK_EXPANSION, |l| l.0);
        let mut out = Outer::default();
        let mut groups = 1;
        let n = self.n();
        let mut visit = |cx: &Self, item: &Item, xf: Xf, comp: Option<&Component>, outline: usize| {
            let key = match (&item.kind, comp) {
                (pcb::Kind::Pad(p), Some(c)) => ItemRef::Pad { designator: c.designator.clone(), pad: p.name.clone() },
                (_, Some(c)) => ItemRef::Part { designator: c.designator.clone(), id: item.id },
                (_, None) => ItemRef::Item(item.id),
            };
            // Pads, mask shapes and free text are each one object.
            let own = groups;
            groups += 1;
            let side = |top: bool| usize::from(top == xf.mirror());
            let (layer, geos, group) = match &item.kind {
                pcb::Kind::Pad(p) => {
                    let sides: Vec<usize> = match p.layer {
                        Layer::MultiLayer => vec![0, 1],
                        l => cx.cu_pos(l).map(|q| if xf.mirror() { n - 1 - q } else { q }).filter(|q| *q == 0 || *q + 1 == n).map(|q| usize::from(q != 0)).into_iter().collect(),
                    };
                    let e = p.expansion.mask.unwrap_or(expansion);
                    let size = p.size + pt(2 * e, 2 * e);
                    let Some(g) = pad_geo(xf.p(p.at), xf.angle(p.angle), p.shape, size) else { return };
                    let info = cx.info(item, xf, comp);
                    for s in sides {
                        out.mask[s].push(Shape { geo: g.clone(), key: key.clone(), info: info.clone(), group: own });
                    }
                    return;
                }
                pcb::Kind::Track { layer, a, b, width } => (*layer, vec![Geo::capsule(xf.p(*a), xf.p(*b), *width)], outline),
                pcb::Kind::Arc { layer, arc, width } => (*layer, xf.arc(arc).flatten(2000).windows(2).map(|w| Geo::capsule(w[0], w[1], *width)).collect(), outline),
                pcb::Kind::Fill { layer, a, b, angle } => {
                    let c = pt((a.x + b.x) / 2, (a.y + b.y) / 2);
                    let (hw, hh) = ((b.x - a.x).abs() / 2, (b.y - a.y).abs() / 2);
                    let ring = [pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)].iter().map(|p| xf.p(p.rotated(*angle) + c)).collect();
                    (*layer, vec![Geo::polygon(vec![ring])], outline)
                }
                pcb::Kind::Region { layer, polygon, .. } => {
                    let rings = std::iter::once(&polygon.outline).chain(polygon.holes.iter()).map(|r| r.iter().map(|p| xf.p(*p)).collect()).collect();
                    (*layer, vec![Geo::polygon(rings)], outline)
                }
                pcb::Kind::Text(t) => {
                    let Some(ring) = text_box(t, xf) else { return };
                    // A footprint's own text is part of it; free text stands alone.
                    (t.layer, vec![Geo::polygon(vec![ring])], if comp.is_some() { outline } else { own })
                }
                _ => return,
            };
            let (list, s) = match layer {
                Layer::TopOverlay => (&mut out.silk, side(true)),
                Layer::BottomOverlay => (&mut out.silk, side(false)),
                Layer::TopSolder => (&mut out.mask, side(true)),
                Layer::BottomSolder => (&mut out.mask, side(false)),
                _ => return,
            };
            // Mask shapes drawn by hand are each their own opening.
            let group = if matches!(layer, Layer::TopSolder | Layer::BottomSolder) { own } else { group };
            let info = cx.info(item, xf, comp);
            list[s].extend(geos.into_iter().map(|geo| Shape { geo, key: key.clone(), info: info.clone(), group }));
        };
        // Free strokes are group 0, so a box drawn from four lines is one object.
        for item in &board.items {
            visit(self, item, Xf(None), None, 0);
        }
        // A footprint's strokes are one object, numbered down from the top so they never meet the per-item ones.
        for (k, comp) in board.components.iter().enumerate() {
            for item in &comp.footprint.items {
                visit(self, item, Xf(Some(comp.placement.xf())), Some(comp), usize::MAX - k);
            }
        }
        out
    }

    /// Silkscreen closer to a solder mask opening than SilkToSolderMaskClearance's
    /// MINSILKSCREENTOMASKGAP (0, touching, when no rule applies). Fabs clip such silk, so the
    /// marking is lost.
    fn silk_to_mask(&mut self, outer: &Outer) {
        let margin = widest(self.rules, &RuleKind::SilkToSolderMaskClearance, "MINSILKSCREENTOMASKGAP");
        let mut seen: HashSet<(ItemRef, ItemRef)> = HashSet::new();
        let mut found = vec![];
        for s in 0..2 {
            let all: Vec<&Shape> = outer.silk[s].iter().chain(&outer.mask[s]).collect();
            let silk = outer.silk[s].len();
            near_pairs(&all, margin, |i, j| {
                let (g, o) = match (i < silk, j < silk) {
                    (true, false) => (all[i], all[j]),
                    (false, true) => (all[j], all[i]),
                    _ => return,
                };
                // Altium's default rule scopes the pad first (IsPad) and the silk second.
                let rule = applicable(self.rules, &RuleKind::SilkToSolderMaskClearance, &o.info, Some(&g.info));
                let gap = rule.and_then(|r| r.length("MINSILKSCREENTOMASKGAP")).map_or(0, |l| l.0);
                if !g.geo.bbox.inflate(gap).intersects(&o.geo.bbox) {
                    return;
                }
                let (d, at) = distance(&g.geo, &o.geo);
                if (d > 0.0 && d + SLACK >= gap as f64) || !seen.insert((g.key.clone(), o.key.clone())) {
                    return;
                }
                let name = rule.map_or_else(|| format!("SilkToSolderMaskClearance {}", mm_str(gap)), |r| label(r, &mm_str(gap)));
                let what = if d <= 0.0 { "runs onto".to_string() } else { format!("is {:.3} mm from", to_mm(d.round() as Coord)) };
                let message = format!("{name}: silkscreen {} {what} the mask opening of {}; fabs clip it, so move the silk away from the opening", g.key, o.key);
                found.push(Violation { kind: Kind::SilkToSolderMask, message, at, items: vec![g.key.clone(), o.key.clone()] });
            });
        }
        self.out.extend(found);
    }

    /// Silkscreen of different objects closer than SilkToSilkClearance's gap: printed marks
    /// that run into each other cannot be read. Checked only where a rule applies.
    fn silk_to_silk(&mut self, outer: &Outer) {
        let margin = widest(self.rules, &RuleKind::SilkToSilkClearance, "SILKTOSILKCLEARANCE");
        let mut seen: HashSet<(ItemRef, ItemRef)> = HashSet::new();
        let mut found = vec![];
        for s in 0..2 {
            let all: Vec<&Shape> = outer.silk[s].iter().collect();
            near_pairs(&all, margin, |i, j| {
                let (a, b) = (all[i], all[j]);
                if a.group == b.group {
                    return;
                }
                let Some(rule) = applicable(self.rules, &RuleKind::SilkToSilkClearance, &a.info, Some(&b.info)) else { return };
                let Some(gap) = rule.length("SILKTOSILKCLEARANCE").map(|l| l.0) else { return };
                let (d, at) = distance(&a.geo, &b.geo);
                if d + SLACK >= gap as f64 {
                    return;
                }
                let (ka, kb) = ordered(&a.key, &b.key);
                if !seen.insert((ka.clone(), kb.clone())) {
                    return;
                }
                let what = if d <= 0.0 { "overlap".to_string() } else { format!("are {:.3} mm apart", to_mm(d.round() as Coord)) };
                let message = format!("{}: silkscreen {ka} and {kb} {what}; move one of them (pcb.move) so both stay readable", label(rule, &mm_str(gap)));
                found.push(Violation { kind: Kind::SilkToSilk, message, at, items: vec![ka, kb] });
            });
        }
        self.out.extend(found);
    }

    /// Solder mask webs between two openings thinner than MinimumSolderMaskSliver's width: the
    /// fab cannot hold them and they flake off. Openings that touch merge into one and are fine.
    fn slivers(&mut self, outer: &Outer) {
        let margin = widest(self.rules, &RuleKind::MinimumSolderMaskSliver, "MINSOLDERMASKWIDTH");
        let mut seen: HashSet<(ItemRef, ItemRef)> = HashSet::new();
        let mut found = vec![];
        for s in 0..2 {
            let all: Vec<&Shape> = outer.mask[s].iter().collect();
            near_pairs(&all, margin, |i, j| {
                let (a, b) = (all[i], all[j]);
                if a.group == b.group || a.key == b.key {
                    return;
                }
                let Some(rule) = applicable(self.rules, &RuleKind::MinimumSolderMaskSliver, &a.info, Some(&b.info)) else { return };
                let Some(min) = rule.length("MINSOLDERMASKWIDTH").map(|l| l.0) else { return };
                let (d, at) = distance(&a.geo, &b.geo);
                if d <= TOUCH || d + SLACK >= min as f64 {
                    return;
                }
                let (ka, kb) = ordered(&a.key, &b.key);
                if !seen.insert((ka.clone(), kb.clone())) {
                    return;
                }
                let message = format!(
                    "{}: the solder mask between {ka} and {kb} is {:.3} mm wide; shrink the mask expansion (SolderMaskExpansion rule or the pads' own) or lower this rule to what the fab can hold",
                    label(rule, &mm_str(min)),
                    to_mm(d.round() as Coord)
                );
                found.push(Violation { kind: Kind::MaskSliver, message, at, items: vec![ka, kb] });
            });
        }
        self.out.extend(found);
    }

    /// Drilled holes (pad holes, slots and vias) closer than HoleToHoleClearance's gap, edge
    /// to edge. Vias whose layer spans do not overlap are drilled separately and are skipped.
    fn hole_to_hole(&mut self, board: &Board) {
        let n = self.n();
        let mut holes: Vec<Shape> = vec![];
        let mut spans: Vec<(usize, usize)> = vec![];
        let mut visit = |cx: &Self, item: &Item, xf: Xf, comp: Option<&Component>| {
            let key = match (&item.kind, comp) {
                (pcb::Kind::Pad(p), Some(c)) => ItemRef::Pad { designator: c.designator.clone(), pad: p.name.clone() },
                (_, Some(c)) => ItemRef::Part { designator: c.designator.clone(), id: item.id },
                (_, None) => ItemRef::Item(item.id),
            };
            let (geo, span) = match &item.kind {
                pcb::Kind::Via(v) => {
                    let (Some(a), Some(b)) = (cx.cu_pos(v.from), cx.cu_pos(v.to)) else { return };
                    (Geo::capsule(xf.p(v.at), xf.p(v.at), v.hole), (a.min(b), a.max(b)))
                }
                pcb::Kind::Pad(p) => {
                    let Some(h) = &p.hole else { return };
                    let at = xf.p(p.at);
                    let half = h.slot.filter(|s| *s > h.diameter).map_or(Point::ZERO, |len| pt((len - h.diameter) / 2, 0).rotated(xf.angle(p.angle)));
                    (Geo::capsule(at - half, at + half, h.diameter), (0, n.saturating_sub(1)))
                }
                _ => return,
            };
            let group = holes.len();
            holes.push(Shape { geo, key, info: cx.info(item, xf, comp), group });
            spans.push(span);
        };
        for item in &board.items {
            visit(self, item, Xf(None), None);
        }
        for comp in &board.components {
            for item in &comp.footprint.items {
                visit(self, item, Xf(Some(comp.placement.xf())), Some(comp));
            }
        }
        let margin = widest(self.rules, &RuleKind::HoleToHoleClearance, "GAP");
        let all: Vec<&Shape> = holes.iter().collect();
        let mut found = vec![];
        near_pairs(&all, margin, |i, j| {
                let (a, b) = (all[i], all[j]);
            let ((a0, a1), (b0, b1)) = (spans[a.group], spans[b.group]);
            if a.key == b.key || a1 < b0 || b1 < a0 {
                return;
            }
            let Some(rule) = applicable(self.rules, &RuleKind::HoleToHoleClearance, &a.info, Some(&b.info)) else { return };
            let Some(gap) = rule.length("GAP").map(|l| l.0) else { return };
            let (d, at) = distance(&a.geo, &b.geo);
            if d + SLACK >= gap as f64 {
                return;
            }
            let (ka, kb) = ordered(&a.key, &b.key);
            let what = if d <= 0.0 { "overlap".to_string() } else { format!("are {:.3} mm apart", to_mm(d.round() as Coord)) };
            let message = format!("{}: the holes of {ka} and {kb} {what}; the drill would break through, so move one of them", label(rule, &mm_str(gap)));
            found.push(Violation { kind: Kind::HoleToHole, message, at, items: vec![ka, kb] });
        });
        self.out.extend(found);
    }

    /// Track and arc ends on a net that touch no other copper of that net on their layer:
    /// stubs left over from routing, which act as antennas. NetAntennae's tolerance lets an end
    /// fall that far short of what it should reach.
    fn antennae(&mut self) {
        const CELL: Coord = 1_000_000;
        let cell = |p: Point| (p.x.div_euclid(CELL), p.y.div_euclid(CELL));
        let mut grid: HashMap<(usize, i64, i64), Vec<usize>> = HashMap::new();
        // The free ends of each track or arc: points one of its segments ends on an odd number of times.
        let mut ends: HashMap<(usize, usize), Vec<(Point, u32)>> = HashMap::new();
        let mut widths: HashMap<usize, Coord> = HashMap::new();
        for (i, o) in self.objs.iter().enumerate() {
            if o.net.is_none() {
                continue;
            }
            let (lo, hi) = (cell(o.geo.bbox.min), cell(o.geo.bbox.max));
            for x in lo.0..=hi.0 {
                for y in lo.1..=hi.1 {
                    grid.entry((o.layer, x, y)).or_default().push(i);
                }
            }
            if matches!(self.infos[o.info].kind, ObjectKind::Track | ObjectKind::Arc) {
                widths.insert(o.owner, (2.0 * o.geo.r).round() as Coord);
                let list = ends.entry((o.owner, o.layer)).or_default();
                for &(a, b) in &o.geo.segs {
                    if a == b {
                        continue;
                    }
                    for p in [a, b] {
                        match list.iter_mut().find(|(q, _)| *q == p) {
                            Some(e) => e.1 += 1,
                            None => list.push((p, 1)),
                        }
                    }
                }
            }
        }
        let mut first: HashMap<usize, usize> = HashMap::new();
        for (i, o) in self.objs.iter().enumerate() {
            first.entry(o.owner).or_insert(i);
        }
        let mut keys: Vec<_> = ends.keys().copied().collect();
        keys.sort_unstable();
        let mut found = vec![];
        for (owner, layer) in keys {
            let Some(rule) = applicable(self.rules, &RuleKind::NetAntennae, &self.infos[owner], None) else { continue };
            let head = &self.objs[first[&owner]];
            let (net, key) = (head.net, head.key.clone());
            let tolerance = rule.length("NETANTENNAETOLERANCE").map_or(0, |l| l.0) as f64;
            for &(p, count) in &ends[&(owner, layer)] {
                if count % 2 == 0 {
                    continue;
                }
                // The end's round cap is copper too: it joins whatever it overlaps.
                let probe = Geo::capsule(p, p, widths[&owner]);
                let reach = probe.bbox.inflate(tolerance.ceil() as Coord + 1);
                let (lo, hi) = (cell(reach.min), cell(reach.max));
                let joined = (lo.0..=hi.0).flat_map(|x| (lo.1..=hi.1).map(move |y| (layer, x, y))).filter_map(|k| grid.get(&k)).flatten().any(|&j| {
                    let o = &self.objs[j];
                    o.owner != owner && o.net == net && distance(&probe, &o.geo).0 <= TOUCH + tolerance
                });
                if joined {
                    continue;
                }
                let message = format!(
                    "{}: {key} ends at ({:.3}, {:.3}) mm on {} without reaching anything else on its net; route it on to a pad, via or track, or delete the stub (edit.delete)",
                    label(rule, ""),
                    to_mm(p.x),
                    to_mm(p.y),
                    self.layer_label(layer)
                );
                found.push(Violation { kind: Kind::NetAntenna, message, at: p, items: vec![key.clone()] });
            }
        }
        self.out.extend(found);
    }

    /// Components whose tallest 3D body is outside the Height rule's min..max. Parts without
    /// bodies have no height and are skipped.
    fn heights(&mut self, board: &Board) {
        for c in &board.components {
            let Some(h) = c.footprint.bodies.iter().map(|b| b.height.max(b.standoff)).max().filter(|h| *h > 0) else { continue };
            let info = Info { kind: ObjectKind::Component, net: None, classes: vec![], component: Some(c.designator.clone()), footprint: Some(c.footprint.name.clone()), layer: Some(if c.placement.mirror { "Bottom Layer" } else { "Top Layer" }.into()), polygon: None, name: None, hole: None };
            let Some(rule) = applicable(self.rules, &RuleKind::Height, &info, None) else { continue };
            let RuleValues::Height(v) = rule.values() else { continue };
            let (msg, limit) = if let Some(m) = v.max.map(|l| l.0).filter(|m| h > *m) {
                ("over the maximum", m)
            } else if let Some(m) = v.min.map(|l| l.0).filter(|m| h < *m) {
                ("under the minimum", m)
            } else {
                continue;
            };
            let message = format!("{}: {} is {:.3} mm tall, {msg} {}; choose another part or change the rule", label(rule, ""), c.designator, to_mm(h), mm_str(limit));
            let at = c.placement.at;
            self.out.push(Violation { kind: Kind::Height, message, at, items: vec![ItemRef::Part { designator: c.designator.clone(), id: Id(0) }] });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(kind: RuleKind, key: &str, len: Coord) -> Rule {
        let mut r = Rule::new(kind, "R", 1);
        r.set(key, coppercraft_rules::format_length(len));
        r
    }

    fn item(id: u64, net: Option<NetId>, kind: pcb::Kind) -> Item {
        Item { id: Id(id), origin: None, net, kind }
    }

    fn pad(name: &str, at: Point, size: Coord, hole: Option<Coord>) -> Item {
        let hole = hole.map(|d| Hole { diameter: d, slot: None, plated: true });
        let layer = if hole.is_some() { Layer::MultiLayer } else { Layer::Copper(0) };
        item(1, None, pcb::Kind::Pad(Pad { name: name.into(), at, angle: 0.0, layer, shape: PadShape::Rect, size: pt(size, size), bottom: None, expansion: Default::default(), hole, net: None }))
    }

    fn silk(id: u64, a: Point, b: Point) -> Item {
        item(id, None, pcb::Kind::Track { layer: Layer::TopOverlay, a, b, width: mm(0.15) })
    }

    fn part(designator: &str, at: Point, items: Vec<Item>) -> Component {
        let footprint = Footprint { name: "X".into(), description: String::new(), items, bodies: vec![] };
        Component { id: Id(0), origin: None, designator: designator.into(), placement: coppercraft_model::geom::BoardPlacement { at, rotation: 0.0, mirror: false }, footprint, params: vec![], unique_id: String::new(), locked: false }
    }

    fn kinds(b: &Board) -> Vec<Kind> {
        check(b).into_iter().map(|v| v.kind).collect()
    }

    #[test]
    fn silk_text_and_mask_layer_openings_count_for_silk_to_mask() {
        let mut b = Board::default();
        let text = Text { layer: Layer::TopOverlay, at: pt(mm(-1.0), mm(-0.2)), text: "R1".into(), height: mm(1.0), stroke: mm(0.15), angle: 0.0, mirror: false, font: Default::default() };
        b.components.push(part("R1", pt(0, 0), vec![pad("1", pt(0, 0), mm(1.0), None), item(2, None, pcb::Kind::Text(text))]));
        assert_eq!(kinds(&b), vec![Kind::SilkToSolderMask]);
        b.components[0].footprint.items.truncate(1);
        assert!(kinds(&b).is_empty());
        // An opening drawn on the solder mask layer is exposed copper too.
        let opening = coppercraft_geom::Polygon { outline: vec![pt(mm(4.0), 0), pt(mm(6.0), 0), pt(mm(6.0), mm(2.0)), pt(mm(4.0), mm(2.0))], holes: vec![] };
        b.items.push(item(3, None, pcb::Kind::Region { layer: Layer::TopSolder, polygon: opening, kind: RegionKind::Copper }));
        b.items.push(silk(4, pt(mm(3.0), mm(1.0)), pt(mm(7.0), mm(1.0))));
        assert_eq!(kinds(&b), vec![Kind::SilkToSolderMask]);
    }

    #[test]
    fn silk_of_two_parts_too_close_is_flagged_only_under_a_rule() {
        let outline = |x: f64| silk(5, pt(mm(x), mm(-1.0)), pt(mm(x), mm(1.0)));
        let mut b = Board::default();
        // Each part's own strokes may cross; the parts' strokes 0.2 mm apart edge to edge.
        b.components.push(part("U1", pt(0, 0), vec![outline(0.0), silk(6, pt(mm(-0.5), 0), pt(mm(-0.1), 0))]));
        b.components.push(part("U2", pt(mm(0.35), 0), vec![outline(0.0)]));
        assert!(kinds(&b).is_empty(), "Altium default silk to silk gap is 0, so strokes 0.2 mm apart are fine");
        b.rules.push(rule(RuleKind::SilkToSilkClearance, "SILKTOSILKCLEARANCE", mm(0.254)));
        let v = check(&b);
        assert_eq!(v.iter().map(|v| v.kind).collect::<Vec<_>>(), vec![Kind::SilkToSilk]);
        assert!(v[0].message.contains("0.200 mm apart"), "{}", v[0].message);
        b.components[1].placement.at = pt(mm(0.45), 0);
        assert!(kinds(&b).is_empty());
    }

    #[test]
    fn thin_mask_webs_are_flagged_but_merged_openings_are_not() {
        // 0.3 mm pads at 0.5 mm pitch with 0.05 mm expansion leave a 0.1 mm web.
        let mut b = Board::default();
        b.components.push(part("U1", pt(0, 0), vec![pad("1", pt(0, 0), mm(0.3), None), pad("2", pt(mm(0.5), 0), mm(0.3), None)]));
        b.rules.push(rule(RuleKind::MinimumSolderMaskSliver, "MINSOLDERMASKWIDTH", mm(0.254)));
        let v = check(&b);
        assert_eq!(v.iter().map(|v| v.kind).collect::<Vec<_>>(), vec![Kind::MaskSliver]);
        assert!(v[0].message.contains("Pad U1-1 and Pad U1-2 is 0.100 mm wide"), "{}", v[0].message);
        b.rules[0] = rule(RuleKind::MinimumSolderMaskSliver, "MINSOLDERMASKWIDTH", mm(0.1));
        assert!(kinds(&b).is_empty());
        b.rules[0] = rule(RuleKind::MinimumSolderMaskSliver, "MINSOLDERMASKWIDTH", mm(0.254));
        b.components[0].footprint.items[1] = pad("2", pt(mm(0.35), 0), mm(0.3), None);
        assert!(kinds(&b).is_empty(), "openings that touch merge into one");
    }

    #[test]
    fn holes_too_close_are_flagged_unless_their_spans_miss() {
        let via = |id: u64, x: f64, from: Layer, to: Layer| item(id, None, pcb::Kind::Via(Via { at: pt(mm(x), 0), diameter: mm(0.6), hole: mm(0.3), from, to }));
        let stack = LayerStack {
            layers: (0..4)
                .map(|i| StackLayer { name: format!("L{i}"), kind: StackKind::Signal, layer: Some(Layer::Copper(i)), thickness: 0, material: String::new(), dielectric_constant: None })
                .collect(),
        };
        let mut b = Board { stack, ..Default::default() };
        b.items = vec![via(1, 0.0, Layer::Copper(0), Layer::Copper(1)), via(2, 0.5, Layer::Copper(0), Layer::Copper(3))];
        b.rules.push(rule(RuleKind::HoleToHoleClearance, "GAP", mm(0.254)));
        b.rules.push(rule(RuleKind::Clearance, "GAP", 0));
        let v = check(&b);
        assert_eq!(v.iter().map(|v| v.kind).collect::<Vec<_>>(), vec![Kind::HoleToHole]);
        assert!(v[0].message.contains("0.200 mm apart"), "{}", v[0].message);
        // A buried via under a top blind via is drilled separately.
        b.items[1] = via(2, 0.5, Layer::Copper(2), Layer::Copper(3));
        assert!(kinds(&b).is_empty());
        b.items[1] = via(2, 0.6, Layer::Copper(0), Layer::Copper(3));
        assert!(kinds(&b).is_empty());
    }

    #[test]
    fn hole_to_hole_and_mask_sliver_default_to_ten_mil_without_a_rule() {
        let mut b = Board::default();
        // Two plated holes 1.0 mm apart centre to centre, 0.8 mm drills: 0.2 mm wall, under 10 mil.
        b.components.push(part("J1", pt(0, 0), vec![pad("1", pt(0, 0), mm(0.6), Some(mm(0.8))), pad("2", pt(mm(1.0), 0), mm(0.6), Some(mm(0.8)))]));
        assert!(kinds(&b).contains(&Kind::HoleToHole), "{:?}", kinds(&b));
        // The default can be overridden: a rule of 0.1 mm lets the 0.2 mm wall pass.
        b.rules.push(rule(RuleKind::HoleToHoleClearance, "GAP", mm(0.1)));
        assert!(!kinds(&b).contains(&Kind::HoleToHole));
        let kinds_listed: Vec<_> = crate::effective_rules(&Board::default()).iter().map(|r| r.kind()).collect();
        for k in [RuleKind::HoleToHoleClearance, RuleKind::MinimumSolderMaskSliver, RuleKind::SilkToSolderMaskClearance, RuleKind::SilkToSilkClearance, RuleKind::NetAntennae] {
            assert!(kinds_listed.contains(&k), "{k} has a default");
        }
    }

    #[test]
    fn a_track_end_reaching_nothing_is_an_antenna() {
        let mut b = Board { nets: vec![Net { name: "A".into() }], ..Default::default() };
        let mut p = pad("1", pt(0, 0), mm(1.0), None);
        if let pcb::Kind::Pad(x) = &mut p.kind {
            x.net = Some(NetId(0));
        }
        b.components.push(part("R1", pt(0, 0), vec![p.clone()]));
        b.components.push(part("R2", pt(mm(5.0), 0), vec![p]));
        let t = |id: u64, a: Point, b: Point| item(id, Some(NetId(0)), pcb::Kind::Track { layer: Layer::Copper(0), a, b, width: mm(0.25) });
        // Routed pad to pad through a corner, plus a stub off the corner.
        b.items = vec![t(1, pt(0, 0), pt(mm(2.5), mm(2.0))), t(2, pt(mm(2.5), mm(2.0)), pt(mm(5.0), 0)), t(3, pt(mm(2.5), mm(2.0)), pt(mm(2.5), mm(4.0)))];
        assert!(kinds(&b).is_empty(), "no NetAntennae rule, no check");
        b.rules.push(rule(RuleKind::NetAntennae, "NETANTENNAETOLERANCE", 0));
        let v = check(&b);
        assert_eq!(v.iter().map(|v| v.kind).collect::<Vec<_>>(), vec![Kind::NetAntenna]);
        assert_eq!(v[0].items, vec![ItemRef::Item(Id(3))]);
        assert_eq!(v[0].at, pt(mm(2.5), mm(4.0)));
        b.items.pop();
        assert!(kinds(&b).is_empty());
        // An end whose cap falls short of the pad by less than the tolerance passes.
        b.items[1] = t(2, pt(mm(2.5), mm(2.0)), pt(mm(4.2), 0));
        assert_eq!(kinds(&b), vec![Kind::Unrouted, Kind::NetAntenna]);
        b.rules[0] = rule(RuleKind::NetAntennae, "NETANTENNAETOLERANCE", mm(0.2));
        assert_eq!(kinds(&b), vec![Kind::Unrouted]);
    }

    #[test]
    fn parts_taller_than_the_height_rule_are_flagged() {
        let mut b = Board::default();
        let mut c = part("C1", pt(0, 0), vec![]);
        c.footprint.bodies.push(Body { model: None, layer: Layer::Mechanical(13), outline: vec![], standoff: 0, height: mm(12.0), params: vec![], placement: None, origin: None });
        b.components.push(c);
        assert!(kinds(&b).is_empty(), "no Height rule, no check");
        let mut r = Rule::new(RuleKind::Height, "Tall", 1);
        r.set("MAXHEIGHT", coppercraft_rules::format_length(mm(10.0)));
        b.rules.push(r);
        let v = check(&b);
        assert_eq!(v.iter().map(|v| v.kind).collect::<Vec<_>>(), vec![Kind::Height]);
        assert!(v[0].message.contains("C1 is 12.000 mm tall, over the maximum 10mm"), "{}", v[0].message);
        b.rules[0].set("MAXHEIGHT", coppercraft_rules::format_length(mm(15.0)));
        assert!(kinds(&b).is_empty());
    }
}
