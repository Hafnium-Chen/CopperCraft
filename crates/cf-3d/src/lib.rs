//! The 3D board: board, mask, copper, finish, silk and component bodies as meshes, drawn with
//! SolidCraft's viewport camera and rasterizer. Millimetres, Z up, the board's bottom face at
//! z = 0 and its top at its thickness.

pub mod bodies;
pub mod board;
pub mod geo;

use std::sync::Arc;

use cad_mesh::Mesh;
pub use cad_values::Vec3;
use cf_model::pcb;
pub use solidcraft_viewport::{Camera, Rgb, Scene, SceneMesh, StandardView};
use solidcraft_viewport::vec::Bounds;

pub use bodies::{Body3d, ModelRef, Models, NoModels, Source};
pub use board::{Look, Material};

/// What a piece of the 3D board is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Board(Material),
    /// A component's body, by its index in [`Board3d::bodies`].
    Body(usize),
}

pub struct Piece {
    pub what: What,
    pub color: Rgb,
    pub mesh: Arc<Mesh>,
}

/// A board ready to draw in 3D.
pub struct Board3d {
    pub pieces: Vec<Piece>,
    /// One per component, in the board's component order.
    pub bodies: Vec<BodyInfo>,
    pub bounds: Bounds,
    /// Laminate plus copper, mm.
    pub thickness: f64,
}

/// A component's body: where it came from and how tall it stands.
#[derive(Debug, Clone)]
pub struct BodyInfo {
    pub designator: String,
    pub source: Source,
    pub height: f64,
    pub bottom: bool,
}

/// The board in 3D: the bare board and a body for every component.
pub fn build(b: &pcb::Board, models: &dyn Models) -> Board3d {
    let t = board::thickness(b);
    let look = Look::of(b);
    let flat = board::Flat::of(b);
    let mut pieces: Vec<Piece> = board::meshes(&flat, t).into_iter().map(|(m, mesh)| Piece { what: What::Board(m), color: look.colour(m), mesh: Arc::new(mesh) }).collect();
    let mut infos = vec![];
    for (i, c) in b.components.iter().enumerate() {
        let frame = bodies::Frame::new(c, t + board::COPPER, -board::COPPER);
        let body = bodies::body(c, &frame, models);
        infos.push(BodyInfo { designator: body.designator, source: body.source, height: body.height, bottom: body.bottom });
        for (col, mesh) in body.pieces {
            pieces.push(Piece { what: What::Body(i), color: col, mesh: Arc::new(mesh) });
        }
    }
    let mut bounds = Bounds::EMPTY;
    for p in &pieces {
        p.mesh.positions.iter().for_each(|v| bounds.add(*v));
    }
    Board3d { pieces, bodies: infos, bounds, thickness: t }
}

/// The scene the viewport draws: every piece on a dark backdrop.
pub fn scene(b: &Board3d) -> Scene {
    Scene {
        meshes: b.pieces.iter().map(|p| SceneMesh::solid(p.mesh.clone(), p.color)).collect(),
        background: Some((Rgb(58, 64, 76), Rgb(22, 24, 30))),
        radius: radius(b),
        ..Scene::default()
    }
}

/// A camera fitted to the board for a named view: `iso` (the default), `top`, `bottom`,
/// `front`, `back`, `left`, `right`, or `yaw,pitch` in degrees. A leading `flip ` (or `flipped`)
/// turns the board over, as View > Flip Board does.
pub fn camera(b: &Board3d, view: &str, aspect: f64) -> Result<Camera, String> {
    let mut cam = Camera::default();
    let v = view.trim().to_ascii_lowercase();
    let (flip, v) = match v.strip_prefix("flip") {
        Some(rest) => (true, rest.trim_start_matches("ped").trim().to_string()),
        None => (false, v),
    };
    let v = if v.is_empty() { "iso".to_string() } else { v };
    if let Some((y, p)) = v.split_once(',') {
        let (y, p): (f64, f64) = (y.trim().parse().map_err(|_| format!("bad yaw in view {view:?}: use \"yaw,pitch\" in degrees"))?, p.trim().parse().map_err(|_| format!("bad pitch in view {view:?}: use \"yaw,pitch\" in degrees"))?);
        cam.yaw = y.to_radians();
        cam.pitch = p.clamp(-89.99, 89.99).to_radians();
    } else {
        let sv = StandardView::parse(&v).ok_or_else(|| format!("unknown 3D view {view:?}: use iso, top, bottom, front, back, left, right or \"yaw,pitch\" in degrees, optionally after \"flip\""))?;
        cam.set_view(sv);
        if sv == StandardView::Iso {
            // Looking down on the board from the front left, a little steeper than a cube's iso.
            cam.yaw = -0.5;
            cam.pitch = 0.75;
        }
    }
    if flip {
        flip_board(&mut cam);
    }
    if !cam.fit_aspect(&b.bounds, aspect) {
        cam.fit(&b.bounds);
    }
    Ok(cam)
}

/// View > Flip Board: look at the other face, turned left to right as the board itself turns.
pub fn flip_board(cam: &mut Camera) {
    cam.pitch = -cam.pitch;
    cam.yaw = (cam.yaw + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU);
}

/// Top view (key 0 in the 3D view), keeping which face is up.
pub fn top_view(cam: &mut Camera, b: &Board3d, aspect: f64) {
    let below = cam.pitch < 0.0;
    cam.set_view(if below { StandardView::Bottom } else { StandardView::Top });
    if below {
        cam.yaw = std::f64::consts::PI;
    }
    if !cam.fit_aspect(&b.bounds, aspect) {
        cam.fit(&b.bounds);
    }
}

/// The board drawn in RGBA, `w` by `h`.
pub fn render(b: &Board3d, cam: &Camera, w: usize, h: usize) -> solidcraft_viewport::Canvas {
    solidcraft_viewport::render(&scene(b), cam, w.max(1), h.max(1))
}

/// A PNG picture of the board from a named view ([`camera`]).
pub fn png(b: &Board3d, view: &str, w: usize, h: usize) -> Result<Vec<u8>, String> {
    let cam = camera(b, view, w as f64 / h.max(1) as f64)?;
    solidcraft_viewport::render_png(&scene(b), &cam, w.max(1), h.max(1)).ok_or_else(|| "could not encode the 3D picture".into())
}

/// The radius the camera's clip planes keep in view.
pub fn radius(b: &Board3d) -> f64 {
    (b.bounds.diagonal() * 0.5).max(1.0) * 4.0
}

/// What a GPU needs to draw the board as the CPU rasterizer does: the view-projection matrix
/// (column-major) and the view, key-light and highlight directions.
pub fn gpu_view(b: &Board3d, cam: &Camera, aspect: f64) -> ([[f32; 4]; 4], [[f32; 3]; 3]) {
    use solidcraft_viewport::vec::Vec3Ops;
    let view = cam.back();
    let key = (view * 0.8 + Vec3::new(-0.3, 0.2, 0.6)).normalized().unwrap_or(view);
    let half = (key + view).normalized().unwrap_or(view);
    let f = |d: Vec3| [d.x as f32, d.y as f32, d.z as f32];
    (cam.view_proj(aspect, radius(b)).to_f32(), [f(view), f(key), f(half)])
}

/// The point of the board's top face under the middle of the box, for orbiting about.
pub fn centre(b: &Board3d) -> Vec3 {
    let c = b.bounds.center();
    Vec3::new(c.x, c.y, b.thickness / 2.0)
}

#[cfg(test)]
mod tests;
