//! Design > Rules (D,R): the PCB Rules and Constraints Editor. A tree of categories, rule kinds
//! and rules on the left; the selected rule's name, scope queries (checked as you type) and
//! constraints on the right; priorities below. The dialog edits a copy; Apply and OK send it to
//! the board with `rules.replace` (one undo step), and Import / Export use `rules.import` /
//! `rules.export`.

use super::Shell;
use coppercraft_model::pcb::{Rule, RuleKind};
use coppercraft_model::rules::{Category, Query, RuleSet, SiKind, format_length, parse_length};
use egui::{Color32, RichText, Ui, vec2};
use serde_json::json;
use std::collections::HashMap;

#[derive(Default)]
pub struct RulesEditor {
    pub open: bool,
    board: usize,
    /// The board's rules when the dialog opened or last applied.
    base: Vec<Rule>,
    /// The copy being edited.
    draft: Vec<Rule>,
    sel: Sel,
    /// Text typed into the length fields of the selected rule, by key.
    bufs: HashMap<String, String>,
    status: Option<(bool, String)>,
}

#[derive(Default, Clone, PartialEq)]
enum Sel {
    #[default]
    None,
    Kind(RuleKind),
    Rule(usize),
}

enum Action {
    Apply { close: bool },
    Cancel,
    Import,
    Export,
}

const CATEGORIES: &[(Category, &str)] = &[
    (Category::Electrical, "Electrical"),
    (Category::Routing, "Routing"),
    (Category::Smt, "SMT"),
    (Category::Mask, "Mask"),
    (Category::Plane, "Plane"),
    (Category::Testpoint, "Testpoint"),
    (Category::Manufacturing, "Manufacturing"),
    (Category::HighSpeed, "High Speed"),
    (Category::Placement, "Placement"),
    (Category::SignalIntegrity, "Signal Integrity"),
    (Category::Other, "Other"),
];

/// One constraint field.
enum F {
    Len(&'static str, &'static str),
    Choice(&'static str, &'static str, &'static [&'static str]),
    Bool(&'static str, &'static str),
}

/// The constraint editor for the kinds that have one; the rest get the key/value grid.
fn fields(k: &RuleKind) -> Option<Vec<F>> {
    use F::*;
    use RuleKind as K;
    Some(match k {
        K::Clearance => vec![Choice("NETSCOPE", "Applies to", &["DifferentNets", "SameNet", "AnyNet"]), Len("GAP", "Minimum clearance")],
        K::ShortCircuit => vec![Bool("ALLOWED", "Allow short circuit")],
        K::ModifiedPolygon => vec![Bool("ALLOWMODIFIED", "Allow modified polygons"), Bool("ALLOWSHELVED", "Allow shelved polygons")],
        K::Width => vec![Len("MINLIMIT", "Min width"), Len("PREFEREDWIDTH", "Preferred width"), Len("MAXLIMIT", "Max width")],
        K::RoutingVias => vec![
            Len("MINWIDTH", "Via diameter min"),
            Len("WIDTH", "Via diameter preferred"),
            Len("MAXWIDTH", "Via diameter max"),
            Len("MINHOLEWIDTH", "Via hole min"),
            Len("HOLEWIDTH", "Via hole preferred"),
            Len("MAXHOLEWIDTH", "Via hole max"),
        ],
        K::HoleSize => vec![Len("MINLIMIT", "Min hole size"), Len("MAXLIMIT", "Max hole size")],
        K::MinimumAnnularRing => vec![Len("MINIMUMRING", "Minimum annular ring (x - y)")],
        K::BoardOutlineClearance => vec![Len("GAP", "Clearance to the board outline")],
        K::PolygonConnect => vec![
            Choice("CONNECTSTYLE", "Connect style", &["Relief", "Direct", "NoConnect"]),
            Choice("RELIEFENTRIES", "Conductors", &["2", "4"]),
            Len("RELIEFCONDUCTORWIDTH", "Conductor width"),
            Len("AIRGAPWIDTH", "Air gap width"),
        ],
        K::SolderMaskExpansion => vec![Len("EXPANSION", "Solder mask expansion")],
        K::PasteMaskExpansion => vec![Len("EXPANSION", "Paste mask expansion")],
        K::PlaneClearance => vec![Len("CLEARANCE", "Plane clearance")],
        K::SilkToSolderMaskClearance => vec![Len("MINSILKSCREENTOMASKGAP", "Silkscreen to mask opening clearance")],
        K::SilkToSilkClearance => vec![Len("SILKTOSILKCLEARANCE", "Silk to silk clearance")],
        K::MinimumSolderMaskSliver => vec![Len("MINSOLDERMASKWIDTH", "Minimum solder mask sliver")],
        K::HoleToHoleClearance => vec![Len("GAP", "Hole to hole clearance")],
        K::NetAntennae => vec![Len("NETANTENNAETOLERANCE", "Net antennae tolerance")],
        K::ComponentClearance => vec![Len("GAP", "Minimum horizontal clearance")],
        K::MatchedLengths => vec![Len("TOLERANCE", "Tolerance"), Bool("CHECKNETSINDIFFPAIR", "Within each differential pair (intra-pair skew)")],
        K::Height => vec![Len("MINHEIGHT", "Min height"), Len("PREFHEIGHT", "Preferred height"), Len("MAXHEIGHT", "Max height")],
        _ => return None,
    })
}

/// Whether anything reads rules of `kind`: DRC, or the router, pours and Gerbers. The rest are
/// kept and written back to Altium but show a Soon pill.
fn built(k: &RuleKind) -> bool {
    use RuleKind as K;
    coppercraft_drc::checks(k) || matches!(k, K::SolderMaskExpansion | K::PasteMaskExpansion | K::PolygonConnect | K::DiffPairsRouting | K::MatchedLengths)
}

fn kinds_of(cat: Category, draft: &[Rule]) -> Vec<RuleKind> {
    let mut v: Vec<RuleKind> = match cat {
        Category::SignalIntegrity => SiKind::ALL.iter().map(|s| RuleKind::SignalIntegrity(*s)).collect(),
        _ => RuleKind::ALL.iter().filter(|k| k.category() == cat).cloned().collect(),
    };
    for r in draft {
        let k = r.kind();
        if k.category() == cat && !v.contains(&k) {
            v.push(k);
        }
    }
    v
}

/// A length in the dialog's units, trimmed.
fn show_len(nm: i64, mm: bool) -> String {
    super::panels::len_number(nm, mm)
}

/// What was typed into a length field: a bare number is in the dialog's units.
fn read_len(text: &str, mm: bool) -> Option<i64> {
    let t = text.trim();
    if t.chars().last().is_some_and(|c| c.is_ascii_alphabetic()) {
        return parse_length(t);
    }
    let v: f64 = t.parse().ok()?;
    Some((if mm { v * 1e6 } else { v * 25_400.0 }).round() as i64)
}

/// Set `key` and keep Altium's twin keys in step (the generic clearance, per-layer widths).
fn set_value(r: &mut Rule, key: &str, value: String) {
    r.set(key, value.clone());
    let twin = match key {
        "MINLIMIT" => "_MINWIDTH",
        "PREFEREDWIDTH" => "_PREFWIDTH",
        "MAXLIMIT" => "_MAXWIDTH",
        _ => "",
    };
    if r.kind() == RuleKind::Clearance && key == "GAP" {
        r.set("GENERICCLEARANCE", value.clone());
    }
    if r.kind() == RuleKind::Width && !twin.is_empty() {
        let keys: Vec<String> = r.props().iter().map(|(k, _)| k.clone()).filter(|k| k.ends_with(twin)).collect();
        for k in keys {
            r.set(&k, value.clone());
        }
    }
}

/// `Name` unused in `rules`: `Clearance`, `Clearance_1`, ...
fn free_name(rules: &[Rule], base: &str) -> String {
    let taken = |n: &str| rules.iter().any(|r| r.name().eq_ignore_ascii_case(n));
    if !taken(base) {
        return base.to_string();
    }
    (1..).map(|i| format!("{base}_{i}")).find(|n| !taken(n)).unwrap_or_default()
}

/// A scope query field, checked as you type: the error and where it is, or what it matches.
fn query_field(ui: &mut Ui, id: &str, text: &mut String) -> bool {
    let mut changed = ui.add(egui::TextEdit::multiline(text).id_salt(id).desired_rows(2).desired_width(f32::INFINITY).code_editor().hint_text("All, InNet('GND'), InNetClass('Power'), OnLayer('Top Layer') ...")).changed();
    ui.horizontal(|ui| {
        if let Some(n) = super::net_pick::button(ui, ("rule_scope", id)) {
            super::net_pick::add_in_net(text, &n);
            changed = true;
        }
        ui.weak("Pick a net from the board to add InNet(...)");
    });
    match Query::parse(text) {
        Ok(q) if q.warnings.is_empty() => {
            ui.label(RichText::new(if q.is_all() { "Matches every object" } else { "Query OK" }).small().color(Color32::from_rgb(0x6c, 0xc0, 0x6c)));
        }
        Ok(q) => {
            ui.label(RichText::new(format!("Query OK; not checked yet: {}", q.warnings.join("; "))).small().color(Color32::from_rgb(0xd8, 0xb0, 0x50)));
        }
        Err(e) => {
            let pos = e.pos.min(text.len());
            let caret = format!("{}^", " ".repeat(text[..pos].chars().count()));
            ui.label(RichText::new(format!("Error at character {}: {}", e.pos + 1, e.message)).small().color(Color32::from_rgb(0xf0, 0x60, 0x60)));
            ui.label(RichText::new(format!("{text}\n{caret}")).monospace().small().color(Color32::from_rgb(0xf0, 0x60, 0x60)));
        }
    }
    changed
}

impl RulesEditor {
    fn dirty(&self) -> bool {
        self.draft != self.base
    }

    fn select(&mut self, s: Sel) {
        if self.sel != s {
            self.sel = s;
            self.bufs.clear();
        }
    }

    fn sel_kind(&self) -> Option<RuleKind> {
        match &self.sel {
            Sel::Kind(k) => Some(k.clone()),
            Sel::Rule(i) => self.draft.get(*i).map(Rule::kind),
            Sel::None => None,
        }
    }

    /// Rule indices of `kind`, by priority.
    fn ranked(&self, kind: &RuleKind) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.draft.len()).filter(|&i| &self.draft[i].kind() == kind).collect();
        v.sort_by_key(|&i| self.draft[i].priority());
        v
    }

    /// Move rule `i` up (`-1`) or down (`1`) among its kind, numbering them 1, 2, ...
    fn shift(&mut self, i: usize, by: isize) {
        let mut order = self.ranked(&self.draft[i].kind());
        let Some(at) = order.iter().position(|&j| j == i) else { return };
        let to = at as isize + by;
        if to < 0 || to as usize >= order.len() {
            return;
        }
        order.swap(at, to as usize);
        for (p, j) in order.into_iter().enumerate() {
            self.draft[j].set_priority(p as i64 + 1);
        }
    }

    fn new_rule(&mut self) {
        let Some(kind) = self.sel_kind() else {
            self.status = Some((false, "Pick a rule kind in the tree first".into()));
            return;
        };
        // Start from the lowest-priority rule of the kind, or the starter rule, as Altium copies defaults.
        let template = self.ranked(&kind).last().map(|&i| self.draft[i].clone()).or_else(|| RuleSet::starter().rules.into_iter().find(|r| r.kind() == kind));
        let name = free_name(&self.draft, kind.name());
        let priority = self.ranked(&kind).len() as i64 + 1;
        let mut r = Rule::new(kind.clone(), &name, priority);
        if let Some(t) = template {
            let common = coppercraft_model::rules::rule::COMMON_KEYS;
            for (k, v) in t.props().iter().filter(|(k, _)| !common.contains(&k.as_str()) || k == "NETSCOPE" || k == "LAYERKIND") {
                r.set(k, v.clone());
            }
        }
        self.draft.push(r);
        self.select(Sel::Rule(self.draft.len() - 1));
    }

    fn delete(&mut self) {
        if let Sel::Rule(i) = self.sel
            && i < self.draft.len()
        {
            let kind = self.draft[i].kind();
            self.draft.remove(i);
            self.select(Sel::Kind(kind));
        }
    }

    fn tree(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.label(RichText::new("Design Rules").strong());
            for (cat, label) in CATEGORIES {
                let kinds = kinds_of(*cat, &self.draft);
                if kinds.is_empty() {
                    continue;
                }
                let n = self.draft.iter().filter(|r| r.kind().category() == *cat).count();
                let open = matches!(cat, Category::Electrical | Category::Routing | Category::Manufacturing);
                egui::CollapsingHeader::new(format!("{label} ({n})")).id_salt(("rcat", *label)).default_open(open).show(ui, |ui| {
                    for k in kinds {
                        let rules = self.ranked(&k);
                        let id = ui.make_persistent_id(("rkind", k.name().to_string()));
                        let st = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, !rules.is_empty() && open);
                        st.show_header(ui, |ui| {
                            let text = if rules.is_empty() { RichText::new(k.name()).weak() } else { RichText::new(format!("{} ({})", k.name(), rules.len())) };
                            if ui.selectable_label(self.sel == Sel::Kind(k.clone()), text).clicked() {
                                self.select(Sel::Kind(k.clone()));
                            }
                            if !built(&k) {
                                let (r, resp) = ui.allocate_exact_size(vec2(40.0, 16.0), egui::Sense::hover());
                                super::soon::pill(ui, r.right(), r.center().y);
                                resp.on_hover_text("Coming soon: kept and exported, but not checked or used yet");
                            }
                        })
                        .body(|ui| {
                            for i in rules {
                                let r = &self.draft[i];
                                let mut t = RichText::new(format!("{}  {}", r.priority(), r.name()));
                                if !r.enabled() {
                                    t = t.weak().strikethrough();
                                }
                                if ui.selectable_label(self.sel == Sel::Rule(i), t).clicked() {
                                    self.select(Sel::Rule(i));
                                }
                            }
                        });
                    }
                });
            }
        });
    }

    fn len_field(&mut self, ui: &mut Ui, i: usize, key: &str, label: &str, mm: bool) {
        let shown = self.draft[i].length(key).map(|l| show_len(l.0, mm)).unwrap_or_default();
        let mut buf = self.bufs.remove(key).unwrap_or(shown);
        let ok = buf.trim().is_empty() || read_len(&buf, mm).is_some();
        ui.label(label);
        let resp = ui
            .horizontal(|ui| {
                let mut te = egui::TextEdit::singleline(&mut buf).id_salt(("rlen", key.to_string())).desired_width(90.0);
                if !ok {
                    te = te.text_color(Color32::from_rgb(0xf0, 0x60, 0x60));
                }
                let resp = ui.add(te);
                ui.weak(if mm { "mm" } else { "mil" });
                resp
            })
            .inner;
        if resp.changed()
            && let Some(nm) = read_len(&buf, mm)
        {
            set_value(&mut self.draft[i], key, format_length(nm));
        }
        // Keep what is being typed; show the stored value again once the field is left.
        if !resp.lost_focus() && resp.has_focus() {
            self.bufs.insert(key.to_string(), buf);
        }
        ui.end_row();
    }

    fn constraints(&mut self, ui: &mut Ui, i: usize, mm: bool) {
        let kind = self.draft[i].kind();
        ui.label(RichText::new("Constraints").strong());
        match fields(&kind) {
            Some(fs) => {
                egui::Grid::new("rule_constraints").num_columns(2).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                    for f in fs {
                        match f {
                            F::Len(key, label) => self.len_field(ui, i, key, label, mm),
                            F::Choice(key, label, opts) => {
                                ui.label(label);
                                let now = self.draft[i].get(key).unwrap_or("").to_string();
                                egui::ComboBox::from_id_salt(("rchoice", key)).selected_text(&now).show_ui(ui, |ui| {
                                    for o in opts {
                                        if ui.selectable_label(now == *o, *o).clicked() {
                                            set_value(&mut self.draft[i], key, o.to_string());
                                        }
                                    }
                                });
                                ui.end_row();
                            }
                            F::Bool(key, label) => {
                                let mut b = self.draft[i].get(key).and_then(coppercraft_model::rules::rule::parse_bool).unwrap_or(false);
                                ui.label(label);
                                if ui.checkbox(&mut b, "").changed() {
                                    set_value(&mut self.draft[i], key, coppercraft_model::rules::rule::fmt_bool(b).into());
                                }
                                ui.end_row();
                            }
                        }
                    }
                });
            }
            None => {
                ui.weak("Values in Altium's keys (lengths take units, such as 10mil or 0.25mm):");
                let common = coppercraft_model::rules::rule::COMMON_KEYS;
                let keys: Vec<(String, String)> = self.draft[i].props().iter().filter(|(k, _)| !common.contains(&k.as_str())).cloned().collect();
                if keys.is_empty() {
                    ui.weak("This kind has no values.");
                }
                egui::ScrollArea::vertical().id_salt("rule_kv").max_height(220.0).show(ui, |ui| {
                    egui::Grid::new("rule_kv_grid").num_columns(2).striped(true).spacing(vec2(16.0, 3.0)).show(ui, |ui| {
                        for (k, v) in keys {
                            ui.monospace(&k);
                            let mut t = v.clone();
                            if ui.add(egui::TextEdit::singleline(&mut t).id_salt(("rkv", k.clone())).desired_width(200.0)).changed() {
                                self.draft[i].set(&k, t);
                            }
                            ui.end_row();
                        }
                    });
                });
            }
        }
    }

    fn priorities(&mut self, ui: &mut Ui, kind: &RuleKind) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Priorities: {kind}")).strong());
            ui.weak("1 wins when several rules match");
        });
        let order = self.ranked(kind);
        if order.is_empty() {
            ui.weak("No rules of this kind: New Rule adds one.");
            return;
        }
        let mut shift = None;
        egui::Grid::new("rule_priorities").num_columns(5).striped(true).spacing(vec2(12.0, 2.0)).show(ui, |ui| {
            for h in ["Priority", "Enabled", "Name", "Scope", ""] {
                ui.weak(h);
            }
            ui.end_row();
            for (n, &i) in order.iter().enumerate() {
                let r = &self.draft[i];
                ui.label(r.priority().to_string());
                let mut on = r.enabled();
                let flip = ui.checkbox(&mut on, "").changed();
                let picked = ui.selectable_label(self.sel == Sel::Rule(i), r.name()).clicked();
                let scope = if kind.is_binary() { format!("{}  /  {}", r.scope1(), r.scope2()) } else { r.scope1().to_string() };
                ui.label(RichText::new(scope).monospace().small());
                ui.horizontal(|ui| {
                    if ui.add_enabled(n > 0, egui::Button::new("Up").small()).clicked() {
                        shift = Some((i, -1));
                    }
                    if ui.add_enabled(n + 1 < order.len(), egui::Button::new("Down").small()).clicked() {
                        shift = Some((i, 1));
                    }
                });
                ui.end_row();
                if flip {
                    self.draft[i].set_enabled(on);
                }
                if picked {
                    self.select(Sel::Rule(i));
                }
            }
        });
        if let Some((i, by)) = shift {
            self.shift(i, by);
        }
    }

    fn rule_pane(&mut self, ui: &mut Ui, i: usize, mm: bool) {
        let kind = self.draft[i].kind();
        egui::Grid::new("rule_head").num_columns(2).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
            ui.label("Name");
            let mut name = self.draft[i].name().to_string();
            if ui.add(egui::TextEdit::singleline(&mut name).id_salt("rname").desired_width(260.0)).changed() {
                self.draft[i].set_name(&name);
            }
            ui.end_row();
            ui.label("Comment");
            let mut c = self.draft[i].comment().to_string();
            if ui.add(egui::TextEdit::singleline(&mut c).id_salt("rcomment").desired_width(f32::INFINITY)).changed() {
                self.draft[i].set_comment(&c);
            }
            ui.end_row();
            ui.label("Kind");
            ui.horizontal(|ui| {
                ui.label(kind.name());
                ui.weak(format!("Unique ID {}", self.draft[i].unique_id()));
                let mut on = self.draft[i].enabled();
                if ui.checkbox(&mut on, "Enabled").changed() {
                    self.draft[i].set_enabled(on);
                }
            });
            ui.end_row();
        });
        if self.draft.iter().filter(|r| r.name().eq_ignore_ascii_case(self.draft[i].name())).count() > 1 || self.draft[i].name().trim().is_empty() {
            ui.colored_label(Color32::from_rgb(0xf0, 0x60, 0x60), "Each rule needs its own name");
        }
        ui.separator();
        ui.label(RichText::new("Where The First Object Matches").strong());
        let mut q1 = self.draft[i].scope1().to_string();
        if query_field(ui, "rq1", &mut q1) {
            self.draft[i].set_scope1(&q1);
        }
        if kind.is_binary() {
            ui.add_space(4.0);
            ui.label(RichText::new("Where The Second Object Matches").strong());
            let mut q2 = self.draft[i].scope2().to_string();
            if query_field(ui, "rq2", &mut q2) {
                self.draft[i].set_scope2(&q2);
            }
        }
        ui.separator();
        self.constraints(ui, i, mm);
    }

    fn body(&mut self, ui: &mut Ui, mm: bool) -> Option<Action> {
        let mut act = None;
        ui.set_min_size(vec2(900.0, 580.0));
        egui::Panel::bottom("rules_ed_buttons").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("New Rule...").clicked() {
                    self.new_rule();
                }
                if ui.add_enabled(matches!(self.sel, Sel::Rule(_)), egui::Button::new("Delete Rule")).clicked() {
                    self.delete();
                }
                ui.separator();
                if ui.button("Import Rules...").clicked() {
                    act = Some(Action::Import);
                }
                if ui.button("Export Rules...").clicked() {
                    act = Some(Action::Export);
                }
                if let Some((ok, s)) = &self.status {
                    ui.colored_label(if *ok { Color32::from_rgb(0x6c, 0xc0, 0x6c) } else { Color32::from_rgb(0xf0, 0x60, 0x60) }, s);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(self.dirty(), egui::Button::new("Apply")).clicked() {
                        act = Some(Action::Apply { close: false });
                    }
                    if ui.button("Cancel").clicked() {
                        act = Some(Action::Cancel);
                    }
                    if ui.button("OK").clicked() {
                        act = Some(Action::Apply { close: true });
                    }
                });
            });
            ui.add_space(2.0);
        });
        egui::Panel::left("rules_ed_tree").resizable(true).default_size(250.0).show(ui, |ui| self.tree(ui));
        egui::ScrollArea::vertical().id_salt("rules_ed_right").auto_shrink(false).show(ui, |ui| {
            ui.add_space(4.0);
            match self.sel.clone() {
                Sel::Rule(i) if i < self.draft.len() => {
                    self.rule_pane(ui, i, mm);
                    ui.separator();
                    self.priorities(ui, &self.draft[i].kind());
                }
                Sel::Kind(k) => {
                    ui.heading(k.name());
                    ui.weak(format!("{} rules. Pick one in the tree to edit it, or New Rule to add one.", self.ranked(&k).len()));
                    ui.separator();
                    self.priorities(ui, &k);
                }
                _ => {
                    ui.weak("Pick a rule kind or a rule in the tree.");
                }
            }
        });
        act
    }
}

impl Shell {
    /// Design > Rules: open the editor on `board` with a copy of its rules.
    pub(super) fn open_rules_editor(&mut self, board: usize) {
        let Some(b) = self.session.project.boards.get(board) else {
            return self.messages.push("Design rules belong to a board: open a PCB document first".into());
        };
        let rules = b.rules.clone();
        let first = rules.iter().position(|r| r.kind() == RuleKind::Clearance).map(Sel::Rule).unwrap_or(Sel::Kind(RuleKind::Clearance));
        self.rules_ed = RulesEditor { open: true, board, base: rules.clone(), draft: rules, sel: first, bufs: HashMap::new(), status: None };
    }

    /// Send the dialog's copy to the board (one undo step). False if it was refused.
    fn rules_apply(&mut self) -> bool {
        if !self.rules_ed.dirty() {
            return true;
        }
        let ed = &self.rules_ed;
        let rules: Vec<serde_json::Value> = ed.draft.iter().map(|r| serde_json::to_value(r).unwrap_or_default()).collect();
        match self.session.run("rules.replace", json!({"board": ed.board, "rules": rules})) {
            Ok(_) => {
                self.messages.push(format!("Rules: applied {} rules to board {}", self.rules_ed.draft.len(), self.rules_ed.board));
                self.rules_ed.base = self.rules_ed.draft.clone();
                self.rules_ed.status = Some((true, "Applied".into()));
                true
            }
            Err(e) => {
                self.rules_ed.status = Some((false, e.to_string()));
                false
            }
        }
    }

    /// Draw the editor when it is open (once a frame).
    pub(super) fn rules_editor(&mut self, ctx: &egui::Context) {
        if !self.rules_ed.open {
            return;
        }
        let mm = self.units_mm;
        let mut open = true;
        let title = format!("PCB Rules and Constraints Editor [{}]", if mm { "mm" } else { "mil" });
        let act = super::dialog::window(ctx, title, super::dialog::Size::Large)
            .id(egui::Id::unique("pcb_rules_editor"))
            .open(&mut open)
            .show(ctx, |ui| self.rules_ed.body(ui, mm))
            .and_then(|r| r.inner.flatten());
        if !open {
            self.rules_ed.open = false;
        }
        let board = self.rules_ed.board;
        match act {
            Some(Action::Apply { close }) => {
                if self.rules_apply() && close {
                    self.rules_ed.open = false;
                }
            }
            Some(Action::Cancel) => self.rules_ed.open = false,
            Some(Action::Import) => {
                let Some(path) = crate::shell::dialog::FileDialog::new().add_filter("Rules", &["RUL", "rul", "ccrules"]).pick_file() else { return };
                if !self.rules_apply() {
                    return;
                }
                if self.engine("rules.import", json!({"board": board, "path": path})).is_some() {
                    self.open_rules_editor(board);
                    self.rules_ed.status = Some((true, format!("Imported {}", path.display())));
                }
            }
            Some(Action::Export) => {
                let Some(path) = crate::shell::dialog::FileDialog::new().add_filter("Altium rules", &["RUL"]).add_filter("CopperCraft rules", &["ccrules"]).set_file_name("rules.RUL").save_file() else { return };
                if self.rules_apply() && self.engine("rules.export", json!({"board": board, "path": path})).is_some() {
                    self.rules_ed.status = Some((true, format!("Exported {}", path.display())));
                }
            }
            None => {}
        }
    }
}
