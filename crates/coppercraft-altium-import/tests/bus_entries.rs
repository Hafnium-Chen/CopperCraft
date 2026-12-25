//! Buses through sheet entries, and ports without sheet symbols: the nets Altium Designer 25.8 made
//! of these projects (our own content), one per line as its pins in `altium-nets.txt`.

use std::path::Path;

/// The project in `dir` has Altium's nets; the warnings about its buses.
fn as_altium(dir: &str, name: &str) -> Vec<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bus_entries").join(dir);
    let project = coppercraft_altium_import::import(&dir.join(name)).unwrap().project;
    let ours = coppercraft_connect::netlist(&project);
    let line = |pins: &[coppercraft_connect::PinRef]| {
        let mut pins: Vec<String> = pins.iter().map(|p| format!("{}.{}", p.designator, p.pin)).collect();
        pins.sort();
        pins.join(" ")
    };
    let mut nets: Vec<String> = ours.nets.iter().map(|n| line(&n.pins)).collect();
    nets.sort();
    let altium = std::fs::read_to_string(dir.join("altium-nets.txt")).unwrap();
    assert!(altium.lines().any(|l| l.contains(' ')));
    // Altium also lists the pins that are on no net.
    let mut altium: Vec<&str> = altium.lines().filter(|l| l.contains(' ') || nets.iter().any(|n| n == l)).collect();
    altium.sort();
    assert_eq!(nets, altium);
    ours.warnings.into_iter().filter(|w| w.contains("on a bus")).collect()
}

#[test]
fn members_join_by_their_place_in_the_range() {
    let w = as_altium("1-BusEntries", "BusEntries.PrjPcb");
    for (case, says) in [("C", "DC7 of the sheet entry joins DC0 of the bus"), ("G", "DG8 of the sheet entry joins DG0 of the bus"), ("G", "(DG8 to DG15) join nothing"), ("H", "DH8 of the sheet entry joins DH0 of the bus"), ("F", "(DF2 to DF3) join nothing")] {
        assert!(w.iter().any(|w| w.contains(&format!("on Top (opens Case{case})")) && w.contains(says)), "{case}: {w:?}");
    }
    assert_eq!(w.len(), 5, "{w:?}");
}

#[test]
fn two_entries_on_one_bus_join() {
    assert_eq!(as_altium("2-OneBusNoLabel", "OneBusNoLabel.PrjPcb"), Vec::<String>::new());
    assert_eq!(as_altium("3-OneBusLabelled", "OneBusLabelled.PrjPcb"), Vec::<String>::new());
}

#[test]
fn ports_without_sheet_symbols_are_flat() {
    as_altium("4-AutoScopePorts", "AutoScopePorts.PrjPcb");
}
