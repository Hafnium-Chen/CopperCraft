//! Routing with cf-route: pad to pad, and the interactive router driven by a list of points.

use super::board::{LayerArg, layer};
use super::design::board_pad;
use super::{Len, P, board_mut};
use crate::{Command, Error, Result, Session, params};
use cf_model::geom::Point;
use cf_model::{Id, pcb};
use cf_route::{Corner, InteractiveRoute, ItemRef, Mode, Options, Proposal, Start};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_ROUTE, &PCB_ROUTE_INTERACTIVE]
}

/// A stop: a point, a pad (`"R1.2"`), or `"via"` / `"via:bottom"` to change layer.
#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum Stop {
    At(P),
    Name(String),
}

fn mm(p: Point) -> String {
    format!("({:.3}, {:.3}) mm", p.x as f64 / 1e6, p.y as f64 / 1e6)
}

fn layer_name(b: &pcb::Board, l: pcb::Layer) -> String {
    let last = b.stack.copper_count().max(2) as u8 - 1;
    match l {
        pcb::Layer::Copper(0) => "the top layer".into(),
        pcb::Layer::Copper(n) if n == last => "the bottom layer".into(),
        pcb::Layer::Copper(n) => format!("inner layer {n}"),
        l => format!("{l:?}"),
    }
}

/// What a blocker is, in words: "R3.1", "track 42 (GND)".
fn name_of(b: &pcb::Board, r: &ItemRef) -> String {
    match r {
        ItemRef::Pad { designator, pad } => format!("{designator}.{pad}"),
        ItemRef::Part { designator, .. } => format!("{designator}'s copper"),
        ItemRef::Item(id) => match b.items.iter().find(|i| i.id == *id) {
            Some(i) => {
                let kind = match &i.kind {
                    pcb::Kind::Track { .. } | pcb::Kind::Arc { .. } => "track",
                    pcb::Kind::Via(_) => "via",
                    pcb::Kind::Pad(_) => "pad",
                    _ => "copper",
                };
                let net = i.net.and_then(|n| b.net_name(n)).map(|n| format!(" ({n})")).unwrap_or_default();
                format!("{kind} {}{net}", id.0)
            }
            None => format!("item {}", id.0),
        },
    }
}

fn blocked(b: &pcb::Board, p: &Proposal) -> Vec<String> {
    let mut v: Vec<String> = p.blocked.iter().map(|r| name_of(b, r)).collect();
    v.dedup();
    v
}

fn not_reached(b: &pcb::Board, what: &str, p: &Proposal) -> Error {
    let by = blocked(b, p);
    let by = if by.is_empty() { "the board edge or a keepout".to_string() } else { by.join(", ") };
    Error::Refused(format!(
        "could not reach {what} on {}: blocked by {by}, the route stops at {}. Add a `through` point around it, try another layer, or use \"mode\": \"shove\" to push other tracks aside",
        layer_name(b, p.layer),
        mm(p.end)
    ))
}

/// Commit the route onto the board; the result lists the new ids and what was pushed.
fn finish(s: &mut Session, board: usize, r: InteractiveRoute) -> Result<Value> {
    let ch = r.commit();
    let ids: Vec<Id> = (0..ch.ids_needed()).map(|_| s.project.new_id()).collect();
    let b = board_mut(s, board)?;
    let new = ch.apply(b, &mut ids.into_iter());
    Ok(json!({
        "ids": new.iter().map(|i| i.0).collect::<Vec<_>>(),
        "tracks": ch.tracks.len() + ch.arcs.len(),
        "vias": ch.vias.len(),
        "moved": ch.moved,
        "end": [ch.end.x, ch.end.y],
    }))
}

fn options(mode: Option<Mode>, corner: Option<Corner>, width: Option<Len>) -> Options {
    Options { mode: mode.unwrap_or_default(), corner: corner.unwrap_or_default(), width: width.map(|w| w.0), ..Default::default() }
}

/// Check a destination pad: same net as the route, and on the route's layer (or through).
fn check_pad(b: &pcb::Board, r: &InteractiveRoute, from: &str, to: &str) -> Result<Point> {
    let (q, ql, qn) = board_pad(b, to)?;
    if qn != r.net() {
        let name = |n: Option<pcb::NetId>| n.and_then(|n| b.net_name(n)).unwrap_or("no net").to_string();
        return Err(Error::Refused(format!("{from} is on {} but {to} is on {}", name(r.net()), name(qn))));
    }
    if ql != pcb::Layer::MultiLayer && ql != r.layer() {
        return Err(Error::Refused(format!("{to} is not on that layer ({to} is on {}, the route on {}): add a \"via\" stop first", layer_name(b, ql), layer_name(b, r.layer()))));
    }
    Ok(q)
}

cmd!(PCB_ROUTE, "pcb.route", "Route", "Route a track between two pads (\"R1.2\") that are on the same net, through any `through` points. The track goes around other copper at the clearance rules (`mode`: walkaround, or shove to push other nets' tracks and vias aside), with 45 degree corners. Width defaults to the Width rule's preferred width.", edits: true,
    example: json!({"board": 0, "from": "R1.2", "to": "D1.2", "width": "0.25mm", "layer": 0, "mode": "walkaround"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, from: String, to: String, width: Option<Len>, layer: Option<LayerArg>, #[serde(default)] through: Vec<P>, mode: Option<Mode>, corner: Option<Corner> }
        let a: A = params("pcb.route", v)?;
        let b = s.project.boards.get(a.board).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
        let (_, pl, pn) = board_pad(b, &a.from)?;
        let (_, ql, qn) = board_pad(b, &a.to)?;
        if pn != qn {
            let name = |n: Option<pcb::NetId>| n.and_then(|n| b.net_name(n)).unwrap_or("no net").to_string();
            return Err(Error::Refused(format!("{} is on {} but {} is on {}", a.from, name(pn), a.to, name(qn))));
        }
        let l = match (&a.layer, pl, ql) {
            (Some(l), _, _) => layer(b, l)?,
            (None, l @ pcb::Layer::Copper(_), _) | (None, _, l @ pcb::Layer::Copper(_)) => l,
            _ => pcb::Layer::Copper(0),
        };
        for (end, el) in [(&a.from, pl), (&a.to, ql)] {
            if el != pcb::Layer::MultiLayer && el != l {
                return Err(Error::Refused(format!("{end} is not on that layer ({end} is on {}): route on its layer, or use pcb.route.interactive with a \"via\" stop", layer_name(b, el))));
            }
        }
        let mut r = InteractiveRoute::start(b, Start::Pad(a.from.clone()), Some(l), options(a.mode, a.corner, a.width)).map_err(Error::Refused)?;
        for t in &a.through {
            let p = r.move_to(t.pt());
            if !p.reached {
                return Err(not_reached(b, &format!("the through point {}", mm(t.pt())), &p));
            }
            r.fix();
        }
        let q = check_pad(b, &r, &a.from, &a.to)?;
        let p = r.move_to(q);
        if !p.reached {
            return Err(not_reached(b, &a.to, &p));
        }
        finish(s, a.board, r)
    });

cmd!(PCB_ROUTE_INTERACTIVE, "pcb.route.interactive", "Interactive Routing", "Route the way a person does with the mouse: start at a pad (\"R1.2\") or a point, then go to each of `to_points` in turn (points, pads, or \"via\" to drop a via and carry on one layer down, \"via:top\" for a given layer). `mode` is walkaround (go around other copper), shove (push other nets' tracks and vias aside), stop (stop short of the first obstacle) or ignore. `corner` is \"45\", \"90\", \"arc45\" or \"any\". With `partial` the route is kept up to where it got stuck instead of refused.", edits: true,
    example: json!({"board": 0, "from": "R1.2", "to_points": [["12mm", "8mm"], "via", "D1.2"], "mode": "shove", "corner": "45"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, from: Stop, layer: Option<LayerArg>, to_points: Vec<Stop>, mode: Option<Mode>, corner: Option<Corner>, width: Option<Len>, #[serde(default)] partial: bool }
        let a: A = params("pcb.route.interactive", v)?;
        let b = s.project.boards.get(a.board).ok_or_else(|| Error::Refused(format!("no board {}", a.board)))?;
        let l = a.layer.as_ref().map(|l| layer(b, l)).transpose()?;
        let (start, from) = match &a.from {
            Stop::At(p) => (Start::Point(p.pt()), mm(p.pt())),
            Stop::Name(n) => {
                board_pad(b, n)?;
                (Start::Pad(n.clone()), n.clone())
            }
        };
        if a.to_points.is_empty() {
            return Err(Error::Refused("give at least one point in `to_points` (a point [x, y], a pad \"R1.2\" or \"via\")".into()));
        }
        let mut r = InteractiveRoute::start(b, start, l, options(a.mode, a.corner, a.width)).map_err(Error::Refused)?;
        let mut last = r.proposal();
        for t in &a.to_points {
            let (what, at) = match t {
                Stop::At(p) => (mm(p.pt()), p.pt()),
                Stop::Name(n) if n == "via" || n.starts_with("via:") => {
                    let res = match n.strip_prefix("via:") {
                        Some(to) => r.switch_to(layer(b, &LayerArg::S(to.into()))?),
                        None => r.switch_layer(),
                    };
                    res.map_err(|e| Error::Refused(format!("{e} (move the via point, or route further before the via)")))?;
                    last = r.proposal();
                    continue;
                }
                Stop::Name(n) => (n.clone(), check_pad(b, &r, &from, n)?),
            };
            last = r.move_to(at);
            if !last.reached {
                if a.partial {
                    break;
                }
                return Err(not_reached(b, &what, &last));
            }
            r.fix();
        }
        let blocked = blocked(b, &last);
        let reached = last.reached;
        let mut out = finish(s, a.board, r)?;
        out["reached"] = json!(reached);
        out["blocked"] = json!(blocked);
        Ok(out)
    });
