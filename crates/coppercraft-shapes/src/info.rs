//! What rule scopes see of a board object (`InNetClass('Power') and IsVia`).

use crate::{Copper, Place};
use coppercraft_geom::Coord;
use coppercraft_model::pairs::scoped_pairs;
use coppercraft_model::pcb::{Board, Component, Item, Kind, Layer, NetId, RegionKind};
use coppercraft_model::rules::query::{Literal, TEXT_PROPERTIES};
use coppercraft_model::rules::{Expr, Func, ObjectInfo, ObjectKind};
use std::collections::HashMap;

/// Altium's built-in class of every pad.
const ALL_PADS: &str = "All Pads";
/// Altium's built-in class of every differential pair.
const ALL_PAIRS: &str = "All Differential Pairs";

/// The net classes and the differential pair of each net, by net number, and the classes of
/// each pair.
#[derive(Debug, Clone, Default)]
pub struct Nets {
    nets: Vec<(Vec<String>, Option<String>)>,
    pair_classes: HashMap<String, Vec<String>>,
    /// Whether the board holds differential pair classes: one imported before they were read has none.
    classed_pairs: bool,
}

impl Nets {
    pub fn of(board: &Board) -> Nets {
        let mut nets = vec![(vec![], None); board.nets.len()];
        let at: HashMap<&str, usize> = board.nets.iter().enumerate().rev().map(|(i, n)| (n.name.as_str(), i)).collect();
        for class in &board.classes {
            for i in class.nets.iter().filter_map(|n| at.get(n.as_str())) {
                if nets[*i].0.last() != Some(&class.name) {
                    nets[*i].0.push(class.name.clone());
                }
            }
        }
        let mut pair_classes = HashMap::new();
        for pair in scoped_pairs(board) {
            let holding = board.pair_classes.iter().filter(|c| c.pairs.iter().any(|p| p.eq_ignore_ascii_case(&pair.name)));
            pair_classes.insert(pair.name.clone(), std::iter::once(ALL_PAIRS.to_string()).chain(holding.map(|c| c.name.clone())).collect());
            for net in [pair.pos, pair.neg] {
                if let Some(n) = nets.get_mut(net.0 as usize) {
                    n.1.get_or_insert_with(|| pair.name.clone());
                }
            }
        }
        Nets { nets, pair_classes, classed_pairs: !board.pair_classes.is_empty() }
    }
}

/// What a scope expression sees of one board object.
#[derive(Debug, Clone)]
pub struct Info {
    pub kind: ObjectKind,
    pub net: Option<String>,
    pub classes: Vec<String>,
    pub pair: Option<String>,
    /// The classes of that pair, and whether the board holds any pair class.
    pub pair_classes: Vec<String>,
    pub classed_pairs: bool,
    /// The component classes of the part this is, or belongs to.
    pub part_classes: Vec<String>,
    pub pad_classes: Vec<String>,
    pub component: Option<String>,
    pub footprint: Option<String>,
    pub layer: Option<String>,
    pub polygon: Option<String>,
    pub name: Option<String>,
    pub hole: Option<Coord>,
    pub keepout: bool,
}

impl Info {
    /// An object of `kind` on no net, layer or part.
    pub fn new(kind: ObjectKind) -> Info {
        let pad_classes = if kind == ObjectKind::Pad { vec![ALL_PADS.into()] } else { vec![] };
        Info { kind, net: None, classes: vec![], pair: None, pair_classes: vec![], classed_pairs: false, part_classes: vec![], pad_classes, component: None, footprint: None, layer: None, polygon: None, name: None, hole: None, keepout: false }
    }

    /// This object on `net`.
    pub fn on(self, board: &Board, nets: &Nets, net: Option<NetId>) -> Info {
        let Some((n, name)) = net.and_then(|n| Some((n, board.net_name(n)?))) else { return self };
        let (classes, pair) = nets.nets.get(n.0 as usize).cloned().unwrap_or_default();
        let pair_classes = pair.as_ref().and_then(|p| nets.pair_classes.get(p)).cloned().unwrap_or_default();
        Info { net: Some(name.to_string()), classes, pair, pair_classes, classed_pairs: nets.classed_pairs, ..self }
    }

    /// A whole part: its designator, footprint, side and component classes.
    pub fn part(board: &Board, c: &Component) -> Info {
        Info { layer: Some(if c.bottom() { "Bottom Layer" } else { "Top Layer" }.into()), ..Info::new(ObjectKind::Component).of(board, c) }
    }

    fn of(self, board: &Board, c: &Component) -> Info {
        Info { part_classes: board.component_classes_of(&c.designator), component: Some(c.designator.clone()), footprint: Some(c.footprint.name.clone()), ..self }
    }

    /// A free object of the board, or one of the part `comp`.
    pub fn item(board: &Board, nets: &Nets, copper: &Copper, item: &Item, comp: Option<&Component>) -> Info {
        let (kind, layer, net) = match &item.kind {
            Kind::Track { layer, .. } => (ObjectKind::Track, *layer, item.net),
            Kind::Arc { layer, .. } => (ObjectKind::Arc, *layer, item.net),
            Kind::Via(_) => (ObjectKind::Via, Layer::MultiLayer, item.net),
            Kind::Pad(p) => (ObjectKind::Pad, p.layer, p.net.or(item.net)),
            Kind::Fill { layer, .. } => (ObjectKind::Fill, *layer, item.net),
            Kind::Region { layer, .. } => (ObjectKind::Region, *layer, item.net),
            Kind::Text(t) => (ObjectKind::Text, t.layer, item.net),
            Kind::Pour(p) => (ObjectKind::Polygon, p.layer, p.net.or(item.net)),
            Kind::Dimension(d) => (ObjectKind::Other, d.layer, None),
        };
        let mut info = Info::new(kind).on(board, nets, net);
        match &item.kind {
            Kind::Via(v) => info.hole = Some(v.hole),
            Kind::Pad(p) => (info.name, info.hole) = (Some(p.name.clone()), p.hole.as_ref().map(|h| h.diameter)),
            Kind::Pour(p) => (info.name, info.polygon) = (Some(p.name.clone()), Some(p.name.clone())),
            _ => {}
        }
        info.keepout = layer == Layer::KeepOut || matches!(item.kind, Kind::Region { kind: RegionKind::KeepOut, .. });
        info.layer = copper.name(layer, comp.is_some_and(|c| Place::of(c).mirror()));
        match comp {
            Some(c) => info.of(board, c),
            None => info,
        }
    }

    /// Whether boards can answer `e`, one function or comparison, for every object. The model has
    /// no pad classes or room of an object, and a board may hold no differential pair classes
    /// (`classed_pairs`).
    pub fn answers(e: &Expr, classed_pairs: bool) -> bool {
        match e {
            Expr::Unsupported(_) => false,
            Expr::Call(Func::InPadClass, args) => args.iter().any(|a| a.trim().eq_ignore_ascii_case(ALL_PADS)),
            Expr::Call(Func::InDifferentialPairClass, args) => classed_pairs || args.iter().any(|a| a.trim().eq_ignore_ascii_case(ALL_PAIRS)),
            Expr::Call(f, _) => !matches!(f, Func::InRoom),
            Expr::Cmp(property, _, value) => {
                let p = property.to_ascii_lowercase();
                match value {
                    Literal::Num(_) => matches!(p.as_str(), "holediameter" | "holesize"),
                    Literal::Str(_) => TEXT_PROPERTIES.contains(&p.as_str()) && p != "padclass",
                }
            }
            _ => true,
        }
    }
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
    fn diff_pair_classes(&self) -> &[String] {
        &self.pair_classes
    }
    fn pad_classes(&self) -> &[String] {
        &self.pad_classes
    }
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    fn has_hole(&self) -> bool {
        self.hole.is_some()
    }
    fn is_keepout(&self) -> bool {
        self.keepout
    }
    fn number(&self, property: &str) -> Option<f64> {
        match property.to_ascii_lowercase().as_str() {
            "holediameter" | "holesize" => self.hole.map(|h| h as f64),
            _ => None,
        }
    }
    fn unknown(&self, e: &Expr) -> bool {
        // Only pads are in pad classes, and only pairs in pair classes.
        !Info::answers(e, self.classed_pairs) && match e {
            Expr::Call(Func::InPadClass, _) => self.kind == ObjectKind::Pad,
            Expr::Call(Func::InDifferentialPairClass, _) => self.pair.is_some(),
            _ => true,
        }
    }
}
