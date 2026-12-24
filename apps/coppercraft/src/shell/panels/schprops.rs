//! Properties of schematic objects, as Altium's Properties panel: one object, or several of the
//! same kind at once. A field the selected objects disagree on shows `*`; setting it sets every
//! one. Each edit is one sch.set_property call over all of them, so it is one undo step.

use super::{cell, cell_lines, len_text, with_unit};
use crate::shell::Shell;
use coppercraft_engine::Sel;
use coppercraft_model::pcb::TextFont;
use coppercraft_model::sch;
use egui::{Ui, vec2};
use serde_json::{Value, json};

/// How a field is edited.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Ed {
    Text,
    /// Text of several lines: Enter starts a new line, clicking away commits.
    Lines,
    Len,
    Check,
    /// A fixed list: (label, value as a JSON literal).
    Pick(&'static [(&'static str, &'static str)]),
    Info,
}

/// One row: its section, label, the sch.set_property name, editor and current value (text for
/// Text, Len and Info, "true"/"false" for Check, the JSON literal for Pick).
#[derive(Clone)]
pub(super) struct Field {
    pub section: &'static str,
    pub label: String,
    pub prop: String,
    pub ed: Ed,
    pub now: String,
}

pub(super) const MIXED: &str = "*";

const ROTATIONS: &[(&str, &str)] = &[("0 Degrees", "0"), ("90 Degrees", "90"), ("180 Degrees", "180"), ("270 Degrees", "270")];
const PORT_STYLE: &[(&str, &str)] = &[("Automatic", "\"auto\""), ("None", "\"none\""), ("Left", "\"left\""), ("Right", "\"right\""), ("Left & Right", "\"left_right\"")];
const PORT_ALIGN: &[(&str, &str)] = &[("Left", "\"left\""), ("Center", "\"center\""), ("Right", "\"right\"")];
const PORT_IO: &[(&str, &str)] = &[("Unspecified", "\"unspecified\""), ("Output", "\"output\""), ("Input", "\"input\""), ("Bidirectional", "\"bidirectional\""), ("Off Sheet", "\"off_sheet\"")];
const POWER_STYLES: &[(&str, &str)] = &[
    ("Circle", "\"circle\""),
    ("Arrow", "\"arrow\""),
    ("Bar", "\"bar\""),
    ("Wave", "\"wave\""),
    ("Power Ground", "\"power_ground\""),
    ("Signal Ground", "\"signal_ground\""),
    ("Earth", "\"earth\""),
    ("GOST Arrow (approximate)", "\"gost_arrow\""),
    ("GOST Power Ground (approximate)", "\"gost_power_ground\""),
    ("GOST Earth (approximate)", "\"gost_earth\""),
    ("GOST Bar (approximate)", "\"gost_bar\""),
];
const PART_TYPES: &[(&str, &str)] = &[
    ("Standard", "\"Standard\""),
    ("Mechanical", "\"Mechanical\""),
    ("Graphical", "\"Graphical\""),
    ("Net Tie (in BOM)", "\"Net Tie (in BOM)\""),
    ("Net Tie", "\"Net Tie\""),
    ("Standard (No BOM)", "\"Standard (No BOM)\""),
    ("Jumper", "\"Jumper\""),
];
const LINE_WIDTHS: &[(&str, &str)] = &[("Smallest", "\"Smallest\""), ("Small", "\"Small\""), ("Medium", "\"Medium\""), ("Large", "\"Large\"")];
const FRAME_ALIGN: &[(&str, &str)] = &[("Left", "\"left\""), ("Centre", "\"centre\""), ("Right", "\"right\"")];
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

/// A Justification list for a tool's options.
pub(in crate::shell) fn justify_pick(ui: &mut Ui, id: &str, now: &mut sch::Justify) {
    let at = |j: sch::Justify| JUSTIFY.iter().find(|o| o.1 == lit(json!(j))).map_or("", |o| o.0);
    egui::ComboBox::from_id_salt(id).selected_text(at(*now)).show_ui(ui, |ui| {
        for (label, v) in JUSTIFY {
            if let Ok(j) = serde_json::from_str(v) {
                ui.selectable_value(now, j, *label);
            }
        }
    });
}

/// The font of a text-like item, for the font picker.
fn font_of(k: &sch::Kind) -> Option<&TextFont> {
    match k {
        sch::Kind::NetLabel(l) => Some(&l.font),
        sch::Kind::PowerPort(p) => Some(&p.font.face),
        sch::Kind::Port(p) => Some(&p.font.face),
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

/// A colour as the panel shows it: #RRGGBB, or empty for the usual one.
fn hex(c: Option<u32>) -> String {
    c.map_or(String::new(), |c| format!("#{c:06X}"))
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
            f(g, "Design Item ID", "design_item_id", Ed::Text, c.design_item_id().to_string());
            f(g, "Type", "type", Ed::Pick(PART_TYPES), lit(json!(c.attrs.kind.label())));
            f(g, "Locked", "locked", Ed::Check, c.attrs.locked.to_string());
            turn = Some((angle(c.placement.rotation), "rotation"));
        }
        sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } | sch::Kind::SignalHarness { points, .. } => {
            if let sch::Kind::SignalHarness { name, .. } = &item.kind {
                f(g, "Name", "name", Ed::Text, name.clone());
            }
            if let sch::Kind::Wire { style, .. } | sch::Kind::Bus { style, .. } = &item.kind {
                let default = if matches!(item.kind, sch::Kind::Bus { .. }) { sch::LineWidth::Large } else { sch::LineWidth::Small };
                f(g, "Width", "width", Ed::Pick(LINE_WIDTHS), lit(json!(style.width.unwrap_or(default).label())));
                f(g, "Colour", "colour", Ed::Text, hex(style.color));
            }
            let length: f64 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
            f(g, "Vertices", "", Ed::Info, points.len().to_string());
            f(g, "Length", "", Ed::Info, len(length.round() as i64));
        }
        sch::Kind::NetLabel(l) => {
            f(g, "Net Name", "text", Ed::Text, l.text.clone());
            f(g, "Colour", "colour", Ed::Text, hex(item.style.color));
            f(g, "Justification", "justify", Ed::Pick(JUSTIFY), lit(json!(l.justify)));
            turn = Some((angle(l.angle), "angle"));
        }
        sch::Kind::PowerPort(p) => {
            f(g, "Net", "net", Ed::Text, p.net.clone());
            f(g, "Style", "style", Ed::Pick(POWER_STYLES), lit(json!(p.style)));
            f(g, "Show Net Name", "show_net", Ed::Check, p.show_net.to_string());
            f(g, "Font Size", "font_size", Ed::Len, len(p.font.height()));
            f(g, "Colour", "colour", Ed::Text, hex(item.style.color));
            turn = Some((angle(p.angle), "angle"));
        }
        sch::Kind::Port(p) => {
            f(g, "Name", "name", Ed::Text, p.name.clone());
            f(g, "I/O Type", "io", Ed::Pick(PORT_IO), lit(json!(p.io)));
            f(g, "Width", "width", Ed::Len, len(p.width));
            f(g, "Height", "height", Ed::Len, len(p.height));
            f(g, "Vertical", "vertical", Ed::Check, p.vertical.to_string());
            f(g, "Style", "style", Ed::Pick(PORT_STYLE), lit(json!(p.style)));
            f(g, "Alignment", "align", Ed::Pick(PORT_ALIGN), lit(json!(p.align)));
            f(g, "Font Size", "font_size", Ed::Len, len(p.font.height()));
            f(g, "Border Colour", "border_colour", Ed::Text, hex(item.style.color));
            f(g, "Fill Colour", "fill_colour", Ed::Text, hex(item.style.fill));
            f(g, "Text Colour", "text_colour", Ed::Text, hex(p.text_color));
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
            f(g, "Text", "text", Ed::Lines, t.text.clone());
            f(g, "Size", "size", Ed::Len, len(t.size));
            if t.note {
                f(g, "Author", "author", Ed::Text, t.author.clone());
            }
            f(g, "Alignment", "align", Ed::Pick(FRAME_ALIGN), lit(json!(t.style.align)));
            f(g, "Underline", "underline", Ed::Check, t.style.underline.to_string());
            f(g, "Word Wrap", "word_wrap", Ed::Check, (!t.style.no_wrap).to_string());
            f("Text Frame", "Show Border", "border", Ed::Check, t.border.to_string());
            f("Text Frame", "Border Width", "border_width", Ed::Pick(LINE_WIDTHS), lit(json!(t.style.border_width.unwrap_or(sch::LineWidth::Small).label())));
            f("Text Frame", "Clip To Area", "clip", Ed::Check, t.style.clip.to_string());
            f("Text Frame", "Border Colour", "border_color", Ed::Text, t.style.border_color.map_or(String::new(), |c| format!("#{c:06X}")));
            f("Text Frame", "Fill", "fill", Ed::Check, t.fill.to_string());
            f("Text Frame", "Fill Colour", "fill_color", Ed::Text, t.style.fill_color.map_or(String::new(), |c| format!("#{c:06X}")));
            f("Text Frame", "Note", "note", Ed::Check, t.note.to_string());
            if t.note {
                f("Text Frame", "Collapsed", "collapsed", Ed::Check, t.style.collapsed.to_string());
            }
            f("Corners", "X1", "x1", Ed::Len, len(t.a.x));
            f("Corners", "Y1", "y1", Ed::Len, len(t.a.y));
            f("Corners", "X2", "x2", Ed::Len, len(t.b.x));
            f("Corners", "Y2", "y2", Ed::Len, len(t.b.y));
        }
        sch::Kind::Image(m) => {
            f("Image", "Keep Aspect", "keep_aspect", Ed::Check, m.keep_aspect.to_string());
            f("Image", "Show Border", "border", Ed::Check, m.border.to_string());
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
        sch::Kind::NoErc { violation, .. } => {
            let rule = violation.as_deref().map_or("Every violation here".to_string(), |kinds| {
                let label = |kind| coppercraft_engine::commands::NO_ERC_RULES.iter().find(|(id, _)| *id == kind).map_or(kind, |(_, label)| *label);
                kinds.split(',').map(|k| label(k.trim())).collect::<Vec<_>>().join(", ")
            });
            f(g, "Violation", "violation", Ed::Info, rule);
        }
        sch::Kind::BusEntry { .. } | sch::Kind::Junction { .. } | sch::Kind::CompileMask { .. } => {}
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
    merged(items.iter().map(|i| fields(i, mm)))
}

/// The rows every object has, from each one's own; a value they disagree on becomes `*`.
pub(super) fn merged(mut each: impl Iterator<Item = Vec<Field>>) -> Vec<Field> {
    let mut rows = each.next().unwrap_or_default();
    for theirs in each {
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

/// Draw rows as label and editor, and return what was set. `id` names the grid and `key` the
/// objects, so a half-typed value stays with them; bare lengths are mm or mil.
pub(super) fn field_grid(ui: &mut Ui, cells: &mut std::collections::HashMap<String, String>, id: &str, key: &str, mm: bool, rows: &[Field]) -> Vec<(String, Value)> {
    let mut set = vec![];
    egui::Grid::new(id).num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
        for r in rows {
            ui.label(&r.label);
            match r.ed {
                Ed::Info => {
                    ui.label(&r.now);
                }
                Ed::Text | Ed::Lines | Ed::Len => {
                    let edit = if r.ed == Ed::Lines { cell_lines } else { cell };
                    if let Some(t) = edit(ui, cells, format!("{key}:{}", r.prop), &r.now, 170.0).filter(|t| t != MIXED) {
                        set.push((r.prop.clone(), json!(if r.ed == Ed::Len { with_unit(&t, mm) } else { t })));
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
    set
}

impl Shell {
    pub(in crate::shell) fn pn_sheet_entry_props(&mut self, ui: &mut Ui) -> bool {
        let Some((sheet, symbol, index, _, entry)) = self.selected_sheet_entry() else { return false };
        let (name, old_io) = (entry.name.clone(), entry.io);
        let choices = [
            ("Unspecified", sch::PortIo::Unspecified), ("Input", sch::PortIo::Input),
            ("Output", sch::PortIo::Output), ("Bidirectional", sch::PortIo::Bidirectional),
        ];
        let mut io = old_io;
        let mut new_name = None;
        ui.strong("Sheet Entry");
        let key = ("sheet_entry", sheet, symbol, index);
        egui::Grid::new(key).num_columns(2).show(ui, |ui| {
            ui.label("Name");
            new_name = cell(ui, &mut self.pn.cells, format!("{key:?}:name"), &name, 170.0);
            ui.end_row();
            ui.label("I/O Type");
            let label = choices.iter().find(|(_, value)| *value == io).map_or("Off Sheet", |(label, _)| *label);
            egui::ComboBox::from_id_salt(key).selected_text(label).show_ui(ui, |ui| {
                for (label, value) in choices {
                    ui.selectable_value(&mut io, value, label);
                }
            });
            ui.end_row();
        });
        if new_name.is_some() || io != old_io {
            self.update_selected_sheet_entry(new_name, (io != old_io).then_some(io));
        }
        true
    }

    /// The Properties panel for schematic items. Mixed kinds show their selection counts.
    pub(in crate::shell) fn pn_sch_props(&mut self, ui: &mut Ui, selection: &[Sel]) {
        let selected: Vec<(Sel, &sch::Item)> = selection.iter().filter_map(|&target| {
            let Sel::Sheet { sheet, id } = target else { return None };
            let item = self.session.project.sheets.get(sheet)?.items.iter().find(|i| i.id.0 == id).map(|i| &**i)?;
            Some((target, item))
        }).collect();
        let items: Vec<&sch::Item> = selected.iter().map(|&(_, item)| item).collect();
        if items.is_empty() {
            ui.weak("Nothing selected");
            return;
        }
        let title = items[0].kind.title();
        if items.iter().any(|i| i.kind.title() != title) {
            let mut kinds: Vec<(&str, usize)> = vec![];
            for i in &items {
                let k = i.kind.title();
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
        let font_mixed = items.iter().any(|item| font_of(&item.kind) != font.as_ref());
        let targets: Vec<Sel> = selected.iter().map(|&(target, _)| target).collect();
        let key = format!("sch:{:?}:{}", targets[0], targets.len());
        let mm = self.units_mm;
        let mut set: Vec<(String, Value)> = vec![];
        ui.strong(if targets.len() > 1 { format!("{title} ({} selected)", targets.len()) } else { title.to_string() });
        if title == "Component" {
            self.replace_button(ui);
        }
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
            set.extend(field_grid(ui, cells, &format!("pn_sch_{n}"), &key, mm, rows));
            // The font picker sits under General, as Altium's Font row.
            if !font_done && rows[0].section == "General" {
                font_done = true;
                if let Some(f) = super::super::font_pick::picker_mixed(ui, "sch_text_font", font.as_ref().unwrap(), "Default", "The schematic's own font on screen, stroke letters in PDF", font_mixed) {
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
            self.engine("sch.set_property", json!({"items": targets, "props": props}));
        }
        if let [Sel::Sheet { sheet, id }] = targets.as_slice() {
            self.pn_sch_net(ui, *sheet, *id);
            self.cover_props(ui, *sheet);
        }
        if let [Sel::Sheet { sheet, id }] = self.session.selection.as_slice()
            && matches!(items_kind(&self.session.project, *sheet, *id), Some("Component"))
        {
            let (sheet, id) = (*sheet, *id);
            self.pn_sch_params(ui, sheet, id);
            self.pn_sch_pins(ui, sheet, id);
        }
    }

    /// Altium's Pins tab: every pin of the selected part with its number, name and electrical type.
    fn pn_sch_pins(&mut self, ui: &mut Ui, sheet: usize, id: u64) {
        let Some(c) = self.session.project.sheets.get(sheet).and_then(|s| s.items.iter().find(|i| i.id.0 == id)).and_then(|i| match &i.kind {
            sch::Kind::Component(c) => Some(c),
            _ => None,
        }) else { return };
        let pins: Vec<&sch::Pin> = c.symbol.pins.iter().filter(|p| p.part == 0 || p.part == c.part).collect();
        let mut hide = None;
        ui.add_space(4.0);
        egui::CollapsingHeader::new(egui::RichText::new(format!("Pins ({})", pins.len())).strong()).id_salt(("sch_pins", sheet, id)).default_open(true).show(ui, |ui| {
            egui::Grid::new(("sch_pins_grid", sheet, id)).num_columns(4).spacing(vec2(10.0, 2.0)).show(ui, |ui| {
                ui.weak("Pin");
                ui.weak("Name");
                ui.weak("Type");
                ui.weak("Hidden");
                ui.end_row();
                for p in pins {
                    ui.label(&p.number);
                    ui.label(&p.name);
                    ui.label(format!("{:?}", p.electrical));
                    let mut hidden = p.hidden;
                    if ui.checkbox(&mut hidden, "").on_hover_text("Do not draw this pin. It still connects, and still counts in checks").changed() {
                        hide = Some(json!({"sheet": sheet, "id": id, "pin": p.number, "hidden": hidden}));
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(v) = hide {
            self.engine("sch.component.set_pin", v);
        }
    }
}

fn items_kind(p: &coppercraft_model::Project, sheet: usize, id: u64) -> Option<&'static str> {
    p.sheets.get(sheet)?.items.iter().find(|i| i.id.0 == id).map(|i| i.kind.title())
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_model::Id;
    use coppercraft_model::geom::{mil, pt};

    fn label(id: u64, x: f64, text: &str) -> sch::Item {
        sch::Item { id: Id(id), origin: None, style: Default::default(), kind: sch::Kind::NetLabel(sch::Label { at: pt(mil(x), mil(100.0)), text: text.into(), angle: 0.0, size: 0, justify: Default::default(), font: TextFont::Stroke }) }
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
    }

    #[test]
    fn a_part_placed_at_2700mil_says_2700mil_and_new_rows_show_their_values() {
        let mut s = coppercraft_engine::session();
        s.run("sch.sheet.add", json!({"name": "S"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2700mil", "1300mil"], "designator": "R1"})).unwrap();
        let port = s.run("sch.place.port", json!({"sheet": 0, "at": ["1000mil", "1000mil"], "name": "A"})).unwrap()["id"].clone();
        s.run("sch.set_property", json!({"sheet": 0, "id": port, "name": "text_color", "value": "#112233"})).unwrap();
        let get = |i: &sch::Item, l: &str| shared(&[i], false).iter().find(|r| r.label == l).unwrap_or_else(|| panic!("no {l} row")).now.clone();
        let items = &s.project.sheets[0].items;
        assert_eq!((get(&items[0], "X"), get(&items[0], "Y")), ("2700mil".into(), "1300mil".into()));
        assert_eq!(get(&items[1], "Text Colour"), "#112233");
        let mut l = label(1, 0.0, "SDA");
        if let sch::Kind::NetLabel(l) = &mut l.kind {
            l.justify = sch::Justify::TopRight;
        }
        assert_eq!(get(&l, "Justification"), "\"top_right\"");
    }
}
