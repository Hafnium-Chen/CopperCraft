//! The 3D view on the GPU: the board's meshes go up once per board change in batches
//! that fit the device's buffer limits. A new camera only rewrites a small uniform, and a new
//! selection only a small buffer of lit parts. The lighting matches the CPU rasterizer
//! (coppercraft_3d::png) used for headless pictures and MCP screenshots.

use coppercraft_3d::{Board3d, Camera};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu::{self, util::DeviceExt};

const SAMPLES: u32 = 4;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Position, normal, colour and part (its component index plus one, 0 for the board): ten f32
/// per vertex.
const STRIDE: u64 = 40;
const FLOATS: usize = 10;

const SHADER: &str = r"
struct U { vp: mat4x4<f32>, view: vec4<f32>, key: vec4<f32>, half: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
// One word per part: non-zero when it is selected.
@group(0) @binding(1) var<storage, read> lit: array<u32>;
struct V { @builtin(position) pos: vec4<f32>, @location(0) n: vec3<f32>, @location(1) c: vec3<f32> };
@vertex fn vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec3<f32>, @location(3) part: f32) -> V {
    var o: V;
    o.pos = u.vp * vec4<f32>(p, 1.0);
    o.n = n;
    o.c = c;
    // Selected parts in the selection colour, as coppercraft_3d::highlighted mixes it.
    let k = u32(part + 0.5);
    if (k > 0u && k < arrayLength(&lit) && lit[k] != 0u) {
        o.c = c * 0.45 + vec3<f32>(120.0, 200.0, 255.0) / 255.0 * 0.55;
    }
    return o;
}
fn lin(x: vec3<f32>) -> vec3<f32> {
    return select(pow((x + 0.055) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}
@fragment fn fs(i: V) -> @location(0) vec4<f32> {
    var n = normalize(i.n);
    if (dot(n, u.view.xyz) < 0.0) { n = -n; }
    let diff = max(dot(n, u.key.xyz), 0.0);
    let fill = max(dot(n, u.view.xyz), 0.0);
    let spec = pow(max(dot(n, u.half.xyz), 0.0), 40.0) * 0.25;
    let k = 0.42 + 0.38 * diff + 0.25 * fill;
    // Shaded in the same byte space as the CPU picture; the sRGB target stores it back unchanged.
    return vec4<f32>(lin(min(i.c * k + spec, vec3<f32>(1.0))), 1.0);
}
";

/// One board's meshes on the GPU, and the texture it is drawn into.
pub(super) struct Gpu {
    rs: RenderState,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    bind: wgpu::BindGroup,
    batches: Vec<Batch>,
    /// One word per part, non-zero when selected, and the selection it holds.
    lit: wgpu::Buffer,
    shown: Vec<usize>,
    /// The build the buffers hold.
    pub(super) scene: u64,
    target: Option<Target>,
}

struct Batch {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

struct Target {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    resolve: wgpu::TextureView,
    id: egui::TextureId,
}

impl Gpu {
    /// Bytes of meshes on the GPU.
    pub(super) fn bytes(&self) -> u64 {
        self.batches.iter().map(|b| b.vertices.size() + b.indices.size()).sum()
    }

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
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("board-3d"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: STRIDE, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })],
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
        let batches = upload(device, b3);
        let (lit, bind) = lit_buffer(device, &layout, &uniform, b3);
        Gpu { rs: rs.clone(), pipeline, uniform, layout, bind, batches, lit, shown: vec![], scene: edits, target: None }
    }

    /// Puts a rebuilt board on the GPU; the same board costs nothing.
    pub(super) fn set_scene(&mut self, b3: &Board3d, edits: u64) {
        if self.scene != edits {
            let device = &self.rs.device;
            self.batches.clear();
            self.batches = upload(device, b3);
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

    /// Draws the board from `cam` into a `w` by `h` texture and returns it for egui.
    pub(super) fn draw(&mut self, b3: &Board3d, cam: &Camera, w: u32, h: u32, wait: bool) -> egui::TextureId {
        let (device, queue) = (&self.rs.device, &self.rs.queue);
        let size = [w.max(1), h.max(1)];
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
        queue.write_buffer(&self.uniform, 0, &uniforms(b3, cam, f64::from(size[0]) / f64::from(size[1])));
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
            for batch in &self.batches {
                pass.set_vertex_buffer(0, batch.vertices.slice(..));
                pass.set_index_buffer(batch.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..batch.count, 0, 0..1);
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

/// Pack each piece once, preserving its indexed vertices when it fits in one buffer.
fn pack(b3: &Board3d, max_bytes: usize, mut emit: impl FnMut(&[f32], &[u32])) {
    let max_vertices = max_bytes / STRIDE as usize;
    let max_indices = max_bytes / size_of::<u32>();
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    let mut flush = |v: &mut Vec<f32>, i: &mut Vec<u32>| {
        if !i.is_empty() {
            emit(v, i);
        }
        v.clear();
        i.clear();
    };
    for p in b3.pieces.iter().filter(|p| !p.mesh.triangles.is_empty()) {
        let c = p.color.f();
        let part = match p.what {
            coppercraft_3d::What::Body(i) => (i + 1) as f32,
            coppercraft_3d::What::Board(_) => 0.0,
        };
        let append = |out: &mut Vec<f32>, i: usize| {
            // Parts that share a model share its mesh in the model's own frame; each goes up
            // through its own map into board space.
            let (q, n) = (p.mesh.positions[i], p.mesh.normals.get(i).copied().unwrap_or(coppercraft_3d::Vec3::Z));
            let (q, n) = match &p.xf {
                Some(xf) => (xf.p(q), xf.d(n)),
                None => (q, n),
            };
            out.extend_from_slice(&[q.x as f32, q.y as f32, q.z as f32, n.x as f32, n.y as f32, n.z as f32, c[0] as f32, c[1] as f32, c[2] as f32, part]);
        };
        let (nv, ni) = (p.mesh.positions.len(), p.mesh.triangles.len() * 3);
        if vertices.len() / FLOATS + nv > max_vertices || indices.len() + ni > max_indices {
            flush(&mut vertices, &mut indices);
        }
        if nv <= max_vertices && ni <= max_indices {
            let base = (vertices.len() / FLOATS) as u32;
            vertices.reserve(nv * FLOATS);
            indices.reserve(ni);
            for i in 0..nv {
                append(&mut vertices, i);
            }
            indices.extend(p.mesh.triangles.iter().flatten().map(|k| base + k));
        } else {
            // One material or model can alone exceed a device buffer. Remap its
            // triangle indices into local vertices for each batch.
            let mut remap = vec![u32::MAX; nv];
            for tri in &p.mesh.triangles {
                if vertices.len() / FLOATS + 3 > max_vertices || indices.len() + 3 > max_indices {
                    flush(&mut vertices, &mut indices);
                    remap.fill(u32::MAX);
                }
                for &source in tri {
                    let i = &mut remap[source as usize];
                    if *i == u32::MAX {
                        *i = (vertices.len() / FLOATS) as u32;
                        append(&mut vertices, source as usize);
                    }
                    indices.push(*i);
                }
            }
        }
    }
    flush(&mut vertices, &mut indices);
}

fn upload(device: &wgpu::Device, b3: &Board3d) -> Vec<Batch> {
    let mut batches = vec![];
    let max_bytes = device.limits().max_buffer_size.min(128 * 1024 * 1024) as usize;
    let buf = |label, contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
    };
    pack(b3, max_bytes, |vertices, indices| {
        batches.push(Batch {
            vertices: buf("board-3d vertices", bytemuck::cast_slice(vertices), wgpu::BufferUsages::VERTEX),
            indices: buf("board-3d indices", bytemuck::cast_slice(indices), wgpu::BufferUsages::INDEX),
            count: indices.len() as u32,
        });
    });
    batches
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

    #[test]
    fn packing_small_buffers_preserves_every_triangle_and_its_attributes() {
        let mut board = coppercraft_3d::preview(&coppercraft_model::pcb::Board::default());
        board.pieces.push(board.pieces[0].clone());
        board.pieces[1].what = coppercraft_3d::What::Body(0);
        let triangles = |max_bytes: usize| {
            let mut output = vec![];
            pack(&board, max_bytes, |vertices, indices| {
                assert!(std::mem::size_of_val(vertices) <= max_bytes);
                assert!(std::mem::size_of_val(indices) <= max_bytes);
                assert!(!indices.is_empty());
                for tri in indices.chunks_exact(3) {
                    output.push([tri[0], tri[1], tri[2]].map(|i| {
                        let start = i as usize * FLOATS;
                        <[f32; FLOATS]>::try_from(&vertices[start..start + FLOATS]).unwrap()
                    }));
                }
            });
            output
        };
        let all = triangles(128 * 1024 * 1024);
        assert!(!all.is_empty());
        assert_eq!(triangles(board.pieces[0].mesh.positions.len() * STRIDE as usize), all);
        assert_eq!(triangles(4 * STRIDE as usize), all);
    }
}
