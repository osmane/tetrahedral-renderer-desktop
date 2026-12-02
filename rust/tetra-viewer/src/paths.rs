//! The drawing paths of Faz 3 measured with perfect labels (T3.2a; docs/mimari/hiz-payi.md, noral-gorunurluk.md "4.").
//! A label record (`labels`) is read and every frame of its path is drawn off the screen at 1920 x 1080 four ways:
//! the classic path (every triangle of the scene with the depth test, back faces culled), A (the triangles of the facets
//! seen, with the depth test), B (the visible cells, without a depth buffer) and the lower bound of C (the triangles of
//! the facets seen whole and the cells of the partial ones, without a depth buffer; the record's cells stand for C's
//! clipping, whose time is not counted). The colour of a triangle is its facet's id (`oracle::id_bytes`).
//!
//! Every path's data is on the GPU before the frames are timed: the parts are ready (noral-gorunurluk.md "4."). A pass
//! is timed on the GPU by its timestamps, clear included; each frame is drawn `runs` times and the median kept. Then
//! each path's image is compared with the teacher's: every triangle of the scene with the depth test and no culling
//! (the GPU oracle's image of the surfaces). The cells of B and C are also counted per pixel: a pixel painted more than
//! once is a layer too many.

use tetra::grid::S;

use crate::draw::ColorVertex;
use crate::gpu::{Backend, block_on};
use crate::labels::{FrameRecord, Record};
use crate::oracle::id_bytes;
use crate::orbit::{Mat4, view_proj_reversed};

/// The size of the images: the acceptance's resolution (noral-gorunurluk.md "5.").
pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;
/// The near and far planes in display units (the cube's edge is 1; its diagonal is below 2). The tet mesh camera has no
/// near plane: an eye may stand nearer a surface than the window's camera's near plane (`orbit::EYE_NEAR`, 1e-4; the
/// walk of 1,600 boxes stops 1.08e-4 above a roof and looks 60 degrees down), so the measurement's is a hundred times
/// nearer. The depth is turned round and of floats: it tells surfaces apart as well far off.
const NEAR: f32 = 1e-6;
const FAR: f32 = 4.0;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const TARGET: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A drawing path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    Classic,
    A,
    B,
    C,
}

impl Path {
    pub const ALL: [Path; 4] = [Path::Classic, Path::A, Path::B, Path::C];

    pub fn name(self) -> &'static str {
        match self {
            Path::Classic => "classic",
            Path::A => "A",
            Path::B => "B",
            Path::C => "C (lower bound)",
        }
    }

    /// Whether the path draws with the depth test.
    fn depth(self) -> bool {
        matches!(self, Path::Classic | Path::A)
    }
}

/// A grid position in display coordinates (f32), as the viewer draws.
fn display(p: &[f64; 3]) -> [f32; 3] {
    p.map(|c| (c / S as f64 - 0.5) as f32)
}

/// The triangles of a facet of the record, coloured by its id.
fn facet_vertices(record: &Record, object: u32, facet: u32, out: &mut Vec<ColorVertex>) {
    let color = id_bytes(object, facet);
    for (t, _) in record.facet_triangles(object, facet) {
        out.extend(t.map(|p| ColorVertex { position: display(&p.map(|c| c as f64)), color }));
    }
}

/// Cells as fans from their first corners, coloured by the id of their facet.
fn cell_vertices(cells: &[Vec<[f64; 3]>], object: u32, facet: u32, out: &mut Vec<ColorVertex>) {
    let color = id_bytes(object, facet);
    for c in cells {
        for k in 1..c.len().saturating_sub(1) {
            out.extend([0, k, k + 1].map(|i| ColorVertex { position: display(&c[i]), color }));
        }
    }
}

/// The scene's triangles: the classic path's and the teacher's, the same in every frame.
pub fn scene_vertices(record: &Record) -> Vec<ColorVertex> {
    let mut out = Vec::new();
    for (o, object) in record.objects.iter().enumerate() {
        for f in 0..object.facets.len() as u32 {
            facet_vertices(record, o as u32, f, &mut out);
        }
    }
    out
}

/// A frame's vertices of A, B and C (`Path::A` ...).
pub fn frame_vertices(record: &Record, frame: &FrameRecord) -> [Vec<ColorVertex>; 3] {
    let (mut a, mut b, mut c) = (Vec::new(), Vec::new(), Vec::new());
    for part in &frame.parts {
        facet_vertices(record, part.object, part.facet, &mut a);
        cell_vertices(&part.cells, part.object, part.facet, &mut b);
        if part.whole {
            facet_vertices(record, part.object, part.facet, &mut c);
        } else {
            cell_vertices(&part.cells, part.object, part.facet, &mut c);
        }
    }
    [a, b, c]
}

/// The camera of a frame: its eye (display coordinates) and the look it was asked with.
fn view_proj(frame: &FrameRecord) -> Mat4 {
    let eye = display(&frame.eye.map(|c| c as f64));
    let f32s = |v: [f64; 3]| v.map(|c| c as f32);
    view_proj_reversed(eye, f32s(frame.look), f32s(frame.up), frame.angle as f32, frame.aspect as f32, NEAR, FAR)
}

/// A buffer of vertices: the vertices of every frame one after the other, and each frame's range.
struct Vertices {
    buffer: wgpu::Buffer,
    ranges: Vec<std::ops::Range<u32>>,
}

impl Vertices {
    /// The same vertices in every one of `frames` frames.
    fn shared(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, vertices: &[ColorVertex], frames: usize) -> Vertices {
        let mut one = Vertices::new(device, queue, label, &[vertices]);
        one.ranges = vec![one.ranges[0].clone(); frames];
        one
    }

    fn new(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, frames: &[&[ColorVertex]]) -> Vertices {
        let all: Vec<ColorVertex> = frames.iter().flat_map(|f| f.iter().copied()).collect();
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (size_of_val(&all[..]) as u64).max(size_of::<ColorVertex>() as u64),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&all));
        let mut first = 0u32;
        let ranges = frames
            .iter()
            .map(|f| {
                let r = first..first + f.len() as u32;
                first = r.end;
                r
            })
            .collect();
        Vertices { buffer, ranges }
    }
}

/// The headless GPU of the measurement: a device with timestamp queries, the target and the depth buffer, and the
/// pipelines of the paths.
pub struct Bench {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub adapter: String,
    camera: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// With the depth test: back faces culled (the classic path), and none culled (A, the teacher).
    culled: wgpu::RenderPipeline,
    tested: wgpu::RenderPipeline,
    /// Without a depth buffer: the ids (B, C) and the layers added up.
    over: wgpu::RenderPipeline,
    count: wgpu::RenderPipeline,
    target: wgpu::Texture,
    target_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    period: f64,
}

/// The pairs of timestamps a submission takes: one pass a path.
const SLOTS: u32 = 2 * Path::ALL.len() as u32;

impl Bench {
    /// The device on the high performance adapter; Err without one or without timestamp queries.
    pub fn new(backend: Option<Backend>) -> Result<Bench, String> {
        let backends = match backend {
            Some(Backend::Dx12) => wgpu::Backends::DX12,
            Some(Backend::Vulkan) => wgpu::Backends::VULKAN,
            None => wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
        };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| e.to_string())?;
        if !adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return Err(format!("{} has no timestamp queries", adapter.get_info().name));
        }
        let info = adapter.get_info();
        let card = adapter.limits();
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("paths"),
            required_features: wgpu::Features::TIMESTAMP_QUERY,
            required_limits: wgpu::Limits { max_buffer_size: card.max_buffer_size, ..wgpu::Limits::default() },
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| e.to_string())?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("paths"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/paths.wgsl").into()) });
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera"),
            size: size_of::<Mat4>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: camera.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("paths"), bind_group_layouts: &[Some(&camera_layout)], immediate_size: 0 });
        const COLORED: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
        let colored = wgpu::VertexBufferLayout { array_stride: size_of::<ColorVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &COLORED };
        // The depth is turned round (`view_proj_reversed`): the larger is the nearer.
        let pipeline = |label: &str, depth: bool, cull: Option<wgpu::Face>, fragment: &str, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_id"), buffers: &[Some(colored.clone())], compilation_options: wgpu::PipelineCompilationOptions::default() },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: cull, ..wgpu::PrimitiveState::default() },
                depth_stencil: depth.then_some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState { format: TARGET, blend, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let culled = pipeline("classic", true, Some(wgpu::Face::Back), "fs_id", None);
        let tested = pipeline("tested", true, None, "fs_id", None);
        let over = pipeline("over", false, None, "fs_id", None);
        let count = pipeline("count", false, None, "fs_count", Some(wgpu::BlendState { color: add, alpha: add }));
        let extent = wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 };
        let texture = |label, format, usage| device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: extent, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] });
        let target = texture("ids", TARGET, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let depth = texture("depth", DEPTH, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("passes"), ty: wgpu::QueryType::Timestamp, count: SLOTS });
        let bytes = SLOTS as u64 * wgpu::QUERY_SIZE as u64;
        let resolved = device.create_buffer(&wgpu::BufferDescriptor { label: Some("resolved"), size: bytes, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("read"), size: bytes, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let period = queue.get_timestamp_period() as f64;
        Ok(Bench {
            adapter: format!("{} ({:?})", info.name, info.backend),
            target_view: target.create_view(&wgpu::TextureViewDescriptor::default()),
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            target,
            device,
            queue,
            camera,
            group,
            culled,
            tested,
            over,
            count,
            queries,
            resolved,
            read,
            period,
        })
    }

    /// A pass into the target: cleared, with the depth buffer cleared too if the pipeline tests depth, timed into the
    /// slot pair `slot` if given.
    fn pass(&self, encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline, depth: bool, vertices: &Vertices, frame: usize, slot: Option<u32>) {
        let timestamps = slot.map(|s| wgpu::RenderPassTimestampWrites { query_set: &self.queries, beginning_of_pass_write_index: Some(2 * s), end_of_pass_write_index: Some(2 * s + 1) });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("path"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.target_view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                depth_slice: None,
            })],
            depth_stencil_attachment: depth.then_some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: timestamps,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let range = vertices.ranges[frame].clone();
        pass.set_bind_group(0, &self.group, &[]);
        if !range.is_empty() {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, vertices.buffer.slice(..));
            pass.draw(range, 0..1);
        }
    }

    /// Waits for the GPU and maps a buffer for reading.
    fn mapped<T>(&self, buffer: &wgpu::Buffer, take: impl FnOnce(&[u8]) -> T) -> Option<T> {
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let value = take(&slice.get_mapped_range().ok()?);
        buffer.unmap();
        Some(value)
    }

    /// The target's pixels after `draw` filled it: RGBA rows without padding.
    fn image(&self, draw: impl FnOnce(&mut wgpu::CommandEncoder)) -> Option<Vec<u8>> {
        let row = (4 * WIDTH).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let out = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("image"),
            size: row as u64 * HEIGHT as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("image") });
        draw(&mut encoder);
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &out, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        self.mapped(&out, |bytes| bytes.chunks(row as usize).flat_map(|r| &r[..4 * WIDTH as usize]).copied().collect())
    }
}

/// The GPU milliseconds of a frame's passes, one a path (the median of the runs), and the frame's images compared.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameResult {
    pub ms: [f64; 4],
    pub quality: [Quality; 4],
}

/// A path's image against the teacher's (noral-gorunurluk.md "5."): the pixels either paints, those both paint with the
/// same id, the teacher's pixels the path leaves empty (cracks and holes), the path's pixels the teacher leaves empty,
/// and the pixels painted more than once (B and C).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quality {
    pub painted: u64,
    pub correct: u64,
    pub empty: u64,
    pub extra: u64,
    pub layered: u64,
}

impl Quality {
    /// The share of correct pixels; 1 for a frame neither paints.
    pub fn share(&self) -> f64 {
        if self.painted == 0 { 1.0 } else { self.correct as f64 / self.painted as f64 }
    }
}

fn compare(teacher: &[u8], path: &[u8]) -> Quality {
    let mut q = Quality::default();
    for (t, p) in teacher.as_chunks::<4>().0.iter().zip(path.as_chunks::<4>().0) {
        let (t_on, p_on) = (*t != [0; 4], *p != [0; 4]);
        if t_on || p_on {
            q.painted += 1;
            q.correct += (t == p) as u64;
            q.empty += (t_on && !p_on) as u64;
            q.extra += (p_on && !t_on) as u64;
        }
    }
    q
}

/// The paths of every frame of a record: their GPU times and their images compared with the teacher's. Before the
/// frames, `warm` frames are drawn untimed.
pub fn measure(bench: &Bench, record: &Record, runs: usize, warm: usize) -> Result<Vec<FrameResult>, String> {
    let scene = scene_vertices(record);
    let frames: Vec<[Vec<ColorVertex>; 3]> = record.frames.iter().map(|f| frame_vertices(record, f)).collect();
    let n = record.frames.len();
    let paths = [
        Vertices::shared(&bench.device, &bench.queue, "classic", &scene, n),
        Vertices::new(&bench.device, &bench.queue, "A", &frames.iter().map(|f| &f[0][..]).collect::<Vec<_>>()),
        Vertices::new(&bench.device, &bench.queue, "B", &frames.iter().map(|f| &f[1][..]).collect::<Vec<_>>()),
        Vertices::new(&bench.device, &bench.queue, "C", &frames.iter().map(|f| &f[2][..]).collect::<Vec<_>>()),
    ];
    let pipelines = [&bench.culled, &bench.tested, &bench.over, &bench.over];
    let set_camera = |frame: &FrameRecord| bench.queue.write_buffer(&bench.camera, 0, bytemuck::bytes_of(&view_proj(frame)));
    // One submission: every path's pass of a frame, timed.
    let timed = |k: usize| -> Option<[f64; 4]> {
        let mut encoder = bench.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("timed") });
        for (p, path) in Path::ALL.iter().enumerate() {
            bench.pass(&mut encoder, pipelines[p], path.depth(), &paths[p], k, Some(p as u32));
        }
        encoder.resolve_query_set(&bench.queries, 0..SLOTS, &bench.resolved, 0);
        encoder.copy_buffer_to_buffer(&bench.resolved, 0, &bench.read, 0, SLOTS as u64 * wgpu::QUERY_SIZE as u64);
        bench.queue.submit([encoder.finish()]);
        bench.mapped(&bench.read, |bytes| {
            let ticks: Vec<u64> = bytes.as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b)).collect();
            [0, 1, 2, 3].map(|p| ticks[2 * p + 1].saturating_sub(ticks[2 * p]) as f64 * bench.period / 1e6)
        })
    };
    let failed = || "the GPU did not answer".to_string();
    for k in 0..warm.min(n) {
        set_camera(&record.frames[k]);
        timed(k).ok_or_else(failed)?;
    }
    let mut results = vec![FrameResult::default(); n];
    for (k, frame) in record.frames.iter().enumerate() {
        set_camera(frame);
        let mut samples: Vec<[f64; 4]> = Vec::with_capacity(runs);
        for _ in 0..runs.max(1) {
            samples.push(timed(k).ok_or_else(failed)?);
        }
        results[k].ms = [0, 1, 2, 3].map(|p| {
            let mut xs: Vec<f64> = samples.iter().map(|s| s[p]).collect();
            xs.sort_by(f64::total_cmp);
            xs[xs.len() / 2]
        });
    }
    // The images, untimed: the teacher's, each path's, and the layers of B and C.
    for (k, frame) in record.frames.iter().enumerate() {
        set_camera(frame);
        let teacher = bench.image(|e| bench.pass(e, &bench.tested, true, &paths[0], k, None)).ok_or_else(failed)?;
        for p in 0..4 {
            let image = bench.image(|e| bench.pass(e, pipelines[p], Path::ALL[p].depth(), &paths[p], k, None)).ok_or_else(failed)?;
            results[k].quality[p] = compare(&teacher, &image);
            if !Path::ALL[p].depth() {
                let layers = bench.image(|e| bench.pass(e, &bench.count, false, &paths[p], k, None)).ok_or_else(failed)?;
                results[k].quality[p].layered = layers.as_chunks::<4>().0.iter().filter(|x| x[0] >= 2).count() as u64;
            }
        }
    }
    Ok(results)
}

/// The pixels of each object in the teacher's image of every frame of a record (T3.6; docs/mimari/akis-ve-pop-in.md
/// "3."): (object, pixels) by object, the objects without a pixel left out. The image is the measurement's: every
/// triangle of the scene with the depth test and no culling, 1920 x 1080; an id's object is its high half
/// (`oracle::id_bytes`).
pub fn object_pixels(bench: &Bench, record: &Record) -> Result<Vec<Vec<(u32, u32)>>, String> {
    let n = record.frames.len();
    let scene = Vertices::shared(&bench.device, &bench.queue, "teacher", &scene_vertices(record), n);
    let mut counts = vec![0u32; record.objects.len()];
    let mut out = Vec::with_capacity(n);
    for (k, frame) in record.frames.iter().enumerate() {
        bench.queue.write_buffer(&bench.camera, 0, bytemuck::bytes_of(&view_proj(frame)));
        let image = bench.image(|e| bench.pass(e, &bench.tested, true, &scene, k, None)).ok_or("the GPU did not answer")?;
        for px in image.as_chunks::<4>().0 {
            let id = u32::from_le_bytes(*px);
            if let Some(c) = id.checked_sub(1).and_then(|v| counts.get_mut((v >> 16) as usize)) {
                *c += 1;
            }
        }
        out.push(counts.iter_mut().enumerate().filter(|(_, c)| **c > 0).map(|(o, c)| (o as u32, std::mem::take(c))).collect());
    }
    Ok(out)
}

/// The triangles each path draws in a frame of a record.
pub fn triangles(record: &Record, frame: &FrameRecord) -> [usize; 4] {
    let [a, b, c] = frame_vertices(record, frame);
    let scene: usize = record.objects.iter().map(|o| o.kept.len()).sum();
    [scene, a.len() / 3, b.len() / 3, c.len() / 3]
}

/// The measurement's report (docs/mimari/hiz-payi.md): by segment and for the whole path, each path's GPU time (mean,
/// 95th percentile), its gain over the classic path on the mean, its triangles (mean), and its pixels: the mean share
/// of correct ones, the mean of the worst 5 % of frames, the cracks, extra and layered pixels a frame (mean).
pub fn print_report(file: &str, bench: &Bench, record: &Record, results: &[FrameResult], runs: usize) {
    println!("record | scene | frames | adapter | runs a frame   ({WIDTH} x {HEIGHT}; GPU ms by timestamps, the median of the runs)");
    println!("{file} | {} | {} | {} | {runs}", record.scene.join(" "), record.frames.len(), bench.adapter);
    println!(
        "segment | path | frames | GPU ms: mean | 95% | longest | gain on the classic mean | triangles: mean | correct pixels: mean | worst 5% | empty a frame | extra a frame | layered a frame"
    );
    let mut segments: Vec<&str> = Vec::new();
    for f in &record.frames {
        if !segments.contains(&f.segment.as_str()) {
            segments.push(&f.segment);
        }
    }
    let all = "the-whole-path";
    for segment in segments.iter().copied().chain([all]) {
        let frames: Vec<usize> = (0..record.frames.len()).filter(|&n| segment == all || record.frames[n].segment == segment).collect();
        let count = frames.len().max(1) as f64;
        let mean = |p: usize| frames.iter().map(|&n| results[n].ms[p]).sum::<f64>() / count;
        let classic = mean(0);
        for (p, path) in Path::ALL.iter().enumerate() {
            let mut ms: Vec<f64> = frames.iter().map(|&n| results[n].ms[p]).collect();
            ms.sort_by(f64::total_cmp);
            let q95 = ms.get(((0.95 * ms.len() as f64).ceil() as usize).saturating_sub(1)).copied().unwrap_or(f64::NAN);
            let mut shares: Vec<f64> = frames.iter().map(|&n| results[n].quality[p].share()).collect();
            shares.sort_by(f64::total_cmp);
            let worst = &shares[..shares.len().div_ceil(20)];
            let per = |f: fn(&Quality) -> u64| frames.iter().map(|&n| f(&results[n].quality[p])).sum::<u64>() as f64 / count;
            let tris = frames.iter().map(|&n| triangles(record, &record.frames[n])[p]).sum::<usize>() as f64 / count;
            println!(
                "{segment} | {} | {} | {:.4} | {:.4} | {:.4} | {:+.1}% | {tris:.0} | {:.4}% | {:.4}% | {:.0} | {:.0} | {:.0}",
                path.name(),
                frames.len(),
                mean(p),
                q95,
                ms.last().copied().unwrap_or(f64::NAN),
                100.0 * (1.0 - mean(p) / classic),
                100.0 * shares.iter().sum::<f64>() / shares.len().max(1) as f64,
                100.0 * worst.iter().sum::<f64>() / worst.len().max(1) as f64,
                per(|q| q.empty),
                per(|q| q.extra),
                per(|q| q.layered)
            );
        }
    }
    println!("path | its worst frame | segment | correct pixels | painted | empty | extra | layered");
    for (p, path) in Path::ALL.iter().enumerate() {
        let Some(n) = (0..results.len()).min_by(|&a, &b| results[a].quality[p].share().total_cmp(&results[b].quality[p].share())) else { continue };
        let q = results[n].quality[p];
        println!("{} | {n} | {} | {:.4}% | {} | {} | {} | {}", path.name(), record.frames[n].segment, 100.0 * q.share(), q.painted, q.empty, q.extra, q.layered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_compared_pixel_by_pixel() {
        let px = |id: u8| [id, 0, 0, if id == 0 { 0 } else { 255 }];
        let teacher: Vec<u8> = [1, 1, 2, 0, 0, 3].into_iter().flat_map(px).collect();
        let path: Vec<u8> = [1, 2, 2, 4, 0, 0].into_iter().flat_map(px).collect();
        // Painted by either: all but the fifth; correct: the first and the third; the sixth is left empty, the fourth
        // painted where the teacher has nothing.
        assert_eq!(compare(&teacher, &path), Quality { painted: 5, correct: 2, empty: 1, extra: 1, layered: 0 });
        assert_eq!(compare(&teacher, &teacher).share(), 1.0);
        assert_eq!(Quality::default().share(), 1.0);
    }
}
