//! The planes of a new file with the copper Altium gives them, for a check of what they still join.

use super::Planes;
use crate::pcb::{PLANE_MIN_WIDTH, fill_planes, plane_voids};
use coppercraft_altium::pcb::PcbDoc;
use coppercraft_model::copper::FIRST_PLANE;
use coppercraft_model::pcb::{Board, Item, Kind, Layer, Pour, PourSettings, StackKind};
use coppercraft_model::rules::Rule;
use coppercraft_model::{Id, Project};

/// A board that was written with internal planes: as it is here, and as Altium has it.
#[derive(Debug, Clone)]
pub struct NewPlanes {
    pub file: String,
    pub here: Board,
    there: Board,
    pours: Vec<Id>,
}

impl NewPlanes {
    /// The names of its planes.
    pub fn names(&self) -> Vec<&str> {
        self.there.stack.layers.iter().filter(|l| l.kind == StackKind::Plane).map(|l| l.name.as_str()).collect()
    }

    /// The board with its planes filled by the plane rules, as an import of the new file fills them.
    /// Its pads, vias and parts are in the order they have in `here`. None when a plane cannot be filled.
    pub fn there(&self) -> Option<Board> {
        let (mut b, mut failed) = (self.there.clone(), vec![]);
        fill_planes(&mut b, &self.pours, &self.file, &mut failed);
        failed.is_empty().then_some(b)
    }
}

impl Planes {
    /// What [`super::prepare`] made of board `here`, with the areas of its planes as pours again and
    /// the rules as `doc` has them.
    pub fn to_fill(&self, here: &Board, ready: &Board, doc: &PcbDoc, file: &str) -> Option<NewPlanes> {
        if self.planes.is_empty() {
            return None;
        }
        let (mut there, mut pours) = (ready.clone(), vec![]);
        there.rules = doc.rules().iter().map(|r| Rule::from_props(&r.pairs())).collect();
        let last = here.items.iter().map(|i| i.id.0).max().unwrap_or(0);
        let mut ids = Project { next_id: last + 1, ..Default::default() };
        for p in &self.planes {
            let layer = Layer::Plane(p.number - 1);
            debug_assert!(there.stack.layers.iter().any(|l| l.layer == Some(layer) && l.altium == Some(FIRST_PLANE + p.number - 1)));
            plane_voids(&mut there, &mut ids, layer);
            for a in p.areas.iter().filter(|a| a.outline.len() > 2) {
                let settings = PourSettings { edge_clearance: Some(p.pullback), min_width: PLANE_MIN_WIDTH, ..Default::default() };
                let pour = Pour { name: String::new(), layer, outline: a.outline.clone(), net: a.net, order: 0, remove_islands: false, settings, fill: Default::default(), poured: 0 };
                let id = ids.new_id();
                there.items.push(Item { id, origin: None, net: a.net, kind: Kind::Pour(pour) }.into());
                pours.push(id);
            }
        }
        Some(NewPlanes { file: file.into(), here: here.clone(), there, pours })
    }
}
