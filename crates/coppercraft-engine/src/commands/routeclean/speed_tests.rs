//! Loop removal answers as it did before it was made fast (`reference`), and its work grows with
//! the net rather than with its square or cube.

use super::{Pads, auto, loops, opens, reference, tests::WORK};
use coppercraft_drc::world::World;
use coppercraft_model::geom::{Arc, BoardPlacement, Coord, Point, Polygon, pt};
use coppercraft_model::pcb::{self, Kind, Layer};
use coppercraft_model::{Id, Shared};
use serde_json::json;
use std::collections::HashSet;

const NET: pcb::NetId = pcb::NetId(0);

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    /// A point of a lattice `size` steps wide, now and then a little or well off it.
    fn point(&mut self, size: u64) -> Point {
        let mut at = || self.below(size) as Coord * 500_000 + [0, 0, 0, 0, 0, 0, 0, 0, 400, -900, 1_200, 70_000, 150_000][self.below(13) as usize];
        pt(at(), at())
    }

    fn layer(&mut self) -> Layer {
        Layer::Copper([0, 0, 0, 3, 3, 1][self.below(6) as usize])
    }

    fn pad(&mut self, at: Point) -> pcb::Pad {
        let through = self.one_in(3);
        let layer = if through { Layer::MultiLayer } else { self.layer() };
        pcb::Pad { name: "1".into(), at, angle: 0.0, layer, shape: pcb::PadShape::Rect, size: pt(300_000 + self.below(3) as Coord * 200_000, 300_000), bottom: None, mid: None, expansion: Default::default(), hole: None, net: Some(NET) }
    }

    fn kind(&mut self, size: u64) -> Kind {
        let (layer, a) = (self.layer(), self.point(size));
        let width = [150_000, 250_000][self.below(2) as usize];
        // Most tracks are a few steps long; some cross the whole net and some have no length.
        let b = if self.one_in(5) { self.point(size) } else { a + pt(self.below(5) as Coord - 2, self.below(5) as Coord - 2) * 500_000 };
        match self.below(40) {
            0..26 => Kind::Track { layer, a, b, width },
            26..29 => Kind::Arc { layer, arc: Arc { centre: a, radius: 500_000 * (1 + self.below(3) as Coord), start: self.below(4) as f64 * 90.0, sweep: [90.0, -90.0, 180.0, 360.0][self.below(4) as usize] }, width },
            29..35 => {
                let (from, to) = [(0, 3), (0, 3), (0, 1), (1, 3), (3, 0)][self.below(5) as usize];
                Kind::Via(pcb::Via { at: a, diameter: 400_000 + self.below(2) as Coord * 300_000, hole: 200_000, from: Layer::Copper(from), to: Layer::Copper(to), mask: Default::default() })
            }
            35..38 => Kind::Pad(self.pad(a)),
            _ if self.one_in(2) => self.area(layer, a),
            _ => Kind::Track { layer: Layer::TopOverlay, a, b, width },
        }
    }

    fn area(&mut self, layer: Layer, a: Point) -> Kind {
        let size = pt(1 + self.below(3) as Coord, 1 + self.below(3) as Coord) * 500_000;
        let outline = vec![a, pt(a.x + size.x, a.y), a + size, pt(a.x, a.y + size.y)];
        match self.below(3) {
            0 => Kind::Fill { layer, a, b: a + size, angle: 0.0 },
            1 => Kind::Region { layer, polygon: Polygon::new(outline), kind: pcb::RegionKind::Copper },
            _ => Kind::Pour(pcb::Pour { name: "P".into(), layer, outline: outline.clone(), net: Some(NET), order: 0, remove_islands: false, settings: Default::default(), fill: Shared::new(vec![Polygon::new(outline)]), poured: 0 }),
        }
    }
}

fn board(plane: bool) -> pcb::Board {
    let mut s = crate::session();
    s.run("pcb.board.add", json!({"name": "B"})).unwrap();
    let second = json!({"name": "GND", "kind": if plane { "plane" } else { "signal" }});
    s.run("pcb.stackup", json!({"board": 0, "layers": ["Top Layer", second, "Signal 2", "Bottom Layer"]})).unwrap();
    let mut b = pcb::Board::clone(&s.project.boards[0]);
    b.nets = ["N", "M"].map(|n| pcb::Net { name: n.into() }).to_vec();
    b
}

fn item(id: u64, net: pcb::NetId, kind: Kind) -> pcb::Item {
    pcb::Item { id: Id(id), origin: None, net: Some(net), kind }
}

/// A net at random on `b`, with the ids of its new route: some tracks and vias end to end.
fn random(b: &pcb::Board, seed: u64) -> (pcb::Board, Vec<Id>) {
    let mut r = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut b = b.clone();
    let (size, count) = (3 + r.below(9), 3 + r.below(45));
    // Not in the order of their ids: the oldest is not always the first on the board.
    let ids: Vec<u64> = (0..count + 20).map(|i| (i * 37) % 101 + 1000).collect();
    for &id in &ids[..count as usize] {
        let mut kind = r.kind(size);
        // Without areas on most boards, or few vias would be free to go.
        while !seed.is_multiple_of(3) && matches!(kind, Kind::Fill { .. } | Kind::Region { .. } | Kind::Pour(_)) {
            kind = r.kind(size);
        }
        let net = if r.one_in(12) { pcb::NetId(1) } else { NET };
        b.items.push(item(id, net, kind).into());
    }
    if r.one_in(2) {
        let pads = (0..3).map(|k| { let at = r.point(4); item(k, NET, Kind::Pad(r.pad(at))) }).collect();
        b.components.push(pcb::Component { id: Id(3), origin: None, designator: "U1".into(), placement: BoardPlacement { at: r.point(size), ..Default::default() }, footprint: pcb::Footprint { items: pads, ..Default::default() }, params: vec![], unique_id: String::new(), locked: r.one_in(2), part: String::new() }.into());
    }
    let ends: Vec<Point> = b.items.iter().filter_map(|i| if let Kind::Track { a, .. } = i.kind { Some(a) } else { None }).collect();
    let mut at = if ends.is_empty() { r.point(size) } else { ends[r.below(ends.len() as u64) as usize] };
    let (mut layer, mut new) = (r.layer(), vec![]);
    for &id in &ids[count as usize..][..1 + r.below(5) as usize] {
        let kind = if r.one_in(5) {
            layer = r.layer();
            Kind::Via(pcb::Via { at, diameter: 400_000, hole: 200_000, from: Layer::Copper(0), to: Layer::Copper(3), mask: Default::default() })
        } else {
            let from = at;
            at = if ends.is_empty() || r.one_in(2) { r.point(size) } else { ends[r.below(ends.len() as u64) as usize] };
            Kind::Track { layer, a: from, b: at, width: 250_000 }
        };
        // A new route has the newest ids, but nothing here should count on it.
        let id = if r.one_in(10) { id } else { id + 1000 };
        new.push(Id(id));
        b.items.push(item(id, NET, kind).into());
    }
    (b, new)
}

#[test]
fn random_nets_lose_the_same_tracks_and_vias_as_before() {
    let boards = [board(false), board(true)];
    let (mut replaced, mut cut, mut vias, mut looped, mut several, mut opened) = (0, 0, 0, 0, 0, 0);
    for seed in 1..=6000 {
        let (b, new) = random(&boards[usize::from(seed % 5 == 0)], seed);
        let plan = auto::plan(&b, &new);
        opened += usize::from(plan.as_ref().is_some_and(|p| p.opens));
        let (now, was) = (plan.map(|p| p.gone), reference::plan(&b, &new));
        assert_eq!(now, was, "seed {seed}: the new route {new:?} replaces something else");
        if let Some((gone, cuts)) = now {
            replaced += 1;
            cut += usize::from(!cuts.is_empty());
            vias += usize::from(b.items.iter().any(|i| gone.contains(&i.id) && matches!(i.kind, Kind::Via(_))));
        }
        let world = World::new(&b);
        let now = loops(&b, &world, &Pads::of(&world), NET);
        opened += usize::from(opens(&world, NET, &now.iter().map(|id| Id(*id)).collect()));
        assert_eq!(now, reference::loops(&b, &world, NET), "seed {seed}: Remove Loops takes out something else");
        looped += usize::from(!now.is_empty());
        several += usize::from(now.len() > 3);
    }
    println!("{replaced} routes replaced something, {cut} cut a track short, {vias} took vias along; {looped} nets had loops, {several} lost more than 3 tracks; {opened} answers would open a net");
    assert!(replaced > 500 && cut > 100 && vias > 20 && looped > 1000 && several > 300, "{replaced} {cut} {vias} {looped} {several}: the nets test too little");
}

/// Parts and pads at any angle, of any shape: their copper is not their upright box.
#[test]
fn nets_with_turned_pads_stay_connected() {
    let plain = board(false);
    let mut s = crate::session();
    s.run("pcb.board.add", json!({"name": "B"})).unwrap();
    // A small pad on each via, so that one that is cut off counts as one more piece.
    let probed = |b: &pcb::Board, vias: &HashSet<Id>| {
        let mut b = b.clone();
        let at: Vec<_> = b.items.iter().filter(|i| i.net == Some(NET) && vias.contains(&i.id)).filter_map(|i| if let Kind::Via(v) = &i.kind { Some((v.at, v.from)) } else { None }).collect();
        b.items.extend(at.into_iter().zip(1 << 40..).map(|((at, layer), id)| item(id, NET, Kind::Pad(pcb::Pad { size: pt(100_000, 100_000), layer, ..Dice(1).pad(at) })).into()));
        World::new(&b).pad_pieces(NET, &HashSet::new())
    };
    let vias = |b: &pcb::Board| b.items.iter().filter(|i| matches!(i.kind, Kind::Via(_))).map(|i| i.id).collect::<HashSet<_>>();
    let islands = |b: &pcb::Board| World::new(b).pad_pieces(NET, &HashSet::new());
    let (mut lost, mut replaced, mut kept, mut unchecked, mut before) = (0, 0, 0, 0, 0);
    for seed in 1..=3000 {
        let (mut b, new) = random(&plain, seed);
        let mut r = Dice(seed);
        for i in &mut b.items {
            let mut item = pcb::Item::clone(i);
            if let Kind::Pad(p) = &mut item.kind {
                p.angle = [30.0, 45.0, 337.5][r.below(3) as usize];
                p.size.x += 600_000;
                p.shape = [pcb::PadShape::Rect, pcb::PadShape::Round][r.below(2) as usize];
            }
            *i = item.into();
        }
        for c in &mut b.components {
            let mut part = pcb::Component::clone(c);
            part.placement.rotation = 45.0;
            *c = part.into();
        }
        let world = World::new(&b);
        let was = islands(&b);
        let off = |ids: Vec<u64>| ids.into_iter().map(Id).collect::<HashSet<_>>();
        unchecked += usize::from(opens(&world, NET, &off(loops(&b, &world, &Pads::of(&world), NET))));
        reference::OLD_LINKS.set(true);
        before += usize::from(opens(&world, NET, &off(reference::loops(&b, &world, NET))));

        s.project.boards[0] = b.clone().into();
        let done = s.run("pcb.route.remove_loops", json!({"board": 0})).unwrap();
        lost += usize::from(done["removed"] != json!([]));
        kept += usize::from(done["kept_nets"] != json!([]));
        assert!(islands(&s.project.boards[0]) <= was, "seed {seed}: Remove Loops opened the net");
        let stay = vias(&s.project.boards[0]);
        assert!(probed(&s.project.boards[0], &stay) <= probed(&b, &stay), "seed {seed}: Remove Loops cut a via off");

        s.project.boards[0] = b.clone().into();
        let (gone, held) = auto::replaced(&mut s, 0, &new).unwrap();
        replaced += usize::from(!gone.is_empty());
        kept += usize::from(held);
        assert!(islands(&s.project.boards[0]) <= was, "seed {seed}: the new route opened the net");
        let stay = vias(&s.project.boards[0]);
        assert!(probed(&s.project.boards[0], &stay) <= probed(&b, &stay), "seed {seed}: the new route cut a via off");
    }
    println!("{lost} nets had loops, {replaced} routes replaced something, {kept} kept by the check; Remove Loops would open {unchecked} without it, and {before} with the pads' upright boxes");
    assert!(lost > 500 && replaced > 200 && before > 0, "{lost} {replaced} {before}: the nets test too little");
    assert!(unchecked * 4 < before, "{unchecked} of {before} nets still open without the check");
}

/// Rows of a net's tracks with a fanout to a via at each corner, `n` in all, and a new way round one
/// of them. With `mesh` the rows are joined at every corner, which makes loops everywhere.
fn fanouts(n: i64, mesh: bool) -> (pcb::Board, Vec<Id>) {
    let mut b = board(false);
    let mut id = 0;
    let mut add = |kind: Kind| {
        id += 1;
        b.items.push(item(id, NET, kind).into());
        Id(id)
    };
    let track = |a: Point, b: Point| Kind::Track { layer: Layer::Copper(0), a, b, width: 200_000 };
    for i in 0..n / 2 {
        let at = pt(i % 40, i / 40) * 2_000_000;
        let via = at + pt(700_000, 700_000);
        add(track(at, via));
        add(Kind::Via(pcb::Via { at: via, diameter: 500_000, hole: 200_000, from: Layer::Copper(0), to: Layer::Copper(3), mask: Default::default() }));
        if i % 40 > 0 {
            add(track(at - pt(2_000_000, 0), at));
        }
        if i >= 40 && (mesh || i % 40 == 0) {
            add(track(at - pt(0, 2_000_000), at));
        }
    }
    // Pads at both ends of every row, so that the rows are routes between pads.
    for row in 0..(n / 2 + 39) / 40 {
        for at in [pt(0, row), pt(39.min(n / 2 - 1 - row * 40), row)] {
            add(Kind::Pad(pcb::Pad { size: pt(300_000, 300_000), layer: Layer::Copper(0), ..Dice(1).pad(at * 2_000_000) }));
        }
    }
    let (a, z) = (pt(8_000_000, 4_000_000), pt(10_000_000, 4_000_000));
    let round = [a, a - pt(0, 600_000), z - pt(0, 600_000), z];
    let new = round.windows(2).map(|w| add(track(w[0], w[1]))).collect();
    (b, new)
}

#[test]
fn the_work_grows_with_the_net() {
    for mesh in [false, true] {
        let work = |n: i64| {
            let (b, new) = fanouts(n, mesh);
            WORK.set(0);
            let plan = auto::plan(&b, &new).map(|p| p.gone);
            if n == 500 {
                assert_eq!(plan, reference::plan(&b, &new));
            }
            assert!(plan.is_some(), "{n} tracks, mesh {mesh}: nothing was replaced");
            WORK.get()
        };
        let (small, big) = (work(500), work(4000));
        println!("mesh {mesh}: {small} steps for 500 tracks, {big} for 4000");
        assert!(big < small * 12, "mesh {mesh}: 8 times the tracks took {small} steps to {big}");
        assert!(big < 4000 * 250, "mesh {mesh}: {big} steps for 4000 tracks");
    }
}
