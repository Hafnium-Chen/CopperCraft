//! Buses through sheet entries, and ports without sheet symbols: the nets Altium Designer 25.8 made
//! of these projects (our own content), one per line as its pins in `altium-nets.txt`.

use coppercraft_model::Project;
use coppercraft_model::sch::{Kind, Port, PortIo};
use std::path::Path;

fn import(dir: &str) -> Project {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bus_entries").join(dir);
    let file = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).find(|f| f.extension().is_some_and(|e| e == "PrjPcb")).unwrap();
    coppercraft_altium_import::import(&file).unwrap().project
}

/// The nets as their pins, in order, and what is said of the buses.
fn nets(project: &Project) -> (Vec<String>, Vec<String>) {
    let ours = coppercraft_connect::netlist(project);
    let line = |pins: &[coppercraft_connect::PinRef]| {
        let mut pins: Vec<String> = pins.iter().map(|p| format!("{}.{}", p.designator, p.pin)).collect();
        pins.sort();
        pins.join(" ")
    };
    let mut nets: Vec<String> = ours.nets.iter().map(|n| line(&n.pins)).collect();
    nets.sort();
    (nets, ours.warnings.into_iter().filter(|w| w.contains("bus")).collect())
}

/// `project`, imported from `dir`, has Altium's nets; what is said of its buses.
fn same_nets(project: &Project, dir: &str) -> Vec<String> {
    let (nets, warnings) = nets(project);
    let altium = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bus_entries").join(dir).join("altium-nets.txt")).unwrap();
    assert!(altium.lines().any(|l| l.contains(' ')));
    // Altium also lists the pins that are on no net.
    let mut altium: Vec<&str> = altium.lines().filter(|l| l.contains(' ') || nets.iter().any(|n| n == l)).collect();
    altium.sort();
    assert_eq!(nets, altium);
    warnings
}

fn as_altium(dir: &str) -> Vec<String> {
    same_nets(&import(dir), dir)
}

/// The same drawing as a project made in CopperCraft.
fn as_ours(dir: &str) -> (Vec<String>, Vec<String>) {
    let mut project = import(dir);
    for sheet in &mut project.sheets {
        sheet.imported = 0;
        sheet.items.iter_mut().for_each(|i| i.origin = None);
    }
    nets(&project)
}

#[test]
fn members_join_by_their_place_in_the_range() {
    let w = as_altium("1-BusEntries");
    for (case, says) in [("C", "DC7 of the sheet entry joins DC0 of the bus"), ("G", "DG8 of the sheet entry joins DG0 of the bus"), ("G", "(DG8 to DG15) join nothing"), ("H", "DH8 of the sheet entry joins DH0 of the bus"), ("F", "(DF2 to DF3) join nothing")] {
        assert!(w.iter().any(|w| w.contains(&format!("on Top (opens Case{case})")) && w.contains(says)), "{case}: {w:?}");
    }
    assert_eq!(w.len(), 5, "{w:?}");
}

#[test]
fn two_entries_on_one_bus_join() {
    assert_eq!(as_altium("2-OneBusNoLabel"), Vec::<String>::new());
    assert_eq!(as_altium("3-OneBusLabelled"), Vec::<String>::new());
}

#[test]
fn ports_without_sheet_symbols_are_flat() {
    as_altium("4-AutoScopePorts");
}

#[test]
fn shorted_halves_two_labels_and_reversed_children() {
    let w = as_altium("5-BusEntries2");
    for (on, says) in [
        ("Top (opens CaseN2)", "so DN0 and DN8 are shorted together, and 8 nets of the bus (DN8 to DN15) join nothing"),
        ("Top (opens CaseO1)", "so DO0 and DO8 are shorted together"),
        ("Top (opens CaseO2)", "so DY8 and DY0 are shorted together"),
        ("Top (opens CaseT2)", "(TR2 to TR3) join nothing"),
        ("Top (opens CaseU2)", "DU1 of the sheet entry joins DU0 of sheet entry DU[0..1]"),
        ("Top (opens CaseU4)", "so DE0 and DE2 are shorted together"),
        ("CaseQ1", "DQ0 of the port joins DQ3 of the bus"),
    ] {
        assert!(w.iter().any(|w| w.contains(&format!("on {on}")) && w.contains(says)), "{on}: {w:#?}");
    }
    assert_eq!(w.len(), 7, "{w:#?}");
}

/// The same drawings made in CopperCraft: ranges of one name join by number.
#[test]
fn our_own_projects_join_one_name_by_number() {
    let (one, _) = as_ours("1-BusEntries");
    let (two, w) = as_ours("5-BusEntries2");
    let has = |nets: &[String], pins: &str| assert!(nets.iter().any(|n| n == pins), "{pins}: {nets:?}");
    for i in 0..8 {
        has(&one, &format!("RCC{i}.2 RPC{i}.1"));
        has(&one, &format!("RCG{0}.2 RPG{0}.1", i + 8));
        has(&one, &format!("RCH{}.2 RPH{i}.1", i + 8)); // no number of the entry is on the bus
        has(&two, &format!("RCNA{i}.2 RPN{i}.1"));
        for case in ["NB", "OA", "OB"] {
            has(&two, &format!("RC{case}{0}.2 RP{1}{0}.1", i + 8, case.replace("NB", "N")));
        }
    }
    has(&two, "RCQA0.2 RPQA0.1");
    has(&two, "RCUA0.2 RCUB0.2");
    assert!(!w.iter().any(|w| w.contains("shorted")), "{w:?}");
}

#[test]
fn bus_ports_and_off_sheet_connectors_without_sheet_symbols() {
    as_altium("6-AutoScopeBusPorts");
    // The import reads Altium's off-sheet connectors as power ports for now: put them back.
    let mut project = import("7-AutoScopeOffSheet");
    let mut found = 0;
    for sheet in &mut project.sheets {
        for i in &mut sheet.items {
            if let Kind::PowerPort(p) = &i.kind && p.net == "DS[0..1]" {
                i.kind = Kind::Port(Port { at: p.at, name: p.net.clone(), io: PortIo::OffSheet, ..Default::default() });
                found += 1;
            }
        }
    }
    assert_eq!(found, 2);
    same_nets(&project, "7-AutoScopeOffSheet");
}
