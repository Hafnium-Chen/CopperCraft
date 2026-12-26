//! One plain sentence for each common command's result, put in its `message` field so the app's
//! Messages panel (and an agent's log) says what happened rather than echoing the result's fields.
//! A command that sets its own `message` keeps it.

use serde_json::{Value, json};

/// The commands whose sentence needs their params; the others are described from the result alone.
pub fn wants_params(id: &str) -> bool {
    matches!(id, "edit.rotate" | "edit.mirror" | "edit.align" | "edit.spacing" | "pcb.board.options" | "sch.set_param" | "pcb.place.region" | "pcb.component.set" | "pcb.route.unroute" | "sch.place.wire" | "sch.place.net_label" | "sch.place.power_port")
}

/// Add `message` to `v` unless it has one. `picked` is how many items the command acted on
/// (its `items`, else the selection), for the commands whose result does not count them.
pub fn add(id: &str, params: &Value, picked: usize, mut v: Value) -> Value {
    if v.get("message").is_none() {
        if let Some(mut m) = describe(id, params, picked, &v) {
            if let Some(cuts) = v["wires_split"].as_array() {
                let mut names: Vec<String> = cuts.iter().map(|c| text(&c["designator"])).collect();
                names.dedup();
                m += &format!(", {} in line with the wire", names.join(", "));
            }
            if let Some(parts) = v["shorted"].as_array() {
                m += &format!(", {} shorted out by a wire", parts.iter().map(text).collect::<Vec<_>>().join(", "));
            }
            if let Some(o) = v.as_object_mut() {
                o.insert("message".into(), json!(m));
            }
        }
    }
    v
}

fn n(k: u64, one: &str, many: &str) -> String {
    format!("{k} {}", if k == 1 { one } else { many })
}

fn num(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_array().map(|a| a.len() as u64)).unwrap_or(0)
}

/// A length param as it was given: a string keeps its units, nanometres show in mm.
fn len(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(x) => format!("{}mm", x.as_f64().unwrap_or(0.0) / 1e6),
        _ => v.to_string(),
    }
}

fn text(v: &Value) -> String {
    v.as_str().map(String::from).unwrap_or_else(|| v.to_string())
}

fn check(what: &str, v: &Value) -> String {
    let (count, errors) = (num(&v["count"]), num(&v["errors"]));
    if count == 0 {
        return format!("{what}: no problems");
    }
    let warnings = v.get("warnings").map_or(count.saturating_sub(errors), num);
    let mut parts = vec![n(errors, "error", "errors")];
    if warnings > 0 {
        parts.push(n(warnings, "warning", "warnings"));
    }
    format!("{what}: {} ({})", n(count, "problem", "problems"), parts.join(", "))
}

fn history(done: &Value, verb: &str, none: &str) -> String {
    match done.as_array().map(Vec::as_slice).unwrap_or_default() {
        [] => none.into(),
        [one] => format!("{verb} {}", text(one)),
        many => format!("{verb} {} changes", many.len()),
    }
}

fn describe(id: &str, p: &Value, picked: usize, v: &Value) -> Option<String> {
    let items = |k: u64| n(k, "item", "items");
    Some(match id {
        "edit.undo" => history(&v["undone"], "Undid", "Nothing to undo"),
        "edit.redo" => history(&v["redone"], "Redid", "Nothing to redo"),
        "edit.select" => match num(&v["selected"]) {
            0 => "Cleared the selection".into(),
            k => format!("Selected {}", items(k)),
        },
        "edit.delete" => format!("Deleted {}", items(num(&v["deleted"]))),
        "edit.move" => format!("Moved {}", items(picked as u64)),
        "edit.rotate" => format!("Rotated {} by {} degrees", items(picked as u64), p.get("angle").map_or("90".into(), text)),
        "edit.mirror" => format!("Mirrored {} {}", items(num(&v["mirrored"])), if p["axis"] == "y" { "top to bottom" } else { "left to right" }),
        "edit.align" => {
            let k = items(num(&v["moved"]));
            match p["mode"].as_str().unwrap_or("") {
                m @ ("left" | "right" | "top" | "bottom") => format!("Aligned {k} to the {m}"),
                "hcenter" | "vcenter" => format!("Centred {k}"),
                "distribute_h" | "distribute_v" => format!("Spaced {k} evenly"),
                _ => format!("Aligned {k}"),
            }
        }
        "edit.spacing" => {
            let k = items(num(&v["moved"]) + 1);
            match p["mode"].as_str().unwrap_or("") {
                "increase" => format!("Widened the gaps between {k}"),
                "decrease" => format!("Narrowed the gaps between {k}"),
                _ => format!("Spaced {k} evenly"),
            }
        }
        "edit.paste" | "edit.paste_special" => format!("Pasted {}", items(num(&v["pasted"]))),
        "edit.paste_array" => format!("Pasted {} ({})", n(num(&v["copies"]), "copy", "copies"), items(num(&v["pasted"]))),
        "sch.place.wire" => format!("Placed a wire of {}", n(num(&p["points"]).saturating_sub(1), "segment", "segments")),
        "sch.place.net_label" => format!("Placed net label {}", text(&p["text"])),
        "sch.place.power_port" => format!("Placed power port {}", text(&p["net"])),
        "sch.place.part" if v["designator"].is_string() => format!("Placed {} ({})", text(&v["designator"]), n(num(&v["pins"]), "pin", "pins")),
        "sch.tools.annotate" => match num(&v["annotated"]) {
            0 => "Every designator already has a number".into(),
            k => format!("Numbered {}", n(k, "designator", "designators")),
        },
        "sch.set_param" => format!("Set {} to {}", p.get("name").map_or("the parameter".into(), text), p.get("value").map_or("nothing".into(), text)),
        "sch.erc" => check("Electrical rules check", v),
        "pcb.drc" => check("Design rule check", v),
        "pcb.flip" => match v["flipped"].as_array().map(Vec::as_slice).unwrap_or_default() {
            [one] => format!("Flipped {} to the {}", text(&one["designator"]), if one["bottom"] == true { "bottom" } else { "top" }),
            many => format!("Flipped {}", n(many.len() as u64, "component", "components")),
        },
        "pcb.items.set" => format!("Changed {}", n(num(&v["changed"]), "object", "objects")),
        "pcb.component.set" => {
            let d = text(&v["component"]["designator"]);
            match p.get("new_designator") {
                Some(_) => format!("Renamed {} to {d}", p.get("designator").map_or(String::new(), text)),
                None => format!("Changed {d}"),
            }
        }
        "pcb.board.options" => {
            let mut said = vec![];
            if let Some(g) = p.get("grid") {
                said.push(format!("grid {}", len(g)));
            }
            if let Some(u) = p.get("units") {
                said.push(format!("units {}", text(u)));
            }
            match p.get("origin") {
                Some(Value::Null) => said.push("origin reset".into()),
                Some(o) => said.push(format!("origin {}", o.as_array().map(|a| a.iter().map(len).collect::<Vec<_>>().join(", ")).unwrap_or_default())),
                None => {}
            }
            if said.is_empty() {
                return None;
            }
            format!("Board options: {}", said.join(", "))
        }
        "pcb.pour.repour" => match v["pours"].as_array().map(Vec::as_slice).unwrap_or_default() {
            [] => "No pours to repour".into(),
            [one] => format!("Repoured {}", text(&one["name"])),
            many => format!("Repoured {} pours", many.len()),
        },
        "pcb.route.unroute" => {
            let k = n(num(&v["removed"]), "routing object", "routing objects");
            match p.get("net").or_else(|| p.get("component")) {
                Some(from) => format!("Removed {k} from {}", text(from)),
                None => format!("Removed {k}"),
            }
        }
        "pcb.route.re_route" => format!("Re-routed {} to {}", text(&v["from"]), text(&v["to"])),
        "pcb.place.region" => {
            let kind = match p["kind"].as_str().unwrap_or("copper") {
                "pour_cutout" => "a pour cutout",
                "board_cutout" => "a board cutout",
                "keepout" => "a keepout",
                _ => "a solid region",
            };
            match p.get("net") {
                Some(net) if !net.is_null() => format!("Placed {kind} on {}", text(net)),
                _ => format!("Placed {kind}"),
            }
        }
        "project.save" => {
            let name = v["path"].as_str().and_then(|f| std::path::Path::new(f).file_name()).map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            format!("Saved {name}{}", if v["new_repository"] == true { " and started its revision history" } else { "" })
        }
        "project.variant.set_active" => match &v["active"] {
            Value::Null => "Showing the base design with every part fitted".into(),
            a => format!("Showing variant {}", text(a)),
        },
        "outjob.run" => {
            let outputs = v["outputs"].as_array().map(Vec::as_slice).unwrap_or_default();
            let dirs: Vec<&std::path::Path> = outputs.iter().filter_map(|o| o["path"].as_str()).filter_map(|f| std::path::Path::new(f).parent()).collect();
            // The folder they all went into: the longest one every path starts with.
            let into = dirs.first().and_then(|d| d.ancestors().find(|a| dirs.iter().all(|x| x.starts_with(a)))).and_then(|d| d.file_name()).map(|d| format!(" into {}/", d.to_string_lossy())).unwrap_or_default();
            let warnings = num(&v["warnings"]);
            let w = if warnings > 0 { format!(" ({})", n(warnings, "warning", "warnings")) } else { String::new() };
            format!("Generated {}{into}{w}", n(outputs.len() as u64, "output", "outputs"))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_results_read_as_sentences() {
        let d = |id: &str, p: Value, v: Value| add(id, &p, 2, v)["message"].as_str().unwrap_or("").to_string();
        assert_eq!(d("edit.undo", json!({}), json!({"undone": ["Move"]})), "Undid Move");
        assert_eq!(d("edit.undo", json!({}), json!({"undone": []})), "Nothing to undo");
        assert_eq!(d("edit.rotate", json!({"angle": 90}), json!({})), "Rotated 2 items by 90 degrees");
        assert_eq!(d("edit.delete", json!({}), json!({"deleted": 1})), "Deleted 1 item");
        assert_eq!(d("pcb.drc", json!({}), json!({"count": 3, "errors": 1})), "Design rule check: 3 problems (1 error, 2 warnings)");
        assert_eq!(d("sch.erc", json!({}), json!({"count": 0, "errors": 0, "warnings": 0})), "Electrical rules check: no problems");
        assert_eq!(d("pcb.route.unroute", json!({"net": "GND"}), json!({"removed": 4})), "Removed 4 routing objects from GND");
        assert_eq!(d("project.variant.set_active", json!({}), json!({"active": null})), "Showing the base design with every part fitted");
        let run = json!({"outputs": [{"path": "/p/Project Outputs/Fab/x.zip"}, {"path": "/p/Project Outputs/Assembly/y.pdf"}], "warnings": ["no Comment"]});
        assert_eq!(d("outjob.run", json!({}), run), "Generated 2 outputs into Project Outputs/ (1 warning)");
        assert_eq!(d("sch.place.wire", json!({"points": [[0, 0], [1, 0], [1, 1]]}), json!({"id": 4})), "Placed a wire of 2 segments");
        assert_eq!(d("sch.place.power_port", json!({"net": "GND"}), json!({"id": 5})), "Placed power port GND");
        assert_eq!(d("sch.place.part", json!({}), json!({"designator": "C?", "pins": 2})), "Placed C? (2 pins)");
        // A command's own message stays; a query with nothing set says nothing.
        assert_eq!(d("vcs.commit", json!({}), json!({"message": "Move R1"})), "Move R1");
        assert_eq!(add("pcb.board.options", &json!({"board": 0}), 0, json!({"grid": 1})).get("message"), None);
    }
}
