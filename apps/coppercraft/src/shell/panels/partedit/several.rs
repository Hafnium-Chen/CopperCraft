//! Properties with several things selected in the symbol and footprint editor: the fields the pins
//! share, or the pads, as a sheet shows them for several objects of one kind (see schprops.rs).

use super::super::schprops::{Ed, Field, MIXED, field_grid, merged};
use super::*;
use coppercraft_parts::Part;

const SIDES: &[(&str, &str)] = &[("Right", "0"), ("Up", "90"), ("Left", "180"), ("Down", "270")];
const PIN_KINDS: &[(&str, &str)] = &[
    ("in", "\"in\""), ("out", "\"out\""), ("bidir", "\"bidir\""), ("power", "\"power\""), ("power_out", "\"power_out\""), ("passive", "\"passive\""),
    ("open_collector", "\"open_collector\""), ("open_emitter", "\"open_emitter\""), ("hiz", "\"hiz\""),
];

/// The rows one pin has. Its number is not among them: two pins cannot share one.
fn pin_fields(p: &sch::Pin) -> Vec<Field> {
    let f = |label: &str, prop: &str, ed: Ed, now: String| Field { section: "Pins", label: label.into(), prop: prop.into(), ed, now };
    let hot = p.hot();
    vec![
        f("Name", "name", Ed::Text, p.name.clone()),
        f("X (mil)", "x", Ed::Len, mil_num(hot.x)),
        f("Y (mil)", "y", Ed::Len, mil_num(hot.y)),
        f("Length (mil)", "length", Ed::Len, mil_num(p.length)),
        f("Type", "type", Ed::Pick(PIN_KINDS), json!(coppercraft_parts::pin_type_name(p.electrical)).to_string()),
        f("Points", "angle", Ed::Pick(SIDES), (p.angle.rem_euclid(360.0) as i64).to_string()),
        f("Show name", "show_name", Ed::Check, (!p.hide_name).to_string()),
        f("Show number", "show_number", Ed::Check, (!p.hide_number).to_string()),
        f("Hidden", "hidden", Ed::Check, p.hidden.to_string()),
    ]
}

impl Shell {
    pub(super) fn pe_several_props(&mut self, ui: &mut Ui, part: &Part) {
        let sel = &self.pn.pe.sel;
        let graphics = sel.iter().filter(|s| matches!(s, PeSel::Shape(_) | PeSel::Item(_))).count();
        ui.strong(format!("{} objects selected", sel.len()));
        if graphics > 0 {
            ui.label(format!("Graphics: {graphics}"));
        }
        let pins = self.pe_selected_pins(part);
        if !pins.is_empty() {
            let rows = merged(pins.iter().map(|(_, _, p)| pin_fields(p)));
            let set = self.pe_shared(ui, format!("pins:{}:{}", pins[0].1, pins.len()), format!("Pins ({})", pins.len()), &rows);
            self.pe_set_pins(part, set);
        }
        let pads = self.pe_selected_pads(part);
        if !pads.is_empty() {
            let rows = merged(pads.iter().map(|p| pad::shared_fields(p)));
            let set = self.pe_shared(ui, format!("pads:{}:{}", pads[0].name, pads.len()), format!("Pads ({})", pads.len()), &rows);
            self.pe_set_pads(part, set);
        }
        ui.add_space(4.0);
        ui.weak("Drag one to move them all.");
        if ui.button("Delete all").clicked() {
            self.pe_command("edit.delete");
        }
    }

    fn pe_shared(&mut self, ui: &mut Ui, key: String, title: String, rows: &[Field]) -> Vec<(String, Value)> {
        ui.add_space(4.0);
        ui.strong(title);
        if rows.iter().any(|r| r.now == MIXED) {
            ui.weak("* they differ; a new value goes to every one");
        }
        field_grid(ui, &mut self.pn.pe.cells, &key, &key, false, rows)
    }

    /// The selected pins of `part`: unit, place in it, and the pin.
    fn pe_selected_pins(&self, part: &Part) -> Vec<(u32, usize, sch::Pin)> {
        self.pn.pe.sel.iter().filter_map(|s| match s {
            PeSel::Pin { part: owner, unit, index, number } if *owner == part.id => {
                unit_symbol(part, *unit).pins.get(*index).filter(|p| p.number == *number).map(|p| (*unit, *index, p.clone()))
            }
            _ => None,
        }).collect()
    }

    fn pe_selected_pads(&self, part: &Part) -> Vec<pcb::Pad> {
        self.pn.pe.sel.iter().filter_map(|s| if let PeSel::Pad(n) = s { super::pad(part, n).cloned() } else { None }).collect()
    }

    /// Give every selected pin the new values, in one undo step.
    pub(super) fn pe_set_pins(&mut self, part: &Part, set: Vec<(String, Value)>) {
        if set.is_empty() {
            return;
        }
        let mut all = json!({});
        let mut pins: Vec<(Point, Value)> = self.pe_selected_pins(part).into_iter().map(|(unit, index, p)| (p.hot(), json!({"pin": p.number, "unit": unit, "index": index}))).collect();
        for (prop, v) in set {
            // One coordinate lines the pins up, and each keeps its other one.
            match prop.as_str() {
                "x" => pins.iter_mut().for_each(|(at, p)| p["at"] = json!([v, at.y])),
                "y" => pins.iter_mut().for_each(|(at, p)| p["at"] = json!([at.x, v])),
                k => all[k] = v,
            }
        }
        all["pins"] = pins.into_iter().map(|p| p.1).collect();
        self.pe_run("part.pins.set", all);
    }

    /// Give every selected pad the new values, in one undo step.
    pub(super) fn pe_set_pads(&mut self, part: &Part, set: Vec<(String, Value)>) {
        if set.is_empty() {
            return;
        }
        let pads: Vec<Value> = self.pe_selected_pads(part).iter().map(|q| {
            let mut row = json!({"pad": q.name});
            for (prop, v) in &set {
                let typed = v.as_str().map_or_else(|| v.to_string(), str::to_string);
                let new = if prop == "plated" { json!({"plated": v}) } else { pad::change(q, prop, &typed) };
                for (k, v) in new.as_object().into_iter().flatten() {
                    row[k] = v.clone();
                }
            }
            row
        }).collect();
        self.pe_run("part.pads.set", json!({"pads": pads}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(s: &Shell) -> Part {
        s.pe_active().unwrap().0
    }

    fn set(k: &str, v: Value) -> Vec<(String, Value)> {
        vec![(k.into(), v)]
    }

    #[test]
    fn selected_pins_change_together_in_one_undo_step_and_show_what_differs() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.dispatch("app.new.library.schematic_library");
        for _ in 0..3 {
            s.dispatch("part.pin_editor.add");
        }
        s.pe_run("part.pin.set", json!({"pin": "2", "length": "300mil", "type": "in"})).unwrap();
        s.dispatch("edit.select.all");
        s.pn.pe.sel.truncate(2);
        let p = part(&s);
        let shown = |s: &Shell, prop: &str| merged(s.pe_selected_pins(&part(s)).iter().map(|q| pin_fields(&q.2))).into_iter().find(|f| f.prop == prop).unwrap().now;
        assert_eq!([shown(&s, "length"), shown(&s, "type"), shown(&s, "angle"), shown(&s, "show_name")], [MIXED, MIXED, "180", "true"]);
        s.pe_set_pins(&p, set("length", json!("100mil")));
        s.pe_set_pins(&p, set("type", json!("power")));
        s.pe_set_pins(&p, set("show_name", json!(false)));
        s.pe_set_pins(&p, set("x", json!("-700mil")));
        let now = part(&s).symbol.pins;
        for (new, old) in now.iter().zip(&p.symbol.pins).take(2) {
            assert_eq!((new.length, new.electrical, new.hide_name, new.hide_number), (100 * MIL, sch::PinType::Power, true, false));
            assert_eq!(new.hot(), pt(-700 * MIL, old.hot().y), "lined up, each on its own row");
        }
        assert_eq!(now[2], p.symbol.pins[2], "a pin that is not selected stays as it is");
        assert_eq!([shown(&s, "length"), shown(&s, "type")], ["100", "\"power\""]);
        for _ in 0..4 {
            s.dispatch("edit.undo");
        }
        assert_eq!(part(&s).symbol, p.symbol, "one undo step for each change");
    }

    #[test]
    fn selected_pads_change_together_and_keep_what_was_not_set() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.dispatch("app.new.library.pcb_library");
        for (x, h) in [(0, "1mm"), (3, "2mm")] {
            s.pe_run("part.pad.add", json!({"at": [x * 1_000_000, 0], "size": ["1mm", h]})).unwrap();
        }
        s.dispatch("edit.select.all");
        let p = part(&s);
        s.pe_set_pads(&p, set("w", json!("0.8")));
        s.pe_set_pads(&p, set("shape", json!("round")));
        let pads = s.pe_selected_pads(&part(&s));
        assert_eq!(pads.iter().map(|q| q.size).collect::<Vec<_>>(), [pt(800_000, 1_000_000), pt(800_000, 2_000_000)]);
        assert!(pads.iter().all(|q| q.shape == pcb::PadShape::Round));
        let rows = merged(pads.iter().map(pad::shared_fields));
        let now = |prop: &str| rows.iter().find(|f| f.prop == prop).map(|f| f.now.as_str());
        assert_eq!((now("w"), now("h"), now("name"), now("slot")), (Some("0.8"), Some(MIXED), None, None));
        s.dispatch("edit.undo");
        s.dispatch("edit.undo");
        assert_eq!(part(&s).footprint, p.footprint);
    }

    /// The Properties panel itself, drawn: a click on Show number sets both pins.
    #[test]
    fn the_properties_panel_sets_every_selected_pin() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.dispatch("app.new.library.schematic_library");
        s.dispatch("part.pin_editor.add");
        s.dispatch("part.pin_editor.add");
        s.dispatch("edit.select.all");
        let ctx = egui::Context::default();
        let click = |s: &mut Shell, events: Vec<egui::Event>| {
            let mut at = None;
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 900.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                s.pe_props(ui);
            });
            out.textures_delta.clear();
            for c in &out.shapes {
                if let egui::Shape::Text(t) = &c.shape && t.galley.text() == "Show number" {
                    at = Some(t.pos + vec2(4.0, 4.0));
                }
            }
            at
        };
        click(&mut s, vec![]);
        let label = click(&mut s, vec![]).expect("the row is there");
        // The box is on the label's row: try along it until it answers.
        for x in (60..200).step_by(6) {
            let pos = pos2(label.x + x as f32, label.y);
            for pressed in [true, false] {
                click(&mut s, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }]);
            }
            if part(&s).symbol.pins[0].hide_number {
                break;
            }
        }
        assert!(part(&s).symbol.pins.iter().all(|p| p.hide_number));
    }
}
