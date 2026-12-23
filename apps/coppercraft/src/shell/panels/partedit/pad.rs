//! Properties for the pad selected in the footprint editor, with its stack: mask and paste
//! expansion, slot and plating, and its own size inside the board and on the bottom.

use super::super::objects::shape_combo;
use super::super::schprops::{Ed, Field};
use super::super::with_unit;
use super::{PeSel, mm_num};
use crate::shell::Shell;
use coppercraft_model::pcb::{Pad, PadShape};
use egui::Ui;
use serde_json::{Value, json};

/// The text fields a pad shows: label, key for [`change`], the value now and a hint.
fn fields(pad: &Pad) -> Vec<(&'static str, &'static str, String, &'static str)> {
    let hole = pad.hole.as_ref().map_or("0".to_string(), |h| mm_num(h.diameter));
    vec![
        ("Name", "name", pad.name.clone(), ""),
        ("X (mm)", "x", mm_num(pad.at.x), ""),
        ("Y (mm)", "y", mm_num(pad.at.y), ""),
        ("Width (mm)", "w", mm_num(pad.size.x), ""),
        ("Height (mm)", "h", mm_num(pad.size.y), ""),
        ("Hole (mm)", "hole", hole, "0 makes it a surface pad"),
        ("Angle", "angle", format!("{}", pad.angle), ""),
    ]
}

/// The text fields of the pad's stack that apply to it as it is: a slot needs a hole, a corner a
/// rounded rectangle, and a size inside the board one of its own.
fn stack_fields(pad: &Pad) -> Vec<(&'static str, &'static str, String, &'static str)> {
    const EXPANSION: &str = "How far the opening reaches past the copper; a negative number shrinks it, and rule follows the board rules";
    let expansion = |e: Option<i64>| e.map_or("rule".to_string(), mm_num);
    let mut v = vec![];
    if let PadShape::RoundRect(c) = pad.shape {
        v.push(("Corner (%)", "corner", c.to_string(), "0 is square and 100 has fully round ends"));
    }
    v.push(("Mask exp. (mm)", "mask", expansion(pad.expansion.mask), EXPANSION));
    v.push(("Paste exp. (mm)", "paste", expansion(pad.expansion.paste), EXPANSION));
    if let Some(h) = &pad.hole {
        v.push(("Slot (mm)", "slot", h.slot.map_or("0".to_string(), mm_num), "The length of a slotted hole; 0 is a round hole"));
    }
    v
}

const SHAPES: &[(&str, &str)] = &[("Round", "\"round\""), ("Rectangular", "\"rect\""), ("Octagonal", "\"octagon\""), ("Rounded Rectangle", "\"roundrect\"")];

/// The rows this pad has in the Properties of several: all but its name, which is its own.
pub(super) fn shared_fields(pad: &Pad) -> Vec<Field> {
    let f = |label: &str, prop: &str, ed: Ed, now: String| Field { section: "Pads", label: label.into(), prop: prop.into(), ed, now };
    let shape = match pad.shape {
        PadShape::Round => "round",
        PadShape::Rect => "rect",
        PadShape::Octagon => "octagon",
        PadShape::RoundRect(_) => "roundrect",
    };
    let mut rows: Vec<Field> = fields(pad).into_iter().filter(|r| r.1 != "name").map(|(label, key, now, _)| f(label, key, Ed::Text, now)).collect();
    rows.push(f("Shape", "shape", Ed::Pick(SHAPES), json!(shape).to_string()));
    rows.extend(stack_fields(pad).into_iter().map(|(label, key, now, _)| f(label, key, Ed::Text, now)));
    if let Some(h) = &pad.hole {
        rows.push(f("Plated", "plated", Ed::Check, h.plated.to_string()));
    }
    rows
}

/// The `part.pad.set` fields for `v` typed into field `key`. The half of a size or place that was
/// not typed goes back to the nanometre.
pub(super) fn change(pad: &Pad, key: &str, v: &str) -> Value {
    let v = v.trim();
    let len = || with_unit(v, true);
    let number = || v.parse::<f64>().map_or_else(|_| json!(v), |n| json!(n));
    let side = |s: Option<(PadShape, coppercraft_model::geom::Point)>| s.map_or(pad.size, |s| s.1);
    match key {
        "x" => json!({"at": [len(), pad.at.y]}),
        "y" => json!({"at": [pad.at.x, len()]}),
        "w" => json!({"size": [len(), pad.size.y]}),
        "h" => json!({"size": [pad.size.x, len()]}),
        "mid_w" => json!({"mid_size": [len(), side(pad.mid).y]}),
        "mid_h" => json!({"mid_size": [side(pad.mid).x, len()]}),
        "bottom_w" => json!({"bottom_size": [len(), side(pad.bottom).y]}),
        "bottom_h" => json!({"bottom_size": [side(pad.bottom).x, len()]}),
        "hole" | "slot" => json!({key: len()}),
        "mask" | "paste" => json!({key: if v.is_empty() { "rule".into() } else { len() }}),
        "angle" => json!({"angle": number()}),
        "corner" => json!({"corner": v.parse::<u8>().map_or_else(|_| json!(v), |n| json!(n))}),
        k => json!({k: v}),
    }
}

impl Shell {
    pub(super) fn pe_pad_props(&mut self, ui: &mut Ui, n: &str, pad: &Pad) {
        ui.strong(format!("Pad {n}"));
        let mut set = None;
        egui::Grid::new("pe_pad").num_columns(2).show(ui, |ui| {
            self.pe_pad_fields(ui, n, pad, fields(pad), &mut set);
            ui.label("Shape");
            if let Some(k) = shape_combo(ui, "pe_pad_shape", Some(pad.shape), None) {
                set = Some(json!({"shape": k}));
            }
            ui.end_row();
        });
        ui.add_space(4.0);
        ui.strong("Stack");
        egui::Grid::new("pe_pad_stack").num_columns(2).show(ui, |ui| {
            self.pe_pad_fields(ui, n, pad, stack_fields(pad), &mut set);
            let Some(hole) = &pad.hole else { return };
            let mut plated = hole.plated;
            ui.label("Plated");
            if ui.checkbox(&mut plated, "").on_hover_text("Copper lines the hole and joins the layers").changed() {
                set = Some(json!({"plated": plated}));
            }
            ui.end_row();
            for (label, side, [w, h, size, shape]) in [("Inner layers", pad.mid, ["mid_w", "mid_h", "mid_size", "mid_shape"]), ("Bottom side", pad.bottom, ["bottom_w", "bottom_h", "bottom_size", "bottom_shape"])] {
                ui.label(label);
                if let Some(k) = shape_combo(ui, shape, side.map(|s| s.0), Some("Same as top")) {
                    set = Some(if k.is_empty() { json!({size: [0, 0]}) } else { json!({shape: k}) });
                }
                ui.end_row();
                if let Some((_, z)) = side {
                    self.pe_pad_fields(ui, n, pad, vec![("  Width (mm)", w, mm_num(z.x), ""), ("  Height (mm)", h, mm_num(z.y), "")], &mut set);
                }
            }
        });
        if let Some(mut p) = set {
            p["pad"] = json!(n);
            let new = p["name"].as_str().map(str::to_string);
            if self.pe_run("part.pad.set", p).is_some()
                && let Some(m) = new
            {
                self.pn.pe.sel = vec![PeSel::Pad(m)];
            }
        }
        if ui.button("Delete pad").clicked() {
            self.pe_command("edit.delete");
        }
    }

    fn pe_pad_fields(&mut self, ui: &mut Ui, n: &str, pad: &Pad, fields: Vec<(&str, &str, String, &str)>, set: &mut Option<Value>) {
        for (label, key, now, hint) in fields {
            let r = ui.label(label);
            if !hint.is_empty() {
                r.on_hover_text(hint);
            }
            if let Some(v) = self.pe_field(ui, &format!("pad.{n}.{key}"), &now) {
                *set = Some(change(pad, key, &v));
            }
            ui.end_row();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::pad;
    use super::*;
    use coppercraft_model::geom::pt;

    #[test]
    fn every_stack_field_reaches_the_pad_and_leaves_the_rest_alone() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.pe_open(json!({"part": "HDR-1x02-2.54", "as": "HDR"}));
        let now = |s: &Shell| pad(&s.pe_active().unwrap().0, "1").unwrap().clone();
        let set = |s: &mut Shell, key: &str, v: &str| {
            let mut p = change(&now(s), key, v);
            p["pad"] = json!("1");
            s.pe_run("part.pad.set", p).is_some()
        };
        assert!(s.pe_run("part.pad.set", json!({"pad": "1", "size": [1_712_345, 1_623_457], "shape": "roundrect"})).is_some());
        // Typing one half keeps the other to the nanometre, and a unit may be typed.
        assert!(set(&mut s, "w", "80mil"));
        assert_eq!(now(&s).size, pt(2_032_000, 1_623_457));
        for (key, v) in [("corner", "40"), ("mask", "0.05"), ("paste", "-0.1"), ("slot", "1.5"), ("mid_w", "1.4"), ("mid_h", "1.35"), ("bottom_h", "1.8")] {
            assert!(set(&mut s, key, v), "{key}");
        }
        let p = now(&s);
        assert_eq!(p.shape, PadShape::RoundRect(40));
        assert_eq!((p.expansion.mask, p.expansion.paste), (Some(50_000), Some(-100_000)));
        assert_eq!(p.hole.as_ref().unwrap().slot, Some(1_500_000));
        assert_eq!((p.mid.unwrap().1, p.bottom.unwrap().1), (pt(1_400_000, 1_350_000), pt(2_032_000, 1_800_000)));
        // The fields then show what was set.
        let shown = stack_fields(&p).into_iter().map(|f| (f.1, f.2)).collect::<Vec<_>>();
        assert_eq!(shown, [("corner", "40"), ("mask", "0.05"), ("paste", "-0.1"), ("slot", "1.5")].map(|(k, v)| (k, v.to_string())));
        assert!(set(&mut s, "mask", ""));
        assert_eq!(now(&s).expansion.mask, None);
        // A size too small for the hole is refused and changes nothing.
        let before = now(&s);
        assert!(!set(&mut s, "mid_w", "0.1"));
        assert_eq!(now(&s), before);
    }
}
