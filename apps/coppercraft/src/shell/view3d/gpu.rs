//! The 3D view on the GPU: the board's meshes go up once per board change, each distinct mesh
//! once however many parts use it (a model shared by a hundred capacitors is one mesh drawn a
//! hundred times). A new camera rewrites a small uniform and the list of parts in view, and a
//! new selection only a small buffer of lit parts. The lighting matches the CPU rasterizer
//! (coppercraft_3d::png) used for headless pictures and MCP screenshots.

use std::collections::HashMap;
use std::ops::Range;

use coppercraft_3d::{Board3d, Camera, Piece, Vec3};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu::{self, util::DeviceExt};

const SAMPLES: u32 = 4;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Position and normal: six f32 per vertex.
const STRIDE: u64 = 24;
/// Per placed copy: the map's three columns and its move, the colour, and the part (its
/// component index plus one, 0 for the board): sixteen f32.
const INSTANCE: u64 = 64;
/// No vertex or index buffer is made bigger than this: every GPU takes it, and a board too big
/// for one buffer goes up in several.
const MAX_BUFFER: u64 = 128 << 20;

const SHADER: &str = r"
struct U { vp: mat4x4<f32>, view: vec4<f32>, key: vec4<f32>, half: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
// One word per part: non-zero when it is selected.
@group(0) @binding(1) var<storage, read> lit: array<u32>;
struct V { @builtin(position) pos: vec4<f32>, @location(0) n: vec3<f32>, @location(1) c: vec3<f32> };
@vertex fn vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) x: vec3<f32>, @location(3) y: vec3<f32>, @location(4) z: vec3<f32>, @location(5) t: vec3<f32>, @location(6) c: vec3<f32>, @location(7) part: f32) -> V {
    var o: V;
    o.pos = u.vp * vec4<f32>(x * p.x + y * p.y + z * p.z + t, 1.0);
    o.n = x * n.x + y * n.y + z * n.z;
    o.c = c;
    // Selected parts in the selection colour, as coppercraft_3d::highlighted mixes it.
    let k = u32(part + 0.5);
    if (k > 0u && k < arrayLength(&lit) && lit[k] != 0u) {
        o.c = c * 0.45 + vec3<f32>(120.0, 200.0, 255.0) / 255.0 * 0.55;
    }
    return o;
}
@fragment fn fs(i: V) -> @location(0) vec4<f32> {
    var n = normalize(i.n);
    if (dot(n, u.view.xyz) < 0.0) { n = -n; }
    let diff = max(dot(n, u.key.xyz), 0.0);
    let fill = max(dot(n, u.view.xyz), 0.0);
    let spec = pow(max(dot(n, u.half.xyz), 0.0), 40.0) * 0.25;
    let k = 0.42 + 0.38 * diff + 0.25 * fill;
    // Shaded in the same byte space as the CPU picture, which is also what egui samples: a target
    // that converts to or from sRGB would darken everything.
    return vec4<f32>(min(i.c * k + spec, vec3<f32>(1.0)), 1.0);
}
";

/// One board's meshes on the GPU, and the texture it is drawn into.
pub(super) struct Gpu {
    rs: RenderState,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    bind: wgpu::BindGroup,
    mesh: Meshes,
    /// The copies in view, written for each camera.
    instances: wgpu::Buffer,
    /// One word per part, non-zero when selected, and the selection it holds.
    lit: wgpu::Buffer,
    shown: Vec<usize>,
    /// The build the buffers hold.
    pub(super) scene: u64,
    target: Option<Target>,
}

struct Target {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    resolve: wgpu::TextureView,
    id: egui::TextureId,
}

impl Gpu {
    pub(super) fn new(rs: &RenderState, b3: &Board3d, edits: u64) -> Gpu {
        let device = &rs.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("board-3d"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("board-3d"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("board-3d"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        let inst = wgpu::vertex_attr_array![2 => Float32x3, 3 => Float32x3, 4 => Float32x3, 5 => Float32x3, 6 => Float32x3, 7 => Float32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("board-3d"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout { array_stride: STRIDE, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs }),
                    Some(wgpu::VertexBufferLayout { array_stride: INSTANCE, step_mode: wgpu::VertexStepMode::Instance, attributes: &inst }),
                ],
            },
            // Both sides drawn, as the CPU path does: the meshes are not all closed.
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: COLOR, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("board-3d"), size: 112, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let (mesh, instances) = upload(device, b3);
        let (lit, bind) = lit_buffer(device, &layout, &uniform, b3);
        Gpu { rs: rs.clone(), pipeline, uniform, layout, bind, mesh, instances, lit, shown: vec![], scene: edits, target: None }
    }

    /// Puts a rebuilt board on the GPU; the same board costs nothing.
    pub(super) fn set_scene(&mut self, b3: &Board3d, edits: u64) {
        if self.scene != edits {
            let device = &self.rs.device;
            // The old buffers go first, so the two boards are never on the GPU together.
            (self.mesh, self.instances) = (Meshes::default(), device.create_buffer(&wgpu::BufferDescriptor { label: None, size: INSTANCE, usage: wgpu::BufferUsages::VERTEX, mapped_at_creation: false }));
            (self.mesh, self.instances) = upload(device, b3);
            (self.lit, self.bind) = lit_buffer(device, &self.layout, &self.uniform, b3);
            self.shown.clear();
            self.scene = edits;
        }
    }

    /// Lights the parts in `sel` (component indices) in the selection colour: a few bytes.
    pub(super) fn set_lit(&mut self, sel: &[usize]) {
        if self.shown != sel {
            let words = (self.lit.size() / 4) as usize;
            let mut flags = vec![0u32; words];
            for &i in sel {
                if let Some(w) = flags.get_mut(i + 1) {
                    *w = 1;
                }
            }
            self.rs.queue.write_buffer(&self.lit, 0, bytemuck::cast_slice(&flags));
            self.shown = sel.to_vec();
        }
    }

    /// Draws the board, and its parts with `bodies`, from `cam` into a texture of `size` and
    /// returns it for egui.
    pub(super) fn draw(&mut self, b3: &Board3d, cam: &Camera, size: [u32; 2], bodies: bool, wait: bool) -> egui::TextureId {
        let (device, queue) = (&self.rs.device, &self.rs.queue);
        let size = size.map(|side| side.max(1));
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let tex = |samples, format, usage| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("board-3d"),
                        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            let resolve = tex(1, COLOR, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
            let mut renderer = self.rs.renderer.write();
            let id = match &self.target {
                Some(t) => {
                    renderer.update_egui_texture_from_wgpu_texture(device, &resolve, wgpu::FilterMode::Linear, t.id);
                    t.id
                }
                None => renderer.register_native_texture(device, &resolve, wgpu::FilterMode::Linear),
            };
            self.target = Some(Target {
                size,
                msaa: tex(SAMPLES, COLOR, wgpu::TextureUsages::RENDER_ATTACHMENT),
                depth: tex(SAMPLES, DEPTH, wgpu::TextureUsages::RENDER_ATTACHMENT),
                resolve,
                id,
            });
        }
        let Some(t) = &self.target else { unreachable!() };
        let aspect = f64::from(size[0]) / f64::from(size[1]);
        queue.write_buffer(&self.uniform, 0, &uniforms(b3, cam, aspect));
        // Only the copies in view are drawn.
        let (vp, _) = coppercraft_3d::gpu_view(b3, cam, aspect);
        let (data, draws) = self.mesh.in_view(&vp, (self.instances.size() / INSTANCE) as usize, bodies);
        if !data.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&data));
        }
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("board-3d") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("board-3d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.msaa,
                    depth_slice: None,
                    resolve_target: Some(&t.resolve),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_vertex_buffer(1, self.instances.slice(..));
            let mut bound = usize::MAX;
            for (span, copies) in draws {
                if span.chunk != bound {
                    let c = &self.mesh.chunks[span.chunk];
                    pass.set_vertex_buffer(0, c.vertices.slice(..));
                    pass.set_index_buffer(c.indices.slice(..), wgpu::IndexFormat::Uint32);
                    bound = span.chunk;
                }
                pass.draw_indexed(span.indices.clone(), span.base, copies);
            }
        }
        queue.submit([enc.finish()]);
        if wait {
            // Timing runs only: count the GPU's work in the frame time too.
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        t.id
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if let Some(t) = &self.target {
            self.rs.renderer.write().free_texture(&t.id);
        }
    }
}

/// The distinct meshes on the GPU and the copies of each.
#[derive(Default)]
struct Meshes {
    chunks: Vec<Chunk>,
    groups: Vec<Group>,
    /// Bytes of vertex and index buffers.
    bytes: u64,
}

struct Chunk {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}

/// Where one mesh (or a part of a big one) lies: its buffers, its indices and its first vertex.
struct Span {
    chunk: usize,
    indices: Range<u32>,
    base: i32,
}

/// A distinct mesh: where it lies, and each copy of it with its box in board space.
struct Group {
    spans: Vec<Span>,
    copies: Vec<([f32; 16], [f32; 6])>,
}

impl Meshes {
    /// The copies in view from `vp` (column-major view-projection), grouped by mesh, and the
    /// draws that show them: each span of each mesh with the range of its copies. At most `room`
    /// copies, as many as the instance buffer holds, and those of parts only with `bodies`.
    fn in_view(&self, vp: &[[f32; 4]; 4], room: usize, bodies: bool) -> (Vec<f32>, Vec<(&Span, Range<u32>)>) {
        let (mut data, mut draws) = (vec![], vec![]);
        for g in &self.groups {
            let first = (data.len() / 16) as u32;
            for (inst, b) in &g.copies {
                if data.len() / 16 < room && (bodies || inst[15] == 0.0) && !off_screen(vp, b) {
                    data.extend_from_slice(inst);
                }
            }
            let last = (data.len() / 16) as u32;
            if last > first {
                draws.extend(g.spans.iter().map(|s| (s, first..last)));
            }
        }
        (data, draws)
    }
}

/// Whether the box (min and max corners) lies wholly beyond one side of the view. Boxes reaching
/// behind the eye are kept.
fn off_screen(vp: &[[f32; 4]; 4], b: &[f32; 6]) -> bool {
    let mut outside = [true; 4];
    for i in 0..8 {
        let p = [b[if i & 1 == 0 { 0 } else { 3 }], b[if i & 2 == 0 { 1 } else { 4 }], b[if i & 4 == 0 { 2 } else { 5 }]];
        let c = |r: usize| vp[0][r] * p[0] + vp[1][r] * p[1] + vp[2][r] * p[2] + vp[3][r];
        let (x, y, w) = (c(0), c(1), c(3));
        if w <= 0.0 {
            return false;
        }
        outside[0] &= x < -w;
        outside[1] &= x > w;
        outside[2] &= y < -w;
        outside[3] &= y > w;
    }
    outside.iter().any(|o| *o)
}

/// What goes on the GPU, worked out without a device: the vertices and indices of each buffer,
/// the distinct meshes with their copies, and the bytes of meshes.
#[derive(Default)]
struct Plan {
    chunks: Vec<(Vec<f32>, Vec<u32>)>,
    groups: Vec<Group>,
    copies: usize,
    bytes: u64,
}

/// Each distinct mesh once, in buffers of at most `max` bytes, and the copies of each.
fn plan(pieces: &[Piece], max: u64) -> Plan {
    let mut order: Vec<usize> = vec![];
    let mut groups: HashMap<usize, (usize, Vec<([f32; 16], [f32; 6])>)> = HashMap::new();
    for (i, p) in pieces.iter().enumerate() {
        let c = p.color.f();
        let part = match p.what {
            coppercraft_3d::What::Body(i) => (i + 1) as f32,
            coppercraft_3d::What::Board(_) => 0.0,
        };
        let xf = p.xf.unwrap_or(coppercraft_3d::Xf { cols: [Vec3::X, Vec3::Y, Vec3::Z], t: Vec3::new(0.0, 0.0, 0.0) });
        let [x, y, z] = xf.cols;
        let f = |v: f64| v as f32;
        let inst = [f(x.x), f(x.y), f(x.z), f(y.x), f(y.y), f(y.z), f(z.x), f(z.y), f(z.z), f(xf.t.x), f(xf.t.y), f(xf.t.z), c[0] as f32, c[1] as f32, c[2] as f32, part];
        let (lo, hi) = (p.bounds.min, p.bounds.max);
        let b = [f(lo.x), f(lo.y), f(lo.z), f(hi.x), f(hi.y), f(hi.z)];
        let key = std::sync::Arc::as_ptr(&p.mesh) as usize;
        groups
            .entry(key)
            .or_insert_with(|| {
                order.push(key);
                (i, vec![])
            })
            .1
            .push((inst, b));
    }
    let mut out = Plan::default();
    let (mut v, mut ix): (Vec<f32>, Vec<u32>) = (vec![], vec![]);
    let flush = |out: &mut Plan, v: &mut Vec<f32>, ix: &mut Vec<u32>| {
        if ix.is_empty() {
            return;
        }
        out.bytes += (v.len() * 4 + ix.len() * 4) as u64;
        out.chunks.push((std::mem::take(v), std::mem::take(ix)));
    };
    let room = |v: &Vec<f32>, ix: &Vec<u32>, verts: usize, tris: usize| (v.len() / 6 + verts) as u64 * STRIDE <= max && (ix.len() + tris * 3) as u64 * 4 <= max;
    for key in order {
        let Some((first, list)) = groups.remove(&key) else { continue };
        let m = &pieces[first].mesh;
        out.copies += list.len();
        let mut spans = vec![];
        // A mesh goes up whole when it fits in a buffer, else a run of its triangles at a time,
        // each with the vertices it uses.
        let vertex = |v: &mut Vec<f32>, k: usize| {
            let (q, n) = (m.positions[k], m.normals.get(k).copied().unwrap_or(Vec3::Z));
            v.extend_from_slice(&[q.x as f32, q.y as f32, q.z as f32, n.x as f32, n.y as f32, n.z as f32]);
        };
        if room(&vec![], &vec![], m.positions.len(), m.triangles.len()) {
            if !room(&v, &ix, m.positions.len(), m.triangles.len()) {
                flush(&mut out, &mut v, &mut ix);
            }
            let (base, start) = (v.len() / 6, ix.len() as u32);
            (0..m.positions.len()).for_each(|k| vertex(&mut v, k));
            ix.extend(m.triangles.iter().flatten());
            spans.push(Span { chunk: out.chunks.len(), indices: start..ix.len() as u32, base: base as i32 });
        } else {
            let mut tri = 0;
            while tri < m.triangles.len() {
                if !room(&v, &ix, 3, 1) {
                    flush(&mut out, &mut v, &mut ix);
                }
                let (base, start) = (v.len() / 6, ix.len() as u32);
                let mut local: HashMap<u32, u32> = HashMap::new();
                while tri < m.triangles.len() && room(&v, &ix, 3, 1) {
                    for k in m.triangles[tri] {
                        let next = local.len() as u32;
                        let at = *local.entry(k).or_insert_with(|| {
                            vertex(&mut v, k as usize);
                            next
                        });
                        ix.push(at);
                    }
                    tri += 1;
                }
                spans.push(Span { chunk: out.chunks.len(), indices: start..ix.len() as u32, base: base as i32 });
            }
        }
        out.groups.push(Group { spans, copies: list });
    }
    flush(&mut out, &mut v, &mut ix);
    out
}

/// The plan on the device: the vertex and index buffers, and an instance buffer big enough for
/// every copy the device's largest buffer can hold.
fn upload(device: &wgpu::Device, b3: &Board3d) -> (Meshes, wgpu::Buffer) {
    let max = device.limits().max_buffer_size.min(MAX_BUFFER);
    let p = plan(&b3.pieces, max);
    let buf = |label, contents: &[u8], usage| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage });
    let chunks = p
        .chunks
        .iter()
        .map(|(v, ix)| Chunk { vertices: buf("board-3d vertices", bytemuck::cast_slice(v), wgpu::BufferUsages::VERTEX), indices: buf("board-3d indices", bytemuck::cast_slice(ix), wgpu::BufferUsages::INDEX) })
        .collect();
    let instances = device.create_buffer(&wgpu::BufferDescriptor { label: Some("board-3d copies"), size: (p.copies.max(1) as u64).min(device.limits().max_buffer_size / INSTANCE) * INSTANCE, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    (Meshes { chunks, groups: p.groups, bytes: p.bytes }, instances)
}

impl Gpu {
    /// Bytes of meshes and copies on the GPU.
    pub(super) fn bytes(&self) -> u64 {
        self.mesh.bytes + self.instances.size()
    }
}

/// The buffer of lit parts, one word per part plus one for the board, all clear, and the bind
/// group that holds it with the camera.
fn lit_buffer(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniform: &wgpu::Buffer, b3: &Board3d) -> (wgpu::Buffer, wgpu::BindGroup) {
    let words = b3.bodies.len() + 1;
    let lit = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("board-3d lit"), contents: bytemuck::cast_slice(&vec![0u32; words]), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("board-3d"),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: lit.as_entire_binding() }],
    });
    (lit, bind)
}

/// The camera and its lights, as the shader's uniform block.
fn uniforms(b3: &Board3d, cam: &Camera, aspect: f64) -> Vec<u8> {
    let (vp, dirs) = coppercraft_3d::gpu_view(b3, cam, aspect);
    let mut out = Vec::with_capacity(112);
    for x in vp.iter().flatten().copied().chain(dirs.iter().flat_map(|d| [d[0], d[1], d[2], 0.0])) {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

/// The render state eframe draws with, so the 3D view can draw with it too.
pub(super) fn render_state(frame: &eframe::Frame) -> Option<RenderState> {
    frame.wgpu_render_state().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_3d::{gpu_bytes, Material, Mesh, Rgb, What, Xf};
    use std::sync::Arc;

    fn tetra() -> Mesh {
        let mut m = Mesh::default();
        for q in [Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)] {
            m.positions.push(q);
            m.normals.push(Vec3::Z);
        }
        m.triangles.extend([[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]]);
        m.tri_face.extend([0; 4]);
        m
    }

    fn at(x: f64) -> Xf {
        Xf { cols: [Vec3::X, Vec3::Y, Vec3::Z], t: Vec3::new(x, 0.0, 0.0) }
    }

    #[test]
    fn a_mesh_shared_by_many_parts_goes_up_once() {
        let shared = Arc::new(tetra());
        let mut pieces: Vec<Piece> = (0..5).map(|i| Piece::at(What::Body(i), Rgb(1, 2, 3), shared.clone(), at(i as f64 * 10.0))).collect();
        let own = Arc::new(tetra());
        pieces.push(Piece::new(What::Board(Material::Core), Rgb(9, 9, 9), own.clone()));
        let p = plan(&pieces, 128 << 20);
        // Two distinct meshes, however many parts use one of them.
        assert_eq!(p.groups.len(), 2);
        assert_eq!(p.groups[0].copies.len(), 5);
        assert_eq!(p.groups[1].copies.len(), 1);
        assert_eq!(p.copies, 6);
        // Each copy carries its part id (body index + 1, the board 0) and its own move.
        let ids: Vec<f32> = p.groups[0].copies.iter().map(|(inst, _)| inst[15]).collect();
        assert_eq!(ids, [1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(p.groups[0].copies[3].0[9], 30.0);
        assert_eq!(p.groups[1].copies[0].0[15], 0.0);
        // 3D Bodies off draws the board alone, from the same buffers.
        let mesh = Meshes { groups: p.groups, ..Default::default() };
        let all = [[0.001, 0.0, 0.0, 0.0], [0.0, 0.001, 0.0, 0.0], [0.0, 0.0, 0.001, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let drawn = |bodies| mesh.in_view(&all, 100, bodies).0.chunks(16).map(|i| i[15]).collect::<Vec<_>>();
        assert_eq!((drawn(true).len(), drawn(false)), (6, vec![0.0]));
        // What is on the GPU is what `Limits.bytes` counts: each distinct mesh once.
        assert_eq!(p.bytes as usize, gpu_bytes(&shared) + gpu_bytes(&own));
        let vertices: usize = p.chunks.iter().map(|(v, _)| v.len() / 6).sum();
        assert_eq!(vertices, shared.positions.len() + own.positions.len());
    }

    #[test]
    fn a_mesh_bigger_than_a_buffer_is_split_and_still_counted() {
        let m = Arc::new(tetra());
        let pieces = [Piece::new(What::Body(0), Rgb(0, 0, 0), m.clone())];
        // Room for about one triangle's three vertices at a time.
        let p = plan(&pieces, 3 * STRIDE);
        assert!(p.chunks.len() > 1);
        assert_eq!(p.groups.len(), 1);
        assert_eq!(p.groups[0].spans.len(), p.chunks.len());
        let tris: usize = p.chunks.iter().map(|(_, ix)| ix.len() / 3).sum();
        assert_eq!(tris, m.triangles.len());
        assert!(p.chunks.iter().all(|(v, ix)| v.len() as u64 / 6 * STRIDE <= 3 * STRIDE && ix.len() as u64 * 4 <= 3 * STRIDE));
    }
}
