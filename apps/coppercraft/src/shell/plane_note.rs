//! Routing on an internal plane is refused, since a plane is negative and takes no tracks. A note
//! over the board says so, with the button that makes the plane a signal layer.

use super::Shell;
use super::live_route::Live;
use super::tools::Tool;
use coppercraft_model::{copper, pcb};
use egui::{Rect, RichText, vec2};
use serde_json::json;

/// A plane the track could not go on.
pub struct PlaneNote {
    board: usize,
    /// Its place among the copper layers, from the top.
    at: u8,
    /// The layer the track was started on instead; none when it was to change to the plane.
    instead: Option<String>,
}

impl Shell {
    /// Offer to make copper layer `l` of `board` a signal layer, if it is an internal plane.
    pub(super) fn plane_noted(&mut self, board: usize, l: pcb::Layer, instead: Option<&str>) {
        let Some(b) = self.session.project.boards.get(board).filter(|b| copper::plane(b, l).is_some()) else { return };
        self.plane_note = copper::position(&copper::layers(b), l).map(|at| PlaneNote { board, at: at as u8, instead: instead.map(str::to_string) });
    }

    /// Make the plane a signal layer, and put the track that was to go on it there.
    pub(super) fn plane_to_signal(&mut self) {
        let Some(note) = self.plane_note.take() else { return };
        let Some(b) = self.session.project.boards.get(note.board) else { return };
        let copper = |l: &(usize, &pcb::StackLayer)| matches!(l.1.kind, pcb::StackKind::Signal | pcb::StackKind::Plane);
        let Some((row, was)) = b.stack.layers.iter().enumerate().filter(copper).nth(note.at.into()).map(|(i, l)| (i, l.layer)) else { return };
        let live = self.live.take();
        if self.engine("pcb.stackup.layer", json!({"board": note.board, "layer": row, "kind": "signal"})).is_none() {
            self.live = live;
            return;
        }
        // An imported plane has a new number as a signal layer: its tab stays the same one.
        let now = pcb::Layer::Copper(note.at);
        self.layers.iter_mut().filter(|l| Some(l.id) == was).for_each(|l| l.id = now);
        self.live = live;
        match (&self.live, &note.instead) {
            (Some(l), Some(_)) if l.unmoved() => self.live_restart(note.at),
            (Some(_), Some(_)) => self.live_again(),
            (Some(_), None) => {
                self.live_again();
                self.route_layer_to(|_| note.at);
            }
            (None, _) => self.active_layer = self.layers.iter().position(|l| l.id == now).unwrap_or(self.active_layer),
        }
    }

    /// The note, at the bottom of the part of the board that no panel covers, while the route tool is in hand.
    pub(super) fn plane_note_overlay(&mut self, ctx: &egui::Context, canvas: Rect) {
        let on = self.live.as_ref().map(Live::board).or_else(|| self.board_index());
        if !matches!(self.tool, Tool::Route { .. }) || self.plane_note.as_ref().is_some_and(|n| Some(n.board) != on) {
            self.plane_note = None;
        }
        let Some(note) = &self.plane_note else { return };
        let Some(name) = self.session.project.boards.get(note.board).and_then(|b| copper::plane(b, pcb::Layer::Copper(note.at))) else {
            self.plane_note = None;
            return;
        };
        let says = match &note.instead {
            Some(on) => format!("Tracks cannot go on it, so this one is on {on}."),
            None => "Tracks cannot go on it, so this one stays on its layer.".into(),
        };
        let free = super::docking::bar_area(canvas);
        let (mut make, mut close) = (false, false);
        egui::Area::new(egui::Id::unique("plane_note")).pivot(egui::Align2::CENTER_BOTTOM).fixed_pos(free.center_bottom() - vec2(0.0, 64.0)).order(egui::Order::Foreground).fade_in(false).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(10.0).show(ui, |ui| {
                ui.set_max_width(420.0);
                ui.label(RichText::new(format!("{name} is an internal plane")).strong());
                ui.label(says);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    make = ui.button("Make this a signal layer").on_hover_text("Its polygons stay, as ordinary polygons. Repour them after routing. Undo makes it a plane again.").clicked();
                    close = ui.button("Close").clicked();
                });
            });
        });
        if make {
            self.plane_to_signal();
        } else if close {
            self.plane_note = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{DocKind, focus::tests::Rig};
    use coppercraft_model::geom::{Point, mm, pt};
    use coppercraft_model::pcb::{Layer, LayerStack, StackKind, StackLayer};

    fn p(x: f64, y: f64) -> Point {
        pt(mm(x), mm(y))
    }

    /// The route tool on a board of signal, plane, plane, signal, numbered as here or as imported.
    fn rig(made_here: bool) -> Rig {
        let row = |i: u8| {
            let plane = matches!(i, 1 | 2);
            let layer = if plane && !made_here { Layer::Plane(i - 1) } else { Layer::Copper(i) };
            StackLayer { layer: Some(layer), name: format!("L{}", i + 1), kind: if plane { StackKind::Plane } else { StackKind::Signal }, thickness: 35_000, material: String::new(), dielectric_constant: None, ply: None, altium: None }
        };
        let mut r = Rig::new(DocKind::Pcb);
        r.s.session.project.boards[0].stack = LayerStack { layers: (0..4).map(row).collect() };
        let tabs = crate::view::board_layers(&r.s.session.project.boards[0], &[]);
        crate::shell::sync_layers(&mut r.s.layers, &mut r.s.active_layer, tabs, 4);
        r.s.dispatch("pcb.route.interactive");
        r
    }

    fn on(r: &Rig) -> Option<Layer> {
        r.s.live.as_ref().map(|l| l.route().layer())
    }

    #[test]
    fn a_track_started_on_a_plane_can_make_it_a_signal_layer_and_go_there() {
        for made_here in [true, false] {
            let mut r = rig(made_here);
            r.s.active_layer = 1;
            r.s.live_click(p(20.0, 20.0), None);
            assert_eq!(on(&r), Some(Layer::Copper(0)), "made here {made_here}");
            r.frame(vec![]);
            assert!(r.s.plane_note.is_some(), "made here {made_here}");
            r.s.plane_to_signal();
            assert_eq!((on(&r), r.s.layers[r.s.active_layer].id), (Some(Layer::Copper(1)), Layer::Copper(1)), "made here {made_here}: {:?}", r.s.messages.last());
            r.s.live_move(p(30.0, 20.0));
            r.s.live_click(p(30.0, 20.0), None);
            r.s.live_finish();
            let b = &r.s.session.project.boards[0];
            assert!(b.items.iter().any(|i| matches!(i.kind, pcb::Kind::Track { layer: Layer::Copper(1), .. })), "made here {made_here}");
            // The track and the layer are two steps to undo.
            r.s.session.undo();
            assert_eq!(r.s.session.project.boards[0].stack.layers[1].kind, StackKind::Signal);
            r.s.session.undo();
            assert_eq!(r.s.session.project.boards[0].stack.layers[1].kind, StackKind::Plane);
        }
    }

    #[test]
    fn a_track_that_was_to_change_to_a_plane_goes_there_from_where_it_was() {
        for made_here in [true, false] {
            let mut r = rig(made_here);
            r.s.active_layer = 0;
            r.s.live_click(p(20.0, 20.0), None);
            r.s.live_move(p(30.0, 20.0));
            r.s.route_layer_to(|_| 2);
            assert_eq!(on(&r), Some(Layer::Copper(0)), "made here {made_here}");
            assert!(r.s.plane_note.is_some(), "made here {made_here}");
            // The pointer goes to the button: the track does not follow it.
            r.s.live_move(p(45.0, 5.0));
            r.s.plane_to_signal();
            assert_eq!(on(&r), Some(Layer::Copper(2)), "made here {made_here}: {:?}", r.s.messages.last());
            assert_eq!(r.s.live.as_ref().map(|l| l.route().anchor()), Some(p(30.0, 20.0)), "made here {made_here}");
        }
    }

    #[test]
    fn the_note_goes_with_the_tool() {
        let mut r = rig(true);
        r.s.active_layer = 1;
        r.s.live_click(p(20.0, 20.0), None);
        r.frame(vec![]);
        assert!(r.s.plane_note.is_some());
        r.s.live_finish();
        r.s.tool = Tool::Select;
        r.frame(vec![]);
        assert!(r.s.plane_note.is_none());
    }
}
