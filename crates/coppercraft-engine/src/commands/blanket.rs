//! Altium's Blanket: an area on the sheet whose parameters (`ClassName`, `DifferentialPairs`,
//! `Impedance`) apply to every net with a wire or label inside it. Design > Update PCB carries them
//! to the board as a net class, differential pairs, an impedance profile and rules scoped to the class.

use super::{P, push_sch};
use crate::{Command, Error, params};
use coppercraft_model::geom::Point;
use coppercraft_model::pcb::{self, Rule, RuleKind};
use coppercraft_model::{Param, Project, sch};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub fn all() -> Vec<&'static Command> {
    vec![&BLANKET]
}

cmd!(BLANKET, "sch.place.directives.blanket", "Blanket", "Place a blanket: a dashed, tinted area (corners `a` and `b`, or a polygon through `points`) that gives its settings to every net with a pin, wire or net identifier inside it. Place it without parameters if you intend to add directives to its edge. `class` puts those nets in that PCB net class (`ClassName`); `differential_pairs` true pairs the nets named like `X_P`/`X_N` (also `+`/`-`, `_DP`/`_DN`) inside it; `impedance` is a target such as \"90R diff\" (add `diff` for a differential pair, \"50R\" for single ended). `params` adds any other parameters. Design > Update PCB then makes the net class, the diff pairs, an impedance profile and a Width and DiffPairsRouting rule scoped to the class. Returns the nets found inside.", edits: true,
    example: json!({"sheet": 0, "a": ["1000mil", "1000mil"], "b": ["4000mil", "3000mil"], "name": "HighSpeed 90R", "class": "HighSpeed", "differential_pairs": true, "impedance": "90R diff"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A {
            sheet: usize,
            a: Option<P>,
            b: Option<P>,
            points: Option<Vec<P>>,
            #[serde(default)] name: String,
            class: Option<String>,
            differential_pairs: Option<bool>,
            impedance: Option<String>,
            #[serde(default)] params: serde_json::Map<String, Value>,
        }
        let a: A = params("sch.place.directives.blanket", v)?;
        let points: Vec<Point> = match (a.points, a.a, a.b) {
            (Some(p), _, _) if p.len() >= 3 => p.into_iter().map(|p| p.pt()).collect(),
            (Some(_), _, _) => return Err(Error::Refused("a blanket polygon needs at least 3 `points`".into())),
            (None, Some(a), Some(b)) => {
                let (a, b) = (a.pt(), b.pt());
                if a.x == b.x || a.y == b.y {
                    return Err(Error::Refused("the blanket's corners `a` and `b` must differ in both x and y (they are opposite corners)".into()));
                }
                vec![a, Point { x: b.x, y: a.y }, b, Point { x: a.x, y: b.y }]
            }
            _ => return Err(Error::Refused("give the blanket corners `a` and `b`, or a polygon `points`".into())),
        };
        let mut ps: Vec<Param> = vec![];
        let mut put = |n: &str, val: String| ps.push(Param { name: n.into(), value: val });
        if let Some(c) = a.class.filter(|c| !c.trim().is_empty()) {
            put("ClassName", c.trim().into());
        }
        if let Some(d) = a.differential_pairs {
            put("DifferentialPairs", if d { "True" } else { "False" }.into());
        }
        if let Some(i) = a.impedance.filter(|i| !i.trim().is_empty()) {
            if coppercraft_model::impedance::parse_target(i.split_whitespace().next().unwrap_or("")).is_none() {
                return Err(Error::Refused(format!("`{i}` is not an impedance target; write it like \"90R diff\" or \"50R\"")));
            }
            put("Impedance", i.trim().into());
        }
        for (name, val) in a.params {
            put(&name, val.as_str().map_or_else(|| val.to_string(), str::to_string));
        }
        let mut out = push_sch(s, a.sheet, sch::Kind::Blanket(sch::Blanket { points, name: a.name, params: ps, tag: None, hidden: vec![] }))?;
        let netlist = coppercraft_connect::netlist(&s.project);
        let id = coppercraft_model::Id(out["id"].as_u64().unwrap_or(0));
        let nets: Vec<String> = nets_in(&s.project, &netlist, a.sheet, id).into_iter().collect();
        if nets.is_empty() {
            out["warning"] = json!("no wire or net label lies inside the blanket yet; draw it around the nets it should cover");
        }
        out["nets"] = json!(nets);
        Ok(out)
    });

/// The nets with a wire, label, power port or port inside the blanket `id` on `sheet`.
pub fn nets_in(project: &Project, netlist: &coppercraft_connect::Netlist, sheet: usize, id: coppercraft_model::Id) -> BTreeSet<String> {
    let Some(sh) = project.sheets.get(sheet) else { return Default::default() };
    let Some(sch::Kind::Blanket(bl)) = sh.items.iter().find(|i| i.id == id).map(|i| &i.kind) else { return Default::default() };
    let mut out = BTreeSet::new();
    for it in &sh.items {
        if let sch::Kind::Component(component) = &it.kind {
            for pin in &component.symbol.pins {
                if (pin.part == 0 || pin.part == component.part)
                    && bl.contains(component.placement.apply(pin.hot()))
                    && let Some(net) = netlist.net_of(&component.designator, &pin.number)
                {
                    out.insert(net.into());
                }
            }
        }
        let inside = match &it.kind {
            sch::Kind::Wire { points, .. } => points.iter().any(|p| bl.contains(*p)),
            sch::Kind::NetLabel(l) => bl.contains(l.at),
            sch::Kind::PowerPort(p) => bl.contains(p.at),
            sch::Kind::Port(p) => bl.contains(p.at),
            _ => false,
        };
        if inside && let Some(n) = netlist.items.get(&(sheet, it.id)) {
            out.insert(n.clone());
        }
    }
    out
}

/// True when a Parameter Set at `at` belongs to a blanket on `sheet` (its tip is on the outline, or a hair off it).
pub(super) fn on_blanket_edge(project: &Project, sheet: usize, at: Point) -> bool {
    project.sheets.get(sheet).is_some_and(|sh| coppercraft_connect::directives::sets_a_blanket(sh, at))
}

pub(super) fn on_edge(blanket: &sch::Blanket, at: Point) -> bool {
    let points = &blanket.points;
    (0..points.len()).any(|i| coppercraft_model::geom::distance_to_segment(at, points[i], points[(i + 1) % points.len()]) < 1.0)
}

/// `(base, true when it is the positive side)` for a net named like a pair side.
pub(super) fn pair_side(net: &str) -> Option<(String, bool)> {
    let up = net.to_ascii_uppercase();
    for (p, n) in [("_P", "_N"), ("_DP", "_DN"), ("_POS", "_NEG"), ("+", "-")] {
        for (suffix, positive) in [(p, true), (n, false)] {
            if up.ends_with(suffix) && net.len() > suffix.len() {
                return Some((net[..net.len() - suffix.len()].trim_end_matches(['_', '-']).to_string(), positive));
            }
        }
    }
    None
}

/// One blanket's settings and the nets it covers, read from the schematic.
pub struct Plan {
    class: Option<String>,
    nets: BTreeSet<String>,
    pairs_on: bool,
    impedance: Option<String>,
    diff_imp: bool,
}

/// Every blanket in the project, ready to apply to a board.
pub fn plan_blankets(project: &Project, netlist: &coppercraft_connect::Netlist) -> Vec<Plan> {
    let mut out = vec![];
    for (si, sheet) in project.sheets.iter().enumerate() {
        for item in &sheet.items {
            let sch::Kind::Blanket(bl) = &item.kind else { continue };
            // A Parameter Set whose tip sits on the blanket's edge adds its parameters (the inline ones win).
            let mut all = bl.params.clone();
            // Altium's Differential Pair directive carries `DifferentialPair=True`.
            let asks = |ps: &[Param]| coppercraft_model::param(ps, "DifferentialPair").is_some_and(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "false" | "no" | "0"));
            let mut edge_pairs = asks(&bl.params);
            let enabled = |value: &str| matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "yes" | "1");
            for other in &sheet.items {
                if let sch::Kind::ParameterSet(ps) = &other.kind
                    && coppercraft_connect::directives::sets_blanket(sheet, bl, ps.at)
                {
                    edge_pairs |= asks(&ps.params) || coppercraft_model::param(&ps.params, "DifferentialPairs").is_some_and(enabled);
                    all.extend(ps.params.iter().filter(|q| !bl.params.iter().any(|b| b.name.eq_ignore_ascii_case(&q.name))).cloned());
                }
            }
            let get = |n: &str| coppercraft_model::param(&all, n).map(str::trim).filter(|v| !v.is_empty());
            let impedance = get("Impedance").map(str::to_string);
            let diff_imp = impedance.as_deref().is_some_and(|i| i.to_ascii_lowercase().contains("diff"));
            out.push(Plan {
                class: get("ClassName").map(str::to_string).or_else(|| (!bl.name.trim().is_empty() && !bl.is_diff_pair()).then(|| bl.name.trim().to_string())),
                nets: nets_in(project, netlist, si, item.id),
                pairs_on: edge_pairs || get("DifferentialPairs").map(enabled).unwrap_or(diff_imp),
                impedance,
                diff_imp,
            });
        }
    }
    out
}

/// Take off the pairs and class memberships the last ECO brought from the schematic, so only the
/// board's own are left.
pub(super) fn drop_schematic_constraints(board: &mut pcb::Board) {
    let previous = std::mem::take(&mut board.schematic_constraints);
    board.pairs.retain(|pair| !previous.pairs.contains(pair));
    for member in previous.members {
        if let Some(class) = board.classes.iter_mut().find(|c| c.name == member.name) {
            class.nets.retain(|net| !member.nets.contains(net));
        }
    }
}

/// Refresh schematic-owned pair definitions and class memberships on every ECO.
pub(super) fn update_schematic_constraints(
    board: &mut pcb::Board,
    netlist: &coppercraft_connect::Netlist,
    plans: &[Plan],
) {
    drop_schematic_constraints(board);
    let board_pairs = board.pairs.len();
    let board_member_count: Vec<_> = board.classes.iter().map(|class| class.nets.len()).collect();
    for (net, params) in &netlist.params {
        let Some(class) = coppercraft_model::param(params, "ClassName").filter(|name| !name.is_empty()) else { continue };
        add_class_members(board, class, std::iter::once(net));
    }
    super::sch_more::pairs_from_netlist(board, netlist);
    apply_blankets(board, plans);

    board.schematic_constraints = pcb::SchematicConstraints {
        pairs: board.pairs[board_pairs..].to_vec(),
        members: board.classes.iter().enumerate().filter_map(|(i, class)| {
            let nets = &class.nets[board_member_count.get(i).copied().unwrap_or(0)..];
            (!nets.is_empty()).then(|| pcb::NetClass { name: class.name.clone(), nets: nets.to_vec() })
        }).collect(),
    };
}

fn add_class_members<'a>(board: &mut pcb::Board, name: &str, nets: impl IntoIterator<Item = &'a String>) {
    let i = board.classes.iter().position(|class| class.name == name).unwrap_or_else(|| {
        board.classes.push(pcb::NetClass { name: name.into(), nets: vec![] });
        board.classes.len() - 1
    });
    let class = &mut board.classes[i];
    for net in nets {
        if !class.nets.contains(net) {
            class.nets.push(net.clone());
        }
    }
}

/// What Update PCB does for every blanket: nets into its class, diff pairs, an impedance profile and
/// rules scoped to the class.
pub fn apply_blankets(b: &mut pcb::Board, plans: &[Plan]) {
    for Plan { class, nets, pairs_on, impedance, diff_imp } in plans {
        if let Some(class) = class {
            add_class_members(b, class, nets);
        }
        if *pairs_on {
            let mut sides: BTreeMap<String, (Option<String>, Option<String>)> = BTreeMap::new();
            for n in nets {
                if let Some((base, pos)) = pair_side(n) {
                    let e = sides.entry(base).or_default();
                    if pos { e.0 = Some(n.clone()) } else { e.1 = Some(n.clone()) }
                }
            }
            for (name, (positive, negative)) in sides {
                let (Some(positive), Some(negative)) = (positive, negative) else { continue };
                if !b.pairs.iter().any(|p| p.name == name
                    || (p.positive == positive && p.negative == negative)
                    || (p.positive == negative && p.negative == positive))
                {
                    b.pairs.push(pcb::DiffPair { name, positive, negative });
                }
            }
        }
        let (Some(class), Some(imp)) = (class, impedance) else { continue };
        let Some(target) = coppercraft_model::impedance::parse_target(imp.split_whitespace().next().unwrap_or("")) else { continue };
        if !b.impedance.iter().any(|p| p.name.eq_ignore_ascii_case(imp)) {
            b.impedance.push(coppercraft_model::impedance::ImpedanceProfile { name: imp.clone(), differential: *diff_imp, target, ..Default::default() });
        }
        let scope = format!("InNetClass('{}')", class.replace('\'', ""));
        let mut kinds = vec![(RuleKind::Width, format!("{class} width"))];
        if *diff_imp {
            kinds.push((RuleKind::DiffPairsRouting, format!("{class} diff pair")));
        }
        for (kind, name) in kinds {
            let at = b.rules.iter().position(|r| r.name().eq_ignore_ascii_case(&name));
            let i = at.unwrap_or_else(|| {
                for r in b.rules.iter_mut().filter(|r| r.kind() == kind) {
                    let p = r.priority();
                    r.set_priority(p + 1);
                }
                b.rules.push(Rule::new(kind.clone(), &name, 1));
                b.rules.len() - 1
            });
            b.rules[i].set_scope1(&scope);
            b.rules[i].set("IMPEDANCEPROFILE", imp.as_str());
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_blanket_carries_class_pairs_and_impedance_to_the_board() {
        let mut s = crate::session();
        s.run("project.new", json!({"name": "T"})).unwrap();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        // Two pairs inside the blanket, one net outside it.
        for (i, name) in ["USB_D_P", "USB_D_N", "ETH_TX_P", "ETH_TX_N", "SLOW"].iter().enumerate() {
            let y = format!("{}mil", 1000 + 500 * i);
            // Two resistors, their facing pins joined by a wire that carries the net label.
            let base = if i < 4 { 1300 } else { 5800 };
            let (xa, xb) = (format!("{}mil", base), format!("{}mil", base + 700));
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [xa, y], "designator": format!("R{}", 2 * i + 1)})).unwrap();
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [xb, y], "designator": format!("R{}", 2 * i + 2)})).unwrap();
            let (w0, w1) = (format!("{}mil", base + 200), format!("{}mil", base + 500));
            s.run("sch.place.wire", json!({"sheet": 0, "points": [[w0, y], [w1, y]]})).unwrap();
            s.run("sch.place.net_label", json!({"sheet": 0, "at": [w0, y], "text": name})).unwrap();
        }
        let r = s.run("sch.place.directives.blanket", json!({"sheet": 0, "a": ["1000mil", "800mil"], "b": ["3000mil", "2700mil"], "name": "HighSpeed 90R", "class": "HighSpeed", "differential_pairs": false, "impedance": "90R diff"})).unwrap();
        let edge = s.run("sch.place.directives.differential_pair", json!({
            "sheet": 0, "at": ["1000mil", "2100mil"], "name": "", "polarity": "positive",
        })).unwrap();
        assert!(edge.get("warning").is_none());
        let nets: Vec<&str> = r["nets"].as_array().unwrap().iter().filter_map(|n| n.as_str()).collect();
        assert_eq!(nets.len(), 4, "{nets:?}");
        assert!(!nets.contains(&"SLOW"));
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
        let b = &s.project.boards[0];
        let class = b.classes.iter().find(|c| c.name == "HighSpeed").expect("net class");
        assert_eq!(class.nets.len(), 4);
        assert!(!class.nets.contains(&"SLOW".to_string()));
        let mut pairs: Vec<&str> = b.pairs.iter().map(|p| p.name.as_str()).collect();
        pairs.sort();
        assert_eq!(pairs, ["ETH_TX", "USB_D"]);
        assert!(b.impedance.iter().any(|p| p.name == "90R diff" && p.differential && (p.target - 90.0).abs() < 1e-9));
        let rule = b.rules.iter().find(|r| r.name() == "HighSpeed diff pair").expect("diff pair rule");
        assert_eq!(rule.scope1(), "InNetClass('HighSpeed')");
        assert!(b.rules.iter().any(|r| r.name() == "HighSpeed width" && r.scope1() == "InNetClass('HighSpeed')"));
        // A second update changes nothing.
        s.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
        let b = &s.project.boards[0];
        assert_eq!((b.classes.len(), b.pairs.len(), b.impedance.len()), (1, 2, 1));
        assert_eq!(b.rules.iter().filter(|r| r.name() == "HighSpeed width").count(), 1);

        // Recreating an identical pair and member in the PCB editor makes those entries PCB-owned.
        s.run("pcb.diff_pair.delete", json!({"name": "USB_D"})).unwrap();
        s.run("pcb.diff_pair.set", json!({"name": "USB_D", "positive": "USB_D_P", "negative": "USB_D_N"})).unwrap();
        s.run("pcb.class.set", json!({"name": "HighSpeed", "remove": ["USB_D_P"]})).unwrap();
        s.run("pcb.class.set", json!({"name": "HighSpeed", "add": ["USB_D_P", "SLOW"]})).unwrap();
        use coppercraft_model::sch;
        s.project.sheets[0].items.retain(|i| !matches!(i.kind, sch::Kind::Blanket(_)));
        s.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
        let b = &s.project.boards[0];
        assert_eq!(b.pairs.len(), 1);
        assert_eq!(b.pairs[0].name, "USB_D");
        assert_eq!(b.classes[0].nets, ["SLOW", "USB_D_P"]);
        assert!(b.schematic_constraints.is_empty());
    }

    #[test]
    fn a_blanket_respects_an_explicit_pair_for_the_same_two_nets() {
        use super::{Plan, apply_blankets, pcb};
        let mut board = pcb::Board::default();
        board.pairs.push(pcb::DiffPair { name: "Named USB".into(), positive: "USB_P".into(), negative: "USB_N".into() });
        let plan = Plan {
            class: None, nets: ["USB_P".into(), "USB_N".into()].into_iter().collect(),
            pairs_on: true, impedance: None, diff_imp: false,
        };
        apply_blankets(&mut board, &[plan]);
        assert_eq!(board.pairs.len(), 1);
        assert_eq!(board.pairs[0].name, "Named USB");
    }

    #[test]
    fn a_parameter_set_on_the_blanket_edge_or_a_few_mil_off_it_adds_its_settings() {
        // LimeSDR-USB has directives up to 7.7 mil outside the blanket Altium applies them to.
        for x in ["1000mil", "992.3mil", "1007.7mil"] {
            edge_directive_sets_the_class(x);
        }
    }

    fn edge_directive_sets_the_class(x: &str) {
        let mut s = crate::session();
        s.run("project.new", json!({"name": "T"})).unwrap();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        for (i, des) in ["R1", "R2"].iter().enumerate() {
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [format!("{}mil", 1300 + 700 * i), "1000mil"], "designator": des})).unwrap();
        }
        s.run("sch.place.wire", json!({"sheet": 0, "points": [["1500mil", "1000mil"], ["1800mil", "1000mil"]]})).unwrap();
        s.run("sch.place.net_label", json!({"sheet": 0, "at": ["1500mil", "1000mil"], "text": "CLK"})).unwrap();
        s.run("sch.place.directives.blanket", json!({"sheet": 0, "a": ["1000mil", "800mil"], "b": ["3000mil", "1500mil"], "name": "Fast", "params": {"Note": "x"}})).unwrap();
        let r = s.run("sch.place.directives.parameter_set", json!({"sheet": 0, "at": [x, "1000mil"], "params": {"ClassName": "Clocks"}})).unwrap();
        assert!(r.get("warning").is_none(), "{r}");
        assert!(coppercraft_connect::netlist(&s.project).warnings.iter().all(|w| !w.contains("touches no net")));
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
        let c = s.project.boards[0].classes.iter().find(|c| c.name == "Clocks").expect("class from the edge directive");
        assert_eq!(c.nets, ["CLK"]);
        let checks = s.run("sch.erc", json!({})).unwrap().to_string();
        assert!(!checks.contains("floating_directive"), "{x}: {checks}");
    }

    #[test]
    fn an_imported_diff_pair_blanket_puts_its_nets_in_the_class_and_pairs_them() {
        use coppercraft_model::sch::{Kind, ParameterSet};
        let mut s = crate::session();
        s.run("project.new", json!({"name": "T"})).unwrap();
        s.run("sch.sheet.add", json!({"name": "Top"})).unwrap();
        for (i, name) in ["USB_P", "USB_N"].iter().enumerate() {
            let y = format!("{}mil", 1000 + 500 * i);
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1300mil", y], "designator": format!("R{}", 2 * i + 1)})).unwrap();
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", y], "designator": format!("R{}", 2 * i + 2)})).unwrap();
            s.run("sch.place.wire", json!({"sheet": 0, "points": [["1500mil", y], ["1800mil", y]]})).unwrap();
            s.run("sch.place.net_label", json!({"sheet": 0, "at": ["1500mil", y], "text": name})).unwrap();
        }
        // Altium's shape: a bare blanket with two directives on its left edge, a DIFFPAIR and a net class.
        s.run("sch.place.directives.blanket", json!({"sheet": 0, "a": ["1000mil", "800mil"], "b": ["3000mil", "1700mil"]})).unwrap();
        for (i, params) in [json!({"DifferentialPair": "True"}), json!({"ClassName": "USB"})].into_iter().enumerate() {
            s.run("sch.place.directives.parameter_set", json!({"sheet": 0, "at": ["1000mil", format!("{}mil", 1000 + 300 * i)], "params": params})).unwrap();
        }
        for it in &mut s.project.sheets[0].items {
            if let Kind::ParameterSet(ParameterSet { name, params, hidden, .. }) = &mut it.kind
                && coppercraft_model::param(params, "DifferentialPair").is_some()
            {
                *name = "DIFFPAIR".into();
                *hidden = vec!["DifferentialPair".into()];
            }
        }
        let dir = std::env::temp_dir().join(format!("coppercraft-diffpair-blanket-{}", std::process::id()));
        let written = coppercraft_altium_import::writeback::export_new(&s.project, &dir).unwrap();
        let prj = written.files.iter().find(|f| f.ends_with(".PrjPcb")).unwrap();
        let back = coppercraft_altium_import::import(&dir.join(prj)).unwrap().project;
        let _ = std::fs::remove_dir_all(&dir);
        let bl = back.sheets[0].items.iter().find_map(|i| if let Kind::Blanket(b) = &i.kind { Some(b) } else { None }).expect("the blanket");
        assert!(bl.is_diff_pair(), "{bl:?}");
        assert_eq!(bl.hidden, ["DifferentialPair"], "hidden parameters stay hidden");
        let mut s = crate::session();
        s.project = back;
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
        let b = &s.project.boards[0];
        assert_eq!(b.classes.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["USB"], "no class named after the directive");
        assert_eq!(b.classes[0].nets.len(), 2);
        assert_eq!(b.pairs.len(), 1);
        assert_eq!((b.pairs[0].name.as_str(), b.pairs[0].positive.as_str(), b.pairs[0].negative.as_str()), ("USB", "USB_P", "USB_N"));
    }

    #[test]
    fn altium_true_directives_on_wires_pair_nets_by_their_names() {
        let mut nl = coppercraft_connect::Netlist::default();
        for net in ["TXD_P", "TXD_N", "RXD_P", "RXD_N", "SOLO"] {
            nl.params.insert(net.into(), vec![coppercraft_model::Param { name: "DifferentialPair".into(), value: "True".into() }]);
        }
        let mut board = coppercraft_model::pcb::Board::default();
        assert_eq!(super::super::sch_more::pairs_from_netlist(&mut board, &nl), ["RXD", "TXD"]);
        assert_eq!((board.pairs[1].positive.as_str(), board.pairs[1].negative.as_str()), ("TXD_P", "TXD_N"));
    }

    #[test]
    fn a_polygon_blanket_tests_points_against_its_outline() {
        use coppercraft_model::geom::pt;
        let bl = coppercraft_model::sch::Blanket { points: vec![pt(0, 0), pt(100, 0), pt(100, 100), pt(50, 50), pt(0, 100)], name: String::new(), params: vec![], tag: None, hidden: vec![] };
        assert!(bl.contains(pt(10, 10)));
        assert!(bl.contains(pt(100, 50)), "edge counts");
        assert!(!bl.contains(pt(50, 90)), "inside the notch is outside");
        assert!(!bl.contains(pt(200, 10)));
    }
}
