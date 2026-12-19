//! Fab capability presets: set a board's rules to what a fab can build, and say whether the board
//! meets them.

use super::board_mut;
use crate::{Command, Error, params};
use cf_model::geom::{Coord, to_mm};
use cf_model::pcb::{self, Board, Layer, Rule, RuleKind};
use cf_model::rules::values::{LayerWidths, RuleValues};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_FAB_PRESET]
}

/// One fab's limits at its standard (cheapest) price for a 2-layer board.
pub struct Preset {
    pub id: &'static str,
    pub fab: &'static str,
    pub title: &'static str,
    /// Where the numbers come from; check it when ordering, fabs change their limits.
    pub source: &'static str,
    pub track: Coord,
    pub space: Coord,
    pub drill: Coord,
    pub ring: Coord,
    pub via_hole: Coord,
    pub silk_width: Coord,
    pub silk_height: Coord,
    pub edge: Coord,
}

impl Preset {
    /// The smallest via pad: the smallest hole plus the annular ring on both sides.
    pub fn via(&self) -> Coord {
        self.via_hole + 2 * self.ring
    }
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "jlcpcb-2layer",
        fab: "JLCPCB",
        title: "JLCPCB 2-layer, standard",
        source: "https://jlcpcb.com/capabilities/pcb-capabilities",
        track: 127_000,
        space: 127_000,
        drill: 300_000,
        ring: 130_000,
        via_hole: 300_000,
        silk_width: 150_000,
        silk_height: 1_000_000,
        edge: 300_000,
    },
    Preset {
        id: "pcbway-2layer",
        fab: "PCBWay",
        title: "PCBWay 2-layer, standard",
        source: "https://www.pcbway.com/capabilities.html",
        track: 152_400,
        space: 152_400,
        drill: 300_000,
        ring: 150_000,
        via_hole: 300_000,
        silk_width: 150_000,
        silk_height: 800_000,
        edge: 300_000,
    },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    let k = id.trim().to_ascii_lowercase().replace([' ', '_'], "-");
    PRESETS.iter().find(|p| p.id == k || p.fab.to_ascii_lowercase() == k)
}

/// The board-wide rule of `kind` (scopes `All`), added if the board has none.
fn wide_rule(rules: &mut Vec<Rule>, kind: RuleKind) -> &mut Rule {
    let i = match rules.iter().position(|r| r.kind() == kind && r.scope1().eq_ignore_ascii_case("all") && (!kind.is_binary() || r.scope2().eq_ignore_ascii_case("all"))) {
        Some(i) => i,
        None => {
            let lowest = rules.iter().filter(|r| r.kind() == kind).map(|r| r.priority()).max().unwrap_or(0);
            rules.push(Rule::new(kind.clone(), &kind.to_string(), lowest + 1));
            rules.len() - 1
        }
    };
    &mut rules[i]
}

/// Set `rules` to the preset's limits. Narrower rules (a Power class width, say) are kept.
fn apply(rules: &mut Vec<Rule>, p: &Preset) {
    let len = mm_s;
    let r = wide_rule(rules, RuleKind::Clearance);
    r.set("GAP", len(p.space));
    r.set("GENERICCLEARANCE", len(p.space));
    let r = wide_rule(rules, RuleKind::Width);
    if let RuleValues::Width(mut w) = r.values() {
        let min = Some(cf_model::rules::Length(p.track));
        // At least the minimum; a missing maximum becomes 10 mm (the fab has none).
        let raise = |v: Option<cf_model::rules::Length>, none: Coord| Some(cf_model::rules::Length(v.map_or(none, |l| l.0.max(p.track))));
        (w.limits.min, w.limits.preferred, w.limits.max) = (min, raise(w.limits.preferred, p.track.max(250_000)), raise(w.limits.max, 10_000_000));
        for (_, l) in &mut w.layers {
            *l = LayerWidths { min, preferred: raise(l.preferred, p.track.max(250_000)), max: raise(l.max, 10_000_000) };
        }
        r.set_values(&RuleValues::Width(w));
    }
    let r = wide_rule(rules, RuleKind::HoleSize);
    r.set("ABSOLUTEVALUES", "TRUE");
    r.set("MINLIMIT", len(p.drill));
    if r.length("MAXLIMIT").is_none() {
        r.set("MAXLIMIT", len(6_300_000));
    }
    let r = wide_rule(rules, RuleKind::MinimumAnnularRing);
    r.set("MINIMUMRING", len(p.ring));
    let r = wide_rule(rules, RuleKind::RoutingVias);
    r.set("MINWIDTH", len(p.via()));
    r.set("MINHOLEWIDTH", len(p.via_hole));
    // Preferred sizes at least the minimum (0.6 / 0.3 mm when unset); maximums 6 mm / 6.3 mm when unset.
    for (key, min, unset) in [("WIDTH", p.via(), p.via().max(600_000)), ("HOLEWIDTH", p.via_hole, p.via_hole), ("MAXWIDTH", p.via(), 6_000_000), ("MAXHOLEWIDTH", p.via_hole, 6_300_000)] {
        match r.length(key) {
            None => r.set(key, len(unset)),
            Some(l) if l.0 < min => r.set(key, len(min)),
            _ => {}
        }
    }
    let r = wide_rule(rules, RuleKind::BoardOutlineClearance);
    r.set("GAP", len(p.edge));
}

cmd!(PCB_FAB_PRESET, "pcb.fab.preset", "Fab Capabilities", "Set the design rules to a fab's minimums (trace and space, drill, annular ring, via, board edge clearance) and record the fab, so design.check says whether the board can be made there, also checking silkscreen line width and text height. Presets: `jlcpcb-2layer`, `pcbway-2layer`. Rules for narrower scopes (a power net class) are kept.", edits: true,
    example: json!({"board": 0, "preset": "jlcpcb-2layer"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, preset: String }
        let a: A = params("pcb.fab.preset", v)?;
        let names: Vec<&str> = PRESETS.iter().map(|p| p.id).collect();
        let p = preset(&a.preset).ok_or_else(|| Error::Refused(format!("no fab preset `{}`: use one of {}", a.preset, names.join(", "))))?;
        let b = board_mut(s, a.board)?;
        apply(&mut b.rules, p);
        b.fab.get_or_insert_with(Default::default).preset = p.id.into();
        Ok(json!({
            "preset": p.id, "fab": p.title, "source": p.source,
            "limits": {"track": mm_s(p.track), "space": mm_s(p.space), "drill": mm_s(p.drill), "annular_ring": mm_s(p.ring),
                "via": mm_s(p.via()), "via_hole": mm_s(p.via_hole), "silk_width": mm_s(p.silk_width), "silk_text_height": mm_s(p.silk_height), "board_edge": mm_s(p.edge)},
        }))
    });

fn mm_s(c: Coord) -> String {
    format!("{}mm", to_mm(c))
}

/// Against the board's fab preset, if it has one: the verdict and what fails. Copper is checked
/// with the preset's own limits (whatever the board's rules say now), silkscreen by line width
/// and text height.
pub fn capability(b: &Board) -> Option<(String, Vec<Value>)> {
    let p = preset(&b.fab.as_ref()?.preset)?;
    let mut rules = vec![];
    apply(&mut rules, p);
    let mut fails: Vec<Value> = cf_drc::check_rules(b, &rules)
        .into_iter()
        .filter(|v| matches!(v.kind, cf_drc::Kind::Clearance | cf_drc::Kind::Width | cf_drc::Kind::Hole | cf_drc::Kind::AnnularRing | cf_drc::Kind::ViaSize | cf_drc::Kind::EdgeClearance))
        .map(|v| json!({"message": v.message, "at": v.at}))
        .collect();
    let silk = |l: Layer| matches!(l, Layer::TopOverlay | Layer::BottomOverlay);
    let mut check = |what: String, item: &pcb::Item| match &item.kind {
        pcb::Kind::Track { layer, width, .. } | pcb::Kind::Arc { layer, width, .. } if silk(*layer) && *width < p.silk_width => {
            fails.push(json!(format!("{what}: silkscreen line {} mm wide, {} needs {} mm", to_mm(*width), p.fab, to_mm(p.silk_width))));
        }
        pcb::Kind::Text(t) if silk(t.layer) && (t.height < p.silk_height || t.stroke < p.silk_width) => {
            fails.push(json!(format!("{what}: text \"{}\" is {} mm high with {} mm strokes, {} needs {} mm and {} mm (pcb.set_text or a bigger height)", t.text, to_mm(t.height), to_mm(t.stroke), p.fab, to_mm(p.silk_height), to_mm(p.silk_width))));
        }
        _ => {}
    };
    for i in &b.items {
        check(format!("item {}", i.id.0), i);
    }
    for c in &b.components {
        for i in &c.footprint.items {
            check(c.designator.clone(), i);
        }
    }
    let verdict = if fails.is_empty() { format!("manufacturable at {} ({})", p.fab, p.title) } else { format!("not manufacturable at {} as is: {} problem(s)", p.fab, fails.len()) };
    Some((verdict, fails))
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn preset_sets_rules_and_design_check_reports_the_fab() {
        let mut s = Session::default();
        s.run("project.new", json!({"name": "F"})).unwrap();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"board": 0, "a": [0, 0], "b": ["20mm", "20mm"]})).unwrap();
        assert!(s.run("pcb.fab.preset", json!({"preset": "oshpark"})).unwrap_err().to_string().contains("jlcpcb-2layer"));
        let r = s.run("pcb.fab.preset", json!({"preset": "JLCPCB"})).unwrap();
        assert_eq!(r["preset"], "jlcpcb-2layer");
        let rules = &s.project.boards[0].rules;
        let get = |k: &str, key: &str| rules.iter().find(|r| r.kind().to_string() == k && r.scope1().eq_ignore_ascii_case("all")).and_then(|r| r.length(key)).map(|l| l.0);
        assert_eq!(get("Clearance", "GAP"), Some(127_000));
        assert_eq!(get("HoleSize", "MINLIMIT"), Some(300_000));
        assert_eq!(get("RoutingVias", "MINWIDTH"), Some(560_000));
        let check = |s: &mut Session| s.run("design.check", json!({})).unwrap();
        assert_eq!(check(&mut s)["fab"], "manufacturable at JLCPCB (JLCPCB 2-layer, standard)");
        // A thin track and tiny text are named.
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["2mm", "2mm"], ["10mm", "2mm"]], "width": "0.1mm"})).unwrap();
        s.run("pcb.place.text", json!({"board": 0, "at": ["2mm", "10mm"], "text": "TINY", "height": "0.6mm"})).unwrap();
        let c = check(&mut s);
        let fab = c["checks"].as_array().unwrap().iter().find(|c| c["name"] == "fab").unwrap().clone();
        assert!(c["fab"].as_str().unwrap().starts_with("not manufacturable at JLCPCB"), "{c}");
        assert_eq!(fab["count"], 2, "{fab}");
        assert!(fab["details"].to_string().contains("TINY"), "{fab}");
    }
}
