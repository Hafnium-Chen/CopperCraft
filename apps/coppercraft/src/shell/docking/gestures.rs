//! The pointer on a panel's header: its menu, its buttons, and dragging it by script.

use super::*;

impl Docking {
    /// Queue the pointer events that drag `panel` by its header to `target`.
    pub(super) fn script_drag(&mut self, panel: &str, target: &str, hold: bool) -> Result<(), String> {
        let frame = self.host.frame().ok_or("panels not drawn yet")?;
        let id = instance(&format!("view.panel.{panel}")).ok_or("bad panel id")?;
        let centre = |t: &HostPointerTarget| frame.controls.iter().find(|c| c.target == HostControlTarget::Pointer(t.clone())).map(|c| egui_rect(c.bounds).center());
        let start = centre(&HostPointerTarget::Tab { instance: id.clone() }).or_else(|| centre(&HostPointerTarget::Header { instance: id.clone() })).ok_or(format!("{panel} has no header on screen"))?;
        let cap = egui_rect(frame.layout.capacity);
        let end = match target {
            "left" => egui::pos2(cap.left() + 6.0, cap.center().y),
            "right" => egui::pos2(cap.right() - 6.0, cap.center().y),
            "bottom" => egui::pos2(cap.center().x, cap.bottom() - 6.0),
            "float" => frame.layout.viewport.map(|v| egui_rect(v).center()).unwrap_or(cap.center()),
            // `<panel>` joins its tabs; `<panel>.above` / `.below` splits its column at that edge.
            other => {
                let (name, edge) = other.split_once('.').unwrap_or((other, ""));
                let other = instance(&format!("view.panel.{name}")).ok_or("bad target")?;
                let s = frame.layout.sections.iter().find(|s| s.instance == other || s.tabs.iter().any(|t| t.instance == other)).ok_or(format!("{target} is not on screen"))?;
                let outer = egui_rect(s.outer);
                match edge {
                    // The middle of each split band (the top 56 points, the bottom third), clear
                    // of the window-edge targets a point at the very edge would hit.
                    "above" => egui::pos2(outer.center().x, outer.top() + 56.0_f32.min(outer.height() * 0.25) / 2.0),
                    "below" => egui::pos2(outer.center().x, outer.bottom() - outer.height() / 6.0),
                    _ => egui_rect(s.tab_strip.unwrap_or(s.header)).center(),
                }
            }
        };
        use egui::{Event, Modifiers, PointerButton};
        let q = &mut self.script.events;
        q.push_back(vec![Event::PointerMoved(start)]);
        q.push_back(vec![Event::PointerButton { pos: start, pressed: true, button: PointerButton::Primary, modifiers: Modifiers::NONE }]);
        for i in 1..=12 {
            q.push_back(vec![Event::PointerMoved(start + (end - start) * (i as f32 / 12.0))]);
        }
        q.push_back(vec![]);
        q.push_back(vec![]);
        if !hold {
            q.push_back(vec![Event::PointerButton { pos: end, pressed: false, button: PointerButton::Primary, modifiers: Modifiers::NONE }]);
            q.push_back(vec![]);
            q.push_back(vec![]);
        }
        Ok(())
    }

    /// Feed the next scripted pointer events into this frame's input.
    pub(in crate::shell) fn raw_input(&mut self, raw: &mut egui::RawInput) {
        if let Some(events) = self.script.events.pop_front() {
            raw.events.retain(|e| !matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::PointerGone));
            raw.events.extend(events);
            // A headless shot window never has focus, and the host ignores input without it.
            raw.focused = true;
        }
    }

    /// A right-click on a panel's title bar or on one of its tabs is ours: take it out of the input
    /// (the host would open its own menu) and remember where and on which panel.
    pub(in crate::shell) fn intercept_menu(&mut self, raw: &mut egui::RawInput) {
        let Some(frame) = self.host.frame() else { return };
        let hit = |p: egui::Pos2| {
            frame.layout.sections.iter().filter(|s| !s.peek).find(|s| egui_rect(s.header).contains(p)).map(|s| {
                s.tabs.iter().find(|t| egui_rect(t.bounds).contains(p)).map_or_else(|| s.instance.clone(), |t| t.instance.clone())
            })
        };
        // The host draws the panel headers and gives us no ui for them, so we cannot use
        // `ui.interact` on a header button here; its press and release are tracked on the raw
        // pointer events instead. (A header hook in the ui-kit would replace this.)
        let buttons = self.header_button_rects();
        let over = |p: egui::Pos2| buttons.iter().find(|(_, _, r)| r.contains(p)).map(|(i, k, r)| (i.clone(), *k, *r));
        let (mut held, mut clicked) = (self.held.clone(), None);
        let mut opened = None;
        raw.events.retain(|e| match e {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. } => match over(*pos) {
                Some((i, k, _)) if *pressed => {
                    held = Some((i, k));
                    false
                }
                Some((i, k, r)) if held.as_ref() == Some(&(i.clone(), k)) => {
                    held = None;
                    clicked = Some((i, k, r));
                    false
                }
                _ => {
                    if !*pressed {
                        held = None;
                    }
                    true
                }
            },
            _ => true,
        });
        self.held = held;
        if clicked.is_some() {
            self.clicked = clicked;
        }
        raw.events.retain(|e| match e {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, .. } => match hit(*pos) {
                Some(i) => {
                    if *pressed {
                        opened = Some((*pos, i));
                    }
                    false
                }
                None => true,
            },
            _ => true,
        });
        if opened.is_some() {
            self.menu = opened;
        }
    }

    /// Where the card header buttons are: right-aligned on each presented section's header.
    fn header_button_rects(&self) -> Vec<(InstanceId, Header, egui::Rect)> {
        let Some(frame) = self.host.frame() else { return vec![] };
        let mut out = vec![];
        for s in frame.layout.sections.iter().filter(|s| !s.peek) {
            let h = egui_rect(s.header);
            if h.width() < 160.0 {
                continue;
            }
            let size = egui::vec2(HEADER_BUTTON, HEADER_BUTTON);
            let close = egui::Rect::from_center_size(egui::pos2(h.right() - 4.0 - HEADER_BUTTON / 2.0, h.center().y), size);
            out.push((s.instance.clone(), Header::Close, close));
            out.push((s.instance.clone(), Header::Menu, close.translate(egui::vec2(-HEADER_BUTTON - 2.0, 0.0))));
        }
        out
    }

    /// Paints the header buttons and carries out a click on one: the menu button opens the panel menu below it, the close button closes the panel.
    pub(super) fn header_buttons(&mut self, ctx: &egui::Context, models: &Models) -> Option<String> {
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, self.menu_id.with("header")));
        let hover = ctx.pointer_hover_pos();
        let ink = ctx.global_style().visuals.text_color();
        for (_, kind, r) in self.header_button_rects() {
            if hover.is_some_and(|p| r.contains(p)) {
                painter.rect_filled(r, 4.0, ink.gamma_multiply(0.18));
            }
            let name = if kind == Header::Menu { "panel-menu" } else { "panel-close" };
            super::super::icons::paint(&painter, r.shrink(3.0), name, ink.gamma_multiply(0.8));
        }
        let (panel, kind, rect) = self.clicked.take()?;
        match kind {
            Header::Menu => {
                self.menu = Some((rect.left_bottom(), panel));
                None
            }
            Header::Close => self.apply(models, vec![Mutation::Close { instance: panel }]).err().map(|e| format!("panels: {e}")),
        }
    }

    pub(in crate::shell) fn scripted(&self) -> bool {
        !self.script.events.is_empty()
    }

    /// Where a panel goes when docked to `zone`: a tab of the section already there, else a section of its own.
    fn dock_destination(&self, zone: Zone, panel: &InstanceId) -> Destination {
        let layout = self.runtime.layout().layout();
        match layout.sections.iter().find(|s| s.location == SectionLocation::Dock { zone } && !s.tabs.contains(panel)) {
            Some(s) => Destination::JoinTab { section: s.id.clone(), index: s.tabs.len() },
            None => Destination::NewSection { section: section(&format!("{}.{}", zone_name(zone), panel.0.trim_start_matches("view.panel."))), index: 0, location: SectionLocation::Dock { zone }, size: Size { width: SIDE, height: 260.0 } },
        }
    }

    /// Draw the panel menu if one is open, and apply what was picked. `title` names a panel for Group With.
    pub(super) fn show_menu(&mut self, ctx: &egui::Context, models: &Models, title: &dyn Fn(&InstanceId) -> String) -> Option<String> {
        let (at, panel) = self.menu.clone()?;
        let Ok(section_now) = self.runtime.layout().layout().containing(&panel).cloned() else {
            self.menu = None;
            return None;
        };
        let (h, v) = self.allow.get(&panel.0).copied().unwrap_or((true, true));
        let floating = section_now.location.zone() == Zone::Floating;
        let others: Vec<(SectionId, String)> = self.runtime.layout().layout().sections.iter().filter(|s| s.id != section_now.id).map(|s| (s.id.clone(), title(&s.active))).collect();
        let maximized = self.unmaximized.contains_key(&panel.0);
        let mut pick = None;
        let area = egui::Area::new(self.menu_id).order(egui::Order::Foreground).fixed_pos(egui::pos2(at.x.min(ctx.content_rect().right() - 200.0), at.y.min(ctx.content_rect().bottom() - 160.0))).show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_min_width(170.0);
                ui.menu_button("Allow Dock", |ui| {
                    let (mut nh, mut nv) = (h, v);
                    ui.checkbox(&mut nh, "Horizontally").on_hover_text("May dock to the bottom edge");
                    ui.checkbox(&mut nv, "Vertically").on_hover_text("May dock to the left and right edges");
                    if (nh, nv) != (h, v) {
                        pick = Some(Pick::Allow(nh, nv));
                        ui.close();
                    }
                });
                ui.add_enabled_ui(!others.is_empty(), |ui| {
                    ui.menu_button("Group With", |ui| {
                        for (id, name) in &others {
                            if ui.button(name).clicked() {
                                pick = Some(Pick::Group(id.clone()));
                                ui.close();
                            }
                        }
                    });
                });
                if !floating && ui.button("Float").clicked() {
                    pick = Some(Pick::Float);
                }
                if floating && ui.button(if maximized { "Restore" } else { "Maximize" }).clicked() {
                    pick = Some(if maximized { Pick::Restore } else { Pick::Maximize });
                }
                ui.separator();
                if ui.button("Close").clicked() {
                    pick = Some(Pick::Close);
                }
            });
        });
        let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) || pick.is_some() {
            self.menu = None;
        }
        let pick = pick?;
        if let Pick::Allow(nh, nv) = pick {
            return self.set_allow(models, &panel, at, nh, nv).err().map(|e| format!("panels: {e}"));
        }
        let mutations = match pick {
            Pick::Allow(..) => vec![],
            Pick::Float => vec![self.float_move(&panel, at)],
            Pick::Group(id) => {
                let index = self.runtime.layout().layout().sections.iter().find(|s| s.id == id).map_or(0, |s| s.tabs.len());
                vec![Mutation::Move { instance: panel.clone(), destination: Destination::JoinTab { section: id, index } }]
            }
            Pick::Maximize => {
                let cap = self.host.frame().map(|f| egui_rect(f.layout.capacity));
                match (cap, &section_now.location) {
                    (Some(cap), SectionLocation::Floating { origin }) => {
                        self.unmaximized.insert(panel.0.clone(), (*origin, section_now.size));
                        vec![Mutation::SetFloatingRect { section: section_now.id.clone(), origin: Point { x: cap.min.x + 8.0, y: cap.min.y + 8.0 }, size: Size { width: cap.width() - 16.0, height: cap.height() - 16.0 } }]
                    }
                    _ => vec![],
                }
            }
            Pick::Restore => match self.unmaximized.remove(&panel.0) {
                Some((origin, size)) => vec![Mutation::SetFloatingRect { section: section_now.id.clone(), origin, size }],
                None => vec![],
            },
            Pick::Close => vec![Mutation::Close { instance: panel.clone() }],
        };
        if mutations.is_empty() {
            return None;
        }
        self.apply(models, mutations).err().map(|e| format!("panels: {e}"))
    }

    /// Allow Dock for `panel`: a panel in a dock it is no longer allowed in moves to one it is
    /// (else floats), then the registry is rebuilt so the host offers no drop target on a barred
    /// side while it is dragged.
    pub(in crate::shell) fn set_allow(&mut self, models: &Models, panel: &InstanceId, at: egui::Pos2, nh: bool, nv: bool) -> PanelResult<()> {
        let zone = self.runtime.layout().layout().containing(panel)?.location.zone();
        let barred = (!nh && is_dock_zone(zone, true)) || (!nv && is_dock_zone(zone, false));
        if barred {
            let mutation = if nv {
                Mutation::Move { instance: panel.clone(), destination: self.dock_destination(Zone::Right, panel) }
            } else if nh {
                Mutation::Move { instance: panel.clone(), destination: self.dock_destination(Zone::Bottom, panel) }
            } else {
                self.float_move(panel, at)
            };
            self.apply(models, vec![mutation])?;
        }
        let before = self.allow.insert(panel.0.clone(), (nh, nv));
        let registry = registry_allowing(&self.nodes, &self.allow);
        let layout = self.runtime.layout().layout().clone();
        match build_runtime(&self.nodes, &registry, layout) {
            Ok(runtime) => {
                self.saved_revision = u64::MAX;
                self.runtime = runtime;
                self.registry = registry;
                self.host.invalidate_geometry();
                Ok(())
            }
            Err(e) => {
                match before {
                    Some(b) => self.allow.insert(panel.0.clone(), b),
                    None => self.allow.remove(&panel.0),
                };
                Err(e)
            }
        }
    }

    pub(super) fn float_move(&self, panel: &InstanceId, at: egui::Pos2) -> Mutation {
        let id = section(&format!("float.{}", panel.0.trim_start_matches("view.panel.")));
        Mutation::Move { instance: panel.clone(), destination: Destination::NewSection { section: id, index: 0, location: SectionLocation::Floating { origin: Point { x: at.x, y: at.y } }, size: Size { width: SIDE, height: 360.0 } } }
    }
}
