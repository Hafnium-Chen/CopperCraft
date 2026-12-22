//! Net classes (Design > Classes) and the PCB Filter: select board objects with a rule query.

use super::board_mut;
use crate::{Command, Error, Sel, params};
use coppercraft_drc::ItemRef;
use coppercraft_model::pcb;
use coppercraft_model::rules::Query;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_CLASS_SET, &PCB_CLASS_DELETE, &PCB_SELECT_QUERY]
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
            if r.is_empty() || b.classes.iter().enumerate().any(|(j, c)| j != i && c.name.eq_ignore_ascii_case(&r)) {
                return Err(Error::Refused(format!("cannot rename {name} to \"{r}\": the name is empty or another class has it")));
            }
            b.classes[i].name = r;
        }
        let c = &mut b.classes[i];
        if let Some(n) = a.nets {
            c.nets = n;
        }
        for n in &a.add {
            if !c.nets.contains(n) {
                c.nets.push(n.clone());
            }
        }
        c.nets.retain(|n| !a.remove.contains(n));
        c.nets.sort();
        c.nets.dedup();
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
    use crate::Session;
    use serde_json::json;

    #[test]
    fn classes_are_made_renamed_and_deleted_and_the_filter_selects_by_class() {
        let mut s = Session::default();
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
