//! Net classes and design rules, from the project's settings, the board's setup and the custom
//! rules file.

use super::board::Cx;
use super::nets::unescaped;
use super::stack::setup;
use crate::import::child_text;
use crate::sexpr::{Doc, Node};
use coppercraft_model::pcb::{NetClass, Rule, RuleKind};
use coppercraft_model::rules::RuleSet;
use serde_json::Value;

/// A net class: its values are millimetres, and none where the class leaves them to the default.
struct Class {
    name: String,
    order: f64,
    values: Value,
    nets: Vec<String>,
}

impl Class {
    fn get(&self, key: &str) -> Option<f64> {
        self.values.get(key).and_then(Value::as_f64)
    }
}

fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Whether `name` fits `pattern`, in which `*` is any text and `?` any one character.
fn fits(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    // The last `*`, and how much of the name it has taken: only that one ever has to give.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => (p, n) = (p + 1, n + 1),
            _ => {
                let Some((at, taken)) = star else { return false };
                star = Some((at, taken + 1));
                (p, n) = (at + 1, taken + 1);
            }
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

fn mm_text(v: f64) -> String {
    format!("{v}mm")
}

fn rule(kind: RuleKind, name: &str, scope: (&str, &str), values: &[(&str, Option<f64>)]) -> Option<Rule> {
    if values.iter().all(|(_, v)| v.is_none()) {
        return None;
    }
    let mut r = Rule::new(kind, name, 1);
    r.set_scope1(scope.0);
    if r.kind().is_binary() {
        r.set_scope2(scope.1);
    }
    for (k, v) in values {
        if let Some(v) = v {
            r.set(k, mm_text(*v));
        }
    }
    Some(r)
}

/// The clearance rules of the classes. KiCad keeps two nets the larger of their gaps apart, and
/// here the first rule that fits decides.
fn clearances(classes: &[Class], least: f64) -> Vec<Rule> {
    let gap = |c: &Class| c.get("clearance").map(|v| v.max(least));
    let base = classes.iter().find(|c| c.name == "Default").and_then(gap).unwrap_or(0.2_f64.max(least));
    let mut own: Vec<(&Class, f64)> = classes.iter().filter(|c| c.name != "Default" && !c.nets.is_empty()).filter_map(|c| Some((c, gap(c)?))).filter(|(_, g)| *g != base).collect();
    own.sort_by(|a, b| b.1.total_cmp(&a.1));
    let is = |c: &Class| format!("InNetClass({})", quoted(&c.name));
    let mut out: Vec<Rule> = own.iter().enumerate().filter_map(|(i, (c, g))| {
        // A gap below the default's holds only between nets that all have such a gap.
        let other = if *g > base { "All".into() } else { own[i..].iter().map(|(c, _)| is(c)).collect::<Vec<_>>().join(" or ") };
        rule(RuleKind::Clearance, &format!("Clearance_{}", c.name), (&is(c), &other), &[("GAP", Some(*g)), ("GENERICCLEARANCE", Some(*g))])
    }).collect();
    out.extend(rule(RuleKind::Clearance, "Clearance", ("All", "All"), &[("GAP", Some(base)), ("GENERICCLEARANCE", Some(base))]));
    out
}

/// A custom rule's length (`0.2mm`, `8mil`) in millimetres.
fn length(t: &str) -> Option<f64> {
    let split = t.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(t.len());
    let v: f64 = t[..split].trim().parse().ok()?;
    let v = v * match t[split..].trim() {
        "" | "mm" => 1.0,
        "mil" | "mils" | "thou" => 0.0254,
        "in" => 25.4,
        "um" => 0.001,
        _ => return None,
    };
    (v.is_finite() && v.abs() <= 10_000.0).then_some(v)
}

/// A custom rule's condition as the scopes of its first and second object, or the part of it that
/// has no scope here.
fn condition(text: &str, layer_name: &dyn Fn(&str) -> Option<String>) -> Result<[String; 2], String> {
    let mut scopes: [Vec<String>; 2] = Default::default();
    for atom in text.split("&&").map(str::trim).filter(|a| !a.is_empty()) {
        let no = || format!("`{atom}` has no scope here");
        let (who, rest) = atom.split_once('.').ok_or_else(no)?;
        let side = match who {
            "A" => 0,
            "B" => 1,
            _ => return Err(no()),
        };
        let (what, value) = match rest.split_once("==") {
            Some((w, v)) => (w.trim(), v.trim()),
            None => rest.strip_suffix(')').and_then(|r| r.split_once('(')).ok_or_else(no)?,
        };
        let value = value.trim().strip_prefix('\'').and_then(|v| v.strip_suffix('\'')).filter(|v| !v.contains('\'')).ok_or_else(no)?;
        let wild = value.contains(['*', '?']);
        scopes[side].push(match (what.to_lowercase().as_str(), value.to_lowercase().as_str()) {
            ("netclass" | "hasnetclass" | "hasexactnetclass", _) if !wild => format!("InNetClass({})", quoted(value)),
            ("netname", _) if !wild => format!("InNet({})", quoted(&unescaped(value))),
            ("type", "via") => "IsVia".into(),
            ("type", "pad") => "IsPad".into(),
            ("type", "track") => "IsTrack".into(),
            ("type", "zone") => "IsPolygon".into(),
            ("layer" | "existsonlayer", _) if !wild => format!("OnLayer({})", quoted(&layer_name(value).ok_or_else(no)?)),
            _ => return Err(no()),
        });
    }
    Ok(scopes.map(|s| if s.is_empty() { "All".into() } else { s.join(" and ") }))
}

/// The rules one custom rule makes, or why it makes none.
fn custom(n: &Node, layer_name: &dyn Fn(&str) -> Option<String>) -> Result<Vec<Rule>, String> {
    let name = n.arg(0).unwrap_or("");
    let mut scopes = condition(child_text(n, "condition").unwrap_or(""), layer_name)?;
    if let Some(l) = child_text(n, "layer") {
        let on = format!("OnLayer({})", quoted(&layer_name(l).ok_or_else(|| format!("the layers `{l}` have no scope here"))?));
        scopes[0] = if scopes[0] == "All" { on } else { format!("{} and {on}", scopes[0]) };
    }
    if matches!(child_text(n, "severity"), Some("ignore" | "exclusion")) {
        return Err("it turns a check off".into());
    }
    let scope = (scopes[0].as_str(), scopes[1].as_str());
    let mut out = vec![];
    let mut left = vec![];
    for c in n.find_all("constraint") {
        let of = c.arg(0).unwrap_or("");
        let get = |k: &str| match child_text(c, k) {
            None => Ok(None),
            Some(t) => length(t).map(Some).ok_or_else(|| format!("its {of} {k} `{t}` is not a length this can use; correct it under Board Setup > Custom Rules in KiCad")),
        };
        let (min, opt, max) = (get("min")?, get("opt")?, get("max")?);
        let made = match of {
            "clearance" => rule(RuleKind::Clearance, name, scope, &[("GAP", min), ("GENERICCLEARANCE", min)]),
            "track_width" => rule(RuleKind::Width, name, scope, &[("MINLIMIT", min), ("PREFEREDWIDTH", opt), ("MAXLIMIT", max)]),
            "via_diameter" => rule(RuleKind::RoutingVias, name, scope, &[("MINWIDTH", min), ("WIDTH", opt), ("MAXWIDTH", max)]),
            "hole_size" => rule(RuleKind::HoleSize, name, scope, &[("MINLIMIT", min), ("MAXLIMIT", max)]),
            "annular_width" => rule(RuleKind::MinimumAnnularRing, name, scope, &[("MINIMUMRING", min)]),
            "hole_to_hole" => rule(RuleKind::HoleToHoleClearance, name, scope, &[("GAP", min)]),
            "silk_clearance" => rule(RuleKind::SilkToSilkClearance, name, scope, &[("SILKTOSILKCLEARANCE", min)]),
            "courtyard_clearance" => rule(RuleKind::ComponentClearance, name, scope, &[("GAP", min)]),
            "edge_clearance" => rule(RuleKind::BoardOutlineClearance, name, scope, &[("GAP", min)]),
            _ => None,
        };
        match made {
            Some(r) => out.push(r),
            None => left.push(of),
        }
    }
    if left.is_empty() { Ok(out) } else { Err(format!("there is no rule for `{}` here", left.join("`, `"))) }
}

impl Cx<'_> {
    /// The project's net classes with the nets of this board in each.
    fn classes(&mut self, settings: &Value) -> Vec<Class> {
        let net_settings = &settings["net_settings"];
        let mut out: Vec<Class> = net_settings["classes"].as_array().into_iter().flatten().map(|c| Class {
            name: c["name"].as_str().unwrap_or("Default").into(),
            order: c["priority"].as_f64().unwrap_or(0.0),
            values: c.clone(),
            nets: vec![],
        }).collect();
        out.sort_by(|a, b| a.order.total_cmp(&b.order));
        let mut given: Vec<(String, String)> = net_settings["netclass_patterns"].as_array().into_iter().flatten().filter_map(|p| Some((p["pattern"].as_str()?.into(), p["netclass"].as_str()?.into()))).collect();
        // One class to a net in KiCad 9, a list of them in KiCad 10.
        for (net, of) in net_settings["netclass_assignments"].as_object().into_iter().flatten() {
            let of = of.as_array().cloned().unwrap_or_else(|| vec![of.clone()]);
            given.extend(of.iter().filter_map(Value::as_str).map(|c| (net.clone(), c.to_string())));
        }
        for (pattern, class) in given {
            let plain: Vec<char> = unescaped(&pattern).chars().collect();
            let found: Vec<String> = self.nets.list.iter().filter(|n| fits(&plain, &n.name.chars().collect::<Vec<_>>())).map(|n| n.name.clone()).collect();
            if found.is_empty() && pattern.contains(['[', '(', '|', '^', '$', '+', '\\']) || pattern.contains(".*") {
                self.notes.note("a net class is given by a regular expression, which is not read; add its nets under Design > Classes", &format!("{class}: {pattern}"));
            }
            match out.iter_mut().find(|c| c.name == class) {
                Some(c) => c.nets.extend(found),
                None => self.notes.note("nets are in a net class that the project does not have", &class),
            }
        }
        for c in &mut out {
            c.nets.sort();
            c.nets.dedup();
        }
        out
    }

    /// The board's rules and net classes.
    pub fn rules(&mut self, root: &Node, settings: &Value, rules: Option<&str>) -> Result<(Vec<Rule>, Vec<NetClass>), String> {
        let design = &settings["board"]["design_settings"]["rules"];
        let least = |key: &str| design[key].as_f64().filter(|v| *v > 0.0);
        let classes = self.classes(settings);
        let default = classes.iter().find(|c| c.name == "Default");
        let mut out = self.custom_rules(rules)?;
        out.extend(clearances(&classes, least("min_clearance").unwrap_or(0.0)));
        let own = classes.iter().filter(|c| c.name != "Default" && !c.nets.is_empty()).chain(default);
        for c in own {
            let all = c.name == "Default";
            let scope = if all { "All".to_string() } else { format!("InNetClass({})", quoted(&c.name)) };
            let name = |k: &str| if all { k.to_string() } else { format!("{k}_{}", c.name) };
            let or = |key: &str| c.get(key).or_else(|| default.and_then(|d| d.get(key)));
            if all || c.get("track_width").is_some() {
                out.extend(rule(RuleKind::Width, &name("Width"), (&scope, ""), &[("MINLIMIT", least("min_track_width")), ("PREFEREDWIDTH", or("track_width"))]));
            }
            if all || c.get("via_diameter").is_some() || c.get("via_drill").is_some() {
                let values = [("MINWIDTH", least("min_via_diameter")), ("WIDTH", or("via_diameter")), ("MINHOLEWIDTH", least("min_through_hole_diameter")), ("HOLEWIDTH", or("via_drill"))];
                out.extend(rule(RuleKind::RoutingVias, &name("RoutingVias"), (&scope, ""), &values));
            }
            if c.get("diff_pair_width").is_some() || c.get("diff_pair_gap").is_some() {
                out.extend(rule(RuleKind::DiffPairsRouting, &name("DiffPairsRouting"), (&scope, ""), &[("MINLIMIT", least("min_track_width")), ("MOSTFREQGAP", or("diff_pair_gap"))]));
            }
        }
        let whole = ("All", "All");
        out.extend([
            rule(RuleKind::HoleSize, "HoleSize", whole, &[("MINLIMIT", least("min_through_hole_diameter"))]),
            rule(RuleKind::MinimumAnnularRing, "MinimumAnnularRing", whole, &[("MINIMUMRING", least("min_via_annular_width"))]),
            rule(RuleKind::HoleToHoleClearance, "HoleToHoleClearance", whole, &[("GAP", least("min_hole_to_hole"))]),
            rule(RuleKind::SilkToSilkClearance, "SilkToSilkClearance", whole, &[("SILKTOSILKCLEARANCE", least("min_silk_clearance"))]),
            rule(RuleKind::BoardOutlineClearance, "BoardOutlineClearance", whole, &[("GAP", least("min_copper_edge_clearance"))]),
            rule(RuleKind::SolderMaskExpansion, "SolderMaskExpansion", whole, &[("EXPANSION", Some(setup(root, "pad_to_mask_clearance").unwrap_or(0.0)))]),
            rule(RuleKind::MinimumSolderMaskSliver, "MinimumSolderMaskSliver", whole, &[("MINSOLDERMASKWIDTH", Some(setup(root, "solder_mask_min_width").unwrap_or(0.0)))]),
            // Courtyards may touch. Without a rule Altium's default would keep them 10 mil apart.
            rule(RuleKind::ComponentClearance, "ComponentClearance", whole, &[("GAP", Some(0.0))]),
            rule(RuleKind::PasteMaskExpansion, "PasteMaskExpansion", whole, &[("EXPANSION", Some(setup(root, "pad_to_paste_clearance").unwrap_or(0.0)))]),
        ].into_iter().flatten());
        if let Some(hole) = least("min_hole_clearance").filter(|h| classes.iter().any(|c| c.get("clearance").is_some_and(|gap| gap < *h))) {
            self.notes.note("the clearance from copper to holes is not a rule here: copper is checked, and poured again, at the copper clearance from them", &format!("{hole} mm"));
        }
        // KiCad always checks these.
        out.extend(RuleSet::starter().rules.into_iter().filter(|r| matches!(r.kind(), RuleKind::ShortCircuit | RuleKind::UnRoutedNet | RuleKind::ModifiedPolygon | RuleKind::PolygonConnect)));
        // Our own export says some rules in the project's settings and in the rules file.
        let mut told: Vec<Rule> = vec![];
        for r in out {
            let same = |o: &Rule| o.kind() == r.kind() && o.queries() == r.queries() && o.values() == r.values();
            if !told.iter().any(same) {
                told.push(r);
            }
        }
        let mut out = told;
        for i in 0..out.len() {
            let place = out[..i].iter().filter(|r| r.kind() == out[i].kind()).count() as i64 + 1;
            out[i].set_priority(place);
            if out[i].kind() == RuleKind::HoleSize {
                out[i].set("ABSOLUTEVALUES", "TRUE");
            }
        }
        let classes = classes.into_iter().filter(|c| c.name != "Default").map(|c| NetClass { name: c.name, nets: c.nets }).collect();
        Ok((out, classes))
    }

    /// The rules of the `.kicad_dru` file, the one that decides first in front: it is last there.
    fn custom_rules(&mut self, text: Option<&str>) -> Result<Vec<Rule>, String> {
        let Some(text) = text else { return Ok(vec![]) };
        let file = format!("{}.kicad_dru", self.file.trim_end_matches(".kicad_pcb"));
        let doc = Doc::parse_many(text).map_err(|e| format!("{file} is damaged: {e}; correct it under Board Setup > Custom Rules in KiCad"))?;
        let roots: Vec<Node> = doc.roots().map(|r| r.to_node()).collect();
        if roots.is_empty() {
            if text.trim().is_empty() {
                return Err(format!("{file} is damaged: it is empty; restore it from a backup, or correct it under Board Setup > Custom Rules in KiCad"));
            }
            return Ok(vec![]);
        }
        if let Some(bad) = roots.iter().find(|r| !matches!(r.head(), Some("version" | "rule"))) {
            let what = bad.head().unwrap_or("a bare word");
            return Err(format!("{file} is not a KiCad custom rules file: it has {what} where a rule is expected; open and save it in KiCad under Board Setup > Custom Rules"));
        }
        if let Some(v) = roots.iter().find(|r| r.head() == Some("version"))
            && v.arg(0).is_none_or(|s| s.parse::<i64>().is_err())
        {
            return Err(format!("{file} is damaged: its version is not a number; restore it from a backup, or correct it under Board Setup > Custom Rules in KiCad"));
        }
        let mut out = vec![];
        let (copper, shown) = (self.copper.clone(), self.shown.clone());
        let layer_name = move |l: &str| copper.iter().position(|c| c == l).map(|i| shown[i].clone());
        for r in roots.iter().filter(|r| r.head() == Some("rule")) {
            match custom(r, &layer_name) {
                Ok(rules) => out.extend(rules.into_iter().rev()),
                Err(why) => self.notes.fab(&format!("a custom rule of {file} is not checked here, because {why}"), r.arg(0).unwrap_or("")),
            }
        }
        out.reverse();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_and_conditions_are_read() {
        let is = |p: &str, n: &str| fits(&p.chars().collect::<Vec<_>>(), &n.chars().collect::<Vec<_>>());
        assert!(is("USB_*", "USB_DP") && is("*", "") && is("A?C", "ABC") && !is("USB_*", "XUSB_") && !is("A", "AB"));
        assert!(is("*A*B*", "xAyABz") && !is("*A*B", "AxBy") && !is(&"*a".repeat(40), &"a".repeat(39)));
        let names = |l: &str| (l == "F.Cu").then(|| "Top Layer".to_string());
        assert_eq!(condition("A.NetClass == 'It' && B.Type == 'Via' && A.Layer == 'F.Cu'", &names).unwrap(), ["InNetClass('It') and OnLayer('Top Layer')", "IsVia"]);
        assert_eq!(condition("", &names).unwrap(), ["All", "All"]);
        for no in ["A.Type == '*Text'", "A.NetClass == 'X' || B.Type == 'Via'", "A.insideArea('x')", "!A.isPlated()"] {
            assert!(condition(no, &names).is_err(), "{no}");
        }
        assert_eq!((length("8mil"), length("0.2 mm"), length("3deg")), (Some(0.2032), Some(0.2), None));
    }

    #[test]
    fn the_larger_gap_of_two_classes_decides() {
        let class = |name: &str, gap: f64| Class { name: name.into(), order: 0.0, values: serde_json::json!({ "clearance": gap }), nets: vec!["n".into()] };
        let rules = clearances(&[class("Default", 0.2), class("Fine", 0.1), class("HV", 1.0), class("Finer", 0.08)], 0.09);
        let got: Vec<_> = rules.iter().map(|r| (r.scope1(), r.scope2(), r.length("GAP").unwrap().0)).collect();
        assert_eq!(got, [
            ("InNetClass('HV')", "All", 1_000_000),
            ("InNetClass('Fine')", "InNetClass('Fine') or InNetClass('Finer')", 100_000),
            ("InNetClass('Finer')", "InNetClass('Finer')", 90_000),
            ("All", "All", 200_000),
        ]);
    }
}
