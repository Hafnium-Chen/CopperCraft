//! Built or soon: every command in the UI data is one or the other. A soon item is drawn greyed
//! with a "Soon" pill and, when invoked, says so in Messages instead of doing nothing.

use egui::{Align2, Color32, FontId, Rect, Response, Sense, Ui, vec2};
use solidcraft_theme::Tokens;

/// Commands the shell carries out today. Add an id here when its handler lands in `dispatch`.
pub const BUILT: &[&str] = &[
    "app.export.altium",
    "help.about",
    "app.smart_pdf",
    "template.outjob.jlcpcb",
    "template.outjob.pcbway",
    "template.rules.jlcpcb_2layer",
    "template.rules.pcbway_2layer",
    "design.make_part",
    "edit.move.move_selection",
    "edit.move.move",
    "view.toggle_units",
    "view.fit_document",
    "view.zoom_fit",
    "view.fit_board",
    "view.zoom_in",
    "view.zoom_out",
    "pcb.layer.next_signal",
    "view.panel.projects",
    "view.panel.properties",
    "view.panel.messages",
    "view.workspace_panels.reset_panel_layout",
    "app.exit",
    "app.cancel",
    "window.next_document",
    "window.previous_document",
    "edit.undo",
    "edit.redo",
    "sch.tools.annotate",
    "sch.tools.annotate_schematic_quietly",
    "sch.design.update_pcb",
    "pcb.design.update_schematics_in_project",
    "pcb.design.import_changes",
    "app.new.project",
    "app.new.schematic",
    "app.new.pcb",
    "app.home",
    "app.preferences",
    "app.open",
    "sch.tools.schematic_preferences",
    "sch.tools.cross_select_mode",
    "pcb.tools.cross_select_mode",
    "app.open_project",
    "app.import.kicad_library",
    "app.import.kicad_folders",
    "app.save",
    "app.save_as",
    "app.save_all",
    "app.save_project",
    "app.save_project_as",
    "app.export.gerber_files",
    "sch.place.wire",
    "sch.place.net_label",
    "sch.place.power_port",
    "sch.place.part",
    "sch.place.manual_junction",
    "sch.place.signal_harness",
    "sch.place.harness_connector",
    "sch.place.harness_entry",
    "sch.place.directives.no_erc",
    "sch.place.directives.generic_no_erc",
    "sch.place.directives.parameter_set",
    "sch.place.directives.compile_mask",
    "sch.place.drawing_tools.line",
    "sch.place.drawing_tools.rectangle",
    "sch.place.drawing_tools.rounded_rectangle",
    "sch.place.drawing_tools.arc",
    "sch.place.drawing_tools.full_circle",
    "sch.place.drawing_tools.ellipse",
    "sch.place.drawing_tools.polygon",
    "sch.place.drawing_tools.bezier",
    "sch.place.drawing_tools.text_frame",
    "sch.place.drawing_tools.note",
    "sch.place.port",
    "sch.place.sheet_symbol",
    "sch.place.sheet_entry",
    "sch.place.bus",
    "sch.place.bus_entry",
    "sch.place.text",
    "sch.design.synchronize_sheet_entries_and_ports",
    "sch.design.navigate_hierarchy.up_down_hierarchy",
    "sch.design.navigate_hierarchy.up_hierarchy",
    "sch.design.navigate_hierarchy.down_hierarchy",
    "edit.break_wire",
    "edit.move.drag",
    "edit.move.rotate_selection_clockwise",
    "edit.move.bring_to_front",
    "edit.move.send_to_back",
    "view.show_hidden_pins",
    "sch.tools.annotation.force_annotate_all_schematics",
    "sch.tools.reset_schematic_designators",
    "sch.place.directives.net_class",
    "app.print",
    "app.print_preview",
    "sch.tools.cross_probe",
    "sch.tools.cross_probe_to_pcb",
    "sch.tools.select_pcb_components",
    "pcb.route.interactive",
    "pcb.place.line",
    "pcb.place.via",
    "edit.rotate",
    "edit.delete",
    "edit.copy",
    "edit.cut",
    "edit.paste",
    "edit.smart_paste",
    "edit.paste_array",
    "edit.paste_special",
    "pcb.tools.teardrops",
    "pcb.place.dimension",
    "pcb.place.dimension.linear_dimension_quick",
    "pcb.place.dimension.angular_dimension",
    "pcb.place.dimension.radial_dimension",
    "pcb.place.dimension.leader_dimension",
    "edit.align.align_to_grid",
    "edit.align.move_all_components_origin_to_grid",
    "edit.align.position_component_text",
    "edit.align.align",
    "pcb.tools.component_placement.align_components",
    "pcb.tools.via_stitching_shielding.add_stitching_to_net",
    "pcb.tools.via_stitching_shielding.add_shielding",
    "pcb.tools.via_stitching_shielding.remove_stitching_vias",
    "edit.duplicate",
    "edit.rubber_stamp",
    "edit.mirror_x",
    "edit.mirror_y",
    "edit.select.connected_copper",
    "edit.deselect.all",
    "pcb.tools.reset_error_markers",
    "edit.align.align_left",
    "edit.align.align_right",
    "edit.align.align_top",
    "edit.align.align_bottom",
    "edit.align.align_horizontal_centers",
    "edit.align.align_vertical_centers",
    "edit.align.distribute_horizontally",
    "edit.align.distribute_vertically",
    "sch.design.create_sheet_from_symbol",
    "sch.design.create_symbol_from_sheet",
    "pcb.tools.component_placement.arrange_within_rectangle",
    "pcb.tools.component_placement.lock",
    "pcb.tools.component_placement.unlock",
    "sch.tools.annotation.reset_schematic_designators",
    "sch.tools.annotation.reset_duplicate_schematic_designators",
    "view.panel.components",
    "view.panel.manufacturer_part_search",
    "view.panel.navigator",
    "view.panel.pcb",
    "view.panel.pcb_list",
    "view.panel.sch_list",
    "view.panel.parameter_manager",
    "view.panel.view_configuration",
    "view.panel.layers",
    "view.panel.layer_stack_manager",
    "view.panel.net_classes",
    "view.panel.pcb_filter",
    "pcb.layer_stack",
    "pcb.design.classes",
    "view.panel.pcb_rules_and_violations",
    "view.panel.output_jobs",
    "view.panel.explorer",
    "view.panel.storage_manager",
    "project.version_control.commit",
    "project.version_control.show_history",
    "project.version_control.push",
    "project.version_control.pull",
    "project.version_control.set_remote",
    "project.version_control.release",
    "project.release_project",
    "view.panel.differences",
    "view.panel.bill_of_materials",
    "reports.bill_of_materials",
    "reports.simple_bom",
    "reports.component_cross_reference",
    "reports.report_project_hierarchy",
    "reports.measure_distance",
    "pcb.reports.measure_distance",
    "reports.project_variants",
    "project.variants",
    "pcb.design.variants",
    "edit.find_similar",
    "edit.find",
    "edit.replace_text",
    "edit.find_next",
    "pcb.view.single_layer_mode",
    "project.show_differences",
    "edit.undo_history",
    "help.getting_started",
    "app.close",
    "app.close_project",
    "app.recent_projects.clear_recent_projects",
    "pcb.place.component",
    "pcb.place.interactive_routing",
    "pcb.drc.run",
    "design.check",
    "sch.tools.erc",
    "project.compile_pcb_project",
    "pcb.rules",
    "reports.design_rule_check",
    "app.fabrication_outputs.gerber_files",
    "app.fabrication_outputs.gerber_x2_files",
    "app.fabrication_outputs.nc_drill_files",
    "app.fabrication_outputs.test_point_report",
    "app.fabrication_outputs.ipc_2581_files",
    "app.assembly_outputs.generate_pick_and_place_files",
    "app.assembly_outputs.assembly_drawings",
    "app.export.nc_drill_files",
    "app.export.netlist",
    "app.export.ipc_2581_files",
    "pcb.design.board_shape.define_from_rectangle",
    "pcb.design.board_shape.redefine_board_shape",
    "pcb.place.polygon_pour",
    "pcb.place.fill",
    "pcb.place.embedded_board_array_panelize",
    "app.new.panel",
    "pcb.place.solid_region",
    "pcb.place.solid_region_board_cutout",
    "pcb.place.polygon_pour_cutout",
    "reports.board_information",
    "reports.measure_selected_objects",
    "reports.net_status_list",
    "reports.routing_status",
    "reports.report_single_pin_nets",
    "reports.report_duplicate_net_names",
    "reports.report_project_statistics",
    "edit.jump.jump_to_origin",
    "edit.jump.jump_to_location",
    "edit.jump.jump_to_net",
    "edit.jump.jump_to_previous_position",
    "edit.jump.jump_to_next_position",
    "pcb.place.keepout.region",
    "pcb.place.keepout.fill",
    "pcb.place.keepout.track",
    "pcb.tools.polygon_pours.polygon_manager",
    "pcb.place.string",
    "pcb.place.hole",
    "pcb.tools.repour_all",
    "pcb.tools.polygon_pours.repour_selected",
    "pcb.route.diff_pair",
    "pcb.route.differential_pair",
    "pcb.place.interactive_differential_pair_routing",
    "pcb.tools.interactive_differential_pair_routing",
    "pcb.route.tune_length",
    "pcb.route.length_tuning",
    "pcb.tools.interactive_length_tuning",
    "pcb.route.diff_pair_length_tuning",
    "pcb.route.interactive_diff_pair_length_tuning",
    "pcb.tools.interactive_diff_pair_length_tuning",
    "edit.cycle_corner_mode",
    "pcb.route.cycle_conflict_mode",
    "pcb.layer.flip",
    "view.switch_layer.top_layer",
    "view.switch_layer.bottom_layer",
    "view.switch_layer.next_layer",
    "view.switch_layer.previous_layer",
    "view.switch_layer.previous_signal_layer",
    "edit.properties",
    // Board editing (shell/board_edit.rs).
    "edit.select.all",
    "edit.select.net",
    "edit.move.move_selection_by_x_y",
    "edit.origin.set",
    "edit.origin.reset",
    "edit.jump.jump_to_component",
    "pcb.route.unroute.all",
    "pcb.route.unroute.net",
    "pcb.route.unroute.connection",
    "pcb.route.unroute.component",
    "pcb.place.pad",
    "pcb.place.arc",
    "pcb.design.board_options",
    "pcb.design.move_origin",
    "pcb.design.board_shape.edit_board_shape",
    "pcb.design.differential_pair.differential_pairs_editor",
    "pcb.design.differential_pair.add_differential_pair",
    "view.show_variants",
    "edit.make_excluded_from_variants",
];

pub fn is_built(command: &str) -> bool {
    BUILT.contains(&command)
}

/// A small "Soon" pill ending at `right`, vertically centred on `cy`; returns its width.
pub fn pill(ui: &Ui, right: f32, cy: f32) -> f32 {
    let t = Tokens::get();
    let font = FontId::proportional((t.font_small - 1.0).max(9.0));
    let galley = ui.painter().layout_no_wrap("Soon".into(), font, t.accent);
    let size = galley.size() + vec2(10.0, 2.0);
    let r = Rect::from_min_size(egui::pos2(right - size.x, cy - size.y / 2.0), size);
    ui.painter().rect_filled(r, size.y / 2.0, t.accent_soft);
    ui.painter().galley(r.center() - galley.size() / 2.0, galley, t.accent);
    size.x
}

/// One menu row: optional icon, label, shortcut, and a Soon pill when the command is not built.
/// The width a [`menu_row`] needs, so a menu can size every row to its widest.
pub fn row_width(ui: &Ui, label: &str, shortcut: Option<&str>, built: bool) -> f32 {
    let font = FontId::proportional(Tokens::get().font_label);
    let w = |s: &str| ui.painter().layout_no_wrap(s.into(), font.clone(), Color32::WHITE).size().x;
    28.0 + w(label) + 24.0 + shortcut.map_or(0.0, |s| w(s) + 16.0) + if built { 0.0 } else { 44.0 } + 8.0
}

pub fn menu_row(ui: &mut Ui, width: f32, icon: Option<&str>, label: &str, accel: Option<usize>, shortcut: Option<&str>, built: bool) -> Response {
    let t = Tokens::get();
    let font = FontId::proportional(t.font_label);
    let (r, resp) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.painter().rect_filled(r.shrink2(vec2(2.0, 0.0)), t.radius_sm, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let ink = if built { t.form_ink } else { t.form_dim };
    if let Some(name) = icon {
        super::icons::paint(ui.painter(), Rect::from_center_size(egui::pos2(r.left() + 15.0, r.center().y), vec2(14.0, 14.0)), name, ink);
    }
    let galley = ui.painter().layout_job(super::accel::job(label, accel, font.clone(), ink));
    ui.painter().galley(egui::pos2(r.left() + 28.0, r.center().y - galley.size().y / 2.0), galley, ink);
    let mut right = r.right() - 8.0;
    if !built {
        right -= pill(ui, right, r.center().y) + 8.0;
    }
    if let Some(keys) = shortcut {
        ui.painter().text(egui::pos2(right, r.center().y), Align2::RIGHT_CENTER, keys, font, t.form_dim);
    }
    if !built { resp.on_hover_text("Coming soon") } else { resp }
}

    // View, Project and File items in shell/viewcmds.rs.
    "view.50",
    "view.100",
    "view.200",
    "view.400",
    "view.area",
    "view.around_point",
    "view.selected_objects",
    "view.pan",
    "view.refresh",
    "view.full_screen",
    "view.status_bar",
    "view.grid_menu",
    "view.grids.cycle_snap_grid",
    "view.grids.toggle_visible_grid",
    "view.grids.toggle_snap_grid",
    "view.grids.set_snap_grid",
    "view.grids.set_global_snap_grid",
    "view.grids.grid_manager",
    "view.highlight_nets",
    "view.clear_highlights",
    "view.show_pad_numbers",
    "view.show_net_names",
    "view.show_origin_marker",
    "view.connections.show_all",
    "view.connections.hide_all",
    "view.connections.show_net",
    "view.connections.hide_net",
    "view.connections.show_component_nets",
    "view.connections.hide_component_nets",
    "project.compile_document",
    "project.add_new_to_project.schematic",
    "project.add_new_to_project.pcb",
    "project.remove_from_project",
    "project.project_options",
    "project.version_control.diff",
    "project.version_control.revert",
    "app.save_copy_as",
    "app.close_all_documents",
    "app.recent_documents.clear_recent_documents",
    "app.import.altium",
    "app.export.kicad",
/// A section heading for a group of soon fields.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(title).strong().color(Tokens::get().form_dim));
}

/// A field that is not built yet: its label greyed, a Soon pill at the right, and no editor.
/// The row stays inside the visible part of the panel (its clip rect, left of a floating scroll
/// bar) and a label too long for it ends in an ellipsis, so the pill is never cut off.
pub fn field_row(ui: &mut Ui, label: &str) {
    let t = Tokens::get();
    let right = ui.available_rect_before_wrap().right().min(ui.clip_rect().right() - 8.0);
    let (r, resp) = ui.allocate_exact_size(vec2((right - ui.cursor().left()).max(80.0), 20.0), Sense::hover());
    let pill_w = pill(ui, r.right() - 4.0, r.center().y);
    let mut job = egui::text::LayoutJob::simple_singleline(label.into(), FontId::proportional(t.font_label), t.form_dim);
    job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - pill_w - 16.0).max(10.0));
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(r.left() + 4.0, r.center().y - galley.size().y / 2.0), galley, t.form_dim);
    resp.on_hover_text(format!("{label}: coming soon"));
}
