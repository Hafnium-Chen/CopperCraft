//! The `.kicad_pro` JSON and the library tables.

use crate::util::mm;
use cf_model::Project;
use cf_model::pcb::{Board, RuleKind};
use serde_json::{Value, json};

pub fn lib_table(kind: &str, nick: &str, uri: &str) -> String {
    format!(
        "({kind}\n\t(version 7)\n\t(lib (name \"{nick}\")(type \"KiCad\")(uri \"${{KIPRJMOD}}/{uri}\")(options \"\")(descr \"Coppercraft export\"))\n)\n"
    )
}

#[derive(Debug, Clone, Copy)]
struct Defaults {
    clearance: f64,
    track: f64,
    via: f64,
    drill: f64,
    min_clearance: f64,
    min_track: f64,
    min_via: f64,
    min_drill: f64,
}

fn defaults(b: Option<&Board>) -> Defaults {
    let mut d = Defaults { clearance: 0.2, track: 0.25, via: 0.8, drill: 0.4, min_clearance: 0.0, min_track: 0.0, min_via: 0.0, min_drill: 0.0 };
    let Some(b) = b else { return d };
    let mut seen = (false, false, false);
    for r in b.rules.iter().filter(|r| r.enabled) {
        match &r.kind {
            RuleKind::Clearance { min } if !seen.0 => {
                d.clearance = mm(*min);
                d.min_clearance = mm(*min);
                seen.0 = true;
            }
            RuleKind::Width { min, preferred, .. } if !seen.1 => {
                d.track = mm(*preferred);
                d.min_track = mm(*min);
                seen.1 = true;
            }
            RuleKind::RoutingVia { diameter, hole, min_diameter, min_hole } if !seen.2 => {
                d.via = mm(*diameter);
                d.drill = mm(*hole);
                d.min_via = mm(*min_diameter);
                d.min_drill = mm(*min_hole);
                seen.2 = true;
            }
            _ => {}
        }
    }
    d
}

fn class(name: &str, d: &Defaults, clearance: f64, track: f64) -> Value {
    json!({
        "name": name,
        "bus_width": 12,
        "clearance": clearance,
        "diff_pair_gap": 0.25,
        "diff_pair_via_gap": 0.25,
        "diff_pair_width": 0.2,
        "line_style": 0,
        "microvia_diameter": 0.3,
        "microvia_drill": 0.1,
        "pcb_color": "rgba(0, 0, 0, 0.000)",
        "schematic_color": "rgba(0, 0, 0, 0.000)",
        "track_width": track,
        "via_diameter": d.via,
        "via_drill": d.drill,
        "wire_width": 6
    })
}

/// A scoped rule's value for a net class, when its scope names the class.
fn class_rule(b: &Board, class: &str, pick: impl Fn(&RuleKind) -> Option<f64>) -> Option<f64> {
    let needle = format!("InNetClass('{class}')").to_lowercase();
    b.rules
        .iter()
        .filter(|r| r.enabled && r.scope.iter().any(|s| s.to_lowercase().replace(' ', "").contains(&needle.replace(' ', ""))))
        .find_map(|r| pick(&r.kind))
}

pub fn project_json(project: &Project, filename: &str) -> Value {
    let b = project.boards.first();
    let d = defaults(b);
    let mut classes = vec![class("Default", &d, d.clearance, d.track)];
    let mut patterns = vec![];
    if let Some(b) = b {
        for c in b.classes.iter().filter(|c| !matches!(c.name.as_str(), "Default" | "All Nets")) {
            let cl = class_rule(b, &c.name, |k| if let RuleKind::Clearance { min } = k { Some(mm(*min)) } else { None }).unwrap_or(d.clearance);
            let tw = class_rule(b, &c.name, |k| if let RuleKind::Width { preferred, .. } = k { Some(mm(*preferred)) } else { None }).unwrap_or(d.track);
            classes.push(class(&c.name, &d, cl, tw));
            for n in &c.nets {
                patterns.push(json!({"netclass": c.name, "pattern": n}));
            }
        }
    }
    json!({
        "board": {
            "design_settings": {
                "rules": {
                    "min_clearance": d.min_clearance,
                    "min_track_width": d.min_track,
                    "min_via_diameter": d.min_via,
                    "min_through_hole_diameter": d.min_drill
                }
            }
        },
        "meta": {"filename": filename, "version": 3},
        "net_settings": {
            "classes": classes,
            "meta": {"version": 4},
            "net_colors": null,
            "netclass_assignments": null,
            "netclass_patterns": patterns
        },
        "sheets": [],
        "text_variables": {}
    })
}
