//! Coppercraft's own tool icons, drawn from `ui/icons.txt` on a 16 x 16 grid. Same meaning and
//! position as the Altium tools they stand for, our own drawing.

use coppercraft_model::geom::Point;
use coppercraft_model::sch::{PowerPort, PowerStyle};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use solidcraft_ui_kit::icons as kit;
use std::collections::HashMap;
use std::sync::LazyLock;

/// The drawings of `ui/icons.txt` by name.
static ICONS: LazyLock<HashMap<&str, Vec<Step>>> = LazyLock::new(|| {
    let lines = include_str!("../../ui/icons.txt").lines().filter(|l| !l.starts_with('#'));
    lines.filter_map(|l| l.split_once(' ')).map(|(name, steps)| (name, steps.split(';').filter_map(|s| Step::read(s.trim())).collect())).collect()
});

/// One step of an icon: what to draw, its points, and the single numbers and the words after them.
struct Step {
    draw: char,
    points: Vec<Vec2>,
    numbers: Vec<f32>,
    text: &'static str,
}

impl Step {
    fn read(s: &'static str) -> Option<Step> {
        let mut step = Step { draw: s.chars().next()?, points: vec![], numbers: vec![], text: "" };
        for word in s[1..].split_whitespace() {
            if step.draw == 't' && !step.numbers.is_empty() {
                step.text = word;
            } else if let Some((x, y)) = word.split_once(',') {
                step.points.push(vec2(x.parse().ok()?, y.parse().ok()?));
            } else {
                step.numbers.push(word.parse().ok()?);
            }
        }
        Some(step)
    }

    /// Paint the step with (0, 0) at `origin` and `s` points to a grid step; `width` is of its lines.
    fn paint(&self, p: &Painter, origin: Pos2, s: f32, width: f32, ink: Color32) {
        let stroke = |w: f32| Stroke::new(w * s.max(1.0), ink);
        let thin = stroke(width);
        let at: Vec<Pos2> = self.points.iter().map(|q| origin + *q * s).collect();
        let n = |i: usize| self.numbers.get(i).copied().unwrap_or(0.0);
        let Some(&first) = at.first() else { return };
        let corners = || Rect::from_min_max(first, at[at.len() - 1]);
        let arc = |from: f32, to: f32| (0..=24).map(|i| first + Vec2::angled(-(from + (to - from) * i as f32 / 24.0).to_radians()) * n(0) * s).collect();
        let shape = match self.draw {
            'l' => Shape::line(at, thin),
            'L' => Shape::line(at, stroke(2.4)),
            'd' => Shape::Vec(Shape::dashed_line(&at, thin, 1.5 * s, 1.5 * s)),
            'p' => Shape::closed_line(at, thin),
            'f' => Shape::convex_polygon(at, ink, Stroke::NONE),
            's' => Shape::convex_polygon(at, ink.gamma_multiply(0.35), Stroke::NONE),
            'r' => Shape::rect_stroke(corners(), n(0) * s, thin, StrokeKind::Middle),
            'R' => Shape::rect_filled(corners(), n(0) * s, ink),
            'e' => Shape::ellipse_stroke(first, self.points[1] * s, thin),
            'o' => Shape::circle_stroke(first, n(0) * s, thin),
            'O' => Shape::circle_filled(first, n(0) * s, ink),
            'a' => Shape::line(arc(n(1), n(2)), thin),
            'b' => egui::epaint::CubicBezierShape::from_points_stroke([at[0], at[1], at[2], at[3]], false, Color32::TRANSPARENT, thin).into(),
            't' => {
                p.text(first, Align2::CENTER_CENTER, self.text, FontId::proportional(n(0) * s), ink);
                return;
            }
            _ => return,
        };
        p.add(shape);
    }
}

/// Paint icon `name`; a plain box stands for a name with no drawing.
pub fn paint(p: &Painter, r: Rect, name: &str, ink: Color32) {
    let s = r.width() / 16.0;
    if let Some(style) = power_style(name) {
        return power(p, r, style, ink);
    }
    let Some(steps) = ICONS.get(name) else {
        p.rect_stroke(Rect::from_center_size(r.center(), r.size() * 0.6), 2.0, Stroke::new(1.2 * s.max(1.0), ink), StrokeKind::Middle);
        return;
    };
    let mut width = 1.2;
    for step in steps {
        match step.draw {
            'w' => width = step.numbers[0],
            _ => step.paint(p, r.min, s, width, ink),
        }
    }
}

fn power_style(name: &str) -> Option<PowerStyle> {
    Some(match name {
        "power-arrow" => PowerStyle::Arrow,
        "power-bar" => PowerStyle::Bar,
        "power-wave" => PowerStyle::Wave,
        "power-circle" => PowerStyle::Circle,
        "power-signal" => PowerStyle::SignalGround,
        "power-earth" => PowerStyle::Earth,
        _ => return None,
    })
}

/// A power port as the sheet draws it.
fn power(p: &Painter, r: Rect, style: PowerStyle, ink: Color32) {
    let s = r.width() / 16.0;
    let thin = Stroke::new(1.2 * s.max(1.0), ink);
    let ground = matches!(style, PowerStyle::SignalGround | PowerStyle::Earth);
    let port = PowerPort { style, angle: if ground { 270.0 } else { 90.0 }, ..Default::default() };
    let geometry = coppercraft_model::sch_look::power_port(&port);
    let scale = 0.055 / 25_400.0;
    let origin = vec2(8.0, if ground { 3.0 } else { 13.0 });
    let screen = |q: Point| r.min + (origin + vec2(q.x as f32, -q.y as f32) * scale) * s;
    for [a, b] in geometry.lines {
        p.line_segment([screen(a), screen(b)], thin);
    }
    if let Some((centre, radius)) = geometry.ring {
        p.circle_stroke(screen(centre), radius as f32 * scale * s, thin);
    }
}

/// Document type icons, in colour, from `assets/doctypes` (made by `scripts/doctype_icons.py`, which
/// also makes the Finder `.icns` of each). Names: project, schematic, pcb, panel, outjob, rules,
/// sheet, library and import (an Altium or KiCad document).
const DOC_PNGS: [(&str, &[u8]); 9] = [
    ("project", include_bytes!("../../assets/doctypes/png/project.png")),
    ("schematic", include_bytes!("../../assets/doctypes/png/schematic.png")),
    ("pcb", include_bytes!("../../assets/doctypes/png/pcb.png")),
    ("panel", include_bytes!("../../assets/doctypes/png/panel.png")),
    ("outjob", include_bytes!("../../assets/doctypes/png/outjob.png")),
    ("rules", include_bytes!("../../assets/doctypes/png/rules.png")),
    ("sheet", include_bytes!("../../assets/doctypes/png/sheet.png")),
    ("library", include_bytes!("../../assets/doctypes/png/library.png")),
    ("import", include_bytes!("../../assets/doctypes/png/import.png")),
];

/// The document icon for a file name or bare extension: `USB.ccpcb` or `ccpcb` gives "pcb".
/// A board that is a panel (it has embedded board arrays) should use "panel" instead.
pub fn doc_type(file: &str) -> &'static str {
    let ext = file.rsplit('.').next().unwrap_or(file).to_ascii_lowercase();
    match ext.as_str() {
        "ccprj" => "project",
        "ccsch" => "schematic",
        "ccpcb" => "pcb",
        "ccpanel" => "panel",
        "ccoutjob" | "outjob" => "outjob",
        "ccrules" => "rules",
        "ccsheet" => "sheet",
        "cclib" => "library",
        _ => "import",
    }
}

/// Paints document icon `name` (see [`doc_type`]) filling `r`; 16 x 16 points is the usual size.
pub fn doc(p: &Painter, r: Rect, name: &str) {
    use std::cell::RefCell;
    thread_local!(static TEX: RefCell<HashMap<&'static str, egui::TextureHandle>> = RefCell::new(HashMap::new()));
    let Some(&(key, png)) = DOC_PNGS.iter().find(|(n, _)| *n == name).or(DOC_PNGS.last()) else { return };
    let id = TEX.with(|t| {
        t.borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let img = image::load_from_memory(png).map(|i| i.to_rgba8()).unwrap_or_default();
                let size = [img.width() as usize, img.height() as usize];
                p.ctx().load_texture(format!("doc-{key}"), egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR)
            })
            .id()
    });
    p.image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// The drawings the shared controls of the Agents panel ask for by name: the kit has none of its
/// own, and draws nothing for a name that is not here. 64 x 64, in the one colour of the control.
static KIT: kit::IconSet = kit::IconSet::new(kit::IconData {
    role_names: &["line"],
    role_source_hex: &["#000000"],
    palette: [&[[0, 0, 0]], &[[255, 255, 255]]],
    masters: &[
        ("chevron_right", "tool", "<svg><path d='M24 14L42 32L24 50' stroke='currentColor' stroke-width='7'/></svg>"),
        ("chevron_down", "tool", "<svg><path d='M14 24L32 42L50 24' stroke='currentColor' stroke-width='7'/></svg>"),
        ("plus", "tool", "<svg><path d='M32 12L32 52M12 32L52 32' stroke='currentColor' stroke-width='6'/></svg>"),
        ("send", "tool", "<svg><path d='M32 54L32 12M14 30L32 12L50 30' stroke='currentColor' stroke-width='6'/></svg>"),
        ("stop", "tool", "<svg><path d='M16 16L48 16L48 48L16 48Z' fill='currentColor'/></svg>"),
        ("shield", "tool", "<svg><path d='M32 7L54 15L54 32C54 45 45 53 32 58C19 53 10 45 10 32L10 15Z' stroke='currentColor' stroke-width='6'/></svg>"),
    ],
    ..kit::IconData::EMPTY
});

/// Give the shared controls their drawings, before the first frame.
pub fn install() {
    kit::install(&KIT);
}

/// A square tool button with a painted icon.
pub fn button(ui: &mut egui::Ui, name: &str, size: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::click());
    let v = ui.style().interact(&resp);
    if resp.hovered() {
        ui.painter().rect_filled(r, 3.0, v.bg_fill);
    }
    paint(ui.painter(), r.shrink(size * 0.18), name, v.fg_stroke.color);
    resp
}

/// A vector chevron, independent of the UI font's supported characters.
pub fn chevron_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(12.0, 26.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "More tools"));
    let visuals = ui.style().interact(&response);
    if response.hovered() {
        ui.painter().rect_filled(rect, 3.0, visuals.bg_fill);
    }
    let centre = rect.center();
    ui.painter().add(Shape::line(
        vec![centre + vec2(-3.0, -1.5), centre + vec2(0.0, 1.5), centre + vec2(3.0, -1.5)],
        Stroke::new(1.5, visuals.fg_stroke.color),
    ));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::outline::{Node, Ui};

    /// What `name` draws, so two names for one drawing count as one icon.
    fn drawing(name: &str) -> Option<String> {
        if power_style(name).is_some() {
            return Some(name.into());
        }
        include_str!("../../ui/icons.txt").lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once(' ')).find(|l| l.0 == name).map(|l| l.1.trim().into())
    }

    #[test]
    fn every_active_bar_tool_has_its_own_icon() {
        let ui = Ui::load();
        let mut wrong = vec![];
        let mut seen: HashMap<String, &Node> = HashMap::new();
        for tool in [&ui.sch_bar, &ui.pcb_bar, &ui.plan_bar].into_iter().flatten().flat_map(|g| &g.children).filter(|n| !n.separator) {
            let name = tool.attr("icon").unwrap_or_default();
            let Some(drawing) = drawing(name) else {
                wrong.push(format!("{} has no drawing called {name:?}", tool.label));
                continue;
            };
            // One tool can be in two bars, under a command of each editor.
            let same = |a: &str, b: &str| a.trim_end_matches("...") == b.trim_end_matches("...") || [["String", "Text String"], ["Part...", "Component..."]].iter().any(|s| s.contains(&a) && s.contains(&b));
            match seen.get(&drawing) {
                Some(other) if other.command != tool.command && !same(&other.label, &tool.label) => wrong.push(format!("{} and {} share {name:?}", other.label, tool.label)),
                _ => drop(seen.insert(drawing, tool)),
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn every_drawing_reads_and_stays_on_its_grid() {
        for line in include_str!("../../ui/icons.txt").lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
            let (name, steps) = line.split_once(' ').unwrap();
            let read = &ICONS[name];
            assert_eq!(read.len(), steps.split(';').count(), "{name} has a step that does not read");
            for s in read {
                assert!("lLdpfsrReoOabtw".contains(s.draw), "{name}: {}", s.draw);
                assert!(s.points.len() >= match s.draw { 'w' => 0, 'b' => 4, 'e' | 'r' | 'R' | 'l' | 'L' | 'd' => 2, _ => 1 }, "{name}: {}", s.draw);
                assert!(s.points.iter().all(|p| (0.0..=16.0).contains(&p.x) && (0.0..=16.0).contains(&p.y)), "{name}");
            }
        }
    }
}
