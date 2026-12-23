//! What the check steps of a script found. A script whose `pcb.drc` step reports violations still
//! runs to the end, so whoever ran it needs the findings beside the "steps ok".

use serde_json::{Value, json};

/// One entry per `sch.erc`, `pcb.drc` or `design.check` step that reported anything: its 1-based
/// `step`, `command`, and counts of `errors` and `warnings`. A `design.check` entry also has
/// `ready` and the names of its `failing` (blocking) checks; its warnings are the checks that
/// failed without blocking.
pub fn script_checks(script: &Value, results: &[Value]) -> Vec<Value> {
    let count = |v: &Value| v.as_u64().unwrap_or(0);
    let steps = script.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out = vec![];
    for (i, (step, r)) in steps.iter().zip(results).enumerate() {
        let command = step["command"].as_str().unwrap_or_default();
        let mut entry = match command {
            "sch.erc" => json!({"errors": count(&r["errors"]), "warnings": count(&r["warnings"])}),
            "pcb.drc" => json!({"errors": count(&r["errors"]), "warnings": count(&r["count"]).saturating_sub(count(&r["errors"]))}),
            "design.check" => {
                let checks = r["checks"].as_array().map(Vec::as_slice).unwrap_or_default();
                let failed = |blocking: bool| checks.iter().filter(|c| c["ok"] == false && (c["blocking"] == true) == blocking).count();
                json!({"errors": failed(true), "warnings": failed(false), "ready": r["ready"] == true, "failing": r["failing"]})
            }
            _ => continue,
        };
        if entry["errors"] != 0 || entry["warnings"] != 0 || entry["ready"] == false {
            entry["step"] = json!(i + 1);
            entry["command"] = json!(command);
            out.push(entry);
        }
    }
    out
}

/// True when a check entry should stop a strict run: it has errors, or the design is not ready.
pub fn check_fails(entry: &Value) -> bool {
    entry["errors"] != 0 || entry["ready"] == false
}

/// One line for a person: `step 430 pcb.drc: 8 errors, 0 warnings`.
pub fn check_line(entry: &Value) -> String {
    let mut line = format!("step {} {}: {} errors, {} warnings", entry["step"], entry["command"].as_str().unwrap_or_default(), entry["errors"], entry["warnings"]);
    if let Some(ready) = entry["ready"].as_bool() {
        line.push_str(&format!(", ready: {ready}"));
        let failing: Vec<&str> = entry["failing"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if !failing.is_empty() {
            line.push_str(&format!(" (failing: {})", failing.join(", ")));
        }
    }
    line
}

/// The reply of a script run for an agent: how many steps ran, each step's result, and what the
/// check steps found (`checks`, empty when they found nothing).
pub fn script_reply(script: &Value, results: Vec<Value>) -> Value {
    let checks = script_checks(script, &results);
    json!({"steps": results.len(), "results": results, "checks": checks})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_check_steps_that_found_something_are_listed() {
        let script = json!([{"command": "sch.erc"}, {"command": "pcb.drc"}, {"command": "pcb.drc"}, {"command": "design.check"}, {"command": "design.check"}, {"command": "pcb.route"}]);
        let results = [
            json!({"errors": 0, "warnings": 2}),
            json!({"errors": 0, "count": 0}),
            json!({"errors": 3, "count": 4}),
            json!({"ready": true, "failing": [], "checks": [{"ok": true, "blocking": true}]}),
            json!({"ready": false, "failing": ["drc", "mpn"], "checks": [{"ok": false, "blocking": true}, {"ok": false, "blocking": true}, {"ok": false, "blocking": false}]}),
            json!({"errors": 9}),
        ];
        let found = script_checks(&script, &results);
        let lines: Vec<String> = found.iter().map(check_line).collect();
        assert_eq!(lines, ["step 1 sch.erc: 0 errors, 2 warnings", "step 3 pcb.drc: 3 errors, 1 warnings", "step 5 design.check: 2 errors, 1 warnings, ready: false (failing: drc, mpn)"]);
        assert_eq!(found.iter().map(check_fails).collect::<Vec<_>>(), [false, true, true]);
        assert_eq!(script_reply(&script, results.to_vec())["checks"], json!(found));
    }
}
