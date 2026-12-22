//! Design rules: list, create or edit, delete, import and export (Altium .RUL or native .ccrules).

use super::board_mut;
use crate::{Command, Error, Result, Session, params};
use coppercraft_model::pcb::{Rule, RuleKind};
use coppercraft_model::rules::{Query, RuleSet, RulFile, format_length, parse_length};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub fn all() -> Vec<&'static Command> {
    vec![&RULES_LIST, &RULES_SET, &RULES_DELETE, &RULES_RESET, &RULES_REPLACE, &RULES_IMPORT, &RULES_EXPORT]
}

/// The native rules file's header line.
pub const CCRULES_HEADER: &str = r#"{"format":"ccrules 1"}"#;

fn board(s: &Session, i: usize) -> Result<&coppercraft_model::pcb::Board> {
    s.project.boards.get(i).map(|x| &**x).ok_or_else(|| Error::Refused(format!("no board {i}")))
}

/// A relative path is taken from the project's folder (or the working folder when unsaved).
fn resolve(s: &Session, p: &Path) -> PathBuf {
    match (&s.path, p.is_relative()) {
        (Some(proj), true) => proj.parent().map(|d| d.join(p)).unwrap_or(p.to_path_buf()),
        _ => p.to_path_buf(),
    }
}

/// One rule as JSON: its common fields, then its own values as Altium keys.
fn rule_json(r: &Rule) -> Value {
    let common = coppercraft_model::rules::rule::COMMON_KEYS;
    let values: Map<String, Value> = r.props().iter().filter(|(k, _)| !common.iter().any(|c| c.eq_ignore_ascii_case(k))).map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
    let mut o = json!({"name": r.name(), "kind": r.kind().to_string(), "enabled": r.enabled(), "priority": r.priority(), "scope1": r.scope1()});
    if r.kind().is_binary() {
        o["scope2"] = json!(r.scope2());
    }
    if !r.comment().is_empty() {
        o["comment"] = json!(r.comment());
    }
    o["values"] = Value::Object(values);
    if !r.warnings().is_empty() {
        o["warnings"] = json!(r.warnings());
    }
    o
}

/// Check a scope query, naming the field and where in it the problem is.
fn check_query(field: &str, q: &str) -> Result<()> {
    Query::parse(q).map(|_| ()).map_err(|e| {
        let caret = format!("{}^", " ".repeat(e.pos.min(q.len())));
        Error::Refused(format!("{field} `{q}` does not parse at character {}: {} (write it like `InNetClass('Power')`, `InNet('GND') and OnLayer('Top Layer')` or `All`)\n  {q}\n  {caret}", e.pos, e.message))
    })
}

/// Keys whose value is a length in this kind of rule (from the Altium defaults, else by name).
fn is_length_key(kind: &RuleKind, key: &str) -> bool {
    let defaults = RuleSet::altium_defaults();
    if let Some(v) = defaults.rules.iter().filter(|r| &r.kind() == kind).find_map(|r| r.get(key)) {
        return v.ends_with("mil");
    }
    let k = key.to_ascii_uppercase();
    ["GAP", "WIDTH", "LIMIT", "CLEARANCE", "EXPANSION", "RING", "HOLE", "AIRGAP", "DISTANCE", "HEIGHT", "LENGTH"].iter().any(|w| k.contains(w))
}

/// A value from JSON in Altium's text form: lengths to mil (numbers are nanometres), booleans
/// as TRUE/FALSE.
fn value_text(kind: &RuleKind, key: &str, v: &Value) -> Result<String> {
    let length = is_length_key(kind, key);
    Ok(match v {
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Value::Number(n) if length => format_length(n.as_f64().unwrap_or(0.0).round() as i64),
        Value::Number(n) => n.to_string(),
        Value::String(t) if length && t.trim().chars().last().is_some_and(|c| c.is_ascii_alphabetic()) => {
            let nm = parse_length(t).ok_or_else(|| Error::Refused(format!("{key}: `{t}` is not a length (write it like \"0.25mm\" or \"10mil\")")))?;
            format_length(nm)
        }
        Value::String(t) => t.clone(),
        other => return Err(Error::Refused(format!("{key}: give a string, number or true/false, not {other}"))),
    })
}

cmd!(RULES_LIST, "rules.list", "Rules", "List a board's design rules: name, kind, priority (1 wins), scope queries and values. The checker uses the highest-priority enabled rule whose scope matches the objects.", edits: false,
    example: json!({"board": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, #[serde(default)] kind: Option<String> }
        let a: A = params("rules.list", v)?;
        let b = board(s, a.board)?;
        let want = a.kind.as_deref().map(RuleKind::parse);
        let mut rules: Vec<&Rule> = b.rules.iter().filter(|r| want.as_ref().is_none_or(|k| &r.kind() == k)).collect();
        rules.sort_by_key(|r| (r.kind().to_string(), r.priority()));
        Ok(json!({"rules": rules.into_iter().map(rule_json).collect::<Vec<_>>()}))
    });

cmd!(RULES_SET, "rules.set", "Set Rule", "Create a design rule or change one, by name. `values` are Altium keys such as GAP, MINLIMIT, MAXLIMIT, PREFEREDWIDTH; lengths take units (\"0.3mm\"). Scopes are queries like `InNetClass('Power')`; a new scoped rule gets priority 1 so it wins over the board-wide default.", edits: true,
    example: json!({"board": 0, "name": "Power", "kind": "Clearance", "scope1": "InNetClass('Power')", "scope2": "All", "values": {"GAP": "0.3mm"}}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A {
            #[serde(default)] board: usize,
            name: String,
            #[serde(default)] kind: Option<String>,
            #[serde(default)] scope1: Option<String>,
            #[serde(default)] scope2: Option<String>,
            #[serde(default)] priority: Option<i64>,
            #[serde(default)] enabled: Option<bool>,
            #[serde(default)] comment: Option<String>,
            #[serde(default)] values: Map<String, Value>,
        }
        let a: A = params("rules.set", v)?;
        for (field, q) in [("scope1", &a.scope1), ("scope2", &a.scope2)] {
            if let Some(q) = q {
                check_query(field, q)?;
            }
        }
        let b = board_mut(s, a.board)?;
        let existing = b.rules.iter().position(|r| r.name().eq_ignore_ascii_case(&a.name));
        let kind = match (&a.kind, existing) {
            (Some(k), _) => {
                let k = RuleKind::parse(k);
                if let RuleKind::Other(o) = &k {
                    return Err(Error::Refused(format!("`{o}` is not a rule kind (try Clearance, Width, HoleSize, RoutingVias, MinimumAnnularRing, BoardOutlineClearance, ShortCircuit)")));
                }
                k
            }
            (None, Some(i)) => b.rules[i].kind(),
            (None, None) => return Err(Error::Refused(format!("there is no rule `{}` yet: give its `kind` (for example Clearance) to create it", a.name))),
        };
        let created = existing.is_none();
        let i = match existing {
            Some(i) if b.rules[i].kind() != kind => return Err(Error::Refused(format!("rule `{}` is a {} rule, not {kind}: pick another name or delete it first", a.name, b.rules[i].kind()))),
            Some(i) => i,
            None => {
                let scoped = a.scope1.as_deref().is_some_and(|q| !q.trim().eq_ignore_ascii_case("all")) || a.scope2.as_deref().is_some_and(|q| !q.trim().eq_ignore_ascii_case("all"));
                let priority = match a.priority {
                    Some(p) => p,
                    None if scoped => 1,
                    None => b.rules.iter().filter(|r| r.kind() == kind).map(Rule::priority).max().unwrap_or(0) + 1,
                };
                for r in b.rules.iter_mut().filter(|r| r.kind() == kind && r.priority() >= priority) {
                    let p = r.priority();
                    r.set_priority(p + 1);
                }
                b.rules.push(Rule::new(kind.clone(), &a.name, priority));
                b.rules.len() - 1
            }
        };
        let r = &mut b.rules[i];
        if let Some(q) = &a.scope1 {
            r.set_scope1(q);
        }
        if let Some(q) = &a.scope2 {
            r.set_scope2(q);
        }
        if !created && let Some(p) = a.priority {
            r.set_priority(p);
        }
        if let Some(e) = a.enabled {
            r.set_enabled(e);
        }
        if let Some(c) = &a.comment {
            r.set_comment(c);
        }
        for (k, val) in &a.values {
            let key = k.to_ascii_uppercase();
            let text = value_text(&kind, &key, val)?;
            r.set(&key, text);
        }
        Ok(json!({"created": created, "rule": rule_json(&b.rules[i])}))
    });

cmd!(RULES_DELETE, "rules.delete", "Delete Rule", "Delete a design rule by name. With no rule of a kind left, the checker falls back to its built-in limits.", edits: true,
    example: json!({"board": 0, "name": "Clearance"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, name: String }
        let a: A = params("rules.delete", v)?;
        let b = board_mut(s, a.board)?;
        let before = b.rules.len();
        b.rules.retain(|r| !r.name().eq_ignore_ascii_case(&a.name));
        if b.rules.len() == before {
            let names: Vec<&str> = b.rules.iter().map(Rule::name).collect();
            return Err(Error::Refused(format!("no rule `{}` on board {} (rules.list shows them; there are: {})", a.name, a.board, names.join(", "))));
        }
        Ok(json!({"deleted": a.name}))
    });

cmd!(RULES_RESET, "rules.reset", "Reset Rules", "Replace all of a board's design rules with a preset: `starter` (tuned for common low-cost 2-layer fabs, what new boards get) or `altium` (Altium's own defaults for a new PCB).", edits: true,
    example: json!({"board": 0, "preset": "starter"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, #[serde(default = "starter")] preset: String }
        fn starter() -> String {
            "starter".into()
        }
        let a: A = params("rules.reset", v)?;
        let set = RuleSet::preset(&a.preset).ok_or_else(|| Error::Refused(format!("no rule preset `{}` (use \"starter\" or \"altium\")", a.preset)))?;
        let b = board_mut(s, a.board)?;
        b.rules = set.rules;
        Ok(json!({"preset": a.preset, "rules": b.rules.len()}))
    });

cmd!(RULES_REPLACE, "rules.replace", "Replace Rules", "Replace all of a board's design rules at once (one undo step), as the Rules editor's Apply does. Each rule is its list of Altium `KEY=VALUE` strings, as rules.export writes them in a .ccrules file.", edits: true,
    example: json!({"board": 0, "rules": [["RULEKIND=Clearance", "NAME=Clearance", "ENABLED=TRUE", "PRIORITY=1", "SCOPE1EXPRESSION=All", "SCOPE2EXPRESSION=All", "GAP=0.15mm"]]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, rules: Vec<Rule> }
        let a: A = params("rules.replace", v)?;
        let mut names = std::collections::HashSet::new();
        for r in &a.rules {
            if r.name().is_empty() {
                return Err(Error::Refused(format!("a {} rule has no NAME", r.kind())));
            }
            if !names.insert(r.name().to_ascii_lowercase()) {
                return Err(Error::Refused(format!("two rules are named `{}`: rule names must be unique", r.name())));
            }
            check_query(&format!("{} scope1", r.name()), r.scope1())?;
            if r.kind().is_binary() {
                check_query(&format!("{} scope2", r.name()), r.scope2())?;
            }
        }
        let b = board_mut(s, a.board)?;
        b.rules = a.rules;
        Ok(json!({"rules": b.rules.len()}))
    });

/// Read rules from an Altium `.RUL` export or a native `.ccrules` file.
pub fn read_rules(path: &Path) -> Result<Vec<Rule>> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let err = |e: std::io::Error| Error::Refused(format!("could not read {}: {e}", path.display()));
    match ext.as_str() {
        "rul" => Ok(RulFile::read(path).map_err(err)?.rules().cloned().collect()),
        "ccrules" => {
            let text = std::fs::read_to_string(path).map_err(err)?;
            let mut lines = text.lines().filter(|l| !l.trim().is_empty());
            let head: Value = lines.next().and_then(|l| serde_json::from_str(l).ok()).unwrap_or(Value::Null);
            if head["format"] != "ccrules 1" {
                return Err(Error::Refused(format!("{} is not a ccrules file (its first line should be {CCRULES_HEADER})", path.display())));
            }
            lines.enumerate().map(|(n, l)| serde_json::from_str::<Rule>(l).map_err(|e| Error::Refused(format!("{} line {}: {e}", path.display(), n + 2)))).collect()
        }
        _ => Err(Error::Refused(format!("{}: rules files end in .RUL (Altium) or .ccrules", path.display()))),
    }
}

/// Write rules as an Altium `.RUL` or a native `.ccrules` file (by extension).
pub fn write_rules(path: &Path, rules: &[Rule]) -> Result<()> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let err = |e: std::io::Error| Error::Refused(format!("could not write {}: {e}", path.display()));
    match ext.as_str() {
        "rul" => RulFile::from_rules(rules.iter().cloned()).write(path).map_err(err),
        "ccrules" => {
            let mut out = format!("{CCRULES_HEADER}\n");
            for r in rules {
                out.push_str(&serde_json::to_string(r).unwrap_or_default());
                out.push('\n');
            }
            std::fs::write(path, out).map_err(err)
        }
        _ => Err(Error::Refused(format!("{}: name the file .RUL (Altium) or .ccrules", path.display()))),
    }
}

cmd!(RULES_IMPORT, "rules.import", "Import Rules", "Load design rules from an Altium .RUL export or a .ccrules file. A rule with the same name as one on the board replaces it; `replace: true` drops all the board's rules first. Altium rules driven by an impedance profile are matched to the board's profile of the same target.", edits: true,
    example: json!({"board": 0, "path": "rules.ccrules"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, path: PathBuf, #[serde(default)] replace: bool }
        let a: A = params("rules.import", v)?;
        let path = resolve(s, &a.path);
        let mut rules = read_rules(&path)?;
        let b = board_mut(s, a.board)?;
        // Altium's impedance-driven rules name their profile by GUID and target; match them to ours.
        let unresolved = coppercraft_altium_import::impedance::from_altium(&mut rules, &b.impedance);
        if a.replace {
            b.rules.clear();
        }
        let (mut added, mut replaced) = (0, 0);
        for r in rules {
            match b.rules.iter_mut().find(|x| x.name().eq_ignore_ascii_case(r.name())) {
                Some(x) => {
                    *x = r;
                    replaced += 1;
                }
                None => {
                    b.rules.push(r);
                    added += 1;
                }
            }
        }
        let mut warnings: Vec<String> = b.rules.iter().flat_map(|r| r.warnings().iter().map(|w| format!("{}: {w}", r.name())).collect::<Vec<_>>()).collect();
        warnings.extend(unresolved.iter().map(|n| format!("{n}: follows an Altium impedance profile this board has no match for (add one with pcb.impedance.profile, then import again)")));
        Ok(json!({"added": added, "replaced": replaced, "rules": b.rules.len(), "warnings": warnings}))
    });

cmd!(RULES_EXPORT, "rules.export", "Export Rules", "Write a board's design rules to an Altium .RUL file or a .ccrules file (one rule per line), chosen by the extension. In a .RUL, rules that follow an impedance profile also get Altium's profile keys.", edits: false,
    example: json!({"board": 0, "path": "rules.ccrules"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, path: PathBuf }
        let a: A = params("rules.export", v)?;
        let path = resolve(s, &a.path);
        let b = board(s, a.board)?;
        let mut rules = b.rules.clone();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rul")) {
            coppercraft_altium_import::impedance::to_altium(&mut rules, &b.impedance);
        }
        write_rules(&path, &rules)?;
        Ok(json!({"path": path, "rules": b.rules.len()}))
    });
