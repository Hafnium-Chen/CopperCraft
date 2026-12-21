//! PolygonConnect: a pad or via on a pour's net must join the poured copper the way the rule
//! says. The check reads the stored fill, so it never pours. A relief connect asks for its
//! entries (thermal spokes) of at least the conductor width across the air gap; a pad whose
//! fill has fewer is thermally starved or hard to solder, and Altium reports it.

use super::*;
use coppercraft_pour::Connect;

/// Samples per spoke width along the ring, enough to see a spoke without sampling forever.
const PER_SPOKE: i64 = 4;
/// Most samples taken around one pad.
const MAX_SAMPLES: i64 = 1440;

/// The points of a closed ring around a pad: a circle for a round pad or via, else its box,
/// `d` away from the copper, spaced about `step` apart.
fn ring_points(geo: &Geo, d: f64, step: f64) -> Vec<Point> {
    let c = geo.core;
    let (cx, cy) = ((c.min.x + c.max.x) as f64 / 2.0, (c.min.y + c.max.y) as f64 / 2.0);
    let round = geo.rings.is_empty() && geo.segs.len() == 1 && geo.segs[0].0 == geo.segs[0].1;
    if round {
        let r = geo.r + d;
        let n = ((std::f64::consts::TAU * r / step).ceil() as i64).clamp(16, MAX_SAMPLES);
        return (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                pt((cx + r * a.cos()).round() as i64, (cy + r * a.sin()).round() as i64)
            })
            .collect();
    }
    let b = geo.bbox;
    let (x0, y0, x1, y1) = (b.min.x as f64 - d, b.min.y as f64 - d, b.max.x as f64 + d, b.max.y as f64 + d);
    let (w, h) = (x1 - x0, y1 - y0);
    let perimeter = 2.0 * (w + h);
    let n = ((perimeter / step).ceil() as i64).clamp(16, MAX_SAMPLES);
    (0..n)
        .map(|i| {
            let mut t = perimeter * i as f64 / n as f64;
            let p = if t < w {
                (x0 + t, y0)
            } else {
                t -= w;
                if t < h {
                    (x1, y0 + t)
                } else {
                    t -= h;
                    if t < w { (x1 - t, y1) } else { (x0, y1 - (t - w)) }
                }
            };
            pt(p.0.round() as i64, p.1.round() as i64)
        })
        .collect()
}

/// How many runs of in-fill samples around the closed ring are wide enough to be spokes.
fn spokes_at_least(inside: &[bool], step: f64, width: Coord) -> usize {
    let n = inside.len();
    if n == 0 || !inside.iter().any(|&b| b) || inside.iter().all(|&b| b) {
        return 0;
    }
    let start = (0..n).find(|&i| !inside[i]).unwrap_or(0);
    let (mut good, mut cur) = (0, 0usize);
    for k in 1..=n {
        if inside[(start + k) % n] {
            cur += 1;
        } else {
            if cur as f64 * step >= width as f64 * 0.75 {
                good += 1;
            }
            cur = 0;
        }
    }
    good
}

impl Ctx<'_> {
    /// Pads and vias on a pour's net whose thermal relief has fewer spokes than the rule asks.
    pub(crate) fn polygon_connect(&mut self, board: &Board) {
        if of_kind(self.rules, &RuleKind::PolygonConnect).is_empty() {
            return;
        }
        let base = coppercraft_pour::Settings::from_board(board);
        let mut found = vec![];
        let mut seen: HashSet<(usize, Id)> = HashSet::new();
        for item in &board.items {
            let pcb::Kind::Pour(p) = &item.kind else { continue };
            let (Some(net), false) = (p.net.or(item.net), p.fill.is_empty()) else { continue };
            let Some(pos) = self.cu_pos(p.layer) else { continue };
            let s = base.with_pour(&p.settings);
            let outline = Polygon::new(p.outline.clone());
            let bounds = p.fill.iter().fold(Rect::EMPTY, |r, f| r.union(f.bbox()));
            for o in &self.objs {
                let info = &self.infos[o.info];
                if o.layer != pos || o.net != Some(net) || !(o.is_pad || info.kind == ObjectKind::Via) {
                    continue;
                }
                let Some(rule) = applicable(self.rules, &RuleKind::PolygonConnect, info, None) else { continue };
                let connect = coppercraft_pour::polygon_connection(&s, &p.settings, Some(rule), info.kind == ObjectKind::Via);
                let Connect::Relief { spokes, conductor_width, air_gap, .. } = connect else { continue };
                if spokes == 0 || !seen.insert((o.owner, item.id)) || !bounds.inflate(air_gap + conductor_width).intersects(&o.geo.bbox) {
                    continue;
                }
                let step = (conductor_width as f64 / PER_SPOKE as f64).max(1.0);
                let ring = ring_points(&o.geo, air_gap as f64 / 2.0, step);
                // Next to the pour's edge there is no room for the spokes: not this rule's finding.
                if ring.iter().any(|q| !outline.contains(*q)) {
                    continue;
                }
                let inside: Vec<bool> = ring.iter().map(|q| p.fill.iter().any(|f| f.contains(*q))).collect();
                let good = spokes_at_least(&inside, step, conductor_width);
                if good >= spokes as usize {
                    continue;
                }
                let net_name = info.net.clone().unwrap_or_default();
                let pour_name = if p.name.is_empty() { item.id.0.to_string() } else { format!("{:?}", p.name) };
                let message = if inside.iter().all(|&b| b) {
                    format!("{}: {} on {net_name} joins pour {pour_name} directly; the rule asks for {spokes} thermal spokes", label(rule, ""), o.key)
                } else {
                    format!("{}: {} on {net_name} joins pour {pour_name} with {good} thermal spoke(s) of at least {}, the rule asks for {spokes}; clear room around the pad, or relax the rule's entries",
                        label(rule, ""), o.key, mm_str(conductor_width))
                };
                let c = o.geo.core;
                found.push(Violation { kind: Kind::PolygonConnect, message, at: pt((c.min.x + c.max.x) / 2, (c.min.y + c.max.y) / 2), items: vec![o.key.clone(), ItemRef::Item(item.id)] });
            }
        }
        self.out.extend(found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        let c = [pt(0, 0), pt(mm(20.0), 0), pt(mm(20.0), mm(20.0)), pt(0, mm(20.0))];
        let outline = (0..4).map(|i| Edge::Line { a: c[i], b: c[(i + 1) % 4] }).collect();
        let mut b = Board { outline, nets: vec![Net { name: "A".into() }, Net { name: "B".into() }], ..Default::default() };
        let ring = vec![pt(mm(2.0), mm(2.0)), pt(mm(18.0), mm(2.0)), pt(mm(18.0), mm(18.0)), pt(mm(2.0), mm(18.0))];
        let pour = Pour { name: "A".into(), layer: Layer::Copper(0), outline: ring, net: Some(NetId(0)), order: 0, remove_islands: false, settings: Default::default(), fill: vec![], poured: 0 };
        b.items.push(Item { id: Id(1), origin: None, net: Some(NetId(0)), kind: pcb::Kind::Pour(pour) });
        let pad = Pad { name: "1".into(), at: pt(mm(10.0), mm(10.0)), angle: 0.0, layer: Layer::Copper(0), shape: PadShape::Round, size: pt(mm(1.0), mm(1.0)), bottom: None, expansion: Default::default(), hole: None, net: Some(NetId(0)) };
        b.items.push(Item { id: Id(2), origin: None, net: Some(NetId(0)), kind: pcb::Kind::Pad(pad) });
        b
    }

    fn connects(b: &Board) -> Vec<Violation> {
        check(b).into_iter().filter(|v| v.kind == Kind::PolygonConnect).collect()
    }

    #[test]
    fn default_thermal_gap_does_not_follow_board_clearance() {
        let mut b = board();
        let mut clearance = Rule::new(RuleKind::Clearance, "Wide clearance", 1);
        clearance.set("GAP", "1mm");
        b.rules.push(clearance);
        coppercraft_pour::repour_all(&mut b).unwrap();
        assert!(connects(&b).is_empty(), "{:?}", connects(&b));
    }

    #[test]
    fn scoped_component_thermal_overrides_board_wide_direct_connect() {
        let mut b = board();
        let pad = b.items.pop().unwrap();
        b.components.push(pcb::Component {
            id: Id(20), origin: None, designator: "R1".into(),
            placement: Default::default(),
            footprint: pcb::Footprint { name: "Custom".into(), items: vec![pad], ..Default::default() },
            params: vec![], unique_id: String::new(), locked: false,
        });
        let mut direct = Rule::new(RuleKind::PolygonConnect, "Default direct", 10);
        direct.set("CONNECTSTYLE", "Direct");
        b.rules.push(direct);
        coppercraft_pour::repour_all(&mut b).unwrap();
        assert!(connects(&b).is_empty());

        let mut thermal = Rule::new(RuleKind::PolygonConnect, "R1 relief", 1);
        thermal.set_scope1("InComponent('R1')");
        thermal.set("CONNECTSTYLE", "Relief");
        thermal.set("RELIEFENTRIES", "4");
        b.rules.push(thermal);
        assert_eq!(coppercraft_pour::stale(&b), [Id(1)]);
        let violations = connects(&b);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("R1 relief") && violations[0].message.contains("directly"));
        coppercraft_pour::repour_all(&mut b).unwrap();
        assert!(connects(&b).is_empty(), "{:?}", connects(&b));
        assert!(coppercraft_pour::stale(&b).is_empty());
    }

    #[test]
    fn a_pad_with_all_its_spokes_passes_and_one_with_two_blocked_does_not() {
        let mut b = board();
        assert!(effective_rules(&b).iter().any(|r| r.kind() == RuleKind::PolygonConnect), "a board with a pour has the default rule");
        coppercraft_pour::repour_all(&mut b).unwrap();
        assert!(connects(&b).is_empty(), "{:?}", connects(&b));
        // Tracks of another net just above and below the pad take two of its four spokes.
        for (id, y) in [(3, 10.8), (4, 9.2)] {
            b.items.push(Item { id: Id(id), origin: None, net: Some(NetId(1)), kind: pcb::Kind::Track { layer: Layer::Copper(0), a: pt(mm(7.0), mm(y)), b: pt(mm(13.0), mm(y)), width: mm(0.25) } });
        }
        coppercraft_pour::repour_all(&mut b).unwrap();
        let v = connects(&b);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].message.contains("2 thermal spoke(s)") && v[0].message.contains("asks for 4"), "{}", v[0].message);
        // A direct connect for this pour lets it pass.
        let pcb::Kind::Pour(p) = &mut b.items[0].kind else { unreachable!() };
        p.settings.pads = Some(PourConnect::Direct);
        assert!(connects(&b).is_empty());
    }
}
