//! The board's copper as the checker sees it, with the rule lookups, for tools that must agree
//! with DRC exactly (the interactive router).

use super::*;
pub use crate::geom::{Geo as Shape, distance};

/// What a scope expression sees of one board primitive.
#[derive(Debug, Clone)]
pub struct Info {
    pub(crate) kind: ObjectKind,
    pub(crate) net: Option<String>,
    pub(crate) classes: Vec<String>,
    /// The component classes of the part this is, or belongs to.
    pub(crate) part_classes: Vec<String>,
    pub(crate) component: Option<String>,
    pub(crate) footprint: Option<String>,
    pub(crate) layer: Option<String>,
    pub(crate) polygon: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) hole: Option<Coord>,
    /// The differential pair its net is in.
    pub(crate) pair: Option<String>,
}

impl ObjectInfo for Info {
    fn kind(&self) -> ObjectKind {
        self.kind
    }
    fn net(&self) -> Option<&str> {
        self.net.as_deref()
    }
    fn net_classes(&self) -> &[String] {
        &self.classes
    }
    fn component(&self) -> Option<&str> {
        self.component.as_deref()
    }
    fn component_classes(&self) -> &[String] {
        &self.part_classes
    }
    fn footprint(&self) -> Option<&str> {
        self.footprint.as_deref()
    }
    fn layer(&self) -> Option<&str> {
        self.layer.as_deref()
    }
    fn polygon(&self) -> Option<&str> {
        self.polygon.as_deref()
    }
    fn diff_pair(&self) -> Option<&str> {
        self.pair.as_deref()
    }
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    fn has_hole(&self) -> bool {
        self.hole.is_some()
    }
    fn number(&self, property: &str) -> Option<f64> {
        match property.to_ascii_lowercase().as_str() {
            "holediameter" | "holesize" => self.hole.map(|h| h as f64),
            _ => None,
        }
    }
}

impl Info {
    /// What the rules see of a whole part: its designator, footprint, side and component classes.
    pub(crate) fn part(board: &Board, c: &Component) -> Info {
        Info {
            kind: ObjectKind::Component,
            net: None,
            classes: vec![],
            part_classes: board.component_classes_of(&c.designator),
            component: Some(c.designator.clone()),
            footprint: Some(c.footprint.name.clone()),
            layer: Some(if c.bottom() { "Bottom Layer" } else { "Top Layer" }.into()),
            polygon: None,
            name: None,
            hole: None,
            pair: None,
        }
    }
}

/// One copper primitive on one copper layer.
#[derive(Debug, Clone)]
pub struct Copper {
    /// Copper layer position, top first (index into [`World::layers`]).
    pub layer: usize,
    pub net: Option<NetId>,
    pub key: ItemRef,
    pub is_pad: bool,
    /// Index into [`World::infos`]; shared by the copies of one primitive on several layers.
    pub info: usize,
    pub shape: Shape,
}

/// Every copper primitive of a board, flattened to world coordinates.
#[derive(Debug, Clone)]
pub struct World {
    pub layers: Vec<Layer>,
    pub objs: Vec<Copper>,
    pub infos: Vec<Info>,
    /// The rules DRC uses ([`effective_rules`]).
    pub rules: Vec<Rule>,
    /// Board outline and cutouts as segments.
    pub edges: Vec<(Point, Point)>,
    /// Keepout regions and board cutout regions: no copper inside.
    pub keepouts: Vec<KeepOut>,
    /// The layer stack and impedance profiles, for rules that name a profile.
    pub stack: coppercraft_model::pcb::LayerStack,
    pub impedance: Vec<coppercraft_model::impedance::ImpedanceProfile>,
    pairs: HashMap<NetId, String>,
}

/// An area copper must stay out of.
#[derive(Debug, Clone)]
pub struct KeepOut {
    /// Copper layer positions it applies to.
    pub layers: Vec<usize>,
    pub shape: Shape,
    pub key: ItemRef,
    /// A board cutout region: keep the board edge clearance from it, not just out of it.
    pub cutout: bool,
}

fn keepouts(board: &Board, layers: &[Layer]) -> Vec<KeepOut> {
    let n = layers.len();
    let mut out = vec![];
    let mut add = |item: &Item, comp: Option<&Component>| {
        let pcb::Kind::Region { layer, polygon, kind } = &item.kind else { return };
        let cutout = match kind {
            RegionKind::KeepOut => false,
            RegionKind::BoardCutout => true,
            _ => return,
        };
        let flip = comp.is_some_and(|c| c.bottom());
        let on: Vec<usize> = match layer {
            _ if cutout => (0..n).collect(),
            Layer::KeepOut | Layer::MultiLayer => (0..n).collect(),
            Layer::Copper(i) => {
                let i = (*i as usize).min(n.saturating_sub(1));
                vec![if flip { n - 1 - i } else { i }]
            }
            l => layers.iter().position(|x| x == l).into_iter().collect(),
        };
        if on.is_empty() || polygon.outline.len() < 3 {
            return;
        }
        let ring: Vec<Point> = polygon.outline.iter().map(|p| comp.map_or(*p, |c| c.placement.apply(*p))).collect();
        let key = comp.map_or(ItemRef::Item(item.id), |c| ItemRef::Part { designator: c.designator.clone(), id: item.id });
        out.push(KeepOut { layers: on, shape: Shape::polygon(vec![ring]), key, cutout });
    };
    for item in &board.items {
        add(item, None);
    }
    for c in &board.components {
        for item in &c.footprint.items {
            add(item, Some(c));
        }
    }
    out
}

impl World {
    pub fn new(board: &Board) -> World {
        let cx = Ctx::flatten(board, &[]);
        let objs = cx.objs.into_iter().map(|o| Copper { layer: o.layer, net: o.net, key: o.key, is_pad: o.is_pad, info: o.info, shape: o.geo }).collect();
        let keepouts = keepouts(board, &cx.copper.0);
        World { layers: cx.copper.0, objs, infos: cx.infos, rules: effective_rules(board), edges: crate::material::Material::of(board).edges(), keepouts, stack: board.stack.clone(), impedance: board.impedance.clone(), pairs: cx.pairs }
    }

    /// Position of a copper layer in the stack (top is 0).
    pub fn layer_pos(&self, l: Layer) -> Option<usize> {
        shapes::layer_pos(&self.layers, l)
    }

    /// What the rules see of a new free track (`layer` is a position) or, with `layer` None, a
    /// through via, on `net`.
    pub fn info(&self, board: &Board, kind: ObjectKind, net: Option<NetId>, layer: Option<usize>, hole: Option<Coord>) -> Info {
        let n = self.layers.len();
        let layer = match layer {
            None => "MultiLayer".to_string(),
            Some(0) => "Top Layer".into(),
            Some(p) if p + 1 == n => "Bottom Layer".into(),
            Some(p) => format!("Mid-Layer {p}"),
        };
        free_copper_info(board, &self.pairs, kind, net, layer, hole)
    }

    /// The clearance DRC asks between two objects on different nets.
    pub fn clearance(&self, a: &Info, b: &Info) -> Coord {
        copper_clearance(&self.rules, a, b)
    }

    /// The clearance DRC asks between an object and the board edge.
    pub fn edge_clearance(&self, a: &Info) -> Coord {
        applicable(&self.rules, &RuleKind::BoardOutlineClearance, a, None).and_then(|r| r.length("GAP")).map_or(0, |l| l.0)
    }

    /// The preferred track width for an object, from its Width rule.
    pub fn preferred_width(&self, a: &Info) -> Option<Coord> {
        let RuleValues::Width(w) = applicable(&self.rules, &RuleKind::Width, a, None)?.values() else { return None };
        w.limits.preferred.or(w.limits.min).map(|l| round10(l.0))
    }

    /// The width for new track on copper layer position `l`: the width the Width rule's impedance
    /// profile solves to there (Altium's impedance-driven width), else its preferred width.
    pub fn width_on(&self, a: &Info, l: usize) -> Option<Coord> {
        let r = applicable(&self.rules, &RuleKind::Width, a, None)?;
        if let Some(&layer) = self.layers.get(l)
            && let Some(w) = profile_width(r, &self.stack, &self.impedance, layer)
        {
            return Some(w);
        }
        self.preferred_width(a)
    }

    /// The smallest and largest track width the Width rule allows an object.
    pub fn width_range(&self, a: &Info) -> (Option<Coord>, Option<Coord>) {
        let Some(RuleValues::Width(w)) = applicable(&self.rules, &RuleKind::Width, a, None).map(|r| r.values()) else { return (None, None) };
        (w.limits.min.map(|l| round10(l.0)), w.limits.max.map(|l| round10(l.0)))
    }

    /// The smallest and largest via (diameter, hole) the RoutingVias rule allows an object.
    pub fn via_range(&self, a: &Info) -> [(Option<Coord>, Option<Coord>); 2] {
        let Some(RuleValues::RoutingVias(v)) = applicable(&self.rules, &RuleKind::RoutingVias, a, None).map(|r| r.values()) else { return [(None, None); 2] };
        let nm = |l: Option<coppercraft_rules::Length>| l.map(|l| round10(l.0));
        [(nm(v.min_width), nm(v.min_hole)), (nm(v.max_width), nm(v.max_hole))]
    }

    /// The preferred via (diameter, hole) for an object, from its RoutingVias rule.
    pub fn preferred_via(&self, a: &Info) -> Option<(Coord, Coord)> {
        let RuleValues::RoutingVias(v) = applicable(&self.rules, &RuleKind::RoutingVias, a, None)?.values() else { return None };
        Some((round10(v.width.or(v.min_width)?.0), round10(v.hole.or(v.min_hole)?.0)))
    }
}

pub(crate) fn free_copper_info(board: &Board, pairs: &HashMap<NetId, String>, kind: ObjectKind, net: Option<NetId>, layer: String, hole: Option<Coord>) -> Info {
    let name = net.and_then(|n| board.net_name(n)).map(str::to_string);
    let classes = name.as_ref().map_or_else(Vec::new, |n| board.classes.iter().filter(|c| c.nets.iter().any(|x| x == n)).map(|c| c.name.clone()).collect());
    Info { kind, net: name, classes, part_classes: vec![], component: None, footprint: None, layer: Some(layer), polygon: None, name: None, hole, pair: net.and_then(|n| pairs.get(&n)).cloned() }
}

pub(crate) fn copper_clearance(rules: &[Rule], a: &Info, b: &Info) -> Coord {
    of_kind(rules, &RuleKind::Clearance)
        .into_iter()
        .find(|r| {
            let scope = r.get("NETSCOPE").map(<NetScope as coppercraft_rules::values::Field>::parse);
            !matches!(scope, Some(Some(NetScope::SameNet))) && r.applies(a, Some(b))
        })
        .and_then(|r| r.clearance_between(a, b))
        .unwrap_or(0)
}

/// The impedance-driven width used for new tracks and by the Width rule checker.
pub(crate) fn profile_width(rule: &Rule, stack: &LayerStack, profiles: &[coppercraft_model::impedance::ImpedanceProfile], layer: Layer) -> Option<Coord> {
    coppercraft_model::impedance::resolve(stack, profiles, rule.get("IMPEDANCEPROFILE")?, layer).map(|(width, _)| round10(width))
}

/// Sizes written in mil come back a nanometre off; new copper gets the round number.
fn round10(c: Coord) -> Coord {
    (c + 5).div_euclid(10) * 10
}
