//! Route > Fanout > Component, Selected Components, Net and Pad: pcb.fanout run over every net
//! of the chosen parts or pads.

use crate::{Command, Error, Result, Sel, Session, params};
use cf_model::pcb;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub fn all() -> Vec<&'static Command> {
    vec![&FAN_COMPONENT, &FAN_SELECTED, &FAN_NET, &FAN_PAD]
}

#[derive(Deserialize)]
struct A {
    #[serde(default)]
    board: usize,
    component: Option<String>,
    designators: Option<Vec<String>>,
    net: Option<String>,
    pad: Option<String>,
    nets: Option<Vec<String>>,
    layer: Option<serde_json::Value>,
}

/// The nets of a part's SMD copper pads, by name.
fn part_nets(b: &pcb::Board, d: &str) -> Result<Vec<String>> {
    let c = b.components.iter().find(|c| c.designator == d).ok_or_else(|| Error::Refused(format!("no component {d} on the board (update the PCB first)")))?;
    let nets: BTreeSet<String> = c.footprint.items.iter().filter_map(|i| match &i.kind {
        pcb::Kind::Pad(p) if p.hole.is_none() && matches!(p.layer, pcb::Layer::Copper(_)) => p.net.or(i.net).map(|n| b.nets[n.0 as usize].name.clone()),
        _ => None,
    }).collect();
    Ok(nets.into_iter().collect())
}

/// Run pcb.fanout once per (part, net) and gather the results. A net with nothing to fan out
/// is reported in `skipped` rather than stopping the rest.
fn fan(s: &mut Session, a: &A, jobs: Vec<(Option<String>, String, Vec<String>)>) -> Result<Value> {
    let (mut ids, mut fanned, mut skipped) = (vec![], vec![], vec![]);
    for (part, net, pads) in jobs {
        if a.nets.as_ref().is_some_and(|n| !n.contains(&net)) {
            continue;
        }
        let mut p = json!({"board": a.board, "net": &net});
        if let Some(c) = &part {
            p["component"] = json!(c);
        }
        if !pads.is_empty() {
            p["pads"] = json!(pads);
        }
        if let Some(l) = &a.layer {
            p["layer"] = l.clone();
        }
        match s.run("pcb.fanout", p) {
            Ok(r) => {
                ids.extend(r["ids"].as_array().cloned().unwrap_or_default());
                fanned.extend(r["fanned"].as_array().cloned().unwrap_or_default());
                skipped.extend(r["skipped"].as_array().cloned().unwrap_or_default());
            }
            Err(e) => skipped.push(json!({"net": net, "component": part, "why": e.to_string()})),
        }
    }
    if fanned.is_empty() && skipped.is_empty() {
        return Err(Error::Refused("nothing to fan out: the parts have no SMD pads on a net".into()));
    }
    Ok(json!({"ids": ids, "fanned": fanned, "skipped": skipped}))
}

fn parts(s: &mut Session, a: A, designators: Vec<String>) -> Result<Value> {
    let b = s.project.boards.get(a.board).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
    let mut jobs = vec![];
    for d in &designators {
        for n in part_nets(b, d)? {
            jobs.push((Some(d.clone()), n, vec![]));
        }
    }
    fan(s, &a, jobs)
}

const LAYER_NOTE: &str = "`layer` is where the vias lead (default the other side) and `nets` limits it to some nets.";

cmd!(FAN_COMPONENT, "pcb.route.fanout.fan_out_component", "Fan Out Component", "Fan out every SMD pad of `component` that is on a net, with a short track and a via each, as pcb.fanout does one net at a time. Returns the new `ids`, the `fanned` pads and the `skipped` ones with the reason.", edits: true,
    example: json!({"board": 0, "component": "U1"}),
    run: |s, v| {
        let a: A = params("pcb.route.fanout.fan_out_component", v)?;
        let Some(d) = a.component.clone() else { return Err(Error::Refused(format!("give the `component` to fan out, such as \"U1\". {LAYER_NOTE}"))) };
        parts(s, a, vec![d])
    });

cmd!(FAN_SELECTED, "pcb.route.fanout.fan_out_selected_components", "Fan Out Selected Components", "Fan out every SMD pad on a net of the selected parts (or `designators`), as Fan Out Component does for one.", edits: true,
    example: json!({"board": 0, "designators": ["U1", "U2"]}),
    run: |s, v| {
        let a: A = params("pcb.route.fanout.fan_out_selected_components", v)?;
        let b = s.project.boards.get(a.board).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
        let d = a.designators.clone().unwrap_or_else(|| s.selection.iter().filter_map(|x| match x {
            Sel::Board { board, id } if *board == a.board => b.components.iter().find(|c| c.id.0 == *id).map(|c| c.designator.clone()),
            _ => None,
        }).collect());
        if d.is_empty() {
            return Err(Error::Refused("select the parts to fan out first, or give `designators`".into()));
        }
        parts(s, a, d)
    });

cmd!(FAN_NET, "pcb.route.fanout.fan_out_net", "Fan Out Net", "Fan out every SMD pad of `net` on the board, as pcb.fanout does without a component.", edits: true,
    example: json!({"board": 0, "net": "GND"}),
    run: |s, v| {
        let a: A = params("pcb.route.fanout.fan_out_net", v)?;
        let Some(n) = a.net.clone() else { return Err(Error::Refused("give the `net` to fan out, such as \"GND\"".into())) };
        let mut p = json!({"board": a.board, "net": n});
        if let Some(l) = &a.layer {
            p["layer"] = l.clone();
        }
        s.run("pcb.fanout", p)
    });

cmd!(FAN_PAD, "pcb.route.fanout.fan_out_pad", "Fan Out Pad", "Fan out one SMD pad, `pad` as \"U1.3\", on its own net.", edits: true,
    example: json!({"board": 0, "pad": "U1.3"}),
    run: |s, v| {
        let a: A = params("pcb.route.fanout.fan_out_pad", v)?;
        let Some(pad) = a.pad.clone() else { return Err(Error::Refused("give the `pad` to fan out, such as \"U1.3\"".into())) };
        let (d, num) = pad.rsplit_once('.').ok_or_else(|| Error::Refused(format!("`{pad}` is not a pad: write it as designator.pad, such as U1.3")))?;
        let b = s.project.boards.get(a.board).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
        let c = b.components.iter().find(|c| c.designator == d).ok_or_else(|| Error::Refused(format!("no component {d} on the board (update the PCB first)")))?;
        let net = c.footprint.items.iter().find_map(|i| match &i.kind {
            pcb::Kind::Pad(p) if p.name == num => Some(p.net.or(i.net)),
            _ => None,
        }).ok_or_else(|| Error::Refused(format!("{d} has no pad {num}")))?;
        let net = net.map(|n| b.nets[n.0 as usize].name.clone()).ok_or_else(|| Error::Refused(format!("{pad} is on no net: there is nothing to fan out to")))?;
        fan(s, &a, vec![(Some(d.to_string()), net, vec![pad.clone()])])
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn fan_out_component_covers_each_net_and_pad_by_name() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["40mm", "40mm"]})).unwrap();
        s.run("pcb.place.footprint", json!({"part": "RES-0603", "at": ["20mm", "20mm"], "designator": "R1"})).unwrap();
        let b = &mut s.project.boards[0];
        let first = b.nets.len() as u32;
        b.nets.push(cf_model::pcb::Net { name: "A".into() });
        b.nets.push(cf_model::pcb::Net { name: "GND".into() });
        let mut k = first;
        for i in &mut b.components[0].footprint.items {
            if let cf_model::pcb::Kind::Pad(p) = &mut i.kind {
                p.net = Some(cf_model::pcb::NetId(k));
                i.net = Some(cf_model::pcb::NetId(k));
                k += 1;
            }
        }
        let r = s.run("pcb.route.fanout.fan_out_component", json!({"component": "R1"})).unwrap();
        assert_eq!(r["fanned"].as_array().unwrap().len() + r["skipped"].as_array().unwrap().len(), 2, "{r}");
        assert!(s.run("pcb.route.fanout.fan_out_component", json!({})).is_err());
        assert!(s.run("pcb.route.fanout.fan_out_pad", json!({"pad": "R1"})).unwrap_err().to_string().contains("designator.pad"));
        assert!(s.run("pcb.route.fanout.fan_out_selected_components", json!({})).unwrap_err().to_string().contains("select the parts"));
    }
}
