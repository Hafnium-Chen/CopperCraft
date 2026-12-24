//! A pour that can never fill, as pours above it in the order cover all of it: striped on the
//! board, and a warning in Properties with Fix This.

use super::{Layer, Shell, prop_rows as rows};
use crate::view::Xf;
use coppercraft_engine::commands::pour_manage::labels;
use coppercraft_model::{Id, Shared, geom::Point, pcb};
use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use std::rc::Rc;

pub const AMBER: Color32 = Color32::from_rgb(0xF0, 0xB0, 0x3F);
const BOX: Color32 = Color32::from_rgb(0x1C, 0x1F, 0x26);
/// Across the stripes: one is this wide, every so many points.
const STRIPE: (f32, f32) = (5.0, 16.0);

/// One pour that never fills.
pub struct Mark {
    pub id: Id,
    layer: pcb::Layer,
    outline: Vec<Point>,
    /// Its net, or its name.
    name: String,
    /// The pours above it, in words.
    by: String,
    several: bool,
}

/// The marks of the boards on screen. Worked out again only when a pour, the stack or a net changed,
/// so neither the view nor another edit pays for them.
#[derive(Default)]
pub struct BlockedPours(Vec<(Shared<pcb::Board>, Rc<Vec<Mark>>)>);

/// Whether both boards have the very same pours, layers and nets.
fn same_pours(a: &pcb::Board, b: &pcb::Board) -> bool {
    fn pours(b: &pcb::Board) -> impl Iterator<Item = &Shared<pcb::Item>> {
        b.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pour(_)))
    }
    let (mut x, mut y) = (pours(a), pours(b));
    loop {
        match (x.next(), y.next()) {
            (None, None) => return a.stack == b.stack && a.nets == b.nets,
            (Some(p), Some(q)) if Shared::same(p, q) => {}
            _ => return false,
        }
    }
}

impl BlockedPours {
    pub fn of(&mut self, b: &Shared<pcb::Board>) -> Rc<Vec<Mark>> {
        let at = self.0.iter().position(|x| x.0.id == b.id);
        if let Some(x) = at.map(|n| &mut self.0[n]) {
            if !Shared::same(&x.0, b) {
                if !same_pours(&x.0, b) {
                    x.1 = Rc::new(marks(b));
                }
                x.0 = b.clone();
            }
            return x.1.clone();
        }
        let new = Rc::new(marks(b));
        self.0.push((b.clone(), new.clone()));
        // Boards of a project closed since are let go.
        if self.0.len() > 8 {
            self.0.remove(0);
        }
        new
    }

    /// The words of [`draw`] once more, over the tint of what is selected on board `b`.
    pub fn say_again(&self, p: &egui::Painter, xf: &Xf, b: &pcb::Board, layers: &[Layer]) {
        for m in self.0.iter().filter(|x| x.0.id == b.id).flat_map(|x| x.1.iter()).filter(|m| m.shows(layers)) {
            say(p, m, Rect::from_points(&m.outline.iter().map(|q| xf.p(*q)).collect::<Vec<_>>()));
        }
    }
}

impl Mark {
    fn shows(&self, layers: &[Layer]) -> bool {
        layers.iter().any(|l| l.id == self.layer && l.visible)
    }
}

fn marks(b: &pcb::Board) -> Vec<Mark> {
    coppercraft_pour::blocked(b).into_iter().filter_map(|x| {
        let pcb::Kind::Pour(p) = &b.items.iter().find(|i| i.id == x.id)?.kind else { return None };
        Some(Mark { id: x.id, layer: p.layer, outline: p.outline.clone(), name: labels(b, &[x.id]), by: labels(b, &x.by), several: x.by.len() > 1 })
    }).collect()
}

/// Stripe each pour of `marks` whose layer shows, and say why where the words fit in it.
pub fn draw(p: &egui::Painter, xf: &Xf, marks: &[Mark], layers: &[Layer]) {
    for m in marks.iter().filter(|m| m.shows(layers)) {
        let mut ring: Vec<Pos2> = m.outline.iter().map(|q| xf.p(*q)).collect();
        let Some(&first) = ring.first() else { continue };
        let bounds = Rect::from_points(&ring);
        let seen = bounds.intersect(p.clip_rect());
        if !seen.is_positive() {
            continue;
        }
        ring.push(first);
        let stripe = Stroke::new(STRIPE.0, AMBER.gamma_multiply(0.6));
        p.extend(stripes(&ring, seen).into_iter().map(|s| Shape::line_segment(s, stripe)));
        p.extend(Shape::dashed_line(&ring, Stroke::new(2.5, AMBER), 9.0, 6.0));
        say(p, m, bounds);
    }
}

/// The 45 degree lines across the closed `ring`, at `seen` of it. They start from the ring's first
/// point, so they stay put on the board while it is panned.
fn stripes(ring: &[Pos2], seen: Rect) -> Vec<[Pos2; 2]> {
    let step = STRIPE.1 * std::f32::consts::SQRT_2;
    let from = ring[0].x + ring[0].y;
    let (lo, hi) = (seen.min.x + seen.min.y, seen.max.x + seen.max.y);
    let mut out = vec![];
    for k in ((lo - from) / step).ceil() as i32..=((hi - from) / step).floor() as i32 {
        // Half a point off the corners, so a line never runs through one.
        let u = from + k as f32 * step + 0.37;
        let mut xs: Vec<f32> = ring.windows(2).filter_map(|e| {
            let (a, b) = (e[0].x + e[0].y - u, e[1].x + e[1].y - u);
            ((a > 0.0) != (b > 0.0)).then(|| e[0].x + (e[1].x - e[0].x) * a / (a - b))
        }).collect();
        xs.sort_by(f32::total_cmp);
        let (left, right) = (seen.min.x.max(u - seen.max.y), seen.max.x.min(u - seen.min.y));
        out.extend(xs.chunks_exact(2).map(|x| (x[0].max(left), x[1].min(right))).filter(|x| x.1 > x.0).map(|(a, b)| [pos2(a, u - a), pos2(b, u - b)]));
    }
    out
}

fn say(p: &egui::Painter, m: &Mark, bounds: Rect) {
    let line = |text: String, size, c| p.layout_no_wrap(text, FontId::proportional(size), c);
    let head = p.layout_no_wrap(format!("{} will never pour", m.name), super::eco::view::bold_font(p.ctx(), 14.0), Color32::WHITE);
    let why = line(format!("{} above it {} all of it", m.by, if m.several { "cover" } else { "covers" }), 13.0, Color32::from_rgb(0xC9, 0xCC, 0xD4));
    let size = vec2(head.size().x.max(why.size().x) + 28.0, head.size().y + why.size().y + 22.0);
    if size.x > bounds.width() || size.y > bounds.height() {
        return;
    }
    let r = Rect::from_center_size(bounds.center(), size);
    p.rect(r, 6.0, BOX, Stroke::new(1.0, AMBER), StrokeKind::Inside);
    let y = r.top() + 9.0;
    p.galley(Align2::CENTER_TOP.anchor_size(pos2(r.center().x, y), head.size()).min, head.clone(), Color32::WHITE);
    p.galley(Align2::CENTER_TOP.anchor_size(pos2(r.center().x, y + head.size().y + 4.0), why.size()).min, why.clone(), Color32::WHITE);
}

/// What Properties says of a pour that never fills.
pub struct Warning {
    pub board: usize,
    pub id: u64,
    pub why: String,
}

impl Shell {
    /// The warning for pour `id`, when it can never fill.
    pub(super) fn blocked_warning(&mut self, board: usize, id: u64) -> Option<Warning> {
        let marks = self.blocked.of(self.session.project.boards.get(board)?);
        let m = marks.iter().find(|m| m.id.0 == id)?;
        let why = if m.several { format!("It is covered by {}, which are higher in the pour order.", m.by) } else { format!("It is enclosed by {}, which is higher in the pour order.", m.by) };
        Some(Warning { board, id, why })
    }

    /// The warning under the header of Properties, with its fix.
    pub(super) fn blocked_band(&mut self, ui: &mut Ui, w: &Warning) {
        rows::warning(ui, AMBER, "This pour will never pour", &w.why, |ui| {
            if rows::filled(ui, "Fix This", "Pour it before the pours that cover it. Nothing is repoured until you ask", AMBER, BOX) {
                self.engine_start("pcb.pour.unblock", json!({"board": w.board, "id": w.id}));
            }
            if rows::button_in(ui, "Pour Manager", 14.0, 32.0).on_hover_text("Tools > Polygon Pours > Polygon Manager: every pour in its order").clicked() {
                self.areas.manager = true;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::popout::fake;
    use super::super::{DocKind, Shell};
    use coppercraft_engine::Sel;
    use coppercraft_model::Shared;
    use egui::{Pos2, Rect, pos2, vec2};
    use serde_json::json;
    use std::rc::Rc;

    /// GND over the whole board and +3V3 inside it, below it in the order. The +3V3 pour is selected.
    fn covered(ctx: &egui::Context) -> (Shell, u64, u64) {
        let mut s = Shell::new(ctx, None);
        let mut run = |id: &str, v| s.session.run(id, v).unwrap();
        run("pcb.outline.rect", json!({"board": 0, "a": [0, 0], "b": ["40mm", "30mm"]}));
        let mut pour = |net: &str, a: u32, b: u32| run("pcb.pour.add", json!({"board": 0, "layer": 0, "net": net, "points": [[format!("{a}mm"), format!("{a}mm")], [format!("{b}mm"), format!("{a}mm")], [format!("{b}mm"), format!("{b}mm")], [format!("{a}mm"), format!("{b}mm")]], "settings": {"remove_islands": false}}))["id"].as_u64().unwrap();
        let (g, v) = (pour("GND", 1, 29), pour("+3V3", 10, 20));
        run("pcb.pour.reorder", json!({"board": 0, "ids": [g, v]}));
        run("edit.select", json!({"items": [Sel::Board { board: 0, id: v }]}));
        s.rebuild_docs();
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Pcb).unwrap();
        (s, g, v)
    }

    fn panel(ctx: &egui::Context, s: &mut Shell, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(360.0, 900.0)));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
            s.view_props(ui);
        });
        out.textures_delta.clear();
        out.shapes.iter().filter_map(|x| if let egui::Shape::Text(t) = &x.shape { Some((t.galley.job.text.clone(), t.visual_bounding_rect())) } else { None }).collect()
    }

    #[test]
    fn properties_warns_of_a_pour_that_never_fills_and_fixes_it_in_one_step() {
        let ctx = egui::Context::default();
        let (mut s, g, v) = covered(&ctx);
        s.jobs.wait_not_at_all();
        let order = |s: &Shell| coppercraft_pour::pour_ids(&s.session.project.boards[0]).iter().map(|i| i.0).collect::<Vec<_>>();
        panel(&ctx, &mut s, vec![]);
        let seen = panel(&ctx, &mut s, vec![]);
        let at = |t: &str| seen.iter().find(|x| x.0 == t).unwrap_or_else(|| panic!("no {t} in {seen:?}")).1;
        at("It is enclosed by GND, which is higher in the pour order.");
        assert_eq!(s.prop("order").as_deref(), Some("2 of 2"));
        let fills = coppercraft_pour::fills_poured();
        for events in fake::click(at("Fix This").center()) {
            panel(&ctx, &mut s, events);
        }
        let start = std::time::Instant::now();
        while s.job_running() && start.elapsed().as_secs() < 60 {
            s.jobs_frame(&ctx);
        }
        assert_eq!((order(&s), coppercraft_pour::fills_poured()), (vec![v, g], fills), "{:?}", s.messages.last());
        assert!(!panel(&ctx, &mut s, vec![]).iter().any(|t| t.0 == "Fix This"));
        assert_eq!(s.prop("order").as_deref(), Some("1 of 2"));
        s.dispatch("edit.undo");
        assert_eq!(order(&s), [g, v]);
    }

    #[test]
    fn the_order_row_moves_the_pour() {
        let ctx = egui::Context::default();
        let (mut s, g, v) = covered(&ctx);
        s.set_prop("order", json!(0));
        assert_eq!(coppercraft_pour::pour_ids(&s.session.project.boards[0]).iter().map(|i| i.0).collect::<Vec<_>>(), [v, g]);
    }

    #[test]
    fn an_edit_that_leaves_the_pours_alone_costs_nothing() {
        let ctx = egui::Context::default();
        let (mut s, ..) = covered(&ctx);
        let first = s.blocked.of(&s.session.project.boards[0]);
        assert_eq!(first.len(), 1);
        s.session.run("pcb.place.via", json!({"board": 0, "at": ["35mm", "25mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "GND"})).unwrap();
        assert!(!Shared::same(&s.blocked.0[0].0, &s.session.project.boards[0]));
        assert!(Rc::ptr_eq(&first, &s.blocked.of(&s.session.project.boards[0])));
    }

    #[test]
    fn stripes_stay_inside_the_pour() {
        // An L: nothing in its notch.
        let ring = [(0.0, 0.0), (100.0, 0.0), (100.0, 40.0), (40.0, 40.0), (40.0, 100.0), (0.0, 100.0), (0.0, 0.0)].map(|(x, y)| pos2(x, y));
        let all = super::stripes(&ring, Rect::from_min_max(Pos2::ZERO, pos2(100.0, 100.0)));
        assert!(all.len() > 5);
        for [a, b] in all {
            let m = a + (b - a) / 2.0;
            assert!(((a.x - b.x) + (a.y - b.y)).abs() < 0.01 && !(m.x > 40.1 && m.y > 40.1), "{a:?} {b:?}");
        }
    }
}
