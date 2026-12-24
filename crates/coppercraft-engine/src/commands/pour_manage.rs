//! The Polygon Pour Manager's commands: list the pours with their state, and change the pour
//! order (lower pours are poured first; later ones keep clear of their copper).

use super::board_mut;
use crate::{Command, Error, params};
use coppercraft_model::{Id, pcb};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_POUR_LIST, &PCB_POUR_REORDER]
}

/// A layer as the commands take it: "top", "bottom", the copper number or the layer's name.
pub(super) fn layer_arg(b: &pcb::Board, l: pcb::Layer) -> Value {
    let last = b.stack.copper_count().max(2) as u8 - 1;
    match l {
        pcb::Layer::Copper(0) => json!("top"),
        pcb::Layer::Copper(n) if n == last => json!("bottom"),
        pcb::Layer::Copper(n) => json!(n),
        pcb::Layer::Mechanical(n) => json!(format!("mechanical{n}")),
        l => json!(format!("{l:?}")),
    }
}

/// Every pour of board `b` in pour order, then the shelved ones.
pub fn listing(b: &pcb::Board) -> Vec<Value> {
    let stale = coppercraft_pour::stale(b);
    let row = |it: &pcb::Item, state: &str| {
        let pcb::Kind::Pour(p) = &it.kind else { return None };
        let net = p.net.and_then(|n| b.net_name(n));
        Some(json!({"id": it.id.0, "name": p.name, "net": net, "layer": layer_arg(b, p.layer), "order": p.order, "state": state, "islands": p.fill.len(), "area_mm2": super::pour::area_mm2(p)}))
    };
    let on = coppercraft_pour::pour_ids(b).into_iter().filter_map(|id| {
        let it = b.items.iter().find(|i| i.id == id)?;
        let empty = matches!(&it.kind, pcb::Kind::Pour(p) if p.fill.is_empty());
        row(it, if stale.contains(&id) { "out of date" } else if empty { "empty" } else { "poured" })
    });
    on.chain(b.shelved.iter().filter_map(|it| row(it, "shelved"))).collect()
}

cmd!(PCB_POUR_LIST, "pcb.pour.list", "Polygon Pours", "List the board's polygon pours in pour order (lower pours are poured first, and later ones keep clear of their copper), each with `id`, `name`, `net`, `layer`, `order`, `state` (\"poured\", \"out of date\", \"empty\" or \"shelved\"), `islands` and `area_mm2`. Shelved pours come last.", edits: false, effect: Reads,
    example: json!({"board": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize }
        let a: A = params("pcb.pour.list", v)?;
        let b = s.project.boards.get(a.board).map(|x| &**x).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
        Ok(json!({"pours": listing(b)}))
    });

cmd!(PCB_POUR_REORDER, "pcb.pour.reorder", "Set Pour Order", "Set the pour order: `ids` lists every pour on the board (not the shelved ones) once, first poured first. Where pours overlap, the earlier one takes the copper and later ones keep clear of it. Every pour is repoured in the new order.", edits: true,
    example: json!({"board": 0, "ids": [51, 50]}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, ids: Vec<u64> }
        let a: A = params("pcb.pour.reorder", v)?;
        let b = board_mut(s, a.board)?;
        let have = coppercraft_pour::pour_ids(b);
        let name = |id: Id| match b.items.iter().find(|i| i.id == id).map(|i| &i.kind) {
            Some(pcb::Kind::Pour(p)) => format!("{} (id {})", p.name, id.0),
            _ => format!("id {}", id.0),
        };
        let list = || have.iter().map(|i| name(*i)).collect::<Vec<_>>().join(", ");
        if let Some(bad) = a.ids.iter().find(|i| !have.contains(&Id(**i))) {
            return Err(Error::Refused(format!("id {bad} is not a pour on the board; its pours in order are {}", list())));
        }
        if let Some((i, dup)) = a.ids.iter().enumerate().find(|(i, x)| a.ids[..*i].contains(x)) {
            return Err(Error::Refused(format!("{} is listed twice (positions {} and {}); list each pour once", name(Id(*dup)), a.ids.iter().position(|x| x == dup).unwrap_or(0) + 1, i + 1)));
        }
        let missing: Vec<String> = have.iter().filter(|i| !a.ids.contains(&i.0)).map(|i| name(*i)).collect();
        if !missing.is_empty() {
            return Err(Error::Refused(format!("the new order leaves out {}; list every pour once (pcb.pour.list gives them in their current order)", missing.join(", "))));
        }
        for it in b.items.iter_mut().map(|it| &mut **it) {
            if let pcb::Kind::Pour(p) = &mut it.kind
                && let Some(n) = a.ids.iter().position(|x| *x == it.id.0)
            {
                p.order = n as u32;
            }
        }
        let set = coppercraft_pour::Settings::from_board(b);
        coppercraft_pour::repour_all_with(b, &set).map_err(|e| Error::Refused(e.to_string()))?;
        Ok(json!({"order": a.ids, "pours": listing(b)}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::{Value, json};

    /// Nothing summed is -0.0, which the manager would show as `-0.0 mm²`.
    #[test]
    fn an_empty_pour_has_an_area_of_plain_zero() {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
        s.run("pcb.pour.add", json!({"board": 0, "layer": "top", "points": [["40mm", "2mm"], ["50mm", "2mm"], ["50mm", "9mm"]]})).unwrap();
        let list = s.run("pcb.pour.list", json!({"board": 0})).unwrap();
        assert_eq!((&list["pours"][0]["state"], list["pours"][0]["area_mm2"].to_string().as_str()), (&json!("empty"), "0.0"));
    }

    /// Two pours on the top layer that overlap in the middle: GND poured first, then VIN.
    fn overlapping() -> (Session, u64, u64) {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
        let mut pour = |net: &str, x0: &str, x1: &str| s.run("pcb.pour.add", json!({"board": 0, "net": net, "layer": "top", "points": [[x0, "2mm"], [x1, "2mm"], [x1, "18mm"], [x0, "18mm"]], "settings": {"remove_islands": false}})).unwrap()["id"].as_u64().unwrap();
        let g = pour("GND", "2mm", "20mm");
        let v = pour("VIN", "10mm", "28mm");
        (s, g, v)
    }

    fn list(s: &mut Session) -> Vec<Value> {
        s.run("pcb.pour.list", json!({"board": 0})).unwrap()["pours"].as_array().unwrap().clone()
    }

    fn area(l: &[Value], net: &str) -> f64 {
        l.iter().find(|p| p["net"] == net).unwrap()["area_mm2"].as_f64().unwrap()
    }

    #[test]
    fn reorder_lets_the_first_pour_take_the_overlap() {
        let (mut s, g, v) = overlapping();
        let l = list(&mut s);
        assert_eq!(l.iter().map(|p| p["net"].as_str().unwrap()).collect::<Vec<_>>(), ["GND", "VIN"]);
        assert!(l.iter().all(|p| p["state"] == "poured" && p["layer"] == "top"), "{l:?}");
        let (gnd, vin) = (area(&l, "GND"), area(&l, "VIN"));
        assert!(gnd > vin, "GND poured first takes the overlap: {gnd} vs {vin}");

        let r = s.run("pcb.pour.reorder", json!({"board": 0, "ids": [v, g]})).unwrap();
        assert_eq!(r["order"], json!([v, g]));
        let l = list(&mut s);
        assert_eq!(l[0]["net"], "VIN");
        assert!(area(&l, "VIN") > area(&l, "GND"), "VIN now takes the overlap");
        // One undo step puts the old order and fills back.
        s.undo().unwrap();
        assert_eq!(list(&mut s)[0]["net"], "GND");

        // Shelved pours come last, and moving copper makes a pour out of date.
        s.run("pcb.tools.polygon_pours.shelve_selected", json!({"board": 0, "ids": [g]})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["15mm", "5mm"], ["25mm", "5mm"]], "width": "0.25mm", "net": "SIG"})).unwrap();
        let l = list(&mut s);
        assert_eq!(l.iter().map(|p| (p["net"].as_str().unwrap(), p["state"].as_str().unwrap())).collect::<Vec<_>>(), [("VIN", "out of date"), ("GND", "shelved")]);
    }

    #[test]
    fn reorder_refuses_a_partial_or_wrong_list() {
        let (mut s, g, v) = overlapping();
        let e = s.run("pcb.pour.reorder", json!({"board": 0, "ids": [v]})).unwrap_err().to_string();
        assert!(e.contains("leaves out Polygon 1") && e.contains("pcb.pour.list"), "{e}");
        let e = s.run("pcb.pour.reorder", json!({"board": 0, "ids": [v, g, 999]})).unwrap_err().to_string();
        assert!(e.contains("id 999 is not a pour"), "{e}");
        let e = s.run("pcb.pour.reorder", json!({"board": 0, "ids": [v, v, g]})).unwrap_err().to_string();
        assert!(e.contains("listed twice"), "{e}");
    }

    #[test]
    fn repour_takes_a_list_of_ids() {
        let (mut s, g, v) = overlapping();
        let r = s.run("pcb.pour.repour", json!({"board": 0, "ids": [v, g]})).unwrap();
        // In pour order, whatever order they were given in.
        assert_eq!(r["pours"].as_array().unwrap().iter().map(|p| p["id"].as_u64().unwrap()).collect::<Vec<_>>(), [g, v]);
    }
}
