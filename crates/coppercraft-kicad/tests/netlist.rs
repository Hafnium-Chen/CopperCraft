//! KiCad reads the exported schematic as the same netlist: the same pins joined to each other.

mod common;
use common::*;
use coppercraft_model::geom::{Point, mm, pt};
use coppercraft_model::sch::{self, Kind, PortIo, Sheet};
use coppercraft_model::{Id, Param, Project};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

type Groups = BTreeSet<BTreeSet<String>>;

/// The groups of two or more joined pins, ours and KiCad's, must be the same.
fn differences(cli: &Path, project: &Project, tag: &str) -> Option<String> {
    let dir = temp_dir(tag);
    let files = coppercraft_kicad::write_project(project, &dir, "demo").unwrap();
    let ours: Groups = coppercraft_connect::netlist(project)
        .nets
        .iter()
        .map(|n| n.pins.iter().map(|p| format!("{}.{}", p.designator, p.pin)).collect::<BTreeSet<_>>())
        .filter(|g| g.len() > 1)
        .collect();
    let theirs: Groups = netlist(cli, &files.root_sheet, &dir.join("demo.net"))
        .iter()
        .map(|(_, pins)| pins.iter().filter(|(r, _)| !r.starts_with('#')).map(|(r, p)| format!("{r}.{p}")).collect::<BTreeSet<_>>())
        .filter(|g| g.len() > 1)
        .collect();
    std::fs::remove_dir_all(&dir).ok();
    if ours == theirs {
        let false_alarm = files.warnings.iter().find(|w| ["signal harness", "KiCad joins", "hidden pins joined"].iter().any(|k| w.contains(k)));
        return false_alarm.map(|w| format!("{tag}\n  the same nets, but warned: {w}\n"));
    }
    let only = |a: &Groups, b: &Groups| a.difference(b).map(|g| format!("{g:?}")).collect::<Vec<_>>().join(" ");
    Some(format!("{tag}\n  only ours:  {}\n  only KiCad: {}\n", only(&ours, &theirs), only(&theirs, &ours)))
}

struct Draw(Sheet);

impl Draw {
    fn new(id: u64, name: &str) -> Draw {
        Draw(Sheet { id: Id(id), name: name.into(), file: format!("{name}.SchDoc"), size: pt(mm(297.0), mm(210.0)), ..Default::default() })
    }
    fn add(&mut self, item: sch::Item) -> &mut Draw {
        self.0.items.push(item.into());
        self
    }
    fn next(&self) -> u64 {
        self.0.items.len() as u64 + 1
    }
    /// A resistor with its pins' wire ends at x - 5.08 and x + 5.08.
    fn r(&mut self, designator: &str, x: f64, y: f64) -> &mut Draw {
        self.add(item(self.next(), Kind::Component(resistor(designator, "1k", pt(mm(x), mm(y)), &format!("uid-{designator}")))))
    }
    fn wire(&mut self, points: &[(f64, f64)]) -> &mut Draw {
        let points = points.iter().map(|&(x, y)| pt(mm(x), mm(y))).collect();
        self.add(item(self.next(), Kind::Wire { points, style: Default::default() }))
    }
    fn label(&mut self, x: f64, y: f64, name: &str) -> &mut Draw {
        self.add(label(self.next(), pt(mm(x), mm(y)), name))
    }
    fn ground(&mut self, x: f64, y: f64) -> &mut Draw {
        let port = sch::PowerPort { at: pt(mm(x), mm(y)), net: "GND".into(), style: sch::PowerStyle::PowerGround, angle: 270.0, show_net: true, label: Default::default(), ..Default::default() };
        self.add(item(self.next(), Kind::PowerPort(port)))
    }
    /// A port 10 mm wide, connecting at x and x + 10.
    fn port(&mut self, x: f64, y: f64, name: &str) -> &mut Draw {
        let port = sch::Port { at: pt(mm(x), mm(y)), name: name.into(), io: PortIo::Bidirectional, width: mm(10.0), height: mm(2.0), vertical: false, ..Default::default() };
        self.add(item(self.next(), Kind::Port(port)))
    }
    fn power(&mut self, x: f64, y: f64, net: &str) -> &mut Draw {
        self.ground(x, y);
        if let Kind::PowerPort(p) = &mut self.0.items.last_mut().unwrap().kind {
            p.net = net.into();
        }
        self
    }
    /// A resistor whose pin 1, unwired, is hidden and called `name`.
    fn hidden(&mut self, designator: &str, x: f64, y: f64, name: &str, electrical: sch::PinType) -> &mut Draw {
        self.r(designator, x, y);
        if let Kind::Component(c) = &mut self.0.items.last_mut().unwrap().kind {
            let pin = &mut c.symbol.pins[0];
            (pin.name, pin.hidden, pin.electrical) = (name.into(), true, electrical);
        }
        self
    }
    /// Two resistors in parallel, wired together at their right pins, (120, y) free to name.
    fn pair(&mut self, a: &str, b: &str, y: f64) -> &mut Draw {
        self.r(a, 100.0, y).r(b, 100.0, y - 10.0).wire(&[(105.08, y), (120.0, y)]).wire(&[(105.08, y - 10.0), (110.0, y - 10.0), (110.0, y)])
    }
    /// A harness connector with entries SCK and MOSI on its left, 5 and 10 mm down.
    fn connector(&mut self, x: f64, y: f64, side: sch::Side) -> &mut Draw {
        let entries = [("SCK", 5.0), ("MOSI", 10.0)].map(|(n, o)| sch::HarnessEntry { name: n.into(), offset: mm(o) }).to_vec();
        self.add(item(self.next(), Kind::HarnessConnector(sch::HarnessConnector { at: pt(mm(x), mm(y)), size: pt(mm(10.0), mm(20.0)), type_name: "SPI".into(), side, entries, exit: None })))
    }
    fn child(&mut self, name: &str, at: Point) -> &mut Draw {
        let entry = sch::SheetEntry { name: "SIG".into(), side: sch::Side::Left, offset: mm(10.0), io: PortIo::Bidirectional, ..Default::default() };
        let symbol = sch::SheetSymbol { at, size: pt(mm(30.0), mm(20.0)), name: name.into(), file: format!("{name}.SchDoc"), entries: vec![entry], ..Default::default() };
        self.add(item(self.next(), Kind::SheetSymbol(symbol)))
    }
}

fn project(sheets: Vec<Draw>) -> Project {
    let mut p = Project::new("demo");
    p.sheets = sheets.into_iter().map(|d| d.0.into()).collect();
    p
}

/// Two sheets and no sheet symbols.
fn flat() -> Project {
    let mut a = Draw::new(1, "A");
    // A T joint with no junction placed: R2's wire ends on the side of R1's.
    a.r("R1", 100.0, 100.0).r("R2", 100.0, 80.0).wire(&[(105.08, 100.0), (130.0, 100.0)]).wire(&[(105.08, 80.0), (115.0, 80.0), (115.0, 100.0)]);
    // A port wired at its right end.
    a.port(60.0, 100.0, "SIG").wire(&[(70.0, 100.0), (94.92, 100.0)]);
    // A label, joined to the other sheet's by name.
    a.r("R3", 100.0, 60.0).wire(&[(105.08, 60.0), (120.0, 60.0)]).label(120.0, 60.0, "NET_A");
    // A port whose right end sits on a pin, with no wire.
    a.port(84.92, 60.0, "DIRECT");
    // A power symbol on the middle of a wire names it.
    a.r("R6", 100.0, 40.0).r("R7", 130.0, 40.0).wire(&[(105.08, 40.0), (124.92, 40.0)]).ground(115.0, 40.0);
    a.r("R8", 100.0, 20.0).ground(105.08, 20.0);
    let mut b = Draw::new(2, "B");
    b.r("R4", 100.0, 100.0).wire(&[(70.0, 100.0), (94.92, 100.0)]).port(60.0, 100.0, "SIG");
    b.r("R5", 100.0, 60.0).wire(&[(105.08, 60.0), (120.0, 60.0)]).label(120.0, 60.0, "NET_A");
    b.port(84.92, 60.0, "DIRECT");
    project(vec![a, b])
}

/// Two children that both have a port SIG and a label LOC, each a net of its own.
fn children() -> Project {
    let mut top = Draw::new(1, "Top");
    // The first child's entry sits on the middle of its wire, which both read as joined.
    top.r("R1", 100.0, 100.0).wire(&[(105.08, 100.0), (160.0, 100.0)]).child("A", pt(mm(150.0), mm(110.0)));
    top.r("R2", 100.0, 60.0).wire(&[(105.08, 60.0), (150.0, 60.0)]).child("B", pt(mm(150.0), mm(70.0)));
    let child = |id, name: &str, first: &str, second: &str| {
        let mut d = Draw::new(id, name);
        d.r(first, 100.0, 100.0).wire(&[(70.0, 100.0), (94.92, 100.0)]).port(60.0, 100.0, "SIG");
        d.r(second, 100.0, 80.0).wire(&[(105.08, 100.0), (120.0, 100.0)]).label(120.0, 100.0, "LOC");
        d.wire(&[(105.08, 80.0), (120.0, 80.0)]).label(120.0, 80.0, "LOC");
        d
    };
    project(vec![top, child(2, "A", "R3", "R5"), child(3, "B", "R4", "R6")])
}

#[test]
fn kicad_reads_the_same_netlist() {
    let Some(cli) = kicad_cli() else {
        eprintln!("kicad-cli not found, skipping");
        return;
    };
    let designs = [
        ("flat", flat()),
        ("flat-scope", scoped(flat(), "Flat")),
        ("children", children()),
        ("children-global", scoped(children(), "Global")),
    ];
    let wrong: String = designs.iter().filter_map(|(tag, p)| differences(&cli, p, tag)).collect();
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn kicad_reads_the_examples_netlists() {
    let Some(cli) = kicad_cli() else {
        eprintln!("kicad-cli not found, skipping");
        return;
    };
    let examples = [
        ("led-board", include_str!("../../../examples/led-board/design.json")),
        ("rp2040-min", include_str!("../../../examples/rp2040-min/design.json")),
        ("rp2040-hierarchy", include_str!("../../../examples/rp2040-hierarchy/design.json")),
        ("usb-4layer", include_str!("../../../examples/usb-4layer/design.json")),
        ("usb-hub", include_str!("../../../examples/usb-hub/design.json")),
        ("usb_led_board", include_str!("../../../examples/usb_led_board.json")),
    ];
    let mut wrong = String::new();
    for (name, script) in examples {
        let script: Value = serde_json::from_str(script).unwrap();
        // The schematic half of the script: the board and fab steps do not change a sheet.
        let dir = temp_dir(name);
        let mut steps: Vec<Value> = script
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| {
                let id = c["command"].as_str().unwrap();
                id.starts_with("sch.") || id.starts_with("part.") || id.starts_with("project.new") || id == "project.save"
            })
            .cloned()
            .collect();
        for c in steps.iter_mut().filter(|c| c["command"] == "project.save") {
            c["params"]["path"] = json!(dir.join(format!("{name}.ccprj")));
        }
        let mut s = coppercraft_engine::session();
        s.run_script(&json!(steps)).unwrap_or_else(|e| panic!("{name}: {e}"));
        wrong += &differences(&cli, &s.project, name).unwrap_or_default();
        std::fs::remove_dir_all(&dir).ok();
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn what_kicad_cannot_say_is_warned_about() {
    let mut p = flat();
    p.variants.push(coppercraft_model::Variant { name: "Lite".into(), active: true, not_fitted: vec!["R1".into()], ..Default::default() }.into());
    coppercraft_connect::variants::load(&mut p);
    let mut a = Draw::new(1, "A");
    std::mem::swap(&mut a.0, &mut p.sheets[0]);
    // R2 is under a compile mask; U1 has a supply pin that belongs to both of its units.
    a.add(item(90, Kind::CompileMask { a: pt(mm(90.0), mm(75.0)), b: pt(mm(110.0), mm(85.0)) }));
    let mut unit = resistor("U1", "dual", pt(mm(200.0), mm(100.0)), "uid-U1");
    unit.part_count = 2;
    unit.symbol.pins[1].part = 0;
    unit.symbol.pins[0].part = 1;
    a.add(item(91, Kind::Component(unit)));
    // Two symbols of one sheet, and a repeated one.
    a.child("B", pt(mm(150.0), mm(60.0))).child("B", pt(mm(200.0), mm(60.0))).child("Repeat(C, 1, 4)", pt(mm(250.0), mm(60.0)));
    p.sheets[0] = a.0.into();
    let dir = temp_dir("unsaid");
    let files = coppercraft_kicad::write_project(&p, &dir, "demo").unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let all = files.warnings.join("\n");
    for (what, who) in [("not fitted", "R1"), ("compile mask", "R2"), ("every unit", "U1"), ("more than once", "B"), ("Repeat", "Repeat(C, 1, 4)")] {
        let w = files.warnings.iter().find(|w| w.contains(what)).unwrap_or_else(|| panic!("no warning for {what}: {all}"));
        assert!(w.contains(who), "{w}");
    }
    let dir = temp_dir("plain");
    let files = coppercraft_kicad::write_project(&flat(), &dir, "demo").unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert!(files.warnings.is_empty(), "{:?}", files.warnings);
}

fn scoped(mut p: Project, scope: &str) -> Project {
    p.params.push(Param { name: coppercraft_connect::SCOPE_PARAM.into(), value: scope.into() });
    p
}

/// Designs KiCad may read as other nets, and what the warning must name (nothing: the same nets).
fn renamed() -> Vec<(&'static str, Project, Vec<&'static str>)> {
    let sheet = |id, name: &str, f: &dyn Fn(&mut Draw)| {
        let mut d = Draw::new(id, name);
        f(&mut d);
        d
    };
    let two = |a: &dyn Fn(&mut Draw), b: &dyn Fn(&mut Draw)| project(vec![sheet(1, "A", a), sheet(2, "B", b)]);
    // Two connectors joined by a harness: R1 to R3 is SCK, R2 to R4 is MOSI.
    let harness = |labelled: bool| {
        two(
            &|d| {
                d.connector(150.0, 100.0, sch::Side::Right).connector(200.0, 100.0, sch::Side::Left);
                d.add(item(d.next(), Kind::SignalHarness { points: vec![pt(mm(160.0), mm(90.0)), pt(mm(200.0), mm(90.0))], name: "SPI".into() }));
                d.r("R1", 100.0, 95.0).wire(&[(105.08, 95.0), (150.0, 95.0)]).r("R2", 100.0, 90.0).wire(&[(105.08, 90.0), (150.0, 90.0)]);
                d.r("R3", 230.0, 95.0).wire(&[(210.0, 95.0), (224.92, 95.0)]).r("R4", 230.0, 90.0).wire(&[(210.0, 90.0), (224.92, 90.0)]);
                if labelled {
                    d.label(120.0, 95.0, "SCK").label(215.0, 95.0, "SCK").label(120.0, 90.0, "MOSI").label(215.0, 90.0, "MOSI");
                }
            },
            &|d| {
                d.r("R9", 100.0, 100.0);
            },
        )
    };
    let powers = || two(&|d| { d.pair("R1", "R2", 100.0).power(120.0, 100.0, "VCC"); }, &|d| { d.pair("R3", "R4", 100.0).power(120.0, 100.0, "VCC"); });
    // SIG names one net by a port and another by a label.
    let same = || two(&|d| { d.pair("R1", "R2", 100.0).port(120.0, 100.0, "SIG"); d.pair("R3", "R4", 60.0).label(120.0, 60.0, "SIG"); }, &|d| { d.r("R9", 100.0, 100.0); });
    let apart = || two(&|d| { d.pair("R1", "R2", 100.0).port(120.0, 100.0, "SIG"); }, &|d| { d.pair("R3", "R4", 100.0).label(120.0, 100.0, "SIG"); });
    let ports = || two(&|d| { d.pair("R1", "R2", 100.0).port(120.0, 100.0, "SIG"); d.pair("R3", "R4", 60.0).port(120.0, 60.0, "SIG"); }, &|d| { d.r("R9", 100.0, 100.0); });
    let label_power = || two(&|d| { d.pair("R1", "R2", 100.0).label(120.0, 100.0, "VCC"); }, &|d| { d.pair("R3", "R4", 100.0).power(120.0, 100.0, "VCC"); });
    let port_power = || two(&|d| { d.pair("R1", "R2", 100.0).port(120.0, 100.0, "VCC"); }, &|d| { d.pair("R3", "R4", 100.0).power(120.0, 100.0, "VCC"); });
    let port_power_here = || two(&|d| { d.pair("R1", "R2", 100.0).port(120.0, 100.0, "VCC"); d.pair("R3", "R4", 60.0).power(120.0, 60.0, "VCC"); }, &|d| { d.r("R9", 100.0, 100.0); });
    // The parent's own net SIG beside a child's entry SIG.
    let entry = || {
        let mut top = Draw::new(1, "A");
        top.pair("R1", "R2", 100.0).wire(&[(120.0, 100.0), (150.0, 100.0)]).child("B", pt(mm(150.0), mm(110.0)));
        top.pair("R3", "R4", 60.0).label(120.0, 60.0, "SIG");
        let mut b = Draw::new(2, "B");
        b.pair("R5", "R6", 100.0).port(120.0, 100.0, "SIG");
        project(vec![top, b])
    };
    let hidden = |kind| two(&|d| { d.pair("R1", "R2", 100.0).power(120.0, 100.0, "VCC"); d.hidden("R3", 100.0, 60.0, "VCC", kind); }, &|d| { d.hidden("R4", 100.0, 60.0, "VCC", kind); });
    let elsewhere = |kind| {
        let mut p = hidden(kind);
        for i in p.sheets.iter_mut().flat_map(|s| &mut s.items) {
            if let Kind::Component(c) = &mut i.kind && c.symbol.pins[0].hidden {
                (c.symbol.pins[0].name, c.symbol.pins[0].hidden_net) = ("PWR".into(), Some("VCC".into()));
            }
        }
        p
    };
    let wired = || two(&|d| { d.pair("R1", "R2", 100.0).power(120.0, 100.0, "VCC"); d.hidden("R3", 100.0, 60.0, "VCC", sch::PinType::Passive).wire(&[(94.92, 60.0), (80.0, 60.0)]).power(80.0, 60.0, "VCC"); }, &|_| {});
    let hidden_label = || two(&|d| { d.pair("R1", "R2", 100.0).label(120.0, 100.0, "VCC"); d.hidden("R3", 100.0, 60.0, "VCC", sch::PinType::Power).hidden("R4", 100.0, 40.0, "VCC", sch::PinType::Power); }, &|_| {});
    vec![
        ("harness", harness(false), vec!["signal harness", "R1.2 to R3.1", "R2.2 to R4.1"]),
        ("harness-labelled", harness(true), vec![]),
        ("strict", scoped(powers(), "Strict Hierarchical"), vec!["Strict Hierarchical", "VCC (on A, B)"]),
        ("not-strict", scoped(powers(), "Hierarchical"), vec![]),
        ("same-hier", scoped(same(), "Hierarchical"), vec!["more than one net", "SIG (on A)"]),
        ("same-flat", scoped(same(), "Flat"), vec!["more than one net", "SIG (on A)"]),
        ("same-global", scoped(same(), "Global"), vec!["more than one net", "SIG (on A)"]),
        ("apart-hier", scoped(apart(), "Hierarchical"), vec![]),
        ("apart-flat", scoped(apart(), "Flat"), vec![]),
        ("apart-global", scoped(apart(), "Global"), vec!["more than one net", "SIG (on A, B)"]),
        ("ports-hier", scoped(ports(), "Hierarchical"), vec!["more than one net", "SIG (on A)"]),
        ("label-power-hier", scoped(label_power(), "Hierarchical"), vec![]),
        ("label-power-global", scoped(label_power(), "Global"), vec![]),
        ("port-power-hier", scoped(port_power(), "Hierarchical"), vec![]),
        ("port-power-flat", scoped(port_power(), "Flat"), vec!["more than one net", "VCC (on A, B)"]),
        ("port-power-here", scoped(port_power_here(), "Hierarchical"), vec!["more than one net", "VCC (on A)"]),
        ("entry", entry(), vec![]),
        ("hidden-passive", hidden(sch::PinType::Passive), vec!["type Power", "R3.1 (VCC)", "R4.1 (VCC)"]),
        ("hidden-power", hidden(sch::PinType::Power), vec![]),
        ("hidden-elsewhere", elsewhere(sch::PinType::Power), vec!["not their own name", "R3.1 (VCC)", "R4.1 (VCC)"]),
        ("hidden-passive-elsewhere", elsewhere(sch::PinType::Passive), vec!["not their own name", "R3.1 (VCC)", "R4.1 (VCC)"]),
        ("hidden-wired", wired(), vec![]),
        ("hidden-label", scoped(hidden_label(), "Hierarchical"), vec!["more than one net", "VCC (on A)"]),
    ]
}

/// The warnings and KiCad's own netlist agree on which designs come out different.
#[test]
fn nets_kicad_joins_or_leaves_apart_are_warned_about() {
    let cli = kicad_cli();
    let mut wrong = String::new();
    for (tag, p, want) in renamed() {
        let dir = temp_dir(tag);
        let said = coppercraft_kicad::write_project(&p, &dir, "demo").unwrap().warnings;
        std::fs::remove_dir_all(&dir).ok();
        let ok = if want.is_empty() { said.is_empty() } else { said.len() == 1 && want.iter().all(|w| said[0].contains(w)) };
        if !ok {
            wrong += &format!("{tag}: wanted {want:?}, warned {said:?}\n");
        }
        if let Some(cli) = &cli {
            let d = differences(cli, &p, tag);
            if d.is_some() == want.is_empty() {
                wrong += &format!("{tag}: KiCad differs: {d:?}\n");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
