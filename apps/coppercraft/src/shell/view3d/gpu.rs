//! The 3D view on the GPU: the board's meshes go up once per board change, and each new camera
//! only rewrites a small uniform and draws them again into a texture egui shows. The lighting
//! matches the CPU rasterizer (cf_3d::png) used for headless pictures and MCP screenshots.

use cf_3d::{Board3d, Camera};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu::{self, util::DeviceExt};

const SAMPLES: u32 = 4;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Position, normal, colour: nine f32 per vertex.
const STRIDE: u64 = 36;

const SHADER: &str = r"
struct U { vp: mat4x4<f32>, view: vec4<f32>, key: vec4<f32>, half: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
struct V { @builtin(position) pos: vec4<f32>, @location(0) n: vec3<f32>, @location(1) c: vec3<f32> };
@vertex fn vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec3<f32>) -> V {
    var o: V;
    o.pos = u.vp * vec4<f32>(p, 1.0);
    o.n = n;
    o.c = c;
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
    bind: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    /// The edit count of the board the buffers hold.
    scene: u64,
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
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("board-3d"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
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
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("board-3d"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
        let (vertices, indices, count) = upload(device, b3);
        Gpu { rs: rs.clone(), pipeline, uniform, bind, vertices, indices, count, scene: edits, target: None }
    }

    /// Puts a rebuilt board on the GPU; the same board costs nothing.
    pub(super) fn set_scene(&mut self, b3: &Board3d, edits: u64) {
        if self.scene != edits {
            (self.vertices, self.indices, self.count) = upload(&self.rs.device, b3);
            self.scene = edits;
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
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.count, 0, 0..1);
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

/// Every piece in one vertex and one index buffer, its colour in each vertex.
fn upload(device: &wgpu::Device, b3: &Board3d) -> (wgpu::Buffer, wgpu::Buffer, u32) {
    let (mut v, mut ix) = (Vec::<u8>::new(), Vec::<u8>::new());
    let mut base = 0u32;
    let mut count = 0u32;
    for p in &b3.pieces {
        let c = p.color.f();
        for (i, q) in p.mesh.positions.iter().enumerate() {
            let n = p.mesh.normals.get(i).copied().unwrap_or(cf_3d::Vec3::Z);
            for x in [q.x, q.y, q.z, n.x, n.y, n.z, c[0], c[1], c[2]] {
                v.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        for t in &p.mesh.triangles {
            for k in t {
                ix.extend_from_slice(&(base + *k).to_le_bytes());
            }
            count += 3;
        }
        base += p.mesh.positions.len() as u32;
    }
    // wgpu refuses empty buffers.
    if count == 0 {
        v.resize(STRIDE as usize, 0);
        ix.resize(12, 0);
    }
    let buf = |label, contents: &[u8], usage| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage });
    (buf("board-3d vertices", &v, wgpu::BufferUsages::VERTEX), buf("board-3d indices", &ix, wgpu::BufferUsages::INDEX), count)
}

/// The camera and its lights, as the shader's uniform block.
fn uniforms(b3: &Board3d, cam: &Camera, aspect: f64) -> Vec<u8> {
    let (vp, dirs) = cf_3d::gpu_view(b3, cam, aspect);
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
