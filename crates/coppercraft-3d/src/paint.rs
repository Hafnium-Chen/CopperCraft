//! The colours of a part's own 3D model. A model is one mesh; each triangle's `tri_face` holds
//! its colour, so the disk cache and the simplifier carry it along. For drawing, the mesh is
//! split into one mesh per colour; checks use it whole.

use cad_mesh::Mesh;
use solidcraft_viewport::Rgb;
use std::collections::HashMap;
use std::sync::Arc;

/// Marks a `tri_face` that holds a colour; 0 is a triangle the file gives no colour.
const PAINTED: u32 = 1 << 24;

/// More colours than this and the rest are drawn in the nearest one kept: a model is a few
/// materials, and each colour is a separate mesh to draw.
const MOST: usize = 16;

/// A colour (0..1 per channel) as a `tri_face` value.
pub fn pack(c: Option<[f32; 3]>) -> u32 {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    c.map_or(0, |[r, g, b]| PAINTED | byte(r) << 16 | byte(g) << 8 | byte(b))
}

fn unpack(f: u32) -> Option<Rgb> {
    (f & PAINTED != 0).then_some(Rgb((f >> 16) as u8, (f >> 8) as u8, f as u8))
}

/// A mesh for each colour in `m`, the most used first; none for triangles without a colour. A
/// model in one colour is `m` itself, not a copy.
pub fn split(m: &Arc<Mesh>) -> Vec<(Option<Rgb>, Arc<Mesh>)> {
    let colour = |i: usize| m.tri_face.get(i).copied().filter(|f| f & PAINTED != 0).unwrap_or(0);
    let mut uses: HashMap<u32, usize> = HashMap::new();
    for i in 0..m.triangles.len() {
        *uses.entry(colour(i)).or_default() += 1;
    }
    let mut order: Vec<(u32, usize)> = uses.into_iter().collect();
    order.sort_by_key(|&(f, n)| (std::cmp::Reverse(n), f));
    if order.len() < 2 {
        return vec![(order.first().and_then(|(f, _)| unpack(*f)), m.clone())];
    }
    let kept = order.len().min(MOST);
    let far = |a: u32, b: u32| [16, 8, 0].iter().map(|s| ((a >> s & 255) as i32 - (b >> s & 255) as i32).pow(2)).sum::<i32>();
    let slot: HashMap<u32, usize> = order.iter().enumerate()
        .map(|(i, (f, _))| (*f, if i < kept { i } else { (0..kept).min_by_key(|&k| far(order[k].0, *f)).unwrap_or(0) })).collect();
    let mut out: Vec<(Mesh, HashMap<u32, u32>)> = (0..kept).map(|_| Default::default()).collect();
    for (i, t) in m.triangles.iter().enumerate() {
        let (mesh, seen) = &mut out[slot[&colour(i)]];
        let t = t.map(|k| *seen.entry(k).or_insert_with(|| {
            mesh.positions.push(m.positions[k as usize]);
            mesh.normals.push(m.normals[k as usize]);
            mesh.positions.len() as u32 - 1
        }));
        mesh.triangles.push(t);
        mesh.tri_face.push(colour(i));
    }
    order.iter().zip(out).map(|((f, _), (mesh, _))| (unpack(*f), Arc::new(mesh))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_values::Vec3;

    fn strip(faces: &[u32]) -> Arc<Mesh> {
        let mut m = Mesh::default();
        for (i, f) in faces.iter().enumerate() {
            let x = i as f64;
            m.positions.extend([Vec3::new(x, 0.0, 0.0), Vec3::new(x + 1.0, 0.0, 0.0), Vec3::new(x, 1.0, 0.0)]);
            m.normals.extend([Vec3::Z; 3]);
            m.triangles.push([0, 1, 2].map(|k| k + 3 * i as u32));
            m.tri_face.push(*f);
        }
        Arc::new(m)
    }

    #[test]
    fn a_model_is_split_by_colour_and_one_colour_is_not_copied() {
        let (red, grey) = (pack(Some([1.0, 0.0, 0.0])), pack(Some([0.5, 0.5, 0.5])));
        let one = strip(&[red, red]);
        let s = split(&one);
        assert!(s.len() == 1 && s[0].0 == Some(Rgb(255, 0, 0)) && Arc::ptr_eq(&s[0].1, &one));
        let s = split(&strip(&[red, grey, grey, 0]));
        let found: Vec<_> = s.iter().map(|(c, m)| (*c, m.triangles.len(), m.positions.len())).collect();
        assert_eq!(found, [(Some(Rgb(128, 128, 128)), 2, 6), (None, 1, 3), (Some(Rgb(255, 0, 0)), 1, 3)]);
    }

    /// No triangle is lost when a file has more colours than are kept.
    #[test]
    fn many_colours_are_merged_into_the_nearest() {
        let faces: Vec<u32> = (0..40).map(|i| pack(Some([i as f32 / 40.0, 0.0, 0.0]))).collect();
        let s = split(&strip(&faces));
        assert_eq!((s.len(), s.iter().map(|(_, m)| m.triangles.len()).sum::<usize>()), (MOST, 40));
    }
}
