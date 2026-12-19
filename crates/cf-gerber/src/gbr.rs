//! The RS-274X writer: apertures, flashes, draws, arcs and regions.

use cf_geom::{Arc, Coord, Point, Polygon};
use std::fmt::Write;

/// An aperture, in nanometres.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ap {
    C(Coord),
    R(Coord, Coord),
    O(Coord, Coord),
    /// Width, height, corner radius.
    RoundRect(Coord, Coord, Coord),
}

/// Something to put on a layer.
#[derive(Debug, Clone)]
pub enum Prim {
    Flash(Point, Ap),
    Draw(Point, Point, Coord),
    Arc(Arc, Coord),
    Region(Polygon),
}

/// X2 attributes of one object: the aperture function (`SMDPad,CuDef`, `Conductor`...) and the
/// object attributes `.N` (net), `.P` (component pad) and `.C` (component).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Attr {
    pub func: Option<&'static str>,
    pub net: Option<String>,
    pub pad: Option<(String, String)>,
    pub comp: Option<String>,
}

/// An attribute field value: characters that would end the field are written as `\uXXXX`.
fn field(s: &str) -> String {
    s.chars().map(|c| if matches!(c, ',' | '*' | '%' | '\\') || c.is_control() { format!("\\u{:04X}", c as u32) } else { c.to_string() }).collect()
}

/// Nanometres as millimetres with six decimals.
pub fn mm6(nm: Coord) -> String {
    let a = nm.unsigned_abs();
    format!("{}{}.{:06}", if nm < 0 { "-" } else { "" }, a / 1_000_000, a % 1_000_000)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Linear,
    Cw,
    Ccw,
}

pub struct Gerber {
    body: String,
    aps: Vec<(Ap, Option<&'static str>)>,
    /// The object attributes in force: net, pad, component.
    obj: (Option<String>, Option<(String, String)>, Option<String>),
    cur_ap: Option<usize>,
    pos: Option<Point>,
    mode: Option<Mode>,
    clear: bool,
}

fn xy(p: Point) -> String {
    format!("X{}Y{}", p.x, p.y)
}

impl Gerber {
    pub fn new() -> Gerber {
        Gerber { body: String::new(), aps: vec![], obj: (None, None, None), cur_ap: None, pos: None, mode: None, clear: false }
    }

    fn select(&mut self, ap: Ap, func: Option<&'static str>) {
        let idx = match self.aps.iter().position(|a| *a == (ap, func)) {
            Some(i) => i,
            None => {
                self.aps.push((ap, func));
                self.aps.len() - 1
            }
        };
        if self.cur_ap != Some(idx) {
            let _ = writeln!(self.body, "D{}*", idx + 10);
            self.cur_ap = Some(idx);
        }
    }

    fn set_mode(&mut self, m: Mode) {
        if self.mode != Some(m) {
            self.body.push_str(match m {
                Mode::Linear => "G01*\n",
                Mode::Cw => "G02*\n",
                Mode::Ccw => "G03*\n",
            });
            self.mode = Some(m);
        }
    }

    fn polarity(&mut self, clear: bool) {
        if self.clear != clear {
            self.body.push_str(if clear { "%LPC*%\n" } else { "%LPD*%\n" });
            self.clear = clear;
        }
    }

    fn move_to(&mut self, p: Point) {
        if self.pos != Some(p) {
            let _ = writeln!(self.body, "{}D02*", xy(p));
            self.pos = Some(p);
        }
    }

    fn contour(&mut self, ring: &[Point]) {
        self.set_mode(Mode::Linear);
        self.body.push_str("G36*\n");
        let _ = writeln!(self.body, "{}D02*", xy(ring[0]));
        for p in &ring[1..] {
            let _ = writeln!(self.body, "{}D01*", xy(*p));
        }
        let _ = writeln!(self.body, "{}D01*", xy(ring[0]));
        self.body.push_str("G37*\n");
        self.pos = Some(ring[0]);
    }

    /// Set the object attributes for what follows, deleting the old ones when they change.
    fn objects(&mut self, a: &Attr) {
        let want = (a.net.clone(), a.pad.clone(), a.comp.clone());
        if want == self.obj {
            return;
        }
        if self.obj != (None, None, None) {
            self.body.push_str("%TD*%\n");
        }
        if let Some(n) = &want.0 {
            let _ = writeln!(self.body, "%TO.N,{}*%", field(n));
        }
        if let Some((d, p)) = &want.1 {
            let _ = writeln!(self.body, "%TO.P,{},{}*%", field(d), field(p));
        }
        if let Some(c) = &want.2 {
            let _ = writeln!(self.body, "%TO.C,{}*%", field(c));
        }
        self.obj = want;
    }

    pub fn add(&mut self, prim: &Prim, attr: &Attr) {
        self.objects(attr);
        let func = attr.func;
        match prim {
            Prim::Flash(p, ap) => {
                self.select(*ap, func);
                let _ = writeln!(self.body, "{}D03*", xy(*p));
                self.pos = Some(*p);
            }
            Prim::Draw(a, b, w) => {
                self.select(Ap::C((*w).max(1)), func);
                self.set_mode(Mode::Linear);
                self.move_to(*a);
                let _ = writeln!(self.body, "{}D01*", xy(*b));
                self.pos = Some(*b);
            }
            Prim::Arc(arc, w) => {
                self.select(Ap::C((*w).max(1)), func);
                let s = arc.start_point();
                let e = if arc.is_circle() { s } else { arc.end_point() };
                self.move_to(s);
                self.set_mode(if arc.sweep < 0.0 { Mode::Cw } else { Mode::Ccw });
                let _ = writeln!(self.body, "{}I{}J{}D01*", xy(e), arc.centre.x - s.x, arc.centre.y - s.y);
                self.pos = Some(e);
            }
            Prim::Region(poly) => {
                if poly.outline.len() < 3 {
                    return;
                }
                if let Some(f) = func {
                    let _ = writeln!(self.body, "%TA.AperFunction,{f}*%");
                }
                self.polarity(false);
                self.contour(&poly.outline);
                for h in poly.holes.iter().filter(|h| h.len() >= 3) {
                    self.polarity(true);
                    self.contour(h);
                }
                self.polarity(false);
                if func.is_some() {
                    self.body.push_str("%TD.AperFunction*%\n");
                }
            }
        }
    }

    /// Erase `prim` from everything drawn so far (clear polarity); used to clip silk off pad openings.
    pub fn add_clear(&mut self, prim: &Prim) {
        match prim {
            Prim::Region(poly) if poly.outline.len() >= 3 => {
                self.polarity(true);
                self.contour(&poly.outline);
            }
            Prim::Region(_) => {}
            other => {
                self.polarity(true);
                self.add(other, &Attr::default());
            }
        }
    }

    /// The finished file: attributes, format, aperture definitions, then the body.
    pub fn finish(self, attrs: &[String]) -> String {
        let mut s = String::new();
        s.push_str("G04 Generated by Coppercraft*\n");
        s.push_str("%TF.GenerationSoftware,Coppercraft,Coppercraft,0.1.0*%\n");
        for a in attrs {
            let _ = writeln!(s, "%TF.{a}*%");
        }
        s.push_str("%FSLAX46Y46*%\n%MOMM*%\n");
        for (i, (ap, func)) in self.aps.iter().enumerate() {
            let d = i + 10;
            if let Some(f) = func {
                let _ = writeln!(s, "%TA.AperFunction,{f}*%");
            }
            match *ap {
                Ap::C(c) => {
                    let _ = writeln!(s, "%ADD{d}C,{}*%", mm6(c));
                }
                Ap::R(w, h) => {
                    let _ = writeln!(s, "%ADD{d}R,{}X{}*%", mm6(w), mm6(h));
                }
                Ap::O(w, h) => {
                    let _ = writeln!(s, "%ADD{d}O,{}X{}*%", mm6(w), mm6(h));
                }
                Ap::RoundRect(w, h, r) => {
                    let (hw, hh) = (w / 2 - r, h / 2 - r);
                    let _ = writeln!(s, "%AMRR{d}*");
                    let _ = writeln!(s, "21,1,{},{},0,0,0*", mm6(w - 2 * r), mm6(h));
                    let _ = writeln!(s, "21,1,{},{},0,0,0*", mm6(w), mm6(h - 2 * r));
                    for (sx, sy) in [(1, 1), (-1, 1), (1, -1), (-1, -1)] {
                        let _ = writeln!(s, "1,1,{},{},{}*", mm6(2 * r), mm6(sx * hw), mm6(sy * hh));
                    }
                    let _ = writeln!(s, "%\n%ADD{d}RR{d}*%");
                }
            }
            if func.is_some() {
                s.push_str("%TD.AperFunction*%\n");
            }
        }
        s.push_str("G75*\nG01*\n%LPD*%\n");
        s.push_str(&self.body);
        if self.obj != (None, None, None) {
            s.push_str("%TD*%\n");
        }
        s.push_str("M02*\n");
        s
    }
}
