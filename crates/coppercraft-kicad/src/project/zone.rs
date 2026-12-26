//! Zones: copper pours with the fill KiCad stored, keepouts and teardrops.

use super::board::Cx;
use super::graphic::{Frame, pts_ring};
use super::layers::{names, takes_in};
use crate::import::{child_text, pin_hidden};
use crate::sexpr::Node;
use crate::slit::bridged;
use coppercraft_model::geom::{Point, Polygon, mm};
use coppercraft_model::pcb::{Item, KeepOutKinds, KeptOut, Kind, Layer, Pour, PourConnect, PourSettings, RegionKind};

/// The pours of a board with the KiCad priority of each, which gives their order at the end.
#[derive(Default)]
pub(super) struct Pours(Vec<(i64, Item)>);

impl Pours {
    /// KiCad fills the highest priority first and ours is the lowest order.
    pub fn in_order(self) -> Vec<Item> {
        let mut ranks: Vec<i64> = self.0.iter().map(|(p, _)| *p).collect();
        ranks.sort_unstable_by(|a, b| b.cmp(a));
        ranks.dedup();
        self.0.into_iter().map(|(priority, mut item)| {
            if let Kind::Pour(p) = &mut item.kind {
                p.order = ranks.iter().position(|r| *r == priority).unwrap_or(0) as u32;
            }
            item
        }).collect()
    }
}

fn length(n: &Node, name: &str) -> Option<i64> {
    child_text(n, name).and_then(|v| v.parse().ok()).map(mm)
}

/// The zone's outlines, each with the holes drawn in it.
fn outlines(zone: &Node, at: &impl Fn((f64, f64)) -> Point) -> Vec<Polygon> {
    let mut out: Vec<Polygon> = vec![];
    for ring in zone.find_all("polygon").map(|p| pts_ring(p, at)).filter(|r| r.len() >= 3) {
        match out.iter_mut().find(|o| ring.iter().all(|p| o.contains(*p))) {
            Some(o) => o.holes.push(ring),
            None => out.push(Polygon::new(ring)),
        }
    }
    out
}

impl Cx<'_> {
    fn pour_settings(&mut self, zone: &Node, who: &str) -> PourSettings {
        let fill = zone.find("fill");
        let get = |name: &'static str| fill.and_then(|f| child_text(f, name));
        let relief = PourConnect::Relief {
            spokes: 4,
            angle: get("thermal_bridge_angle").and_then(|a| a.parse().ok()).unwrap_or(0.0),
            width: get("thermal_bridge_width").and_then(|v| v.parse().ok()).map_or(mm(0.5), mm),
            air_gap: get("thermal_gap").and_then(|v| v.parse().ok()).map_or(mm(0.5), mm),
        };
        let connect = zone.find("connect_pads");
        let pads = match connect.and_then(|c| c.arg(0)) {
            Some("yes") => PourConnect::Direct,
            Some("no") => PourConnect::None,
            Some("thru_hole_only") => {
                self.notes.note("a zone with thermal reliefs on through-hole pads only gets them on every pad when it is poured again", who);
                relief
            }
            _ => relief,
        };
        if get("mode") == Some("hatch") {
            self.notes.note("a hatched zone keeps its stored fill, and becomes solid when it is poured again", who);
        }
        if get("smoothing").is_some_and(|s| s != "none") {
            self.notes.note("a zone with smoothed corners keeps its stored fill, and gets sharp corners when it is poured again", who);
        }
        if get("island_removal_mode") == Some("2") {
            self.notes.note("a zone that removes only small islands keeps them all when it is poured again", who);
        }
        PourSettings {
            clearance: connect.and_then(|c| length(c, "clearance")),
            edge_clearance: Some(self.edge_clearance),
            pads: Some(pads),
            vias: Some(PourConnect::Direct),
            min_width: length(zone, "min_thickness"),
            min_island: None,
            remove_dead: false,
        }
    }

    /// The fill KiCad stored for `layer`, its slits closed up into holes.
    fn fill(zone: &Node, layer: &str, at: &impl Fn((f64, f64)) -> Point) -> Vec<Polygon> {
        let grow = if child_text(zone, "filled_areas_thickness") == Some("yes") { length(zone, "min_thickness").unwrap_or(0) / 2 } else { 0 };
        zone.find_all("filled_polygon")
            .filter(|f| names(f).first().is_none_or(|l| *l == layer))
            .flat_map(|f| coppercraft_pour::unslit(&pts_ring(f, at)))
            .flat_map(|p| coppercraft_pour::grown(&p, grow))
            .collect()
    }

    /// A zone on the board or in a part (`frame`), whose corners are the board's either way.
    /// Returns what belongs to the part.
    pub fn zone(&mut self, zone: &Node, frame: Option<&Frame>, who: &str) -> Vec<Item> {
        let uuid = child_text(zone, "uuid").unwrap_or("").to_string();
        let at = crate::import::fp;
        let outlines = outlines(zone, &at);
        let list = names(zone);
        let copper: Vec<String> = self.copper.iter().filter(|c| takes_in(&list, c)).cloned().collect();
        let net = self.nets.of(zone);
        let name = child_text(zone, "name").unwrap_or("").to_string();
        let who = if name.is_empty() { net.map_or_else(|| who.to_string(), |n| self.nets.name(n).to_string()) } else { name.clone() };
        if outlines.is_empty() {
            self.notes.note("a zone with no outline is left out", &who);
            return vec![];
        }
        if let Some(k) = zone.find("keepout") {
            let Some((kind, kinds)) = self.kept_out(zone, k, &who) else { return vec![] };
            let every = if kind == RegionKind::KeepOut { Layer::KeepOut } else { Layer::MultiLayer };
            let layers = if copper.len() == self.copper.len() { vec![every] } else { copper.iter().filter_map(|c| self.layer(c)).collect() };
            let mut out = vec![];
            for (o, layer) in outlines.iter().flat_map(|o| layers.iter().map(move |l| (o, *l))) {
                let mut polygon = o.clone();
                if let Some(f) = frame {
                    polygon.outline.iter_mut().chain(polygon.holes.iter_mut().flatten()).for_each(|p| *p = f.place.unapply(*p));
                }
                let it = self.item(&uuid, Kind::Region { layer: frame.map_or(layer, |f| f.layer(layer)), polygon, kind }, None);
                if !kinds.is_empty() {
                    self.keepouts.push(KeepOutKinds { id: it.id, kinds: kinds.clone() });
                }
                out.push(it);
            }
            if frame.is_none() {
                self.items.append(&mut out);
            }
            return out;
        }
        self.drawn_zone(zone, &list, &uuid, &who);
        if frame.is_some() {
            self.notes.note("a copper zone of a part is a polygon of the board, and does not move with the part", &who);
        }
        let teardrop = zone.find("attr").is_some_and(|a| a.find("teardrop").is_some());
        let settings = self.pour_settings(zone, &who);
        let priority = child_text(zone, "priority").and_then(|p| p.parse().ok()).unwrap_or(0);
        let keeps = matches!(zone.find("fill").and_then(|f| child_text(f, "island_removal_mode")), Some("1" | "2"));
        if pin_hidden(zone) || child_text(zone, "locked") == Some("yes") {
            self.locked += 1;
        }
        let split = outlines.len() > 1;
        for (oi, o) in outlines.iter().enumerate() {
            for c in &copper {
                let Some(layer) = self.layer(c) else { continue };
                let mut fill = Self::fill(zone, c, &at);
                if split {
                    // Each piece of copper goes with the outline it is in.
                    fill.retain(|f| outlines.iter().position(|o| f.outline.iter().filter(|p| o.contains(**p)).count() * 2 >= f.outline.len()).unwrap_or(0) == oi);
                }
                if teardrop {
                    for polygon in fill {
                        let it = self.item(&uuid, Kind::Region { layer, polygon, kind: RegionKind::Teardrop }, net);
                        self.items.push(it);
                    }
                    continue;
                }
                if fill.is_empty() && zone.find("filled_polygon").is_none() {
                    self.notes.note("a zone was saved with no fill; pour it (Tools > Polygon Pours > Repour All)", &who);
                }
                let pour = Pour { name: name.clone(), layer, outline: bridged(o), net, order: 0, remove_islands: !keeps, settings, fill: fill.into(), poured: 0 };
                let it = self.item(&uuid, Kind::Pour(pour), net);
                self.pours.0.push((priority, it));
            }
        }
        vec![]
    }

    /// The fill of a zone on layers that are not copper, which nothing pours here: areas that stay.
    fn drawn_zone(&mut self, zone: &Node, list: &[&str], uuid: &str, who: &str) {
        for name in list.iter().filter(|l| !l.contains('*') && !l.contains('&') && !self.copper.iter().any(|c| c == *l)).map(ToString::to_string).collect::<Vec<_>>() {
            let Some(layer) = (if name == "Edge.Cuts" { None } else { self.layer(&name) }) else {
                self.notes.fab(&format!("a zone on {name} is left out"), who);
                continue;
            };
            self.notes.note("a zone on a layer other than copper is its stored fill, as areas that are not poured again", who);
            for polygon in Self::fill(zone, &name, &crate::import::fp) {
                let it = self.item(uuid, Kind::Region { layer, polygon, kind: RegionKind::Copper }, None);
                self.items.push(it);
            }
        }
    }

    /// What the rule area `k` of `zone` keeps out: the kind of region, and the kinds of copper
    /// when it is not all of them. None when it keeps out nothing that is checked here.
    fn kept_out(&mut self, zone: &Node, k: &Node, who: &str) -> Option<(RegionKind, Vec<KeptOut>)> {
        let no = |what: &str| child_text(k, what) == Some("not_allowed");
        let pads = [KeptOut::SmdPad, KeptOut::ThroughPad];
        let mut kinds: Vec<KeptOut> = vec![];
        for (what, of) in [("vias", &[KeptOut::Via][..]), ("tracks", &[KeptOut::Track]), ("copperpour", &[KeptOut::Copper]), ("pads", &pads)] {
            if no(what) {
                kinds.extend(of);
            }
        }
        if no("footprints") {
            self.notes.note("a rule area that keeps out footprints does not keep them out here", who);
        }
        if zone.find("placement").is_some_and(|p| child_text(p, "enabled") == Some("yes")) {
            self.notes.note("a rule area that places a sheet's parts together does not here", who);
        }
        match &kinds[..] {
            [] => None,
            [KeptOut::Copper] => Some((RegionKind::Cutout, vec![])),
            all if all.len() == 5 => Some((RegionKind::KeepOut, vec![])),
            _ => {
                self.notes.note("a rule area that allows some kinds of copper is checked here as a keepout for all of them", who);
                Some((RegionKind::KeepOut, kinds))
            }
        }
    }
}
