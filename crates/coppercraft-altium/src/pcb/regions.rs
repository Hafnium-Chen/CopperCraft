//! Regions6, ShapeBasedRegions6 and BoardRegions: one subrecord holding a header, a property
//! string and an outline. Component bodies share this layout (see [`super::bodies`]).
//!
//! Subrecord: header (13), 5 bytes unknown, `u32` property length, properties (`|KEY=VALUE|`,
//! NUL terminated; keys include `V7_LAYER`, `KIND`, `NAME`), `u32` vertex count, outline, then
//! zero or more holes, each `u32 count` followed by that many `(f64 x, f64 y)` pairs.
//!
//! Two encodings of the outline exist and a file stores both: Regions6 uses `(f64 x, f64 y)`
//! pairs; ShapeBasedRegions6 uses `count + 1` 37 byte vertices (round flag, x, y, arc centre
//! x/y, radius as `i32`, start/end angle as `f64`), the last repeating the first.

use super::layer::Layer;
use super::prim::{Primitive, prim_type};
use super::props::PropRecord;
use super::record::{Record, rd_f64, rd_i32, rd_u32, wr};

prim_type!(Region, super::prim::kind::REGION, 0, None);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub x: f64,
    pub y: f64,
}

/// A vertex of a shape based outline: a straight or arc segment ending at (`x`, `y`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeVertex {
    pub is_round: bool,
    pub x: i32,
    pub y: i32,
    pub cx: i32,
    pub cy: i32,
    pub radius: i32,
    pub start_angle: f64,
    pub end_angle: f64,
}

const SHAPE_STRIDE: usize = 37;

/// Outline access shared by regions and bodies, over the main subrecord bytes.
pub(crate) struct OutlineView<'a>(pub &'a [u8]);

impl OutlineView<'_> {
    pub fn props(&self) -> PropRecord {
        let n = rd_u32(self.0, 18) as usize;
        let body = self.0.get(22..22 + n).unwrap_or(&[]);
        let mut raw = (body.len() as u32).to_le_bytes().to_vec();
        raw.extend_from_slice(body);
        PropRecord::from_raw(raw)
    }

    fn count_at(&self) -> usize {
        22 + rd_u32(self.0, 18) as usize
    }

    pub fn vertex_count(&self) -> usize {
        rd_u32(self.0, self.count_at()) as usize
    }

    fn verts_at(&self) -> usize {
        self.count_at() + 4
    }

    /// Number of vertices actually stored for the outline.
    fn stored(&self, shape_based: bool) -> usize {
        if shape_based { self.vertex_count() + 1 } else { self.vertex_count() }
    }

    fn holes_at(&self, shape_based: bool) -> usize {
        self.verts_at() + self.stored(shape_based) * if shape_based { SHAPE_STRIDE } else { 16 }
    }

    pub fn vertices(&self, shape_based: bool) -> Vec<Vertex> {
        let n = self.vertex_count();
        if self.0.len() < self.verts_at() + n * if shape_based { SHAPE_STRIDE } else { 16 } {
            return vec![];
        }
        (0..n).filter_map(|i| self.vertex(shape_based, i)).collect()
    }

    /// Vertex `i` of the outline.
    fn vertex(&self, shape_based: bool, i: usize) -> Option<Vertex> {
        let o = self.vertex_at(shape_based, i);
        if i >= self.vertex_count() || self.0.len() < o + if shape_based { 8 } else { 16 } {
            return None;
        }
        Some(if shape_based { Vertex { x: f64::from(rd_i32(self.0, o)), y: f64::from(rd_i32(self.0, o + 4)) } } else { Vertex { x: rd_f64(self.0, o), y: rd_f64(self.0, o + 8) } })
    }

    pub fn shape_vertices(&self) -> Vec<ShapeVertex> {
        let at = self.verts_at();
        let n = self.stored(true);
        if self.0.len() < at + n * SHAPE_STRIDE {
            return vec![];
        }
        (0..n)
            .map(|i| {
                let o = at + i * SHAPE_STRIDE;
                ShapeVertex {
                    is_round: self.0[o] != 0,
                    x: rd_i32(self.0, o + 1),
                    y: rd_i32(self.0, o + 5),
                    cx: rd_i32(self.0, o + 9),
                    cy: rd_i32(self.0, o + 13),
                    radius: rd_i32(self.0, o + 17),
                    start_angle: rd_f64(self.0, o + 21),
                    end_angle: rd_f64(self.0, o + 29),
                }
            })
            .collect()
    }

    /// Holes after the outline. `None` if the trailing bytes are not a clean run of holes.
    pub fn holes(&self, shape_based: bool) -> Option<Vec<Vec<Vertex>>> {
        let mut p = self.holes_at(shape_based);
        let mut out = vec![];
        while p < self.0.len() {
            if p + 4 > self.0.len() {
                return None;
            }
            let n = rd_u32(self.0, p) as usize;
            p += 4;
            if p + n * 16 > self.0.len() {
                return None;
            }
            out.push((0..n).map(|i| Vertex { x: rd_f64(self.0, p + i * 16), y: rd_f64(self.0, p + i * 16 + 8) }).collect());
            p += n * 16;
        }
        Some(out)
    }

    /// Byte offset of vertex `i`'s coordinates inside the subrecord.
    pub fn vertex_at(&self, shape_based: bool, i: usize) -> usize {
        if shape_based { self.verts_at() + i * SHAPE_STRIDE + 1 } else { self.verts_at() + i * 16 }
    }
}

/// Patch vertex `i` in place. Shape based vertices are rounded to whole units.
pub(crate) fn patch_vertex(sub: &mut [u8], shape_based: bool, i: usize, x: f64, y: f64) -> bool {
    let (n, at) = {
        let v = OutlineView(sub);
        (v.vertex_count(), v.vertex_at(shape_based, i))
    };
    if i >= n {
        return false;
    }
    if shape_based {
        wr(sub, at, &(x.round() as i32).to_le_bytes());
        wr(sub, at + 4, &(y.round() as i32).to_le_bytes());
        // the closing vertex repeats the first
        if i == 0 {
            let end = OutlineView(sub).vertex_at(true, n);
            wr(sub, end, &(x.round() as i32).to_le_bytes());
            wr(sub, end + 4, &(y.round() as i32).to_le_bytes());
        }
    } else {
        wr(sub, at, &x.to_le_bytes());
        wr(sub, at + 8, &y.to_le_bytes());
    }
    true
}

/// A rigid move of an outline: points through `f` (Altium units), arc angles through `angle`.
/// `mirrors` says the move flips the outline over, so arcs swap their start and end.
pub struct Rigid<'a> {
    pub f: &'a dyn Fn(f64, f64) -> (f64, f64),
    pub angle: &'a dyn Fn(f64) -> f64,
    pub mirrors: bool,
}

/// Move every outline vertex, shape based arc centre and hole vertex of `sub` in place.
pub(crate) fn transform_outline(sub: &mut [u8], shape_based: bool, m: &Rigid) {
    let v = OutlineView(&*sub);
    let (at, stored, holes) = (v.verts_at(), v.stored(shape_based), v.holes_at(shape_based));
    if sub.len() < holes {
        return;
    }
    let i32s = |sub: &mut [u8], o: usize| {
        let (x, y) = (m.f)(f64::from(rd_i32(sub, o)), f64::from(rd_i32(sub, o + 4)));
        wr(sub, o, &(x.round() as i32).to_le_bytes());
        wr(sub, o + 4, &(y.round() as i32).to_le_bytes());
    };
    let f64s = |sub: &mut [u8], o: usize| {
        let (x, y) = (m.f)(rd_f64(sub, o), rd_f64(sub, o + 8));
        wr(sub, o, &x.to_le_bytes());
        wr(sub, o + 8, &y.to_le_bytes());
    };
    for k in 0..stored {
        if shape_based {
            let o = at + k * SHAPE_STRIDE;
            i32s(sub, o + 1);
            i32s(sub, o + 9);
            let (s, e) = ((m.angle)(rd_f64(sub, o + 21)), (m.angle)(rd_f64(sub, o + 29)));
            let (s, e) = if m.mirrors { (e, s) } else { (s, e) };
            wr(sub, o + 21, &s.to_le_bytes());
            wr(sub, o + 29, &e.to_le_bytes());
        } else {
            f64s(sub, at + k * 16);
        }
    }
    let mut p = holes;
    while p + 4 <= sub.len() {
        let n = rd_u32(sub, p) as usize;
        p += 4;
        if p + n * 16 > sub.len() {
            return;
        }
        (0..n).for_each(|k| f64s(sub, p + k * 16));
        p += n * 16;
    }
}

/// `sub` with its property string replaced by `props`.
pub(crate) fn with_props(sub: &[u8], props: &PropRecord) -> Vec<u8> {
    let n = rd_u32(sub, 18) as usize;
    let mut out = sub[..18.min(sub.len())].to_vec();
    out.extend_from_slice(props.raw());
    out.extend_from_slice(sub.get(22 + n..).unwrap_or(&[]));
    out
}

impl Region {
    /// Move the whole outline (and holes) rigidly, in place.
    pub fn transform(&mut self, shape_based: bool, m: &Rigid) {
        transform_outline(self.0.sub_mut(0), shape_based, m);
    }

    fn view(&self) -> OutlineView<'_> {
        OutlineView(self.main())
    }

    /// Property string as a record (`V7_LAYER`, `KIND`, `NAME`, ...). Read only copy.
    pub fn props(&self) -> PropRecord {
        self.view().props()
    }

    /// Replace the property string. Pairs keep their order.
    pub fn set_props(&mut self, props: &PropRecord) {
        let sub = with_props(self.0.sub(0), props);
        self.0.replace_sub(0, &sub);
    }

    pub fn vertex_count(&self) -> usize {
        self.view().vertex_count()
    }

    /// Region `KIND` property: 0 copper, 1 polygon cutout, 2 board cutout, ...
    pub fn kind(&self) -> Option<i64> {
        self.props().get_i64("KIND")
    }

    /// Layer named by the `V7_LAYER` property (covers mechanical layers above 16).
    pub fn v7_layer(&self) -> Option<Layer> {
        Layer::from_v7_name(&self.props().get("V7_LAYER")?)
    }

    /// The first vertex of [`Self::outline`], without reading the others.
    pub fn start(&self, shape_based: bool) -> Option<Vertex> {
        self.view().vertex(shape_based, 0)
    }

    /// Outline vertices in Altium units. `shape_based` selects the ShapeBasedRegions6 encoding.
    pub fn outline(&self, shape_based: bool) -> Vec<Vertex> {
        self.view().vertices(shape_based)
    }

    pub fn shape_outline(&self) -> Vec<ShapeVertex> {
        self.view().shape_vertices()
    }

    pub fn holes(&self, shape_based: bool) -> Option<Vec<Vec<Vertex>>> {
        self.view().holes(shape_based)
    }

    /// Give the region another outline; its properties and holes stay.
    pub fn set_outline(&mut self, shape_based: bool, outline: &[super::OutlineVertex]) {
        let (v, sub) = (self.view(), self.main());
        let mut out = sub[..v.count_at()].to_vec();
        out.extend(super::build::vertices(outline, shape_based));
        out.extend_from_slice(sub.get(v.holes_at(shape_based)..).unwrap_or(&[]));
        self.0.replace_sub(0, &out);
    }

    /// Give the region another outline and other holes; its properties stay.
    pub fn set_shape(&mut self, shape_based: bool, outline: &[super::OutlineVertex], holes: &[Vec<(i32, i32)>]) {
        let new = super::build::region_with_holes(self.layer_id(), &self.props(), outline, holes, shape_based);
        let mut out = new.main().to_vec();
        out[..14].copy_from_slice(&self.main()[..14]);
        self.0.replace_sub(0, &out);
    }

    /// Move outline vertex `i` in place. Returns false if `i` is out of range.
    pub fn set_vertex(&mut self, shape_based: bool, i: usize, x: f64, y: f64) -> bool {
        patch_vertex(self.0.sub_mut(0), shape_based, i, x, y)
    }
}
