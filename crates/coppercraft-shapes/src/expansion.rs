//! The solder mask and paste expansion each pad gets: its own, else the one its rule gives it.

use crate::Copper;
use coppercraft_model::pcb::{Board, Component, Expansion, Item, Kind, Pad, Rule, RuleKind};
use coppercraft_model::rules::{ObjectInfo, ObjectKind, of_kind};

/// A board's enabled SolderMaskExpansion and PasteMaskExpansion rules, best priority first.
pub struct Expansions<'a> {
    board: &'a Board,
    copper: Copper,
    mask: Vec<&'a Rule>,
    paste: Vec<&'a Rule>,
}

/// What a rule's scope sees of a pad.
struct PadScope<'a> {
    pad: &'a Pad,
    part: Option<&'a Component>,
    net: Option<&'a str>,
    classes: Vec<String>,
    /// Altium's built-in `All Pads` class holds every pad.
    pad_classes: [String; 1],
    layer: Option<String>,
}

impl ObjectInfo for PadScope<'_> {
    fn kind(&self) -> ObjectKind {
        ObjectKind::Pad
    }
    fn net(&self) -> Option<&str> {
        self.net
    }
    fn net_classes(&self) -> &[String] {
        &self.classes
    }
    fn pad_classes(&self) -> &[String] {
        &self.pad_classes
    }
    fn component(&self) -> Option<&str> {
        self.part.map(|c| c.designator.as_str())
    }
    fn footprint(&self) -> Option<&str> {
        self.part.map(|c| c.footprint.name.as_str())
    }
    fn layer(&self) -> Option<&str> {
        self.layer.as_deref()
    }
    fn name(&self) -> Option<&str> {
        Some(&self.pad.name)
    }
    fn has_hole(&self) -> bool {
        self.pad.hole.is_some()
    }
    fn number(&self, property: &str) -> Option<f64> {
        let hole = property.eq_ignore_ascii_case("HoleDiameter") || property.eq_ignore_ascii_case("HoleSize");
        self.pad.hole.as_ref().filter(|_| hole).map(|h| h.diameter as f64)
    }
}

impl<'a> Expansions<'a> {
    pub fn of(board: &'a Board) -> Expansions<'a> {
        Expansions { board, copper: Copper::of(board), mask: of_kind(&board.rules, &RuleKind::SolderMaskExpansion), paste: of_kind(&board.rules, &RuleKind::PasteMaskExpansion) }
    }

    /// The expansions of the pad `item` is, in `part` or free on the board: the pad's own, else
    /// that of the best priority rule whose scope matches it (a scoped rule beats a board-wide
    /// one of lower priority). `None` where neither says, and for an item that is not a pad.
    pub fn of_pad(&self, item: &Item, part: Option<&Component>) -> Expansion {
        let Kind::Pad(pad) = &item.kind else { return Expansion::default() };
        let mut scope = None;
        let mut rule = |rules: &[&Rule]| {
            // Most boards have one rule for every pad: no need to describe the pad for it.
            let all = |r: &Rule| r.queries().0.is_all();
            let scope = scope.get_or_insert_with(|| (!rules.iter().all(|r| all(r))).then(|| self.scope(item, pad, part)));
            let found = rules.iter().find(|r| scope.as_ref().map_or_else(|| all(r), |s| r.applies(s, None)))?;
            found.length("EXPANSION").map(|l| l.0)
        };
        Expansion { mask: pad.expansion.mask.or_else(|| rule(&self.mask)), paste: pad.expansion.paste.or_else(|| rule(&self.paste)) }
    }

    fn scope<'p>(&'p self, item: &Item, pad: &'p Pad, part: Option<&'p Component>) -> PadScope<'p> {
        let net = pad.net.or(item.net).and_then(|n| self.board.net_name(n));
        let classes = net.map_or_else(Vec::new, |n| self.board.classes.iter().filter(|c| c.nets.iter().any(|x| x == n)).map(|c| c.name.clone()).collect());
        let layer = self.copper.name(pad.layer, part.is_some_and(|c| c.placement.mirror));
        PadScope { pad, part, net, classes, pad_classes: ["All Pads".to_string()], layer }
    }
}
