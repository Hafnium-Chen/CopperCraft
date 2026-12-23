//! Net and component classes (Design > Classes) and the PCB Filter: select board objects with a
//! rule query.

use super::board_mut;
use crate::{Command, Error, Sel, params};
use coppercraft_model::{Project, Shared};
use coppercraft_drc::ItemRef;
use coppercraft_model::pcb;
use coppercraft_model::rules::Query;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_CLASS_SET, &PCB_CLASS_DELETE, &PCB_COMPONENT_CLASS_SET, &PCB_COMPONENT_CLASS_DELETE, &PCB_SELECT_QUERY]
}

fn describe(b: &pcb::Board) -> Value {
    json!({"classes": b.classes.iter().map(|c| json!({"name": c.name, "nets": c.nets})).collect::<Vec<_>>()})
}

cmd!(PCB_CLASS_SET, "pcb.class.set", "Net Class", "Create net class `name` or change it: `nets` replaces its nets, `add` and `remove` change some, `rename` gives it a new name. Rules use a class with InNetClass('Power'), so a wider track or bigger clearance can cover every net in it. Nets must be on the board (Update PCB first). With only `board` it lists the classes.", edits: true,
    example: json!({"board": 0, "name": "Power", "nets": ["GND", "VCC"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, name: Option<String>, nets: Option<Vec<String>>, #[serde(default)] add: Vec<String>, #[serde(default)] remove: Vec<String>, rename: Option<String> }
        let a: A = params("pcb.class.set", v)?;
        let b = board_mut(s, a.board)?;
        let Some(name) = a.name.map(|n| n.trim().to_string()) else { return Ok(describe(b)) };
        if name.is_empty() {
            return Err(Error::Refused("a net class needs a name, such as \"Power\"".into()));
        }
        if name.eq_ignore_ascii_case("All Nets") {
            return Err(Error::Refused("\"All Nets\" is built in and always holds every net; pick another name".into()));
        }
        for n in a.nets.iter().flatten().chain(&a.add) {
            if b.net(n).is_none() {
                return Err(Error::Refused(format!("the board has no net {n} (Design > Update PCB brings the schematic's nets across)")));
            }
        }
        let i = match b.classes.iter().position(|c| c.name.eq_ignore_ascii_case(&name)) {
            Some(i) => i,
            None => {
                b.classes.push(pcb::NetClass { name: name.clone(), nets: vec![] });
                b.classes.len() - 1
            }
        };
        let original_name = b.classes[i].name.clone();
        let replace = a.nets.is_some() || a.rename.is_some();
        if let Some(r) = a.rename.map(|r| r.trim().to_string()) {
            b.classes[i].name = new_name(&name, r, b.classes.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, c)| c.name.as_str()))?;
        }
        let c = &mut b.classes[i];
        change(&mut c.nets, a.nets, &a.add, &a.remove);
        if let Some(owned) = b.schematic_constraints.members.iter_mut().find(|owned| owned.name == original_name) {
            owned.nets.retain(|n| !replace && !a.add.contains(n) && !a.remove.contains(n));
        }
        b.schematic_constraints.members.retain(|owned| !owned.nets.is_empty());
        Ok(json!({"name": c.name, "nets": c.nets}))
    });

cmd!(PCB_CLASS_DELETE, "pcb.class.delete", "Delete Net Class", "Delete net class `name`. Its nets stay; rules that name the class stop matching them, so pcb.drc may report rules with an empty scope.", edits: true,
    example: json!({"board": 0, "name": "Power"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, name: String }
        let a: A = params("pcb.class.delete", v)?;
        let b = board_mut(s, a.board)?;
        let before = b.classes.len();
        b.classes.retain(|c| !c.name.eq_ignore_ascii_case(&a.name));
        if b.classes.len() == before {
            let have: Vec<_> = b.classes.iter().map(|c| c.name.as_str()).collect();
            return Err(Error::Refused(format!("no net class {} (the board has: {})", a.name, if have.is_empty() { "none".into() } else { have.join(", ") })));
        }
        b.schematic_constraints.members.retain(|c| !c.name.eq_ignore_ascii_case(&a.name));
        Ok(describe(b))
    });

/// The name `rename` asks for class `name`, refused when it is empty or one of `others` has it.
fn new_name<'a>(name: &str, rename: String, mut others: impl Iterator<Item = &'a str>) -> Result<String, Error> {
    if rename.is_empty() || others.any(|o| o.eq_ignore_ascii_case(&rename)) {
        return Err(Error::Refused(format!("cannot rename {name} to \"{rename}\": the name is empty or another class has it")));
    }
    Ok(rename)
}

/// Change a class's members: `all` replaces them, then `add` and `remove` change some. They
/// are kept sorted, each once.
fn change(members: &mut Vec<String>, all: Option<Vec<String>>, add: &[String], remove: &[String]) {
    if let Some(all) = all {
        *members = all;
    }
    members.extend(add.iter().cloned());
    members.retain(|m| !remove.contains(m));
    members.sort();
    members.dedup();
}

fn describe_parts(b: &pcb::Board) -> Value {
    json!({"classes": b.component_classes.iter().map(|c| json!({"name": c.name, "components": c.components})).collect::<Vec<_>>()})
}

/// After an edit, keep each board's component classes on their parts: a renamed part stays in
/// its classes and a deleted one leaves them. Then the variants' own upkeep.
pub(crate) fn after_edit(before: &Project, after: &mut Project, result: &mut Value) {
    let names = |b: &pcb::Board| b.components.iter().map(|c| (c.id, c.designator.clone())).collect::<Vec<_>>();
    for b in &mut after.boards {
        let Some(old) = before.boards.iter().find(|o| o.id == b.id) else { continue };
        if !b.component_classes.is_empty() && !Shared::same(b, old) && names(b) != names(old) {
            b.follow_components(old);
        }
    }
    super::variants::after_edit(before, after, result);
}

/// The designators of the board parts selected in `free` and `locked`, sorted.
fn designators(b: &pcb::Board, free: &[Sel], locked: &[Sel]) -> Vec<String> {
    let ids: Vec<u64> = free.iter().chain(locked).filter_map(|s| if let Sel::Board { id, .. } = s { Some(*id) } else { None }).collect();
    let mut parts: Vec<String> = b.components.iter().filter(|c| ids.contains(&c.id.0)).map(|c| c.designator.clone()).collect();
    parts.sort();
    parts
}

fn sorted(parts: &[String]) -> Vec<String> {
    let mut parts = parts.to_vec();
    parts.sort();
    parts
}

/// Arrange By Sheet: the name of the room and class for a sheet's parts. A class that already
/// holds exactly those parts gives its name, so a board from Altium keeps the class Altium made
/// for the sheet (it names one after the sheet symbol); otherwise `sheet`, the sheet's own name.
pub(crate) fn room_name(b: &pcb::Board, sheet: String, free: &[Sel], locked: &[Sel]) -> String {
    let parts = designators(b, free, locked);
    b.component_classes.iter().find(|c| sorted(&c.components) == parts).map_or(sheet, |c| c.name.clone())
}

/// Arrange By Sheet: make each sheet's component class hold that sheet's parts on the board
/// (`groups` is the room name with its free and its locked parts), as Altium's class for a
/// sheet does, so the room of the same name checks them. Returns the classes made or changed.
pub(crate) fn hold_sheets(b: &mut pcb::Board, groups: &[(String, Vec<Sel>, Vec<Sel>)]) -> Vec<String> {
    let mut set = vec![];
    for (name, free, locked) in groups {
        let parts = designators(b, free, locked);
        match b.component_classes.iter_mut().find(|c| c.name.eq_ignore_ascii_case(name)) {
            Some(c) if sorted(&c.components) == parts => continue,
            Some(c) => c.components = parts,
            None => b.component_classes.push(pcb::ComponentClass { name: name.clone(), components: parts }),
        }
        set.push(name.clone());
    }
    set
}

cmd!(PCB_COMPONENT_CLASS_SET, "pcb.component_class.set", "Component Class", "Create component class `name` or change it: `components` replaces its parts (designators), `add` and `remove` change some, `rename` gives it a new name. Rules use a class with InComponentClass('Power'), so a clearance, a height limit or a room can cover every part in it. Parts must be on the board (Update PCB first). A part that is renamed stays in its classes and a deleted one leaves them. With only `board`, lists the classes.", edits: true,
    example: json!({"board": 0, "name": "Power", "components": []}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, name: Option<String>, components: Option<Vec<String>>, #[serde(default)] add: Vec<String>, #[serde(default)] remove: Vec<String>, rename: Option<String> }
        let mut a: A = params("pcb.component_class.set", v)?;
        let b = board_mut(s, a.board)?;
        let Some(name) = a.name.map(|n| n.trim().to_string()) else { return Ok(describe_parts(b)) };
        if name.is_empty() {
            return Err(Error::Refused("a component class needs a name, such as \"Power\"".into()));
        }
        if name.eq_ignore_ascii_case("All Components") {
            return Err(Error::Refused("\"All Components\" is built in and always holds every part; pick another name".into()));
        }
        // Members are kept as the board spells the designator.
        let spelt = |d: &str| b.components.iter().find(|c| c.designator.eq_ignore_ascii_case(d.trim())).map(|c| c.designator.clone());
        for d in a.components.iter_mut().flatten().chain(&mut a.add) {
            *d = spelt(d).ok_or_else(|| Error::Refused(format!("no component {d} on the board (update the PCB first)")))?;
        }
        for d in &mut a.remove {
            *d = spelt(d).unwrap_or_else(|| d.trim().to_string());
        }
        let i = match b.component_classes.iter().position(|c| c.name.eq_ignore_ascii_case(&name)) {
            Some(i) => i,
            None => {
                b.component_classes.push(pcb::ComponentClass { name: name.clone(), components: vec![] });
                b.component_classes.len() - 1
            }
        };
        if let Some(r) = a.rename.map(|r| r.trim().to_string()) {
            b.component_classes[i].name = new_name(&name, r, b.component_classes.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, c)| c.name.as_str()))?;
        }
        let c = &mut b.component_classes[i];
        change(&mut c.components, a.components, &a.add, &a.remove);
        Ok(json!({"name": c.name, "components": c.components}))
    });

cmd!(PCB_COMPONENT_CLASS_DELETE, "pcb.component_class.delete", "Delete Component Class", "Delete component class `name`. Its parts stay; rules and rooms that name the class stop matching them, and pcb.drc reports each one as unchecked_scope.", edits: true,
    example: json!({"board": 0, "name": "Power"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, name: String }
        let a: A = params("pcb.component_class.delete", v)?;
        let b = board_mut(s, a.board)?;
        let before = b.component_classes.len();
        b.component_classes.retain(|c| !c.name.eq_ignore_ascii_case(&a.name));
        if b.component_classes.len() == before {
            let have: Vec<_> = b.component_classes.iter().map(|c| c.name.as_str()).collect();
            return Err(Error::Refused(format!("no component class {} (the board has: {})", a.name, if have.is_empty() { "none".into() } else { have.join(", ") })));
        }
        Ok(describe_parts(b))
    });

cmd!(PCB_SELECT_QUERY, "pcb.select.query", "PCB Filter", "Select the board objects a rule query matches, such as InNet('GND') and IsVia, or IsComponent and OnLayer('Bottom Layer'). Free tracks, vias, pours and components become the selection; matching component pads are listed in `pads` (\"U1.3\"). The query language is the one design rules use for their scope.", edits: false,
    example: json!({"board": 0, "query": "InNet('GND') and IsVia"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, query: String }
        let a: A = params("pcb.select.query", v)?;
        let q = Query::parse(&a.query).map_err(|e| Error::Refused(format!("{e}. Write queries like InNet('GND') and IsVia, InNetClass('Power'), OnLayer('Top Layer'), IsComponent")))?;
        let b = s.project.boards.get(a.board).map(|x| &**x).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
        let found = coppercraft_drc::query(b, &q);
        let (mut items, mut pads, mut parts) = (vec![], vec![], 0);
        for r in &found {
            match r {
                ItemRef::Item(id) => items.push(Sel::Board { board: a.board, id: id.0 }),
                ItemRef::Pad { designator, pad } => pads.push(format!("{designator}.{pad}")),
                ItemRef::Part { designator, id } => match b.components.iter().find(|c| c.designator == *designator) {
                    Some(c) if c.id == *id => items.push(Sel::Board { board: a.board, id: id.0 }),
                    _ => parts += 1,
                },
            }
        }
        s.selection = items;
        Ok(json!({"selected": s.selection.len(), "pads": pads, "footprint_primitives": parts, "warnings": q.warnings}))
    });

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn classes_are_made_renamed_and_deleted_and_the_filter_selects_by_class() {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let via = s.run("pcb.place.via", json!({"board": 0, "at": [0, 0], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        s.run("pcb.place.via", json!({"board": 0, "at": ["2mm", 0], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        s.run("pcb.set_net", json!({"items": [{"in": "board", "board": 0, "id": via["id"]}], "net": "VCC"})).unwrap();
        let e = s.run("pcb.class.set", json!({"board": 0, "name": "Power", "nets": ["VBAT"]})).unwrap_err().to_string();
        assert!(e.contains("VBAT") && e.contains("Update PCB"), "{e}");
        s.run("pcb.class.set", json!({"board": 0, "name": "Power", "nets": ["VCC"]})).unwrap();
        let r = s.run("pcb.select.query", json!({"board": 0, "query": "InNetClass('Power') and IsVia"})).unwrap();
        assert_eq!(r["selected"], 1);
        assert_eq!(s.selection.len(), 1);
        s.run("pcb.class.set", json!({"board": 0, "name": "power", "rename": "Supplies"})).unwrap();
        assert_eq!(s.project.boards[0].classes[0].name, "Supplies");
        assert!(s.run("pcb.select.query", json!({"board": 0, "query": "InNet('GND' and"})).unwrap_err().to_string().contains("InNet('GND')"));
        s.run("pcb.class.delete", json!({"board": 0, "name": "Supplies"})).unwrap();
        assert!(s.project.boards[0].classes.is_empty());
        assert!(s.run("pcb.class.delete", json!({"board": 0, "name": "Supplies"})).is_err());
    }
}
