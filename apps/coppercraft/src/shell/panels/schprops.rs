//! Properties of schematic objects, as Altium's Properties panel: one object, or several of the
//! same kind at once. A field the selected objects disagree on shows `*`; setting it sets every
//! one. Each edit is one sch.set_property call over all of them, so it is one undo step.

use super::{cell, len_text};
use crate::shell::Shell;
use coppercraft_engine::Sel;
use coppercraft_model::pcb::TextFont;
use coppercraft_model::sch;
use egui::{Ui, vec2};
use serde_json::{Value, json};

/// How a field is edited.
#[derive(Clone, Copy, PartialEq)]
enum Ed {
    Text,
    Len,
    Check,
    /// A fixed list: (label, value as a JSON literal).
    Pick(&'static [(&'static str, &'static str)]),
    Info,
}

/// One row: its section, label, the sch.set_property name, editor and current value (text for
/// Text, Len and Info, "true"/"false" for Check, the JSON literal for Pick).
#[derive(Clone)]
struct Field {
    section: &'static str,
    label: String,
    prop: String,
    ed: Ed,
    now: String,
}

const MIXED: &str = "*";

const ROTATIONS: &[(&str, &str)] = &[("0 Degrees", "0"), ("90 Degrees", "90"), ("180 Degrees", "180"), ("270 Degrees", "270")];
const PORT_IO: &[(&str, &str)] = &[("Unspecified", "\"unspecified\""), ("Output", "\"output\""), ("Input", "\"input\""), ("Bidirectional", "\"bidirectional\""), ("Off Sheet", "\"off_sheet\"")];
const POWER_STYLES: &[(&str, &str)] = &[
    ("Circle", "\"circle\""),
    ("Arrow", "\"arrow\""),
    ("Bar", "\"bar\""),
    ("Wave", "\"wave\""),
    ("Power Ground", "\"power_ground\""),
    ("Signal Ground", "\"signal_ground\""),
    ("Earth", "\"earth\""),
];
const SIDES: &[(&str, &str)] = &[("Left", "\"left\""), ("Right", "\"right\""), ("Top", "\"top\""), ("Bottom", "\"bottom\"")];
const JUSTIFY: &[(&str, &str)] = &[
    ("Bottom Left", "\"bottom_left\""),
    ("Bottom Centre", "\"bottom_centre\""),
    ("Bottom Right", "\"bottom_right\""),
    ("Middle Left", "\"middle_left\""),
    ("Middle Centre", "\"middle_centre\""),
    ("Middle Right", "\"middle_right\""),
    ("Top Left", "\"top_left\""),
    ("Top Centre", "\"top_centre\""),
    ("Top Right", "\"top_right\""),
];

/// Altium's name for an item kind, as the Properties panel heads it.
pub(in crate::shell) fn kind_title(k: &sch::Kind) -> &'static str {
    match k {
        sch::Kind::Component(_) => "Component",
        sch::Kind::Wire { .. } => "Wire",
        sch::Kind::Bus { .. } => "Bus",
        sch::Kind::BusEntry { .. } => "Bus Entry",
        sch::Kind::Junction { .. } => "Junction",
        sch::Kind::NetLabel(_) => "Net Label",
        sch::Kind::PowerPort(_) => "Power Port",
        sch::Kind::Port(_) => "Port",
        sch::Kind::SheetSymbol(_) => "Sheet Symbol",
        sch::Kind::NoErc { .. } => "Generic No ERC",
        sch::Kind::Text(_) => "Text",
        sch::Kind::Shape(_) => "Drawing",
        sch::Kind::HarnessConnector(_) => "Harness Connector",
        sch::Kind::SignalHarness { .. } => "Signal Harness",
        sch::Kind::TextFrame(f) if f.note => "Note",
        sch::Kind::TextFrame(_) => "Text Frame",
        sch::Kind::ParameterSet(_) => "Parameter Set",
        sch::Kind::CompileMask { .. } => "Compile Mask",
        sch::Kind::Blanket(_) => "Blanket",
    }
}

/// The font of a text-like item, for the font picker.
fn font_of(k: &sch::Kind) -> Option<&TextFont> {
    match k {
        sch::Kind::NetLabel(l) => Some(&l.font),
        sch::Kind::Text(t) => Some(&t.font),
        sch::Kind::TextFrame(f) => Some(&f.font),
        _ => None,
    }
}

fn angle(a: f64) -> String {
    let r = (a.rem_euclid(360.0) * 1000.0).round() / 1000.0;
    format!("{r}")
}

/// A JSON literal for a serde enum value (`"input"`).
fn lit(v: Value) -> String {
    v.to_string()
}

/// The rows for one item, in Altium's order.
fn fields(item: &sch::Item, mm: bool) -> Vec<Field> {
    let len = |v: i64| len_text(v, mm);
    let mut out = vec![];
    let mut f = |section: &'static str, label: &str, prop: &str, ed: Ed, now: String| out.push(Field { section, label: label.into(), prop: prop.into(), ed, now });
    let g = "General";
    let at = coppercraft_engine::commands::sch_anchor(item);
    let located = !matches!(item.kind, sch::Kind::Wire { .. } | sch::Kind::Bus { .. } | sch::Kind::CompileMask { .. } | sch::Kind::Blanket(_));
    let mut turn: Option<(String, &str)> = None;
    match &item.kind {
        sch::Kind::Component(c) => {
            f(g, "Designator", "designator", Ed::Text, c.designator.clone());
            f(g, "Value", "value", Ed::Text, coppercraft_model::param(&c.params, "Value").unwrap_or_default().to_string());
            f(g, "Description", "description", Ed::Text, c.description.clone());
            f(g, "Footprint", "footprint", Ed::Text, c.footprints.first().cloned().unwrap_or_default());
            if c.part_count > 1 {
                f(g, "Part", "", Ed::Info, format!("{} of {}", c.part, c.part_count));
            }
            f(g, "Library Reference", "", Ed::Info, c.lib_ref.clone());
            turn = Some((angle(c.placement.rotation), "rotation"));
        }
        sch::Kind::Wire { points } | sch::Kind::Bus { points } | sch::Kind::SignalHarness { points, .. } => {
            if let sch::Kind::SignalHarness { name, .. } = &item.kind {
                f(g, "Name", "name", Ed::Text, name.clone());
            }
            let length: f64 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
            f(g, "Vertices", "", Ed::Info, points.len().to_string());
            f(g, "Length", "", Ed::Info, len(length.round() as i64));
        }
        sch::Kind::NetLabel(l) => {
            f(g, "Net Name", "text", Ed::Text, l.text.clone());
            turn = Some((angle(l.angle), "angle"));
        }
        sch::Kind::PowerPort(p) => {
            f(g, "Net", "net", Ed::Text, p.net.clone());
            f(g, "Style", "style", Ed::Pick(POWER_STYLES), lit(json!(p.style)));
            f(g, "Show Net Name", "show_net", Ed::Check, p.show_net.to_string());
            turn = Some((angle(p.angle), "angle"));
        }
        sch::Kind::Port(p) => {
            f(g, "Name", "name", Ed::Text, p.name.clone());
            f(g, "I/O Type", "io", Ed::Pick(PORT_IO), lit(json!(p.io)));
            f(g, "Width", "width", Ed::Len, len(p.width));
            f(g, "Height", "height", Ed::Len, len(p.height));
            f(g, "Vertical", "vertical", Ed::Check, p.vertical.to_string());
        }
        sch::Kind::SheetSymbol(x) => {
            f(g, "Designator", "name", Ed::Text, x.name.clone());
            f(g, "File Name", "file", Ed::Text, x.file.clone());
            f(g, "Width", "width", Ed::Len, len(x.size.x));
            f(g, "Height", "height", Ed::Len, len(x.size.y));
            f(g, "Sheet Entries", "", Ed::Info, x.entries.len().to_string());
        }
        sch::Kind::HarnessConnector(x) => {
            f(g, "Harness Type", "type", Ed::Text, x.type_name.clone());
            f(g, "Side", "side", Ed::Pick(SIDES), lit(json!(x.side)));
            f(g, "Width", "width", Ed::Len, len(x.size.x));
            f(g, "Height", "height", Ed::Len, len(x.size.y));
            f(g, "Entries", "", Ed::Info, x.entries.len().to_string());
        }
        sch::Kind::Text(t) => {
            f(g, "Text", "text", Ed::Text, t.text.clone());
            f(g, "Size", "size", Ed::Len, len(t.size));
            f(g, "Justification", "justify", Ed::Pick(JUSTIFY), lit(json!(t.justify)));
            turn = Some((angle(t.angle), "angle"));
        }
        sch::Kind::TextFrame(t) => {
            f(g, "Text", "text", Ed::Text, t.text.clone());
            f(g, "Size", "size", Ed::Len, len(t.size));
            if t.note {
                f(g, "Author", "author", Ed::Text, t.author.clone());
            }
            f("Text Frame", "Show Border", "border", Ed::Check, t.border.to_string());
            f("Text Frame", "Fill", "fill", Ed::Check, t.fill.to_string());
            f("Text Frame", "Note", "note", Ed::Check, t.note.to_string());
        }
        sch::Kind::ParameterSet(p) => {
            f(g, "Name", "name", Ed::Text, p.name.clone());
            for q in &p.params {
                f("Parameters", &q.name, &q.name, Ed::Text, q.value.clone());
            }
            turn = Some((angle(p.angle), "angle"));
        }
        sch::Kind::Blanket(b) => {
            f(g, "Name", "name", Ed::Text, b.name.clone());
            for q in &b.params {
                f("Parameters", &q.name, &q.name, Ed::Text, q.value.clone());
            }
        }
        sch::Kind::Shape(sh) => {
            let (width, filled) = match sh {
                sch::Shape::Line { width, .. } | sch::Shape::Polyline { width, .. } | sch::Shape::Arc { width, .. } | sch::Shape::Bezier { width, .. } => (Some(*width), None),
                sch::Shape::Polygon { width, filled, .. } | sch::Shape::Rect { width, filled, .. } | sch::Shape::RoundRect { width, filled, .. } | sch::Shape::Ellipse { width, filled, .. } => (Some(*width), Some(*filled)),
                #[allow(unreachable_patterns)]
                _ => (None, None),
            };
            if let Some(w) = width {
                f(g, "Line Width", "width", Ed::Len, len(w));
            }
            if let Some(v) = filled {
                f(g, "Filled", "filled", Ed::Check, v.to_string());
            }
        }
        sch::Kind::BusEntry { .. } | sch::Kind::Junction { .. } | sch::Kind::NoErc { .. } | sch::Kind::CompileMask { .. } => {}
    }
    if located {
        f("Location", "X", "x", Ed::Len, len(at.x));
        f("Location", "Y", "y", Ed::Len, len(at.y));
    }
    if let Some((now, prop)) = turn {
        f("Location", "Rotation", prop, Ed::Pick(ROTATIONS), now);
    }
    if let sch::Kind::Component(c) = &item.kind {
        f("Location", "Mirrored", "mirror", Ed::Check, c.placement.mirror.to_string());
    }
    out
}

/// The rows the selected items share; a value they disagree on becomes `*`.
fn shared(items: &[&sch::Item], mm: bool) -> Vec<Field> {
    let mut rows = fields(items[0], mm);
    for other in &items[1..] {
        let theirs = fields(other, mm);
        rows.retain_mut(|r| match theirs.iter().find(|t| t.section == r.section && t.label == r.label && t.prop == r.prop) {
            Some(t) => {
                if t.now != r.now {
                    r.now = MIXED.into();
                }
                true
            }
            None => false,
        });
    }
    rows
}

impl Shell {
    /// The Properties panel for schematic items `ids` on `sheet`. Items of different kinds show
    /// how many of each are selected.
    pub(in crate::shell) fn pn_sch_props(&mut self, ui: &mut Ui, sheet: usize, ids: &[u64]) {
        let Some(sh) = self.session.project.sheets.get(sheet) else { return };
        let items: Vec<&sch::Item> = ids.iter().filter_map(|id| sh.items.iter().find(|i| i.id.0 == *id)).collect();
        if items.is_empty() {
            ui.weak("Nothing selected");
            return;
        }
        let title = kind_title(&items[0].kind);
        if items.iter().any(|i| kind_title(&i.kind) != title) {
            let mut kinds: Vec<(&str, usize)> = vec![];
            for i in &items {
                let k = kind_title(&i.kind);
                match kinds.iter_mut().find(|e| e.0 == k) {
                    Some(e) => e.1 += 1,
                    None => kinds.push((k, 1)),
                }
            }
            ui.strong(format!("{} objects", items.len()));
            for (k, n) in kinds {
                ui.label(format!("{n} {k}"));
            }
            ui.weak("Select objects of one kind to edit them together (Find Similar Objects, Shift+F)");
            return;
        }
        let rows = shared(&items, self.units_mm);
        let font = font_of(&items[0].kind).cloned();
        let ids: Vec<u64> = items.iter().map(|i| i.id.0).collect();
        let key = format!("sch:{sheet}:{}:{}", ids[0], ids.len());
        let mm = self.units_mm;
        let mut set: Vec<(String, Value)> = vec![];
        ui.strong(if ids.len() > 1 { format!("{title} ({} selected)", ids.len()) } else { title.to_string() });
        let cells = &mut self.pn.cells;
        let mut section = "";
        let mut font_done = font.is_none();
        let mut grid_rows: Vec<Vec<Field>> = vec![];
        for r in rows {
            if r.section != section || grid_rows.is_empty() {
                section = r.section;
                grid_rows.push(vec![]);
            }
            grid_rows.last_mut().unwrap().push(r);
        }
        for (n, rows) in grid_rows.iter().enumerate() {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(rows[0].section).strong());
            egui::Grid::new(format!("pn_sch_{n}")).num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
                for r in rows {
                    ui.label(&r.label);
                    match r.ed {
                        Ed::Info => {
                            ui.label(&r.now);
                        }
                        Ed::Text | Ed::Len => {
                            if let Some(t) = cell(ui, cells, format!("{key}:{}", r.prop), &r.now, 170.0) {
                                if t != MIXED {
                                    set.push((r.prop.clone(), json!(if r.ed == Ed::Len { with_unit(&t, mm) } else { t })));
                                }
                            }
                        }
                        Ed::Check => {
                            let mut on = r.now == "true";
                            let c = ui.checkbox(&mut on, if r.now == MIXED { MIXED } else { "" });
                            if c.changed() {
                                set.push((r.prop.clone(), json!(on)));
                            }
                        }
                        Ed::Pick(opts) => {
                            let shown = opts.iter().find(|o| o.1 == r.now).map_or(r.now.as_str(), |o| o.0);
                            egui::ComboBox::from_id_salt(format!("{key}:{}", r.prop)).width(160.0).selected_text(shown).show_ui(ui, |ui| {
                                for (label, v) in opts.iter() {
                                    if ui.selectable_label(*v == r.now, *label).clicked() && *v != r.now {
                                        set.push((r.prop.clone(), serde_json::from_str(v).unwrap_or(Value::Null)));
                                    }
                                }
                            });
                        }
                    }
                    ui.end_row();
                }
            });
            // The font picker sits under General, as Altium's Font row.
            if !font_done && rows[0].section == "General" {
                font_done = true;
                if let Some(f) = super::super::font_pick::picker_as(ui, "sch_text_font", font.as_ref().unwrap(), "Default", "The schematic's own font on screen, stroke letters in PDF") {
                    set.push(("props".into(), Value::Object(super::super::font_pick::params(&f, ""))));
                }
            }
        }
        if !set.is_empty() {
            let mut props = serde_json::Map::new();
            for (name, v) in set {
                match v {
                    Value::Object(m) if name == "props" => props.extend(m),
                    v => {
                        props.insert(name, v);
                    }
                }
            }
            self.engine("sch.set_property", json!({"sheet": sheet, "ids": ids, "props": props}));
        }
        if let [Sel::Sheet { sheet, id }] = self.session.selection.as_slice()
            && matches!(items_kind(&self.session.project, *sheet, *id), Some("Component"))
        {
            let (sheet, id) = (*sheet, *id);
            self.pn_sch_params(ui, sheet, id);
        }
    }
}

fn items_kind(p: &coppercraft_model::Project, sheet: usize, id: u64) -> Option<&'static str> {
    p.sheets.get(sheet)?.items.iter().find(|i| i.id.0 == id).map(|i| kind_title(&i.kind))
}

/// A typed length: a bare number takes the panel's unit.
fn with_unit(t: &str, mm: bool) -> String {
    let t = t.trim();
    if t.parse::<f64>().is_ok() { format!("{t}{}", if mm { "mm" } else { "mil" }) } else { t.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_model::Id;
    use coppercraft_model::geom::{mil, pt};

    fn label(id: u64, x: f64, text: &str) -> sch::Item {
        sch::Item { id: Id(id), origin: None, kind: sch::Kind::NetLabel(sch::Label { at: pt(mil(x), mil(100.0)), text: text.into(), angle: 0.0, size: 0, font: TextFont::Stroke }) }
    }

    #[test]
    fn shared_fields_mark_what_differs() {
        let (a, b) = (label(1, 100.0, "SDA"), label(2, 200.0, "SDA"));
        let rows = shared(&[&a, &b], false);
        let get = |l: &str| rows.iter().find(|r| r.label == l).unwrap().now.clone();
        assert_eq!(get("Net Name"), "SDA");
        assert_eq!(get("X"), MIXED);
        assert_eq!(get("Y"), "100mil");
        assert_eq!(get("Rotation"), "0");
        assert_eq!(with_unit("2.5", true), "2.5mm");
        assert_eq!(with_unit("100mil", true), "100mil");
    }
}
