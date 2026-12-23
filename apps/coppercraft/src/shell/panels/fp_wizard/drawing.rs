//! The Footprint Wizard's pictures: the small one on each package card, and the package drawing
//! with the datasheet's letters, where the focused number lights up and a click finds its box.
//! They are schematic, drawn here and to no scale, so a wrong number never spoils them.

use super::fields::Form;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use solidcraft_theme::Tokens;

pub const SIZE: Vec2 = vec2(432.0, 420.0);

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

/// The greys of both pictures, from the theme so they hold on light and dark.
struct Ink {
    lead: Color32,
    body: Color32,
    pad: Color32,
}

impl Ink {
    fn get(t: &Tokens) -> Ink {
        Ink { lead: mix(t.text_dim, t.text, 0.25), body: mix(t.dialog_bg, t.text_dim, 0.32), pad: mix(t.dialog_bg, t.text_dim, 0.75) }
    }
}

/// The picture on a package card, 120 x 72, centred on `at`.
pub fn thumb(p: &egui::Painter, at: Pos2, kind: &str) {
    let ink = Ink::get(&Tokens::get());
    let o = at - vec2(60.0, 36.0);
    let r = |x: f32, y: f32, w: f32, h: f32, c: Color32| {
        p.rect_filled(Rect::from_min_size(o + vec2(x, y), vec2(w, h)), 1.0, c);
    };
    let two = |n: usize, pitch: f32, (lw, ll): (f32, f32), (bw, bh): (f32, f32)| {
        for i in 0..n {
            let y = 36.0 + (i as f32 - (n as f32 - 1.0) / 2.0) * pitch - lw / 2.0;
            r(60.0 - bw / 2.0 - ll, y, ll, lw, ink.lead);
            r(60.0 + bw / 2.0, y, ll, lw, ink.lead);
        }
        r(60.0 - bw / 2.0, 36.0 - bh / 2.0, bw, bh, ink.body);
    };
    match kind {
        "chip" => {
            r(38.0, 24.0, 44.0, 24.0, ink.body);
            r(34.0, 24.0, 12.0, 24.0, ink.lead);
            r(74.0, 24.0, 12.0, 24.0, ink.lead);
        }
        "sodfl" => {
            r(28.0, 30.0, 64.0, 12.0, ink.lead);
            r(40.0, 20.0, 40.0, 32.0, ink.body);
            r(45.0, 20.0, 4.0, 32.0, ink.lead);
        }
        "sot23" => {
            for (x, y) in [(42.0, 10.0), (70.0, 10.0), (56.0, 50.0)] {
                r(x, y, 8.0, 12.0, ink.lead);
            }
            r(36.0, 22.0, 48.0, 28.0, ink.body);
        }
        "sot223" => {
            for x in [38.0, 56.0, 74.0] {
                r(x, 54.0, 8.0, 12.0, ink.lead);
            }
            r(46.0, 6.0, 28.0, 12.0, ink.lead);
            r(32.0, 18.0, 56.0, 36.0, ink.body);
        }
        "soic" => two(4, 14.0, (7.0, 12.0), (36.0, 58.0)),
        "tssop" => two(7, 8.4, (4.0, 10.0), (40.0, 62.0)),
        "dfn" => {
            r(38.0, 12.0, 44.0, 48.0, ink.body);
            for i in 0..4 {
                let y = 18.0 + 11.0 * i as f32;
                r(38.0, y, 9.0, 5.0, ink.lead);
                r(73.0, y, 9.0, 5.0, ink.lead);
            }
            r(51.0, 20.0, 18.0, 32.0, ink.pad);
        }
        "qfn" | "qfp" => {
            let (half, l, from) = if kind == "qfn" { (24.0, 7.0, 17.0) } else { (22.0, 8.0, 22.0) };
            r(60.0 - half, 36.0 - half, 2.0 * half, 2.0 * half, ink.body);
            for i in 0..5 {
                let v = (i as f32 - 2.0) * 8.0 - 2.0;
                r(60.0 + from, 36.0 + v, l, 4.0, ink.lead);
                r(60.0 - from - l, 36.0 + v, l, 4.0, ink.lead);
                r(60.0 + v, 36.0 + from, 4.0, l, ink.lead);
                r(60.0 + v, 36.0 - from - l, 4.0, l, ink.lead);
            }
            if kind == "qfn" {
                r(48.0, 24.0, 24.0, 24.0, ink.pad);
            }
        }
        "bga" => {
            r(34.0, 10.0, 52.0, 52.0, ink.body);
            for i in 0..25 {
                p.circle_filled(o + vec2(42.0 + 9.0 * (i % 5) as f32, 18.0 + 9.0 * (i / 5) as f32), 3.0, ink.lead);
            }
        }
        "header" => {
            for i in 0..4 {
                let x = 26.0 + 18.0 * i as f32;
                r(x, 27.0, 16.0, 18.0, ink.body);
                p.circle_filled(o + vec2(x + 8.0, 36.0), 4.0, ink.lead);
            }
        }
        "usbc" => {
            p.rect_filled(Rect::from_min_size(o + vec2(32.0, 14.0), vec2(56.0, 38.0)), 5.0, ink.body);
            for i in 0..8 {
                r(41.0 + 5.0 * i as f32, 52.0, 3.0, 9.0, ink.lead);
            }
        }
        _ => {
            r(34.0, 16.0, 52.0, 40.0, ink.body);
            for (x, y) in [(34.0, 16.0), (72.0, 16.0), (34.0, 44.0), (72.0, 44.0)] {
                r(x, y, 14.0, 12.0, ink.lead);
            }
        }
    }
}

type Key = &'static str;

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Body,
    Lead,
    /// The part of a bent lead that does not touch the board.
    Shoulder,
    Pad,
    Hole,
    /// An outline only: a body over the pads of a land drawing.
    Outline,
}

/// A piece of the package: it lights up for its keys.
struct Piece {
    rect: Rect,
    look: Look,
    round: bool,
    keys: Vec<Key>,
}

/// A dimension line from `a` to `b`, with the points of the package it measures.
struct Measure {
    key: Key,
    a: Pos2,
    b: Pos2,
    from: [Pos2; 2],
    label: Pos2,
    /// A short line from the label to a narrow dimension.
    leader: Option<[Pos2; 2]>,
    /// Drawn only while its box is focused, as the drawing already names it.
    quiet: bool,
}

/// One package's drawing, about the middle of the body.
#[derive(Default)]
struct Sketch {
    pieces: Vec<Piece>,
    measures: Vec<Measure>,
    /// A letter with no line, for counts and codes.
    marks: Vec<(Key, Pos2)>,
    notes: Vec<(Pos2, String)>,
}

impl Sketch {
    fn piece(&mut self, x: f32, y: f32, w: f32, h: f32, look: Look, keys: &[Key]) {
        self.pieces.push(Piece { rect: Rect::from_center_size(pos2(x, y), vec2(w, h)), look, round: false, keys: keys.to_vec() });
    }
    fn disc(&mut self, x: f32, y: f32, r: f32, look: Look, keys: &[Key]) {
        self.pieces.push(Piece { rect: Rect::from_center_size(pos2(x, y), Vec2::splat(2.0 * r)), look, round: true, keys: keys.to_vec() });
    }
    /// A width: from `x0` to `x1` at height `feature`, dimensioned at height `y`.
    fn wide(&mut self, key: Key, x0: f32, x1: f32, feature: f32, y: f32) -> &mut Measure {
        let away = if y > feature { 14.0 } else { -14.0 };
        self.measures.push(Measure { key, a: pos2(x0, y), b: pos2(x1, y), from: [pos2(x0, feature), pos2(x1, feature)], label: pos2((x0 + x1) / 2.0, y + away), leader: None, quiet: false });
        self.measures.last_mut().expect("just pushed")
    }
    /// A height: from `y0` to `y1` at `feature` across, dimensioned at `x`.
    fn tall(&mut self, key: Key, y0: f32, y1: f32, feature: f32, x: f32) -> &mut Measure {
        let away = if x > feature { 14.0 } else { -14.0 };
        self.measures.push(Measure { key, a: pos2(x, y0), b: pos2(x, y1), from: [pos2(feature, y0), pos2(feature, y1)], label: pos2(x + away, (y0 + y1) / 2.0), leader: None, quiet: false });
        self.measures.last_mut().expect("just pushed")
    }

    /// Bent leads on two sides: SOIC, TSSOP, MSOP, SOT-23 and SOT-223. `left` and `right` are the
    /// leads' heights in pitches; `tab` is a wide lead in place of the right ones.
    fn gull(&mut self, left: &[f32], right: &[f32], (pitch, width): (f32, f32), (hw, hh): (f32, f32), tab: Option<f32>) {
        let (tip, foot) = (hw + 44.0, 22.0);
        for (side, at) in [(-1.0, left), (1.0, right)] {
            for (i, y) in at.iter().map(|y| y * pitch).enumerate() {
                let w = if side > 0.0 { tab.unwrap_or(width) } else { width };
                let mut keys = vec!["pins"];
                if side < 0.0 && i + 1 == at.len() {
                    keys.insert(0, "lead_w");
                }
                if side > 0.0 && i + 1 == at.len() {
                    keys.insert(0, "lead_len");
                }
                if side > 0.0 && tab.is_some() {
                    keys.insert(0, "tab_w");
                }
                self.piece(side * (hw + 11.0), y, 22.0, w, Look::Shoulder, &["pins"]);
                self.piece(side * (tip - foot / 2.0), y, foot, w, Look::Lead, &keys);
            }
        }
        self.piece(0.0, 0.0, 2.0 * hw, 2.0 * hh, Look::Body, &[]);
        let last = |s: &[f32]| s.last().copied().unwrap_or_default() * pitch;
        let first = |s: &[f32]| s.first().copied().unwrap_or_default() * pitch;
        self.wide("body_w", -hw, hw, -hh, -hh - 30.0);
        let top = self.wide("span", -tip, tip, first(left) - width / 2.0, -hh - 64.0);
        top.from[1].y = first(right) - tab.unwrap_or(width) / 2.0;
        self.tall("body_l", -hh, hh, -hw, -tip - 62.0);
        self.tall("lead_w", last(left) - width / 2.0, last(left) + width / 2.0, -tip, -tip - 24.0);
        let low = last(right) + tab.unwrap_or(width) / 2.0;
        self.wide("lead_len", tip - foot, tip, low, low + 28.0);
        if let Some(w) = tab {
            self.tall("tab_w", -w / 2.0, w / 2.0, tip, tip + 26.0);
        }
        if right.len() > 1 && right[1] - right[0] == 1.0 {
            self.tall("pitch", first(right), first(right) + pitch, tip, tip + 26.0);
        } else {
            self.tall("pitch", first(left), first(left) + pitch, -tip, -tip - 24.0);
        }
    }

    /// Flat leads under the body, with the exposed pad: QFN and DFN.
    fn no_lead(&mut self, quad: bool) {
        let (hw, hh) = if quad { (117.0, 117.0) } else { (96.0, 112.0) };
        let (pitch, b, l) = if quad { (39.0, 18.7, 31.2) } else { (48.0, 24.0, 36.0) };
        let (ew, eh) = if quad { (65.5, 65.5) } else { (38.0, 80.0) };
        self.piece(0.0, 0.0, 2.0 * hw, 2.0 * hh, Look::Body, if quad { &["body"] } else { &["body_w", "body_l"] });
        for i in 0..4 {
            let at = (i as f32 - 1.5) * pitch;
            for side in [-1.0, 1.0] {
                let keys: &[Key] = if side > 0.0 && i == 3 { &["lead_len", "pins"] } else if !quad && side < 0.0 && i == 3 { &["lead_w", "pins"] } else { &["pins"] };
                self.piece(side * (hw - l / 2.0), at, l, b, Look::Lead, keys);
                if quad {
                    self.piece(at, side * (hh - l / 2.0), b, l, Look::Lead, if side > 0.0 && i == 3 { &["lead_w", "pins"] } else { &["pins"] });
                }
            }
        }
        self.piece(0.0, 0.0, 2.0 * ew, 2.0 * eh, Look::Pad, &["ep_w", "ep_h"]);
        self.notes.push((pos2(0.0, -8.0), if quad { "D2 × E2".into() } else { "E2 × D2".into() }));
        self.notes.push((pos2(0.0, 11.0), if quad { "exposed pad".into() } else { "exposed".into() }));
        self.wide("ep_w", -ew, ew, eh, eh - 14.0).quiet = true;
        self.tall("ep_h", -eh, eh, ew, ew - 12.0).quiet = true;
        self.wide(if quad { "body" } else { "body_w" }, -hw, hw, -hh, -hh - 41.0);
        self.tall(if quad { "body" } else { "body_l" }, -hh, hh, -hw, -hw - if quad { 47.0 } else { 66.0 });
        self.tall("pitch", -1.5 * pitch, -0.5 * pitch, hw, hw + 26.0);
        self.wide("lead_len", hw - l, hw, 1.5 * pitch + b / 2.0, hh + 26.0);
        if quad {
            let (x0, x1, y) = (1.5 * pitch - b / 2.0, 1.5 * pitch + b / 2.0, hh + 52.0);
            let m = self.wide("lead_w", x0, x1, hh, y);
            m.leader = Some([pos2(x0, y), pos2(x0 - 24.0, y)]);
            m.label = pos2(x0 - 36.0, y);
        } else {
            self.tall("lead_w", 1.5 * pitch - b / 2.0, 1.5 * pitch + b / 2.0, -hw, -hw - 26.0);
        }
    }

    fn qfp(&mut self) {
        let (hs, pitch, b, len, foot) = (84.0, 30.0, 13.0, 40.0, 20.0);
        let tip = hs + len;
        for i in 0..5 {
            let at = (i as f32 - 2.0) * pitch;
            for side in [-1.0, 1.0] {
                let near = side * (hs + (len - foot) / 2.0);
                let far = side * (tip - foot / 2.0);
                let hot = side > 0.0 && i == 4;
                self.piece(near, at, len - foot, b, Look::Shoulder, &["pins"]);
                self.piece(at, near, b, len - foot, Look::Shoulder, &["pins"]);
                self.piece(far, at, foot, b, Look::Lead, if hot { &["lead_len", "pins"] } else { &["pins"] });
                self.piece(at, far, b, foot, Look::Lead, if hot { &["lead_w", "pins"] } else { &["pins"] });
            }
        }
        self.piece(0.0, 0.0, 2.0 * hs, 2.0 * hs, Look::Body, &["body"]);
        self.wide("body", -hs, hs, -hs, -tip - 18.0);
        self.wide("span", -tip, tip, -2.0 * pitch, -tip - 50.0);
        self.tall("span", -tip, tip, -2.0 * pitch, -tip - 34.0);
        self.tall("pitch", -2.0 * pitch, -pitch, tip, tip + 26.0);
        self.wide("lead_len", tip - foot, tip, 2.0 * pitch + b / 2.0, 2.0 * pitch + 40.0);
        let (x0, x1, y) = (2.0 * pitch - b / 2.0, 2.0 * pitch + b / 2.0, tip + 30.0);
        let m = self.wide("lead_w", x0, x1, tip, y);
        m.leader = Some([pos2(x0, y), pos2(x0 - 24.0, y)]);
        m.label = pos2(x0 - 36.0, y);
    }

    fn bga(&mut self) {
        let (hs, pitch, r) = (106.0, 33.0, 10.5);
        self.piece(0.0, 0.0, 2.0 * hs, 2.0 * hs, Look::Body, &["body"]);
        let at = |i: usize| (i as f32 - 2.5) * pitch;
        for (row, col) in (0..36).map(|i| (i / 6, i % 6)) {
            let mut keys = vec![];
            if col == 5 && row == 0 {
                keys.push("ball");
            }
            if col == 0 {
                keys.push("rows");
            }
            if row == 0 {
                keys.push("cols");
            }
            self.disc(at(col), at(row), r, Look::Lead, &keys);
        }
        self.wide("body", -hs, hs, -hs, -hs - 52.0);
        self.tall("body", -hs, hs, -hs, -hs - 52.0);
        self.marks.push(("cols", pos2(0.0, -hs - 18.0)));
        self.marks.push(("rows", pos2(-hs - 20.0, 0.0)));
        self.wide("pitch", at(4), at(5), at(5), hs + 26.0);
        self.tall("ball", at(0) - r, at(0) + r, at(5), hs + 26.0);
    }

    fn header(&mut self) {
        let (pitch, pad, hole) = (62.0, 24.0, 12.0);
        for (row, col) in (0..8).map(|i| (i / 2, i % 2)) {
            let (x, y) = ((col as f32 - 0.5) * pitch, (row as f32 - 1.5) * pitch);
            let mut keys = vec![];
            for (on, key) in [(col == 0, "cols"), (row == 0, "rows")] {
                if on {
                    keys.push(key);
                }
            }
            self.piece(x, y, pitch - 4.0, pitch - 4.0, Look::Body, &keys);
            self.disc(x, y, pad, Look::Lead, &[&keys[..], if row == 0 && col == 0 { &["pad"] } else { &[] }].concat());
            self.disc(x, y, hole, Look::Hole, if row == 3 && col == 0 { &["drill"] } else { &[] });
        }
        let (left, top) = (-0.5 * pitch, -1.5 * pitch);
        self.wide("pad", left - pad, left + pad, top, top - 56.0);
        self.marks.push(("rows", pos2(-left, top - 48.0)));
        self.marks.push(("cols", pos2(left - 54.0, 0.0)));
        self.tall("pitch", top, top + pitch, -left, -left + 60.0);
        let y = -top + 52.0;
        let m = self.wide("drill", left - hole, left + hole, -top, y);
        m.leader = Some([pos2(left - hole, y), pos2(left - hole - 24.0, y)]);
        m.label = pos2(left - hole - 36.0, y);
    }

    fn chip(&mut self) {
        let (hw, hh, cap) = (112.0, 62.0, 44.0);
        self.piece(0.0, 0.0, 2.0 * hw, 2.0 * hh, Look::Body, &["size"]);
        for side in [-1.0, 1.0] {
            self.piece(side * (hw - cap / 2.0), 0.0, cap, 2.0 * hh, Look::Lead, if side > 0.0 { &["terminal"] } else { &[] });
        }
        self.marks.push(("size", pos2(0.0, 0.0)));
        self.wide("body_l", -hw, hw, -hh, -hh - 44.0);
        self.tall("body_w", -hh, hh, -hw, -hw - 44.0);
        self.wide("terminal", hw - cap, hw, hh, hh + 30.0);
    }

    /// A recommended land drawing: two or four pads, with the body's outline over them.
    fn land(&mut self, form: &Form, four: bool, diode: bool) {
        let (cx, cy, w, h) = if four { (84.0, 66.0, 108.0, 82.0) } else if diode { (92.0, 0.0, 84.0, 60.0) } else { (92.0, 0.0, 84.0, 150.0) };
        let (hw, hh) = if four { (124.0, 92.0) } else if diode { (92.0, 70.0) } else { (124.0, 60.0) };
        let (ox, oy) = (cx + w / 2.0, cy + h / 2.0);
        for x in [-cx, cx] {
            for y in if four { vec![-cy, cy] } else { vec![0.0] } {
                let first = x < 0.0 && y >= 0.0;
                self.piece(x, y, w, h, Look::Lead, if first { &["pad_w", "pad_h", "pins"] } else { &["pins"] });
            }
        }
        if diode {
            self.piece(-hw + 14.0, 0.0, 8.0, 2.0 * hh, Look::Shoulder, &[]);
            self.notes.push((pos2(-cx, 0.0), "1".into()));
        }
        self.piece(0.0, 0.0, 2.0 * hw, 2.0 * hh, Look::Outline, &["body_l", "body_w"]);
        let (far_x, far_y) = (ox.max(hw), oy.max(hh));
        self.wide("body_l", -hw, hw, -hh, -far_y - 56.0);
        self.wide("pad_w", -ox, -ox + w, -oy, -far_y - 22.0);
        self.tall("body_w", -hh, hh, -hw, -far_x - 56.0);
        self.tall("pad_h", cy - h / 2.0, oy, -ox, -far_x - 22.0);
        // Centre to centre, the gap between inner edges, or outer edge to outer edge.
        let reach = |key: &str, c: f32, size: f32| if key.starts_with("gap") { c - size / 2.0 } else if key.starts_with("pitch") { c } else { c + size / 2.0 };
        for c in form.cells.iter().filter(|c| !c.row.ways.is_empty() && form.shown(c)) {
            if c.key.ends_with("_x") {
                let x = reach(c.key, cx, w);
                self.wide(c.key, -x, x, cy, far_y + 30.0);
            } else {
                let y = reach(c.key, cy, h);
                self.tall(c.key, -y, y, cx, far_x + 26.0);
            }
        }
    }

    /// A USB-C receptacle's recommended land: contacts at the top, the opening at the bottom.
    fn usbc(&mut self) {
        // y runs from the contacts' front edge.
        let up = 75.0;
        let y = |v: f32| v - up;
        let contact = |s: &mut Sketch, x: f32, w: f32, keys: &[Key]| s.piece(x, y(-17.0), w, 34.0, Look::Lead, keys);
        self.piece(0.0, y(93.0), 268.0, 220.0, Look::Outline, &["body_w", "body_l"]);
        for i in 0..8 {
            contact(self, (i as f32 - 3.5) * 15.0, 9.0, if i == 6 { &["pad_w"] } else { &["pitch"] });
        }
        for x in [-96.0, 96.0] {
            contact(self, x, 18.0, if x < 0.0 { &["power_w", "gnd_span"] } else { &["pad_len", "gnd_span"] });
            contact(self, x * 0.75, 18.0, &["vbus_span"]);
            self.disc(x * 87.0 / 96.0, y(15.0), 10.0, Look::Hole, &["peg_drill", "peg_span", "peg_y"]);
        }
        for side in [-1.0, 1.0] {
            let x = side * 130.0;
            self.piece(x, y(8.0), 30.0, 62.0, Look::Lead, &["rear_pad_w", "rear_pad_l"]);
            self.piece(x, y(8.0), 16.0, 48.0, Look::Hole, &["rear_drill_w", "rear_drill_l"]);
            self.piece(x, y(125.0), 30.0, 54.0, Look::Lead, &["front_pad_w", "front_pad_l"]);
            self.piece(x, y(125.0), 16.0, 40.0, Look::Hole, &["front_drill_w", "front_drill_l"]);
        }
        self.piece(0.0, y(188.0), 300.0, 1.5, Look::Shoulder, &["edge_y"]);
        self.notes.push((pos2(0.0, y(179.0)), "board edge".into()));
        self.wide("pitch", -7.5, 7.5, y(-34.0), y(-50.0));
        self.wide("pad_w", 33.0, 42.0, y(-34.0), y(-50.0));
        self.wide("power_w", -105.0, -87.0, y(-34.0), y(-50.0));
        self.wide("vbus_span", -72.0, 72.0, y(-34.0), y(-78.0));
        self.wide("gnd_span", -96.0, 96.0, y(-34.0), y(-106.0));
        self.tall("pad_len", y(-34.0), y(0.0), 105.0, 110.0).label = pos2(110.0, y(-46.0));
        self.tall("rear_slot_y", y(0.0), y(8.0), 105.0, 109.0).label = pos2(108.0, y(20.0));
        self.tall("peg_y", y(0.0), y(15.0), -77.0, -62.0).label = pos2(-50.0, y(9.0));
        self.wide("peg_drill", 77.0, 97.0, y(15.0), y(34.0));
        self.wide("peg_span", -87.0, 87.0, y(25.0), y(58.0)).label.y = y(47.0);
        self.wide("slot_span", -130.0, 130.0, y(39.0), y(82.0)).label.y = y(71.0);
        self.wide("rear_pad_w", 115.0, 145.0, y(-23.0), y(-40.0)).label.x = 136.0;
        self.wide("rear_drill_w", -138.0, -122.0, y(-16.0), y(-40.0));
        self.wide("front_pad_w", 115.0, 145.0, y(152.0), y(164.0)).label.y = y(174.0);
        self.wide("front_drill_w", -138.0, -122.0, y(145.0), y(164.0)).label.y = y(174.0);
        self.tall("rear_pad_l", y(-23.0), y(39.0), 145.0, 156.0).label.x = 166.0;
        self.tall("front_pad_l", y(98.0), y(152.0), 145.0, 156.0).label.x = 166.0;
        self.tall("rear_drill_l", y(-16.0), y(32.0), -138.0, -156.0).label.x = -166.0;
        self.tall("front_drill_l", y(105.0), y(145.0), -138.0, -156.0).label.x = -166.0;
        self.tall("front_slot_y", y(0.0), y(125.0), 130.0, 180.0).label.x = 190.0;
        self.tall("body_front_y", y(0.0), y(203.0), 134.0, 201.0).label.x = 210.0;
        self.tall("edge_y", y(0.0), y(188.0), -105.0, -180.0).label.x = -190.0;
        self.tall("body_l", y(-17.0), y(203.0), -134.0, -201.0).label.x = -210.0;
        self.wide("body_w", -134.0, 134.0, y(203.0), y(228.0));
    }

    fn of(form: &Form) -> Sketch {
        let mut s = Sketch::default();
        let pins: u32 = form.cell("pins").and_then(|c| c.min.trim().parse().ok()).unwrap_or(0);
        const FOUR: [f32; 4] = [-1.5, -0.5, 0.5, 1.5];
        const THREE: [f32; 3] = [-1.0, 0.0, 1.0];
        match form.kind {
            "chip" => s.chip(),
            "soic" => s.gull(&FOUR, &FOUR, (50.0, 18.0), (72.0, 104.0), None),
            "msop" => s.gull(&FOUR, &FOUR, (42.0, 15.0), (78.0, 84.0), None),
            "tssop" => s.gull(&[-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0], &[-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0], (28.0, 11.0), (68.0, 106.0), None),
            "sot23" => {
                let (left, right): (&[f32], &[f32]) = match pins {
                    5 => (&THREE, &[-1.0, 1.0]),
                    6 => (&THREE, &THREE),
                    _ => (&[-1.0, 1.0], &[0.0]),
                };
                s.gull(left, right, (62.0, 26.0), (56.0, 94.0), None);
                if left.len() == 2 {
                    s.notes.push((pos2(0.0, 178.0), "e is half the distance between pins 1 and 2".into()));
                }
            }
            "sot223" => s.gull(&THREE, &[0.0], (66.0, 24.0), (66.0, 102.0), Some(90.0)),
            "qfn" => s.no_lead(true),
            "dfn" => s.no_lead(false),
            "qfp" => s.qfp(),
            "bga" => s.bga(),
            "header" => s.header(),
            "usbc" => s.usbc(),
            "osccc" => s.land(form, pins != 2, false),
            _ => s.land(form, false, true),
        }
        s
    }

    /// The numbers at a point: dimensions and letters before the package's pieces.
    fn at(&self, p: Pos2) -> Vec<Key> {
        let mut keys: Vec<Key> = vec![];
        let on_label = |at: Pos2| (at - p).length() < 13.0;
        keys.extend(self.measures.iter().filter(|m| !m.quiet && on_label(m.label)).map(|m| m.key));
        keys.extend(self.marks.iter().filter(|m| on_label(m.1)).map(|m| m.0));
        if keys.is_empty() {
            keys.extend(self.measures.iter().filter(|m| !m.quiet && Rect::from_two_pos(m.a, m.b).expand(5.0).contains(p)).map(|m| m.key));
        }
        if keys.is_empty() {
            keys.extend(self.pieces.iter().rev().filter(|x| x.rect.expand(2.0).contains(p)).flat_map(|x| x.keys.iter().copied()));
        }
        let mut seen = std::collections::BTreeSet::new();
        keys.retain(|k| seen.insert(*k));
        keys
    }
}

/// Draw the package with `focus` lit. The number the user clicked, if any.
pub fn show(ui: &mut Ui, form: &Form, focus: Option<&str>) -> Option<&'static str> {
    let t = Tokens::get();
    let ink = Ink::get(&t);
    let sketch = Sketch::of(form);
    let (rect, response) = ui.allocate_exact_size(SIZE, Sense::click());
    let p = ui.painter_at(rect);
    let o = rect.center().to_vec2();
    let hot = |k: &str| focus == Some(k);
    for x in &sketch.pieces {
        let lit = x.keys.iter().any(|k| hot(k));
        let r = x.rect.translate(o);
        let flat = |c: Color32| if lit { t.accent } else { c };
        let edge = Stroke::new(1.5, if lit { t.accent } else { mix(t.text_dim, t.text, 0.7) });
        let half = x.rect.width().min(x.rect.height()) / 2.0;
        let _ = match x.look {
            Look::Body => p.rect(r, 3.0, mix(t.dialog_bg, t.text_dim, 0.08), edge, StrokeKind::Middle),
            Look::Outline => p.rect_stroke(r, 3.0, edge, StrokeKind::Middle),
            // Clicked pads light at the edge, so the words on them stay readable.
            Look::Pad => p.rect(r, 1.0, mix(t.dialog_bg, t.text_dim, 0.45), if lit { edge } else { Stroke::NONE }, StrokeKind::Inside),
            Look::Lead => p.rect_filled(r, if x.round { half } else { 1.0 }, flat(ink.lead)),
            Look::Shoulder => p.rect_filled(r, 0.0, flat(mix(t.dialog_bg, ink.lead, 0.6))),
            Look::Hole => p.rect_filled(r, half, flat(t.dialog_bg)),
        };
    }
    let line = |a: Pos2, b: Pos2, w: f32, c: Color32| p.add(Shape::line_segment([a + o, b + o], Stroke::new(w, c)));
    let letter = |key: &str, at: Pos2, size: f32| {
        let on = hot(key);
        let text = form.cell(key).map_or("", |c| c.row.letter);
        // A body drawn square has one row for both its letters.
        let text = match text.split_once(' ') {
            Some((d, e)) => if at.y.abs() < 1.0 { e } else { d },
            None => text,
        };
        p.text(at + o, Align2::CENTER_CENTER, text, FontId::proportional(if on { size + 2.0 } else { size }), if on { t.accent } else { mix(t.text_dim, t.text, 0.25) });
    };
    let size = if form.kind == "usbc" { 12.0 } else { 15.0 };
    for m in &sketch.measures {
        let on = hot(m.key);
        if m.quiet && !on {
            continue;
        }
        let c = if on { t.accent } else { mix(t.dialog_bg, t.text_dim, 0.8) };
        let along = (m.b - m.a).normalized();
        let tick = vec2(along.y, along.x) * 4.0;
        for (end, from) in [(m.a, m.from[0]), (m.b, m.from[1])] {
            line(from + (end - from).normalized() * 3.0, end, if on { 1.2 } else { 0.7 }, c);
            line(end - tick, end + tick, 1.2, c);
        }
        line(m.a, m.b, 1.2, c);
        if let Some([a, b]) = m.leader {
            line(a, b, 1.2, c);
        }
        if !m.quiet {
            letter(m.key, m.label, size);
        }
    }
    for (key, at) in &sketch.marks {
        letter(key, *at, size);
    }
    for (at, text) in &sketch.notes {
        p.text(*at + o, Align2::CENTER_CENTER, text, FontId::proportional(12.0), mix(t.text_dim, t.text, 0.5));
    }
    let under = response.hover_pos().map(|p| sketch.at(p - o)).unwrap_or_default();
    if !under.is_empty() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if !response.clicked() {
        return None;
    }
    // Clicking the same place again goes on to the next number there.
    let next = under.iter().position(|k| hot(k)).map_or(0, |i| (i + 1) % under.len());
    under.get(next).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every number in the main list has a letter on its package's drawing, inside the picture,
    /// and a click on that letter finds it.
    #[test]
    fn every_number_has_its_place_on_the_drawing() {
        for (kind, ..) in coppercraft_parts::ipc::KINDS {
            let form = Form::new(kind).unwrap();
            let s = Sketch::of(&form);
            for c in form.cells.iter().filter(|c| !c.row.folded) {
                let label = s.measures.iter().filter(|m| m.key == c.key).map(|m| m.label).chain(s.marks.iter().filter(|m| m.0 == c.key).map(|m| m.1)).next();
                match label {
                    Some(at) => {
                        assert!(at.x.abs() < SIZE.x / 2.0 - 4.0 && at.y.abs() < SIZE.y / 2.0 - 6.0, "{kind} {}: letter outside at {at:?}", c.key);
                        if !s.measures.iter().any(|m| m.key == c.key && m.quiet) {
                            assert!(s.at(at).contains(&c.key), "{kind} {}", c.key);
                        }
                    }
                    None => assert!(s.pieces.iter().any(|p| p.keys.contains(&c.key)), "{kind}: nothing for {}", c.key),
                }
            }
        }
    }
}
