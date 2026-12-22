//! Interactive Routing (P,T) started on a net of a differential pair offers to route the pair:
//! a small list at the cursor, "USB_D is a differential pair: Route as pair (P,I) / Single track".
//! Route as pair switches to the pair tool at that pad, at the pair's rule width and gap (an
//! impedance profile's when the rule names one). The answer is kept for the session unless
//! Preferences > PCB Editor > Grids turns that off.

use super::Shell;
use super::tools::Tool;
use coppercraft_model::geom::{Coord, Point};
use egui::Color32;
use std::sync::Mutex;

/// A route start waiting for Route as pair or Single track.
pub struct Offer {
    at: Point,
    copper: Option<Option<String>>,
    pair: String,
    /// The pad the route started on: (designator, centre).
    pad: Option<(String, Point)>,
    hint: String,
    /// 0 Route as pair, 1 Single track.
    sel: usize,
}

#[derive(Default)]
struct State {
    offer: Option<Offer>,
    /// The session's answer: Some(true) routes pairs, Some(false) single tracks.
    chosen: Option<bool>,
}

thread_local! {
    static STATE: &'static Mutex<State> = Box::leak(Box::default());
}

fn st() -> std::sync::MutexGuard<'static, State> {
    STATE.with(|s| s.lock().unwrap_or_else(|e| e.into_inner()))
}

fn mm(c: Coord) -> String {
    format!("{}mm", (c as f64 / 1e3).round() / 1e3)
}

const ROWS: [&str; 2] = ["Route as pair (P,I)", "Single track"];

impl Shell {
    /// The pair's width, gap and impedance target on the current layer, as one line.
    pub(super) fn pair_hint(&self, name: &str) -> Option<String> {
        let b = self.board_index().and_then(|i| self.session.project.boards.get(i))?;
        let pair = coppercraft_route::pairs(b).into_iter().find(|p| p.name == name)?;
        let layer = self.layers.get(self.active_layer).map(|l| l.id).filter(|l| matches!(l, coppercraft_model::pcb::Layer::Copper(_)));
        let r = coppercraft_route::pair_rules(b, &pair, layer);
        let target = match r.target.map(|z| (z * 10.0).round() / 10.0) {
            Some(z) if r.solved => format!(", {z} ohm differential"),
            Some(z) => format!(", {z} ohm differential (the profile does not solve on this layer: check the stackup in Layer Stack Manager)"),
            None => String::new(),
        };
        Some(format!("{name}: {} tracks, {} gap{target}", mm(r.width), mm(r.gap)))
    }

    /// The first click of Interactive Routing at `at` on `copper`: true when the net belongs to a
    /// pair and the click became an offer (or went straight to the pair tool).
    pub(super) fn pair_offer_start(&mut self, at: Point, copper: &Option<Option<String>>, tol: Coord) -> bool {
        if st().offer.is_some() {
            return true;
        }
        let Some(Some(net)) = copper else { return false };
        let Some(b) = self.board_index().and_then(|i| self.session.project.boards.get(i)) else { return false };
        let Some(id) = b.nets.iter().position(|n| &n.name == net).map(|i| coppercraft_model::pcb::NetId(i as u32)) else { return false };
        let Some(pair) = coppercraft_route::pairs(b).into_iter().find(|p| p.pos == id || p.neg == id) else { return false };
        let pad = super::pair_tools::pad_under(b, at, tol).filter(|(_, _, n)| *n == Some(id)).map(|(d, c, _)| (d, c));
        let hint = self.pair_hint(&pair.name).unwrap_or_default();
        let offer = Offer { at, copper: copper.clone(), pair: pair.name, pad, hint, sel: 0 };
        let chosen = st().chosen.filter(|_| super::prefs::get().pair_remember);
        match chosen {
            Some(as_pair) => {
                st().offer = Some(offer);
                self.pair_offer_done(Some(as_pair));
                as_pair
            }
            None => {
                st().offer = Some(offer);
                true
            }
        }
    }

    /// The pair and the selected row while the offer is open.
    #[cfg(test)]
    pub(super) fn pair_offer_rows(&self) -> Option<(String, usize)> {
        st().offer.as_ref().map(|o| (o.pair.clone(), o.sel))
    }

    /// Answer the offer: Some(true) routes the pair, Some(false) a single track, None drops it.
    fn pair_offer_done(&mut self, as_pair: Option<bool>) {
        let Some(o) = st().offer.take() else { return };
        let Some(as_pair) = as_pair else { return };
        st().chosen = Some(as_pair);
        if as_pair {
            let from = o.pad.map(|(d, c)| (d, o.pair.clone(), c));
            let next = if from.is_some() { "click the pair's pads on the other part" } else { "click a pad of the pair to start" };
            self.messages.push(format!("Route as pair: {} ({next})", o.hint));
            self.tool = Tool::DiffPair { from };
        } else {
            self.live_click(o.at, o.copper);
        }
    }

    /// One key while the offer is open ("Up", "Down", "Enter", "Esc", "I"); true when it took it.
    pub(super) fn pair_offer_key(&mut self, key: &str) -> bool {
        let Some(sel) = st().offer.as_ref().map(|o| o.sel) else { return false };
        match key {
            "Up" | "ArrowUp" | "Down" | "ArrowDown" => {
                if let Some(o) = st().offer.as_mut() {
                    o.sel = 1 - sel;
                }
            }
            "Enter" => self.pair_offer_done(Some(sel == 0)),
            "I" | "P" => self.pair_offer_done(Some(true)),
            "Esc" | "Escape" => self.pair_offer_done(None),
            _ => {}
        }
        true
    }

    /// While the offer is open it has the keyboard: true when it took this frame's keys.
    pub(super) fn pair_offer_keys(&mut self, ctx: &egui::Context) -> bool {
        if st().offer.is_none() {
            return false;
        }
        for (k, name) in [(egui::Key::ArrowUp, "Up"), (egui::Key::ArrowDown, "Down"), (egui::Key::Enter, "Enter"), (egui::Key::Escape, "Esc"), (egui::Key::I, "I"), (egui::Key::P, "P")] {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k)) {
                self.pair_offer_key(name);
            }
        }
        true
    }

    /// Draw the offer beside the start point.
    pub(super) fn pair_offer_popup(&mut self, ctx: &egui::Context, p: &egui::Painter, xf: &crate::view::Xf) {
        if !matches!(self.tool, Tool::Route { .. }) {
            st().offer = None;
            return;
        }
        let Some((at, pair, hint, sel)) = st().offer.as_ref().map(|o| (o.at, o.pair.clone(), o.hint.clone(), o.sel)) else { return };
        let c = xf.p(at);
        p.circle_stroke(c, 6.0, egui::Stroke::new(1.5, Color32::from_rgb(0x40, 0xE0, 0xFF)));
        let mut chosen = None;
        egui::Area::new(egui::Id::unique("pair_offer")).fixed_pos(c + egui::vec2(14.0, 10.0)).constrain(true).order(egui::Order::Foreground).fade_in(false).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(200.0);
                ui.strong(format!("{pair} is a differential pair"));
                for (i, row) in ROWS.iter().enumerate() {
                    if ui.selectable_label(i == sel, *row).clicked() {
                        chosen = Some(i == 0);
                    }
                }
                if !hint.is_empty() {
                    ui.weak(hint);
                }
            });
        });
        if let Some(c) = chosen {
            self.pair_offer_done(Some(c));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DocKind, Shell};
    use super::*;
    use serde_json::json;

    /// The blanket fixture: a schematic blanket puts USB_D_P/N and ETH_TX_P/N in HighSpeed with
    /// pairs and a 90R diff profile; Update PCB carries them to the board.
    fn blanket_shell() -> Shell {
        let mut s = Shell::new(&egui::Context::default(), None);
        let r = |s: &mut Shell, id: &str, v: serde_json::Value| s.session.run(id, v).unwrap_or_else(|e| panic!("{id}: {e}"));
        // The new project's one empty sheet, as in parts' blanket test.
        let sheet = 0;
        for (i, name) in ["USB_D_P", "USB_D_N", "ETH_TX_P", "ETH_TX_N", "SLOW"].iter().enumerate() {
            let y = format!("{}mil", 1000 + 500 * i);
            // Two resistors, their facing pins joined by a wire that carries the net label (Update PCB
            // brings only nets with pins).
            let base = if i < 4 { 1300 } else { 5800 };
            for (k, x) in [base, base + 700].into_iter().enumerate() {
                r(&mut s, "sch.place.part", json!({"sheet": sheet, "part": "RES-0603", "at": [format!("{x}mil"), y.as_str()], "designator": format!("R{}", 2 * i + k + 1)}));
            }
            let (w0, w1) = (format!("{}mil", base + 200), format!("{}mil", base + 500));
            r(&mut s, "sch.place.wire", json!({"sheet": sheet, "points": [[w0.as_str(), y.as_str()], [w1.as_str(), y.as_str()]]}));
            r(&mut s, "sch.place.net_label", json!({"sheet": sheet, "at": [w0, y], "text": name}));
        }
        r(&mut s, "sch.place.directives.blanket", json!({"sheet": sheet, "a": ["1000mil", "800mil"], "b": ["3000mil", "2700mil"], "name": "HighSpeed 90R", "class": "HighSpeed", "differential_pairs": true, "impedance": "90R diff"}));
        r(&mut s, "pcb.update_from_schematic", json!({"board": 0}));
        let b = &s.session.project.boards[0];
        assert!(b.classes.iter().any(|c| c.name == "HighSpeed" && c.nets.len() == 4), "the blanket's class reaches the board");
        assert!(b.impedance.iter().any(|p| p.name == "90R diff"), "and its impedance profile");
        // Copper on USB_D_P, USB_D_N and SLOW to start routes from, below the board where nothing else is.
        r(&mut s, "pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, "-50mm"], ["10mm", "-50mm"]], "width": "0.2mm", "net": "USB_D_P"}));
        r(&mut s, "pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, "-60mm"], ["10mm", "-60mm"]], "width": "0.2mm", "net": "SLOW"}));
        // The board finds a pair only when both its nets are on it.
        r(&mut s, "pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, "-55mm"], ["10mm", "-55mm"]], "width": "0.2mm", "net": "USB_D_N"}));
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Pcb).expect("the new project has a board");
        s
    }

    fn start(s: &mut Shell, y_mm: i64) -> bool {
        s.dispatch("pcb.route.interactive");
        let at = Point { x: 10_000_000, y: y_mm * 1_000_000 };
        s.pair_offer_start(at, &Some(view_net(s, at)), 100_000)
    }

    fn view_net(s: &Shell, at: Point) -> Option<String> {
        let b = &s.session.project.boards[0];
        crate::view::copper_at(b, at, 100_000).flatten().and_then(|n| b.net_name(n)).map(str::to_string)
    }

    #[test]
    fn a_rejected_destination_keeps_the_pair_start_pad() {
        use super::super::tools::Click;

        let mut s = blanket_shell();
        for (designator, x) in [("R1", "10mm"), ("R2", "20mm"), ("R5", "30mm")] {
            s.session.run("pcb.component.place", json!({"board": 0, "designator": designator, "at": [x, "10mm"]})).unwrap();
        }
        let pad = |designator: &str, number: &str| {
            let board = &s.session.project.boards[0];
            let part = board.components.iter().find(|c| c.designator == designator).unwrap();
            part.footprint.items.iter().find_map(|i| match &i.kind {
                coppercraft_model::pcb::Kind::Pad(p) if p.name == number => Some(part.placement.apply(p.at)),
                _ => None,
            }).unwrap()
        };
        let start = pad("R1", "2");
        let incomplete = pad("R2", "1");
        let wrong_pair = pad("R5", "2");
        assert!(s.pair_tool("pcb.route.diff_pair"));
        assert!(s.pair_tool_click(start, Click::Left, 100_000));
        let chosen = Tool::DiffPair { from: Some(("R1".into(), "USB_D".into(), start)) };
        assert!(s.tool == chosen);
        let before = s.session.project.boards[0].items.clone();
        for target in [wrong_pair, incomplete] {
            assert!(s.pair_tool_click(target, Click::Left, 100_000));
            assert!(s.tool == chosen, "the dashed line still starts at the selected pad");
            assert_eq!(s.session.project.boards[0].items, before);
        }

        // An explicit pair may share the negative net of a pair inferred from names.
        s.session.run("pcb.diff_pair.delete", json!({"name": "USB_D"})).unwrap();
        s.session.run("pcb.diff_pair.set", json!({"name": "AUX", "positive": "SLOW", "negative": "USB_D_N"})).unwrap();
        let board = &mut s.session.project.boards[0];
        let neg = board.net("USB_D_N").unwrap();
        let r2 = board.components.iter_mut().find(|c| c.designator == "R2").unwrap();
        for item in &mut r2.footprint.items {
            if let coppercraft_model::pcb::Kind::Pad(p) = &mut item.kind
                && p.name == "1"
            {
                p.net = Some(neg);
                item.net = Some(neg);
            }
        }
        let first = coppercraft_route::pairs(board).into_iter().find(|p| p.pos == neg || p.neg == neg).unwrap();
        assert_eq!(first.name, "AUX");
        let error = s.session.run("pcb.route.diff_pair", json!({"board": 0, "from": "R1", "to": "R2", "pair": "USB_D"})).unwrap_err();
        assert!(s.pair_tool_click(incomplete, Click::Left, 100_000));
        assert_eq!(s.messages.items.last().unwrap().text, error.to_string());
        assert!(s.tool == chosen, "the selected pair and its start pad stay fixed");
    }

    #[test]
    fn a_route_started_on_a_pair_offers_the_pair() {
        let mut s = blanket_shell();
        // The pair's rules name the 90R diff profile: the hint carries the target.
        let b = &s.session.project.boards[0];
        let pair = coppercraft_route::pairs(b).into_iter().find(|p| p.name == "USB_D").expect("USB_D pair");
        let class = b.classes.iter().find(|c| c.name == "HighSpeed").expect("class");
        assert!(class.nets.iter().any(|n| n == "USB_D_P"), "class nets {:?}, pair {pair:?}", class.nets);
        let rule = b.rules.iter().find(|r| r.name() == "HighSpeed diff pair").unwrap_or_else(|| panic!("rules {:?}", b.rules.iter().map(|r| r.name()).collect::<Vec<_>>()));
        assert_eq!((rule.scope1(), rule.get("IMPEDANCEPROFILE"), rule.enabled()), ("InNetClass('HighSpeed')", Some("90R diff"), true));
        let rules = coppercraft_route::pair_rules(b, &pair, None);
        assert_eq!(rules.target, Some(90.0), "{rules:?}");
        // Starting on SLOW routes at once; starting on USB_D_P asks.
        assert!(!start(&mut s, -60));
        assert!(s.pair_offer_rows().is_none());
        assert!(start(&mut s, -50));
        assert_eq!(s.pair_offer_rows(), Some(("USB_D".to_string(), 0)));
        assert!(s.live.is_none(), "nothing starts until the offer is answered");
        let hint = s.pair_hint("USB_D").unwrap();
        assert!(hint.contains("90 ohm differential"), "{hint}");
        // Single track starts the ordinary route.
        s.pair_offer_key("Down");
        assert!(s.pair_offer_key("Enter"));
        assert!(s.live.is_some());
        s.live = None;
        // Remembered for the session (when Preferences keep it): the next start on the pair routes
        // a single track again without asking.
        if super::super::prefs::get().pair_remember {
            assert!(!start(&mut s, -50));
            assert!(s.pair_offer_rows().is_none() && s.live.is_some());
        }
        s.live = None;
        // Route as pair switches to the pair tool.
        st().chosen = None;
        assert!(start(&mut s, -50));
        s.pair_offer_key("I");
        assert!(matches!(s.tool, Tool::DiffPair { .. }));
        st().chosen = None;
    }
}
