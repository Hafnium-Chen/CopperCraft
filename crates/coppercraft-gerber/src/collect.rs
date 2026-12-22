//! Flatten a board into per-layer primitives, in world coordinates.

use crate::Options;
use crate::drill::Drill;
use crate::font;
use crate::gbr::{Ap, Attr, Prim};
use coppercraft_geom::{Arc, Coord, Placement, Point, Polygon, pt};
use coppercraft_model::pcb::*;

pub struct Collected {
    /// Copper primitives with their X2 attributes (aperture function, net, pad, component).
    pub copper: Vec<Vec<(Prim, Attr)>>,
    pub silk: [Vec<Prim>; 2],
    pub mask: [Vec<Prim>; 2],
    pub paste: [Vec<Prim>; 2],
    pub edge: Vec<Prim>,
    /// Mechanical layers by number (Mechanical 10, the outline marks, goes in `edge` instead).
    pub mech: std::collections::BTreeMap<u8, Vec<Prim>>,
    /// Mechanical layers holding board objects, not only what component footprints draw.
    pub free_mech: std::collections::BTreeSet<u8>,
    pub drills: Vec<Drill>,
}

#[derive(Clone, Copy)]
enum Target {
    Cu(usize),
    Silk(usize),
    Mask(usize),
    Paste(usize),
    /// The profile (Edge_Cuts) Gerber: [`Layer::OUTLINE_MARKS`].
    Edge,
    /// A mechanical layer's own Gerber.
    Mech(u8),
}

struct Ctx {
    layers: Vec<Layer>,
    mask_exp: Coord,
    paste_exp: Coord,
    out: Collected,
    /// Net and component of the item being collected, for copper attributes.
    net: Option<String>,
    comp: Option<String>,
    /// Inner layers the current via or pad has no shape on (Remove Unused Pad Shapes).
    bare: Vec<Layer>,
}

/// Footprint frame to world.
#[derive(Clone, Copy)]
struct Xf(Option<Placement>);

impl Xf {
    fn p(&self, p: Point) -> Point {
        self.0.map_or(p, |pl| pl.apply(p))
    }
    fn mirror(&self) -> bool {
        self.0.is_some_and(|p| p.mirror)
    }
    fn angle(&self, a: f64) -> f64 {
        self.0.map_or(a, |p| p.angle(a))
    }
    fn arc(&self, a: &Arc) -> Arc {
        match self.0 {
            None => *a,
            Some(pl) => Arc {
                centre: pl.apply(a.centre),
                radius: a.radius,
                start: pl.angle(a.start),
                sweep: if pl.mirror { -a.sweep } else { a.sweep },
            },
        }
    }
    fn polygon(&self, g: &Polygon) -> Polygon {
        Polygon { outline: g.outline.iter().map(|p| self.p(*p)).collect(), holes: g.holes.iter().map(|h| h.iter().map(|p| self.p(*p)).collect()).collect() }
    }
}

/// The copper layers from top to bottom.
fn copper_layers(board: &Board) -> Vec<Layer> {
    let layers: Vec<Layer> = board.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).filter_map(|l| l.layer).collect();
    if layers.is_empty() { vec![Layer::Copper(0), Layer::Copper(1)] } else { layers }
}

/// The copper positions (0 is the top) a via is drilled between, when it does not go right
/// through: a blind or buried via.
pub fn via_span(board: &Board, v: &Via) -> Option<(u8, u8)> {
    span(&copper_layers(board), v)
}

/// The position of copper layer `l`: where the stack lists it, else by its number (a stack that
/// lists an internal plane as `Plane` still has copper layer `i` in position `i`).
fn cu_pos(layers: &[Layer], l: Layer) -> Option<usize> {
    layers.iter().position(|x| *x == l).or(match l {
        Layer::Copper(i) if (i as usize) < layers.len() => Some(i as usize),
        _ => None,
    })
}

/// Refuse a via, free or in a footprint, that starts or ends on a layer the stack does not have:
/// it cannot be drilled as drawn.
pub fn check_vias(board: &Board) -> Result<(), String> {
    let layers = copper_layers(board);
    let name = |l: Layer| match l {
        Layer::Copper(i) => format!("copper layer {}", u16::from(i) + 1),
        l => format!("{l:?}"),
    };
    let mut bad = vec![];
    let mut note = |v: &Via, at: Point, owner: &str| {
        if cu_pos(&layers, v.from).is_none() || cu_pos(&layers, v.to).is_none() {
            bad.push(format!("the via at ({:.3}, {:.3}) mm{owner} from {} to {}", at.x as f64 / 1e6, at.y as f64 / 1e6, name(v.from), name(v.to)));
        }
    };
    for it in &board.items {
        if let Kind::Via(v) = &it.kind {
            note(v, v.at, "");
        }
    }
    for c in &board.components {
        let xf = c.placement.xf();
        for it in &c.footprint.items {
            if let Kind::Via(v) = &it.kind {
                note(v, xf.apply(v.at), &format!(" (in {}'s footprint)", c.designator));
            }
        }
    }
    if bad.is_empty() {
        return Ok(());
    }
    let more = if bad.len() > 5 { format!("; and {} more", bad.len() - 5) } else { String::new() };
    bad.truncate(5);
    Err(format!("vias use copper layers that this {}-layer stack does not have: {}{more}. Delete or replace them (or the footprint holding them), or give the board those layers again with pcb.stackup", layers.len(), bad.join("; ")))
}

/// What to tell the user when fab files have blind or buried drill files: how many vias, between
/// which layers, and which parts' footprints hold some.
pub fn blind_warning(board: &Board) -> Option<String> {
    let layers = copper_layers(board);
    let (mut n, mut pairs, mut parts) = (0, std::collections::BTreeSet::new(), Vec::<&str>::new());
    let mut note = |k: &Kind| {
        let Kind::Via(v) = k else { return false };
        let Some(s) = span(&layers, v) else { return false };
        n += 1;
        pairs.insert(s);
        true
    };
    for it in &board.items {
        note(&it.kind);
    }
    for c in &board.components {
        // Every one is counted, so no `any`, which stops at the first.
        if c.footprint.items.iter().filter(|it| note(&it.kind)).count() > 0 {
            parts.push(&c.designator);
        }
    }
    if n == 0 {
        return None;
    }
    let pairs = pairs.into_iter().map(crate::drill::span_name).collect::<Vec<_>>().join(", ");
    let more = if parts.len() > 10 { format!(" and {} more", parts.len() - 10) } else { String::new() };
    parts.truncate(10);
    let held = if parts.is_empty() { String::new() } else { format!(", some in the footprints of {}{more}", parts.join(", ")) };
    Some(format!("blind or buried vias: {n} ({pairs}){held}. They are drilled from their own files: check they are meant to be blind and that the fab offers them"))
}

fn span(layers: &[Layer], v: &Via) -> Option<(u8, u8)> {
    let (a, b) = (cu_pos(layers, v.from)?, cu_pos(layers, v.to)?);
    let (a, b) = (a.min(b), a.max(b));
    (a != 0 || b + 1 != layers.len()).then_some((a as u8, b as u8))
}

pub fn collect(board: &Board, opts: &Options) -> Collected {
    let layers = copper_layers(board);
    let mut mask_exp = opts.mask_expansion;
    let mut paste_exp = opts.paste_expansion;
    let wide = |k: RuleKind| coppercraft_model::rules::board_wide(&board.rules, &k).and_then(|r| r.length("EXPANSION"));
    if let Some(e) = wide(RuleKind::SolderMaskExpansion) {
        mask_exp = e.0;
    }
    if let Some(e) = wide(RuleKind::PasteMaskExpansion) {
        paste_exp = e.0;
    }
    let n = layers.len();
    let mut cx = Ctx {
        layers,
        mask_exp,
        paste_exp,
        out: Collected { copper: vec![vec![]; n], silk: Default::default(), mask: Default::default(), paste: Default::default(), edge: vec![], mech: Default::default(), free_mech: Default::default(), drills: vec![] },
        net: None,
        comp: None,
        bare: vec![],
    };
    let net_name = |i: &Item| {
        let id = match &i.kind {
            Kind::Pad(p) => p.net.or(i.net),
            Kind::Pour(p) => p.net.or(i.net),
            _ => i.net,
        };
        id.and_then(|n| board.net_name(n)).map(str::to_string)
    };
    for item in &board.items {
        cx.net = net_name(item);
        cx.bare = board.stripped_layers(item.id, None).to_vec();
        cx.item(item, Xf(None));
    }
    for comp in &board.components {
        cx.comp = Some(comp.designator.clone());
        for item in &comp.footprint.items {
            cx.net = net_name(item);
            cx.bare = match &item.kind {
                Kind::Pad(p) => board.stripped_layers(comp.id, Some(&p.name)).to_vec(),
                Kind::Via(_) => board.stripped_layers(item.id, None).to_vec(),
                _ => vec![],
            };
            cx.item(item, Xf(Some(comp.placement.xf())));
        }
    }
    cx.bare.clear();
    // Fab drawing tables, counting the holes collected above.
    let drills = cx.out.drills.clone();
    (cx.net, cx.comp) = (None, None);
    for t in &board.tables {
        for kind in crate::table::kinds(board, t, &drills) {
            cx.item(&Item { id: t.id, origin: None, net: None, kind }, Xf(None));
        }
    }
    let w = opts.profile_width;
    for e in board.outline.iter().chain(board.cutouts.iter().flatten()) {
        cx.out.edge.push(match e {
            Edge::Line { a, b } => Prim::Draw(*a, *b, w),
            Edge::Arc { arc } => Prim::Arc(*arc, w),
        });
    }
    cx.out
}

fn rotated_rect(c: Point, w: Coord, h: Coord, angle: f64) -> Polygon {
    let (hw, hh) = (w / 2, h / 2);
    Polygon::new([pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)].iter().map(|p| p.rotated(angle) + c).collect())
}

fn rounded_rect(c: Point, w: Coord, h: Coord, r: Coord, angle: f64) -> Polygon {
    let (hw, hh) = (w / 2 - r, h / 2 - r);
    let mut pts = vec![];
    for (k, (sx, sy)) in [(1, 1), (-1, 1), (-1, -1), (1, -1)].into_iter().enumerate() {
        let centre = pt(sx * hw, sy * hh);
        for i in 0..=8 {
            let a = k as f64 * 90.0 + 90.0 * i as f64 / 8.0;
            pts.push(centre + Point::polar(Point::ZERO, r, a));
        }
    }
    Polygon::new(pts.iter().map(|p| p.rotated(angle) + c).collect())
}

fn octagon(c: Point, w: Coord, h: Coord, angle: f64) -> Polygon {
    let (hw, hh, k) = (w / 2, h / 2, w.min(h) / 4);
    let v = [pt(hw - k, -hh), pt(hw, -hh + k), pt(hw, hh - k), pt(hw - k, hh), pt(-hw + k, hh), pt(-hw, hh - k), pt(-hw, -hh + k), pt(-hw + k, -hh)];
    Polygon::new(v.iter().map(|p| p.rotated(angle) + c).collect())
}

/// Copper shape of a pad grown by `grow` on every side.
pub fn pad_prims(at: Point, angle: f64, shape: PadShape, size: Point, grow: Coord) -> Vec<Prim> {
    let (mut w, mut h) = (size.x + 2 * grow, size.y + 2 * grow);
    if w <= 0 || h <= 0 {
        return vec![];
    }
    let a = angle.rem_euclid(360.0);
    let q = a % 90.0;
    let axis = q < 1e-6 || 90.0 - q < 1e-6;
    if axis && ((a / 90.0).round() as i64) % 2 == 1 {
        std::mem::swap(&mut w, &mut h);
    }
    let a = if axis { 0.0 } else { a };
    let round_like = |w: Coord, h: Coord| -> Vec<Prim> {
        if w == h {
            vec![Prim::Flash(at, Ap::C(w))]
        } else if axis {
            vec![Prim::Flash(at, Ap::O(w, h))]
        } else {
            let (long, short) = (w.max(h), w.min(h));
            let half = pt((long - short) / 2, 0);
            let half = if w >= h { half } else { pt(0, (long - short) / 2) };
            vec![Prim::Draw(at - half.rotated(a), at + half.rotated(a), short)]
        }
    };
    let region = |p: Polygon| vec![Prim::Region(p)];
    match shape {
        PadShape::Round => round_like(w, h),
        PadShape::Rect => {
            if axis { vec![Prim::Flash(at, Ap::R(w, h))] } else { region(rotated_rect(at, w, h, a)) }
        }
        PadShape::Octagon => region(octagon(at, w, h, a)),
        PadShape::RoundRect(pct) => {
            let r0 = (size.x.min(size.y) as f64 / 2.0 * pct as f64 / 100.0).round() as Coord + grow;
            if r0 <= 0 {
                return pad_prims(at, angle, PadShape::Rect, size, grow);
            }
            if 2 * r0 >= w.min(h) {
                return round_like(w, h);
            }
            if axis { vec![Prim::Flash(at, Ap::RoundRect(w, h, r0))] } else { region(rounded_rect(at, w, h, r0, a)) }
        }
    }
}

impl Ctx {
    fn n(&self) -> usize {
        self.layers.len()
    }

    fn cu_pos(&self, l: Layer) -> Option<usize> {
        cu_pos(&self.layers, l)
    }

    fn side(&self, pos: usize) -> Option<usize> {
        if pos == 0 {
            Some(0)
        } else if pos + 1 == self.n() {
            Some(1)
        } else {
            None
        }
    }

    fn targets(&self, l: Layer, mirror: bool) -> Vec<Target> {
        let s = usize::from(mirror);
        let flip = |side: usize| side ^ s;
        match l {
            Layer::Copper(_) | Layer::Plane(_) => self.cu_pos(l).map(|p| Target::Cu(if mirror { self.n() - 1 - p } else { p })).into_iter().collect(),
            Layer::MultiLayer => (0..self.n()).map(Target::Cu).collect(),
            Layer::TopOverlay => vec![Target::Silk(flip(0))],
            Layer::BottomOverlay => vec![Target::Silk(flip(1))],
            Layer::TopSolder => vec![Target::Mask(flip(0))],
            Layer::BottomSolder => vec![Target::Mask(flip(1))],
            Layer::TopPaste => vec![Target::Paste(flip(0))],
            Layer::BottomPaste => vec![Target::Paste(flip(1))],
            l if l == Layer::OUTLINE_MARKS => vec![Target::Edge],
            // A bottom-side part's courtyard is on the paired layer.
            l => match if mirror { l.paired_mechanical() } else { l } {
                Layer::Mechanical(n) => vec![Target::Mech(n)],
                _ => vec![],
            },
        }
    }

    /// Copper attributes for the current item with aperture function `func`.
    fn attr(&self, func: &'static str, pad: Option<&str>) -> Attr {
        Attr { func: Some(func), net: self.net.clone(), pad: pad.zip(self.comp.as_deref()).map(|(p, c)| (c.to_string(), p.to_string())), comp: self.comp.clone() }
    }

    fn bucket(&mut self, t: Target) -> &mut Vec<Prim> {
        match t {
            Target::Cu(_) => unreachable!("copper goes through put_cu"),
            Target::Silk(s) => &mut self.out.silk[s],
            Target::Mask(s) => &mut self.out.mask[s],
            Target::Paste(s) => &mut self.out.paste[s],
            Target::Edge => &mut self.out.edge,
            Target::Mech(n) => self.out.mech.entry(n).or_default(),
        }
    }

    fn put(&mut self, layer: Layer, xf: Xf, prim: Prim) {
        self.put_as(layer, xf, prim, "Conductor");
    }

    /// Like [`Ctx::put`], with the aperture function copper gets.
    fn put_as(&mut self, layer: Layer, xf: Xf, prim: Prim, func: &'static str) {
        for t in self.targets(layer, xf.mirror()) {
            match t {
                Target::Cu(i) => {
                    let a = self.attr(func, None);
                    self.out.copper[i].push((prim.clone(), a));
                }
                t => {
                    if let (Target::Mech(n), None) = (&t, xf.0) {
                        self.out.free_mech.insert(*n);
                    }
                    self.bucket(t).push(prim.clone());
                }
            }
        }
    }

    fn item(&mut self, item: &Item, xf: Xf) {
        match &item.kind {
            Kind::Track { layer, a, b, width } => self.put(*layer, xf, Prim::Draw(xf.p(*a), xf.p(*b), *width)),
            Kind::Arc { layer, arc, width } => self.put(*layer, xf, Prim::Arc(xf.arc(arc), *width)),
            Kind::Via(v) => self.via(v, xf),
            Kind::Pad(p) => self.pad(p, xf),
            Kind::Fill { layer, a, b, angle } => {
                let c = pt((a.x + b.x) / 2, (a.y + b.y) / 2);
                let poly = rotated_rect(Point::ZERO, (b.x - a.x).abs(), (b.y - a.y).abs(), *angle);
                let poly = Polygon::new(poly.outline.iter().map(|p| *p + c).collect());
                self.put(*layer, xf, Prim::Region(xf.polygon(&poly)));
            }
            Kind::Region { layer, polygon, kind } => match kind {
                RegionKind::Copper | RegionKind::Teardrop => self.put(*layer, xf, Prim::Region(xf.polygon(polygon))),
                RegionKind::BoardCutout => {
                    let o = &polygon.outline;
                    for i in 0..o.len() {
                        self.out.edge.push(Prim::Draw(xf.p(o[i]), xf.p(o[(i + 1) % o.len()]), coppercraft_geom::mm(0.1)));
                    }
                }
                _ => {}
            },
            Kind::Text(t) => self.text(t, xf),
            Kind::Pour(p) => {
                for g in &p.fill {
                    self.put(p.layer, xf, Prim::Region(xf.polygon(g)));
                }
            }
            // A dimension plots the lines, arcs and text it draws.
            Kind::Dimension(d) => {
                for kind in d.shapes() {
                    self.item(&Item { id: item.id, origin: None, net: None, kind }, xf);
                }
            }
        }
    }

    /// Stroke text plots as stroke-font segments (see [`font::board_text`]), so silk designators
    /// read like the board view shows them; TrueType text as its filled outlines.
    fn text(&mut self, t: &Text, xf: Xf) {
        let placed = xf.0.map_or_else(|| t.clone(), |pl| font::placed_text(t, &pl));
        let func = if self.net.is_some() { "Conductor" } else { "NonConductor" };
        if !placed.font.is_stroke() {
            // TrueType text plots as filled regions, holes joined by cut-ins.
            for g in font::board_outline(&placed) {
                self.put_as(t.layer, xf, Prim::Region(g), func);
            }
            return;
        }
        for (a, b) in font::board_text(&placed) {
            self.put_as(t.layer, xf, Prim::Draw(a, b, t.stroke), func);
        }
    }

    fn via(&mut self, v: &Via, xf: Xf) {
        let at = xf.p(v.at);
        let (Some(a), Some(b)) = (self.cu_pos(v.from), self.cu_pos(v.to)) else {
            return;
        };
        for p in a.min(b)..=a.max(b) {
            if self.side(p).is_none() && self.bare.contains(&self.layers[p]) {
                continue;
            }
            let attr = self.attr("ViaPad", None);
            self.out.copper[p].push((Prim::Flash(at, Ap::C(v.diameter)), attr));
        }
        let span = span(&self.layers, v);
        self.out.drills.push(Drill { at, dia: v.hole, slot: None, plated: true, span });
    }

    fn pad(&mut self, pad: &Pad, xf: Xf) {
        let n = self.n();
        let at = xf.p(pad.at);
        let angle = xf.angle(pad.angle);
        let positions: Vec<usize> = match pad.layer {
            Layer::MultiLayer => (0..n).collect(),
            l => self.cu_pos(l).into_iter().collect(),
        };
        // A non-plated hole with no pad bigger than the hole has no copper, only a mask opening.
        // A slot runs along the pad's x axis: its length is compared with that side.
        let slot_len = pad.hole.as_ref().map(|h| h.slot.map_or(h.diameter, |s| s.max(h.diameter)));
        let bare = pad.hole.as_ref().zip(slot_len).is_some_and(|(h, len)| !h.plated && pad.size.x <= len && pad.size.y <= h.diameter);
        let func = match (&pad.hole, &self.comp) {
            // A panel's fiducial (a free pad called Fiducial).
            (None, None) if pad.name == "Fiducial" => "FiducialPad,Global",
            (None, _) => "SMDPad,CuDef",
            (Some(h), _) if !h.plated => "WasherPad",
            (Some(_), Some(_)) => "ComponentPad",
            (Some(_), None) => "WasherPad",
        };
        let attr = self.attr(func, Some(&pad.name));
        for p in positions {
            let (shape, size) = if p + 1 == n && n > 1 { pad.bottom.unwrap_or((pad.shape, pad.size)) } else { (pad.shape, pad.size) };
            let wp = if xf.mirror() { n - 1 - p } else { p };
            let unused = self.side(wp).is_none() && self.bare.contains(&self.layers[wp]);
            if !bare && !unused {
                self.out.copper[wp].extend(pad_prims(at, angle, shape, size, 0).into_iter().map(|q| (q, attr.clone())));
            }
            if let Some(side) = self.side(wp) {
                // The opening of a bare slot covers the whole slot.
                let open = match (&pad.hole, slot_len) {
                    (Some(h), Some(len)) if bare => pt(size.x.max(len), size.y.max(h.diameter)),
                    _ => size,
                };
                let m = pad_prims(at, angle, shape, open, pad.expansion.mask.unwrap_or(self.mask_exp));
                self.out.mask[side].extend(m);
                // A paste expansion that shrinks the pad to nothing (fiducials) means no stencil opening.
                let no_paste = pad.expansion.paste.is_some_and(|e| 2 * e <= -size.x.min(size.y));
                if pad.hole.is_none() && !bare && !no_paste {
                    let pp = pad_prims(at, angle, shape, size, pad.expansion.paste.unwrap_or(self.paste_exp));
                    self.out.paste[side].extend(pp);
                }
            }
        }
        if let Some(h) = &pad.hole {
            let slot = h.slot.filter(|s| *s > h.diameter).map(|len| {
                let half = pt((len - h.diameter) / 2, 0).rotated(angle);
                (at - half, at + half)
            });
            self.out.drills.push(Drill { at, dia: h.diameter, slot, plated: h.plated, span: None });
        }
    }
}
