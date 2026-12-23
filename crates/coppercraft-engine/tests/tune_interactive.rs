//! Interactive length tuning as the app's T,R tool drives it: pcb.route.tune_length on one clicked
//! track (`item`, `from`, `to`), aimed at the longest net under the MatchedLengths rule.

use coppercraft_engine::Session;
use coppercraft_model::pcb;
use serde_json::{Value, json};

fn matched(s: &Session) -> usize {
    coppercraft_drc::check(&s.project.boards[0]).iter().filter(|v| v.kind == coppercraft_drc::Kind::MatchedLength).count()
}

#[test]
fn the_usb_4layer_pair_tuned_track_by_track_is_drc_clean() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb-4layer/design.json")).unwrap();
    let steps = script.as_array().unwrap();
    // The whole board up to its checks, but with the pair left untuned.
    let end = steps.iter().position(|c| c["command"] == "pcb.drc").unwrap();
    let board: Vec<Value> = steps[..end].iter().filter(|c| c["command"] != "pcb.route.tune_length").cloned().collect();
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(board)).unwrap();
    // Routed but not tuned: the 0.1 mm MatchedLengths rule catches the corner's extra length.
    assert_eq!(matched(&s), 1, "the routed pair should start out of tolerance");

    let b = &s.project.boards[0];
    let group = coppercraft_drc::length_groups(b).into_iter().next().expect("the pair is under the USB lengths rule");
    let target = group.target();
    let (short, _) = *group.nets.iter().min_by_key(|n| n.1).unwrap();
    let name = b.net_name(short).unwrap().to_string();

    // A refusal names the fix: a track of another net is not one to tune.
    let other = b.items.iter().find(|i| i.net.is_some_and(|n| n != short) && matches!(i.kind, pcb::Kind::Track { .. })).unwrap().id.0;
    let e = s.run("pcb.route.tune_length", json!({"net": name, "item": other})).unwrap_err().to_string();
    assert!(e.contains("is on"), "{e}");

    // The fixture's own silk-to-mask findings are not the tuner's doing: only new violations count.
    let before: Vec<String> = coppercraft_drc::check(&s.project.boards[0]).into_iter().map(|v| v.message).collect();

    // Click the longest tracks of the shorter net one after another, end to end, as a user would.
    for _ in 0..8 {
        let b = &s.project.boards[0];
        if coppercraft_route::net_length(b, short) >= target - 1000 {
            break;
        }
        let mut tracks: Vec<(u64, f64)> = b.items.iter().filter(|i| i.net == Some(short)).filter_map(|i| match i.kind { pcb::Kind::Track { a, b, .. } => Some((i.id.0, a.distance(b))), _ => None }).collect();
        tracks.sort_by(|x, y| y.1.total_cmp(&x.1));
        let r = s.run("pcb.route.tune_length", json!({"item": tracks[0].0, "amplitude": "0.6mm"})).unwrap();
        let t = &r["tuned"][0];
        assert_eq!(t["target"], target, "the target is the longest net under the rule: {r}");
        assert!(t["after"].as_i64() > t["before"].as_i64(), "a click on the longest track adds length: {r}");
    }
    let v = coppercraft_drc::check(&s.project.boards[0]);
    let real: Vec<&String> = v.iter().filter(|v| v.kind != coppercraft_drc::Kind::Unrouted && !before.contains(&v.message)).map(|v| &v.message).collect();
    assert!(real.is_empty(), "DRC after tuning: {real:#?}");
    assert_eq!(matched(&s), 0);
}

#[test]
fn the_usb_4layer_pair_lengthened_together_keeps_its_skew_then_skew_tuning_evens_it() {
    let script: Value = serde_json::from_str(include_str!("../../../examples/usb-4layer/design.json")).unwrap();
    let steps = script.as_array().unwrap();
    let end = steps.iter().position(|c| c["command"] == "pcb.drc").unwrap();
    let board: Vec<Value> = steps[..end].iter().filter(|c| c["command"] != "pcb.route.tune_length").cloned().collect();
    let mut s = coppercraft_engine::session();
    s.run_script(&Value::Array(board)).unwrap();
    let before: Vec<String> = coppercraft_drc::check(&s.project.boards[0]).into_iter().map(|v| v.message).collect();
    let b = &s.project.boards[0];
    let pair = coppercraft_route::pairs(b).into_iter().next().expect("the board has a pair");
    let (lp, ln) = (coppercraft_route::net_length(b, pair.pos), coppercraft_route::net_length(b, pair.neg));
    let longest = |b: &pcb::Board, net| {
        let mut t: Vec<(u64, f64)> = b.items.iter().filter(|i| i.net == Some(net)).filter_map(|i| match i.kind { pcb::Kind::Track { a, b, .. } => Some((i.id.0, a.distance(b))), _ => None }).collect();
        t.sort_by(|x, y| y.1.total_cmp(&x.1));
        t[0].0
    };
    let track = longest(b, pair.pos);

    // Not longer than both nets: the refusal points at skew tuning.
    let e = s.run("pcb.route.tune_length", json!({"item": track, "pair": pair.name, "target": lp.max(ln)})).unwrap_err().to_string();
    assert!(e.contains("skew tuning"), "{e}");

    // Both nets grow together on the clicked track and its partner, keeping their skew.
    let target = lp.max(ln) + 1_000_000;
    let r = s.run("pcb.route.tune_length", json!({"item": track, "pair": pair.name, "target": target, "amplitude": "0.5mm"})).unwrap();
    assert_eq!(r["tuned"].as_array().map(Vec::len), Some(2), "{r}");
    let b = &s.project.boards[0];
    let (np, nn) = (coppercraft_route::net_length(b, pair.pos), coppercraft_route::net_length(b, pair.neg));
    assert!((np.max(nn) - target).abs() <= 1000, "the longer net reaches the target: {np} {nn} {target}");
    assert!(((np - nn) - (lp - ln)).abs() <= 2000, "the skew is kept: before {} after {}", lp - ln, np - nn);
    let v = coppercraft_drc::check(b);
    let real: Vec<&String> = v.iter().filter(|v| v.kind != coppercraft_drc::Kind::Unrouted && v.kind != coppercraft_drc::Kind::MatchedLength && !before.contains(&v.message)).map(|v| &v.message).collect();
    assert!(real.is_empty(), "DRC after pair tuning: {real:#?}");

    // Skew tuning: a track of the shorter net matched to its partner.
    let (short, long) = if np < nn { (pair.pos, pair.neg) } else { (pair.neg, pair.pos) };
    let long_name = b.net_name(long).unwrap().to_string();
    for _ in 0..6 {
        let b = &s.project.boards[0];
        if coppercraft_route::net_length(b, short) >= coppercraft_route::net_length(b, long) - 1000 {
            break;
        }
        let t = longest(b, short);
        s.run("pcb.route.tune_length", json!({"item": t, "match_to": long_name, "amplitude": "0.3mm"})).unwrap();
    }
    assert_eq!(matched(&s), 0, "skew tuning evens the pair");
}

#[test]
fn four_pairs_tune_up_to_the_longest_net_in_the_group() {
    use coppercraft_model::geom::{mm, pt};
    let mut s = coppercraft_engine::session();
    s.run("pcb.board.add", json!({"name": "Four downstream pairs"})).unwrap();
    let corners = [pt(0, 0), pt(mm(40.0), 0), pt(mm(40.0), mm(30.0)), pt(0, mm(30.0))];
    s.project.boards[0].outline = (0..4).map(|i| pcb::Edge::Line { a: corners[i], b: corners[(i + 1) % 4] }).collect();
    for pair in 1..=4 {
        for (i, polarity) in ['+', '-'].into_iter().enumerate() {
            let id = s.project.new_id();
            let board = &mut s.project.boards[0];
            let net = pcb::NetId(board.nets.len() as u32);
            board.nets.push(pcb::Net { name: format!("DN{pair}_D{polarity}") });
            let y = mm(f64::from(pair) * 5.0 + i as f64 * 0.5);
            let length = mm(14.0 + f64::from(pair) + i as f64 * 0.25);
            board.items.push(pcb::Item { id, origin: None, net: Some(net), kind: pcb::Kind::Track {
                layer: pcb::Layer::Copper(0), a: pt(mm(5.0), y), b: pt(mm(5.0) + length, y), width: mm(0.2),
            }}.into());
        }
    }
    let nets: Vec<String> = s.project.boards[0].nets.iter().map(|net| format!("InNet('{}')", net.name)).collect();
    s.run("rules.set", json!({"name": "DN ports", "kind": "MatchedLengths", "scope1": nets.join(" or "), "values": {"TOLERANCE": "0.01mm"}})).unwrap();
    let target = mm(18.25);
    assert!(matched(&s) > 0);
    for pair in 1..=4 {
        // A prior meander can move the longest measured net by a few nanometres.
        let group = coppercraft_drc::length_groups(&s.project.boards[0]).into_iter().find(|group| group.rule == "DN ports").unwrap();
        let measured_target = group.target();
        assert!((measured_target - target).abs() <= 1000, "unexpected drift in group target");
        let report = s.run("pcb.route.tune_length", json!({"pair": format!("DN{pair}_D"), "amplitude": "2mm", "style": "trombone"})).unwrap();
        let tuned = report["tuned"].as_array().unwrap();
        if pair < 4 {
            assert_eq!(tuned.len(), 2, "{report}");
        } else {
            assert!(!tuned.is_empty(), "{report}");
        }
        assert!(tuned.iter().all(|result| result["target"].as_i64() == Some(measured_target)), "{report}");
    }
    let board = &s.project.boards[0];
    for net in 0..board.nets.len() {
        assert!((coppercraft_route::net_length(board, pcb::NetId(net as u32)) - target).abs() <= 1000);
    }
    assert_eq!(matched(&s), 0);
}
