//! The classes a part, pad or pour is in, and keeping their members right across an edit.

use crate::Id;
use crate::pcb::{Board, Kind};
use std::collections::{HashMap, HashSet};

impl Board {
    /// The component classes that hold the part `designator`. Names compare without case, as
    /// rule scopes do.
    pub fn component_classes_of(&self, designator: &str) -> Vec<String> {
        self.component_classes.iter().filter(|c| c.components.iter().any(|m| m.eq_ignore_ascii_case(designator))).map(|c| c.name.clone()).collect()
    }

    /// The pad classes that hold pad `pad` of the part `designator`, written `U1-3`.
    pub fn pad_classes_of(&self, designator: &str, pad: &str) -> Vec<String> {
        let is = |m: &String| m.len() == designator.len() + 1 + pad.len() && pad_part(m, designator).is_some_and(|p| p.eq_ignore_ascii_case(pad));
        self.pad_classes.iter().filter(|c| c.pads.iter().any(is)).map(|c| c.name.clone()).collect()
    }

    /// The polygon classes that hold the pours named `name`.
    pub fn polygon_classes_of(&self, name: &str) -> Vec<String> {
        self.polygon_classes.iter().filter(|c| c.polygons.iter().any(|m| m.eq_ignore_ascii_case(name))).map(|c| c.name.clone()).collect()
    }

    /// Keep the component and pad classes on their parts across an edit: `before` is this board
    /// as it was. A part given a new designator keeps its classes (all renames at once, so two
    /// parts may swap), and a part that is gone leaves them unless another part now has its
    /// designator. When two parts shared a designator (a copy pasted with its designators kept)
    /// and one is renamed, the member stays with the one that still has it. Only classes that held
    /// such a part change, and their members keep their order.
    pub fn follow_components(&mut self, before: &Board) {
        if self.component_classes.is_empty() && self.pad_classes.is_empty() {
            return;
        }
        let names = |b: &Board| b.components.iter().map(|c| (c.id, c.designator.clone())).collect();
        let renamed = renames(names(before), names(self));
        for class in &mut self.component_classes {
            follow(&mut class.components, |m| renamed.get(&m.to_lowercase()).cloned());
        }
        for class in &mut self.pad_classes {
            follow(&mut class.pads, |m| {
                let (to, pad) = renamed.iter().find_map(|(d, to)| Some((to, pad_part(m, d)?)))?;
                Some(to.as_ref().map(|d| format!("{d}-{pad}")))
            });
        }
    }

    /// Keep the polygon classes on their pours across an edit, as [`Board::follow_components`]
    /// does for parts. A shelved pour stays in its classes.
    pub fn follow_polygons(&mut self, before: &Board) {
        if self.polygon_classes.is_empty() {
            return;
        }
        let renamed = renames(before.polygon_names(), self.polygon_names());
        for class in &mut self.polygon_classes {
            follow(&mut class.polygons, |m| renamed.get(&m.to_lowercase()).cloned());
        }
    }

    /// Every pour's id and name, the shelved ones too.
    pub fn polygon_names(&self) -> Vec<(Id, String)> {
        self.items.iter().chain(&self.shelved).filter_map(|i| if let Kind::Pour(p) = &i.kind { Some((i.id, p.name.clone())) } else { None }).collect()
    }
}

/// The pad of a pad class's member (`U1-3`) when it is one of the part `designator`.
pub(crate) fn pad_part<'a>(member: &'a str, designator: &str) -> Option<&'a str> {
    let (part, pad) = member.split_at_checked(designator.len())?;
    pad.strip_prefix('-').filter(|_| part.eq_ignore_ascii_case(designator))
}

/// What became of each name in `before`, in lower case: its new name, or None when the object is
/// gone. A name something still has, or has now, is left out.
fn renames(before: Vec<(Id, String)>, now: Vec<(Id, String)>) -> HashMap<String, Option<String>> {
    let now: HashMap<Id, String> = now.into_iter().collect();
    let used: HashSet<String> = now.values().map(|n| n.to_lowercase()).collect();
    let stayed: HashSet<String> = before.iter().filter(|(id, n)| now.get(id) == Some(n)).map(|(_, n)| n.to_lowercase()).collect();
    let mut out = HashMap::new();
    for (id, name) in before {
        let key = name.to_lowercase();
        let to = now.get(&id).cloned();
        if !stayed.contains(&key) && (to.is_some() || !used.contains(&key)) {
            out.insert(key, to);
        }
    }
    out
}

/// Give the members of a class their new names from `to`, in place and each once. None from it
/// leaves a member as it is, `Some(None)` takes it out. A class with no such member is not touched.
fn follow(members: &mut Vec<String>, to: impl Fn(&str) -> Option<Option<String>>) {
    if !members.iter().any(|m| to(m).is_some()) {
        return;
    }
    let mut kept: Vec<String> = vec![];
    for m in members.drain(..) {
        let m = to(&m).unwrap_or(Some(m));
        kept.extend(m.filter(|m| !kept.contains(m)));
    }
    *members = kept;
}
