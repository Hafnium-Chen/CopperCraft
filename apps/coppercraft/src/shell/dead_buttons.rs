//! Every built command must do something when its button is pressed. A command id that falls
//! all the way through `Shell::dispatch` only logs "command: <id>", which is a dead button: it
//! must either be wired up or leave `soon::BUILT` so it shows a Soon badge.

use super::{DocKind, Shell, soon};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Commands that open a native file dialog, a print or launch another program, or quit. A file
/// dialog off the main thread never returns, so these are checked by reading their handlers.
const SKIP: &[&str] = &[
    "app.new.schematic", "app.new.pcb", "app.open", "app.open_project", "app.exit", "help.about",
    "app.save", "app.save_as", "app.save_all", "app.save_project", "app.save_project_as", "app.save_copy_as",
    "app.import.altium", "app.import.kicad_library", "app.import.kicad_folders",
    "app.export.altium", "app.export.kicad", "app.export.gerber_files", "app.smart_pdf", "app.print", "app.print_preview",
    "app.fabrication_outputs.gerber_files", "app.fabrication_outputs.gerber_x2_files",
    "project.add_existing_to_project", "project.remove_from_project", "project.version_control.revert",
    "edit.delete", "view.panel.bill_of_materials", "reports.component_cross_reference", "edit.find_similar",
    "help.getting_started", "view.workspace_panels.reset_panel_layout",
    "app.fabrication_outputs.nc_drill_files", "app.fabrication_outputs.test_point_report", "app.fabrication_outputs.ipc_2581_files",
    "app.assembly_outputs.generate_pick_and_place_files", "app.assembly_outputs.assembly_drawings",
    "app.export.nc_drill_files", "app.export.netlist", "app.export.ipc_2581_files", "app.export.step_3d",
];

fn shell(kind: DocKind) -> Shell {
    let mut s = Shell::new(&egui::Context::default(), None);
    s.active = s.docs.iter().position(|d| d.kind == kind).expect("the new project has a sheet and a board");
    s
}

#[test]
fn every_built_command_does_something() {
    // A command that never returns names itself rather than hanging the test run.
    static AT: AtomicUsize = AtomicUsize::new(usize::MAX);
    let ids: Vec<&str> = soon::BUILT.iter().copied().filter(|c| !SKIP.contains(c)).collect();
    let names = ids.clone();
    std::thread::spawn(move || {
        let mut last = (usize::MAX, 0);
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let at = AT.load(Ordering::Relaxed);
            last = if at == last.0 { (at, last.1 + 1) } else { (at, 0) };
            if last.1 > 30 && at < names.len() {
                eprintln!("dead_buttons: {} has not returned after 30 s", names[at]);
                std::process::exit(101);
            }
        }
    });
    let mut dead = Vec::new();
    let mut panics = Vec::new();
    for (i, id) in ids.iter().enumerate() {
        AT.store(i, Ordering::Relaxed);
        // Dead only when it does nothing on a schematic and on a board.
        let mut live = false;
        for kind in [DocKind::Schematic, DocKind::Pcb] {
            let mut s = shell(kind);
            let before = s.messages.len();
            match catch_unwind(AssertUnwindSafe(|| s.dispatch(id))) {
                Err(_) => panics.push(format!("{id} ({})", if kind == DocKind::Pcb { "pcb" } else { "sch" })),
                Ok(()) => live |= !s.messages.items.iter().skip(before).any(|m| m.text == format!("command: {id}")),
            }
        }
        if !live {
            dead.push(*id);
        }
    }
    AT.store(usize::MAX, Ordering::Relaxed);
    assert!(dead.is_empty() && panics.is_empty(), "dead buttons ({}): {dead:?}\npanics ({}): {panics:?}", dead.len(), panics.len());
}
