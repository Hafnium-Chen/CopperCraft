//! `pcb.drc.report`: the Design Rule Check report Altium writes after Tools > Design Rule Check,
//! as one HTML file: a summary of rules with their violation counts, then every violation with its
//! location and objects. Built from the `pcb.drc` result itself, so the counts always agree.

use super::design::project_dir;
use crate::{Command, Error, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_DRC_REPORT]
}

/// The rule a violation kind belongs to, named as Altium names its rules.
pub fn rule_class(kind: &str) -> String {
    match kind {
        "unrouted" => "Un-Routed Net Constraint".into(),
        "short_circuit" | "short" => "Short-Circuit Constraint".into(),
        k => {
            let words: Vec<String> = k.split('_').filter(|w| !w.is_empty()).map(|w| {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }).collect();
            format!("{} Constraint", words.join(" "))
        }
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn mm(v: &Value) -> String {
    format!("{:.3}", v.as_f64().unwrap_or(0.0) / 1e6)
}

/// "R1.2", "item 17", for the objects a violation points at.
fn objects(v: &Value) -> String {
    let one = |o: &Value| -> String {
        if let Some(p) = o.get("pad") { format!("{}.{}", p["designator"].as_str().unwrap_or("?"), p["pad"].as_str().unwrap_or("?")) }
        else if let Some(p) = o.get("part") { format!("{} item {}", p["designator"].as_str().unwrap_or("?"), p["id"]) }
        else if let Some(i) = o.get("item") { format!("item {i}") }
        else { o.to_string() }
    };
    v.as_array().map(|a| a.iter().map(one).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

/// The report for a `pcb.drc` result: (html, rules as (class, count) in first-seen order).
pub fn html(title: &str, board: &str, date: &str, drc: &Value) -> (String, Vec<(String, usize)>) {
    let list = drc["violations"].as_array().cloned().unwrap_or_default();
    let mut rules: Vec<(String, usize)> = vec![];
    for x in &list {
        let c = rule_class(x["kind"].as_str().unwrap_or("?"));
        match rules.iter_mut().find(|r| r.0 == c) {
            Some(r) => r.1 += 1,
            None => rules.push((c, 1)),
        }
    }
    let total = list.len();
    let mut h = String::new();
    h.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Design Rule Verification Report</title>\n<style>\nbody{font-family:Segoe UI,Helvetica,Arial,sans-serif;margin:24px;color:#222}\nh1{font-size:20px;margin:0 0 4px}h2{font-size:15px;margin:22px 0 6px}\ntable{border-collapse:collapse;min-width:520px}th,td{border:1px solid #bbb;padding:4px 10px;text-align:left;font-size:13px}\nth{background:#e8edf3}td.n{text-align:right}tr.bad td{background:#fdecea}tr.ok td{background:#eaf6ea}tr.warn td{background:#fff6dd}\n.meta{color:#555;font-size:13px}.pass{font-weight:600;color:#1a7f37}.fail{font-weight:600;color:#b42318}\n</style></head><body>\n");
    h.push_str("<h1>Design Rule Verification Report</h1>\n");
    h.push_str(&format!("<p class=\"meta\">Date: {}<br>Project: {}<br>Board: {}</p>\n", esc(date), esc(title), esc(board)));
    h.push_str(&if total == 0 { "<p class=\"pass\">DRC passed: 0 violations</p>\n".to_string() } else { format!("<p class=\"fail\">DRC finished: {total} violation(s) in {} rule(s)</p>\n", rules.len()) });
    h.push_str("<h2>Summary</h2>\n<table>\n<tr><th>Rule</th><th>Violations</th></tr>\n");
    for (c, n) in &rules { h.push_str(&format!("<tr class=\"bad\"><td>{}</td><td class=\"n\">{n}</td></tr>\n", esc(c))); }
    h.push_str(&format!("<tr class=\"{}\"><td><b>Total</b></td><td class=\"n\"><b>{total}</b></td></tr>\n</table>\n", if total == 0 { "ok" } else { "bad" }));
    if total > 0 {
        h.push_str("<h2>Violations</h2>\n<table>\n<tr><th>No.</th><th>Rule</th><th>Severity</th><th>Message</th><th>Objects</th><th>Location (mm)</th></tr>\n");
        for (i, x) in list.iter().enumerate() {
            let warn = x["severity"] == "warning";
            h.push_str(&format!("<tr class=\"{}\"><td class=\"n\">{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}, {}</td></tr>\n",
                if warn { "warn" } else { "bad" }, i + 1, esc(&rule_class(x["kind"].as_str().unwrap_or("?"))), if warn { "Warning" } else { "Error" },
                esc(x["message"].as_str().unwrap_or("")), esc(&objects(&x["items"])), mm(&x["at"]["x"]), mm(&x["at"]["y"])));
        }
        h.push_str("</table>\n");
    }
    h.push_str("</body></html>\n");
    (h, rules)
}

cmd!(PCB_DRC_REPORT, "pcb.drc.report", "Design Rule Check Report", "Run the design rule check on board `board` and write the report as an HTML file (what Altium writes after Tools > Design Rule Check): a summary table of rules with their violation counts, then every violation with its message, objects and location. `path` is a .html file or a folder, relative to the project's folder; default `Project Outputs/<project>-DRC.html`. Returns the path and the same count and per-rule counts as pcb.drc.", edits: false,
    example: json!({"board": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, path: Option<PathBuf> }
        let a: A = params("pcb.drc.report", v)?;
        let drc = s.run("pcb.drc", json!({"board": a.board}))?;
        let name = super::design::output_name(s);
        let base = s.path.as_deref().map(project_dir).unwrap_or_default();
        let dir = match a.path { Some(p) if p.is_relative() => base.join(p), Some(p) => p, None => base.join("Project Outputs") };
        let path = if dir.extension().is_some_and(|e| e.eq_ignore_ascii_case("html")) { dir } else { dir.join(format!("{name}-DRC.html")) };
        let (html, rules) = html(&name, &s.project.boards[a.board].name, &cf_outjob::today(), &drc);
        if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d).map_err(|e| Error::Refused(format!("could not make {}: {e}", d.display())))?;
        }
        std::fs::write(&path, html).map_err(|e| Error::Refused(format!("could not write {}: {e} (is it open in a browser or editor that locks it?)", path.display())))?;
        let rules: Vec<Value> = rules.into_iter().map(|(rule, count)| json!({"rule": rule, "count": count})).collect();
        Ok(json!({"path": path, "count": drc["count"], "errors": drc["errors"], "rules": rules}))
    });
