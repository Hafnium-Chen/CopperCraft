//! The canvas: the ground, the grid, the document and the tool bar over it.

use super::*;

impl Shell {
    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        self.drop_old_layer_notice();
        ui.horizontal(|ui| {
            let o = self.be_origin();
            match self.cursor_mils.map(|p| p - egui::vec2(o.x as f32, o.y as f32) / view::NM_PER_MIL) {
                Some(p) if self.units_mm => ui.monospace(format!("X:{:.3}mm Y:{:.3}mm", p.x * 0.0254, p.y * 0.0254)),
                Some(p) => ui.monospace(format!("X:{:.0}mil Y:{:.0}mil", p.x, p.y)),
                None => ui.monospace("X:- Y:-"),
            };
            ui.separator();
            ui.monospace(format!("Grid:{}", prefs::grid_label(if self.kind() == DocKind::Schematic { prefs::sheet_grid() } else { prefs::board_grid() })));
            ui.separator();
            ui.monospace(self.mode_name().or_else(|| self.sch_tool_name()).unwrap_or(self.tool.name()));
            if let Some(mode) = self.route_mode_name() {
                ui.separator();
                ui.monospace(format!("Mode: {mode} (Shift+R)"));
                ui.separator();
                ui.monospace(format!("Corner: {} (Shift+Space, Space)", self.route_posture()));
            }
            if self.kind() == DocKind::Pcb
                && !self.dr_is(self.active)
                && !self.st_is(self.active)
                && !self.bom_is(self.active)
            {
                if let Some((_, rats, _)) = &self.rats {
                    ui.separator();
                    ui.monospace(format!("Unrouted: {}", rats.len()));
                }
                self.stale_pours_label(ui);
                if self.pn.show.single {
                    ui.separator();
                    ui.monospace(format!("{} (Shift+S)", panels::SINGLE_MODES[self.pn.show.single_mode()]));
                }
            }
            if self.kind() == DocKind::Pcb
                && let Some(net) = &self.hover_net
            {
                ui.separator();
                ui.monospace(if net == "No Net" { net.clone() } else { format!("Net: {net}") });
            }
            self.dr_badges(ui);
            if !self.notice.is_empty() {
                ui.separator();
                ui.monospace(&self.notice);
            }
        });
    }

    pub(super) fn canvas(&mut self, ui: &mut egui::Ui, over_panel: bool) {
        if !self.doc_open() {
            return;
        }
        self.fp_banner(ui);
        let whole = ui.available_rect_before_wrap();
        if self.pe_canvas(ui, over_panel) {
            self.pause_overlay(ui, whole);
            return pointer::refuse_part(ui.ctx(), ui.clip_rect(), over_panel);
        }
        if self.dr_canvas(ui) || self.st_canvas(ui) || self.bom_canvas(ui) || self.gv_canvas(ui, over_panel) || self.oj_canvas(ui) || self.v3_canvas(ui, over_panel) {
            // Nothing here shows a pause, so none is left on.
            self.opts.resume();
            return pointer::refuse_part(ui.ctx(), ui.clip_rect(), over_panel);
        }
        let kind = self.kind();
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        focus::take_keyboard(&resp);
        // Net colours need the netlist (kept until the next edit). The boxes on unconnected net labels
        // take the one that comes with the marks, so an edit does not wait for it.
        let net_colours = view::net_colours();
        if net_colours && self.drag_view.is_none() && self.docs.get(self.active).is_some_and(|d| d.kind == DocKind::Schematic) {
            self.sheet_netlist();
        }
        let cover = self.docs.get(self.active).filter(|d| d.kind == DocKind::Schematic).map(|d| d.index).and_then(|si| self.covered(si));
        let nav_lit = self.docs.get(self.active).filter(|d| d.kind == DocKind::Schematic).map(|d| self.nav_lit(d.index)).unwrap_or_default();
        self.ready_variant();
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let project = self.drag_view.as_ref().map_or(&self.session.project, |v| &v.1);
        // The first frame has no panel layout yet: fit on the next one, clear of the panels.
        let free = docking::uncovered().map(|f| f.intersect(rect));
        if free.is_none() && doc.fit.is_some() {
            ui.ctx().request_repaint();
        }
        if let (Some(how), Some(free)) = (doc.fit, free) {
            tiles::fit(doc, project, rect, free, how);
        }
        doc.drawn = Some((rect, free.unwrap_or(rect)));
        // Ctrl+Shift+wheel while routing changes layer (and drops a via) instead of zooming.
        let layer_wheel = !over_panel && !self.opts.paused && resp.hovered() && matches!(self.tool, tools::Tool::Route { .. })
            && ui.input(|i| i.modifiers.shift && (i.modifiers.ctrl || i.modifiers.command) && i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. })));
        doc.navigate(&resp, !over_panel && !layer_wheel);
        self.cursor_mils = resp.hover_pos().map(|hover| doc.to_world(rect, hover));
        let p = ui.painter_at(rect);
        let xf = doc.xf(rect);
        match kind {
            DocKind::Schematic => {
                sheet_ground(&p, rect, doc, project);
                if let Some(sheet) = project.sheets.get(doc.index) {
                    let preview = self.drag_view.as_ref().map(|(delta, _)| (*delta, self.opts.preview_plain));
                    let key = Self::sheet_cache_key(self.session.edits, doc.index, sheet, preview);
                    let committed = self.cross.netlist.as_ref()
                        .filter(|_| net_colours && self.drag_view.is_none()).map(|(_, nets)| nets);
                    self.sheet_cache.update(key, project, doc.index, committed, self.rep.marks.built());
                    view::load_pictures(p.ctx(), &project.images);
                    view::sheet_cached(&p, &xf, &self.sheet_cache, sheet);
                    sch_snap::draw_guides(&p, &xf, rect, sheet);
                    if let Some((ids, veil)) = self.pn.sch_masked(doc.index) {
                        view::sheet_mask(&p, &xf, &self.sheet_cache, sheet, ids, veil);
                    }
                    cover::dim(&p, &xf, &self.sheet_cache, sheet, cover.as_deref());
                    view::sheet_glow(&p, &xf, &self.sheet_cache, sheet, &nav_lit, Color32::from_rgba_unmultiplied(0xFF, 0x9A, 0x00, 110), 3.0);
                }
            }
            DocKind::Pcb => {
                board_ground(&p, rect, doc);
                if let Some(board) = project.boards.get(doc.index).filter(|_| planning::is_on(doc.index)) {
                    planning::draw(&p, &xf, doc.index, board);
                } else if let Some(flat::Flat { board, refused }) = self.flats.get(project, doc.index) {
                    // A panel shows every copy of its Embedded Board Arrays, drawn from the child board.
                    let board = &*board;
                    let shown = self.pn.board_view(board);
                    let key = board_key(self.flats.mark(self.session.edits), doc.index, board, self.drag_view.as_ref().map(|v| v.0), &self.pn.show);
                    let ready = self.board_open.ready(&mut self.board_cache, self.pn.show.rats.then_some(&mut self.rats), ui.ctx(), key, board, &shown);
                    if ready.is_none() {
                        return board_open::notice(ui, rect, &board.name);
                    }
                    if ready == Some(true) {
                        let left = self.layers.iter().filter(|l| !l.visible).map(|l| l.id).collect();
                        sync_layers(&mut self.layers, &mut self.active_layer, view::board_layers(board, &self.board_cache.used_layers()), board.stack.copper_count());
                        self.layer_views.open(&mut self.layers, left, board);
                    }
                    let looks = panels::layer_looks(&self.layers, self.active_layer, &self.pn.show);
                    // A net under the pointer while one is being picked only dims the others, so they can still be found.
                    let lit = match net_pick::hover_net(doc.index, board) {
                        Some(net) => Some(net).into(),
                        None => self.pn.lit(doc.index, self.net_hl.filter(|h| h.0 == doc.index).map(|h| h.1)),
                    };
                    view::board_cached(&p, &xf, &mut self.board_cache, &shown, &looks, self.layers[self.active_layer].id, lit);
                    let held = self.drag_view.as_ref().and_then(|v| v.1.boards.get(doc.index)).map(|b| &**b);
                    if let Some(real) = self.session.project.boards.get(doc.index) {
                        blocked_pours::draw(&p, &xf, &self.blocked.during(real, held, p.ctx()), &self.layers);
                    }
                    if self.pn.show.rats {
                        viewcmds::draw_rats(&p, &xf, board, checks::rats(&mut self.rats, board, self.drag_view.as_ref().and(self.session.project.boards.get(doc.index)).map(|b| &**b)));
                    }
                    if let Some((_, marks)) = self.drc.as_ref().filter(|d| d.0 == doc.index) {
                        let mark_hover = (!over_panel && self.tool == tools::Tool::Select).then(|| resp.hover_pos()).flatten();
                        checks::draw_marks(&p, &xf, doc.index, marks, mark_hover);
                    }
                    if let Some(e) = refused {
                        flat::draw_refusal(&p, rect, &e);
                    }
                }
            }
        }
        if kind == DocKind::Schematic {
            let si = self.docs.get(self.active).map_or(0, |d| d.index);
            view::port_xrefs(&p, &xf, &self.session.project, si);
            self.cross_draw_sheet(&p, &xf, si);
            let pointer = self.dev.cursor.map(|q| xf.p(q)).or_else(|| resp.hover_pos()).filter(|_| !over_panel && self.tool == tools::Tool::Select && !self.opts.paused);
            self.sheet_marks_draw(&p, &xf, si, Some(pointer));
        }
        if let Some(d) = self.docs.get(self.active) {
            self.variant_marks(&p, &xf, kind, d.index);
        }
        self.compare_draw(&p, xf);
        if layer_wheel {
            self.tool_key("pcb.layer.next_signal");
        }
        if !self.net_pick_frame(&resp, &p, xf) && !self.view_frame(&resp, &p, xf) && !self.measure_frame(&resp, &p, xf) && !self.sch_tool_frame(&resp, &p, xf) {
            self.tool_frame(&resp, &p, xf);
        }
        if !self.opts.paused {
            self.canvas_pointer(&resp, over_panel, &xf);
        }
        self.pause_overlay(ui, rect);
        self.active_bar_overlay(ui, rect);
        self.plane_note_overlay(ui.ctx(), rect);
        self.chord_hint(ui.ctx(), rect.min + vec2(12.0, 44.0));
        self.key_toast(ui.ctx(), rect);
    }

    fn active_bar_overlay(&mut self, ui: &mut egui::Ui, canvas: Rect) {
        let mut chosen: Option<String> = None;
        let (name, bar) = if self.kind() == DocKind::Schematic {
            ("schematic", &self.ui.sch_bar)
        } else if self.plan_on() {
            ("planning", &self.ui.plan_bar)
        } else {
            ("pcb", &self.ui.pcb_bar)
        };
        let (keys, context) = (&self.keys, self.context());
        // Over the part of the document no panel covers, on more rows when that is narrow.
        let free = docking::bar_area(canvas);
        let (rows, width) = bar_rows(bar, free.width() - 10.0);
        egui::Area::new(egui::Id::unique(("active_bar", name)))
            .fixed_pos(pos2(free.center().x - width / 2.0, free.top() + 6.0))
            .constrain(false)
            .fade_in(false)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).inner_margin(3.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let bar_id = ui.scope_id();
                    for row in rows {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            for group in row {
                                let tools: Vec<&outline::Node> = if group.children.is_empty() { vec![group] } else { group.children.iter().filter(|n| !n.separator).collect() };
                                let Some(first) = tools.first() else { continue };
                                let saved_id = bar_id.with(("primary_tool", &group.label));
                                let saved = ui.data(|data| data.get_temp::<String>(saved_id));
                                let primary = tools.iter().find(|tool| saved.is_some() && tool.command == saved).unwrap_or(first);
                                let cmd = primary.command.clone().unwrap_or_default();
                                let built = soon::is_built_in(&cmd, context);
                                let r = icons::button(ui, primary.attr("icon").unwrap_or("box"), 26.0);
                                if !built {
                                    // A dot marks a group whose tool is not built yet.
                                    ui.painter().circle_filled(r.rect.right_top() + vec2(-4.0, 4.0), 2.5, solidcraft_theme::Tokens::get().accent);
                                }
                                let tip = format!("{}{}", primary.label, if built { "" } else { " (Soon)" });
                                let r = r.on_hover_text(tip);
                                if tools.len() < 2 {
                                    if r.clicked() {
                                        chosen = Some(cmd);
                                    }
                                    continue;
                                }
                                let (held, just_held) = active_bar_hold(ui, &r);
                                if r.clicked() && !held {
                                    chosen = Some(cmd);
                                }
                                let arrow = icons::chevron_button(ui).on_hover_text(format!("{} tools", group.label));
                                let open = if r.secondary_clicked() || just_held {
                                    Some(egui::SetOpenCommand::Bool(true))
                                } else if arrow.clicked() {
                                    Some(egui::SetOpenCommand::Toggle)
                                } else {
                                    None
                                };
                                let close = if held { egui::PopupCloseBehavior::IgnoreClicks } else { egui::PopupCloseBehavior::CloseOnClickOutside };
                                egui::Popup::menu(&arrow).open_memory(open).close_behavior(close).show(|ui| {
                                    soon_heading(ui, &group.label);
                                    for t in &tools {
                                        let c = t.command.as_deref().unwrap_or_default();
                                        let ready = soon::is_built_in(c, context);
                                        if soon::menu_row(ui, 240.0, t.attr("icon"), &t.label, None, keys.shortcut(c, context).as_deref(), ready).clicked() {
                                            if ready {
                                                ui.data_mut(|data| data.insert_temp(saved_id, c.to_string()));
                                            }
                                            chosen = Some(c.to_string());
                                            ui.close();
                                        }
                                    }
                                });
                            }
                        });
                    }
                });
            });
        if let Some(c) = chosen {
            self.dispatch(&c);
        }
    }
}

/// The Active Bar's groups in rows no wider than `room`, and how wide the bar then is. A tool
/// takes 29 with its gap; the arrow of a group with more tools takes 15.
fn bar_rows(bar: &[outline::Node], room: f32) -> (Vec<Vec<&outline::Node>>, f32) {
    const EDGES: f32 = 5.0;
    let (mut rows, mut width, mut widest) = (vec![Vec::new()], EDGES, 0.0f32);
    for group in bar.iter().filter(|n| !n.separator) {
        let w = if group.children.iter().filter(|n| !n.separator).count() < 2 { 29.0 } else { 44.0 };
        if width + w > room && width > EDGES {
            rows.push(Vec::new());
            width = EDGES;
        }
        width += w;
        widest = widest.max(width);
        rows.last_mut().unwrap().push(group);
    }
    (rows, widest)
}

/// Open the group once after a hold. The subsequent release belongs to the popup,
/// so it must not dispatch the primary tool or dismiss the menu.
pub(super) fn active_bar_hold(ui: &egui::Ui, response: &egui::Response) -> (bool, bool) {
    const HOLD_SECONDS: f64 = 0.6;
    let id = response.id.with("tool_hold");
    let prior = ui.data(|data| data.get_temp::<(f64, bool)>(id));
    let (down, now) = ui.input(|input| {
        // Egui can stop tracking a potential click after its timeout while the
        // button is still held. Once acquired, track the physical button state.
        let owned = prior.is_some() || response.is_pointer_button_down_on();
        (owned && input.pointer.primary_down(), input.time)
    });
    if !down {
        ui.data_mut(|data| data.remove::<(f64, bool)>(id));
        return (prior.is_some_and(|(_, held)| held), false);
    }
    let (start, held) = prior.unwrap_or((now, false));
    let left = start + HOLD_SECONDS - now;
    let just_held = !held && left <= 0.0;
    if !held && !just_held {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    ui.data_mut(|data| data.insert_temp(id, (start, held || just_held)));
    (held || just_held, just_held)
}

/// Under a sheet's drawing: the paper, the grid, then the border and title block from the sheet's
/// template, as the PDF draws them.
pub(super) fn sheet_ground(p: &egui::Painter, rect: Rect, doc: &Doc, project: &coppercraft_model::Project) {
    p.rect_filled(rect, 0.0, Color32::from_gray(0xD8));
    let sheet = project.sheets.get(doc.index);
    let size = sheet.map(|s| s.size).unwrap_or_default();
    let paper = Rect::from_two_pos(doc.to_screen(rect, pos2(0.0, 0.0)), doc.to_screen(rect, pos2(size.x as f32 / view::NM_PER_MIL, size.y as f32 / view::NM_PER_MIL)));
    p.rect_filled(paper, 0.0, view::rgb(sheet.map_or(coppercraft_model::frame::PAPER, |s| coppercraft_model::frame::paper_color(s))));
    if prefs::sheet_grid_visible() {
        grid(p, rect, doc, prefs::sheet_grid() as f32 / view::NM_PER_MIL, Color32::from_gray(0xE4));
    }
    sheet_frame::paint(p, &doc.xf(rect), project, doc.index);
}

/// Under a board's drawing: black, with the Grid Manager's fine and coarse lines (board_props).
pub(super) fn board_ground(p: &egui::Painter, rect: Rect, doc: &Doc) {
    p.rect_filled(rect, 0.0, Color32::from_gray(0x1C));
    let (fine, coarse) = board_props::visible();
    for (step, grey) in [(fine, 0x26), (coarse, 0x32)] {
        if let Some(step) = step {
            grid(p, rect, doc, step, Color32::from_gray(grey));
        }
    }
}

pub(super) fn grid(p: &egui::Painter, rect: Rect, doc: &Doc, step: f32, color: Color32) {
    let px = step * doc.zoom;
    if px < 6.0 {
        return;
    }
    let tl = doc.centre + vec2(-rect.width() / 2.0, rect.height() / 2.0) / doc.zoom;
    let br = doc.centre + vec2(rect.width() / 2.0, -rect.height() / 2.0) / doc.zoom;
    let mut x = (tl.x / step).floor() * step;
    while x <= br.x {
        let s = doc.to_screen(rect, pos2(x, 0.0));
        p.vline(s.x, rect.y_range(), Stroke::new(1.0, color));
        x += step;
    }
    let mut y = (br.y / step).floor() * step;
    while y <= tl.y {
        let s = doc.to_screen(rect, pos2(0.0, y));
        p.hline(rect.x_range(), s.y, Stroke::new(1.0, color));
        y += step;
    }
}
