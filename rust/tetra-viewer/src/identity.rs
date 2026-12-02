//! The z-buffer's identity image of a scene's faces (T3.4t4; K133, K135; docs/mimari/okuyan-model-olcek.md "8."):
//! off the screen, each pixel holds the face its ray meets first by the depth buffer (the face's number + 1, 0 the
//! background). It measures a model's list where the tet mesh camera is not built: the share of the image's pixels
//! whose face is listed, K73's correct area with pixels for the visible area. It is not exact (the rasteriser decides
//! the pixels on the edges) and it is not a training label (K71, K135).
//!
//! The scene's triangles go to the GPU in parts of `PART` triangles, each part a buffer of its own and a draw of its
//! own into the same image: a scene of millions of blocks does not fit one buffer.

use std::collections::HashMap;

use crate::gpu::block_on;
use crate::orbit::view_proj_reversed;

/// The image's size: the training's frame (16:9).
pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;
/// The triangles a buffer holds (corners 108 bytes a triangle: 6 million is ~650 MB).
const PART: usize = 6 << 20;
/// The near and far planes in display units (the cube's edge is 1), the depth turned round.
const NEAR: f32 = 1e-5;
const FAR: f32 = 4.0;

const SHADER: &str = r#"
struct G { view_proj: mat4x4<f32> }
@group(0) @binding(0) var<uniform> g: G;
@group(0) @binding(1) var<storage, read> corners: array<f32>;
@group(0) @binding(2) var<storage, read> faces: array<u32>;

struct V {
    @builtin(position) p: vec4<f32>,
    @location(0) @interpolate(flat) id: u32,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> V {
    var v: V;
    v.p = g.view_proj * vec4<f32>(corners[3u * i], corners[3u * i + 1u], corners[3u * i + 2u], 1.0);
    v.id = faces[i / 3u];
    return v;
}

@fragment
fn fs(v: V) -> @location(0) u32 {
    return v.id;
}
"#;

/// A scene's faces on the GPU for its identity images.
pub struct Identity {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    parts: Vec<(wgpu::BindGroup, u32)>,
    color: wgpu::Texture,
    depth: wgpu::Texture,
    read: wgpu::Buffer,
}

impl Identity {
    /// The faces of a scene: three corners a triangle (each corner's first three numbers), where each face's triangles
    /// start and their end.
    pub fn new<const W: usize>(device: &wgpu::Device, queue: &wgpu::Queue, corners: &[[f32; W]], face_triangles: &[u32]) -> Result<Identity, String> {
        let (device, queue) = (device.clone(), queue.clone());
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("identity"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let entry = |binding: u32, ty: wgpu::BufferBindingType, stage: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: stage,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("identity"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform, wgpu::ShaderStages::VERTEX),
                entry(1, wgpu::BufferBindingType::Storage { read_only: true }, wgpu::ShaderStages::VERTEX),
                entry(2, wgpu::BufferBindingType::Storage { read_only: true }, wgpu::ShaderStages::VERTEX),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("identity"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("identity"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::R32Uint, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor { label: Some("identity globals"), size: 64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        // The parts: each triangle's three corners (three numbers each) and its face + 1.
        let triangles = corners.len() / 3;
        let faces = face_triangles.len() - 1;
        let mut face_of = vec![0u32; triangles];
        for f in 0..faces {
            face_of[face_triangles[f] as usize..face_triangles[f + 1] as usize].fill(f as u32 + 1);
        }
        let mut parts = Vec::new();
        for start in (0..triangles).step_by(PART) {
            let n = (triangles - start).min(PART);
            let flat: Vec<f32> = corners[3 * start..3 * (start + n)].iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
            let buffer = |label: &str, bytes: &[u8]| {
                let b = device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: bytes.len().max(16) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                queue.write_buffer(&b, 0, bytes);
                b
            };
            let c = buffer("identity corners", bytemuck::cast_slice(&flat));
            let f = buffer("identity faces", bytemuck::cast_slice(&face_of[start..start + n]));
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("identity"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: c.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: f.as_entire_binding() },
                ],
            });
            parts.push((group, (3 * n) as u32));
        }
        let texture = |label: &str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = texture("identity", wgpu::TextureFormat::R32Uint, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let depth = texture("identity depth", wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("identity read"), size: (4 * WIDTH * HEIGHT) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        if let Some(e) = block_on(scope.pop()) {
            return Err(format!("the identity image: {e}"));
        }
        Ok(Identity { device, queue, pipeline, globals, parts, color, depth, read })
    }

    /// The image of a camera (eye, look, up, vertical angle, aspect: the 11 numbers of a view), a face + 1 a pixel.
    pub fn draw(&self, camera: &[f32; 11]) -> Result<Vec<u32>, String> {
        let m = view_proj_reversed([camera[0], camera[1], camera[2]], [camera[3], camera[4], camera[5]], [camera[6], camera[7], camera[8]], camera[9], camera[10], NEAR, FAR);
        self.queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&m));
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("identity") });
        {
            let color = self.color.create_view(&Default::default());
            let depth = self.depth.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("identity"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &color, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store }, depth_slice: None })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            for (group, vertices) in &self.parts {
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..*vertices, 0..1);
            }
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &self.color, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &self.read, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * WIDTH), rows_per_image: Some(HEIGHT) } },
            wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let slice = self.read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the GPU did not answer: {e}"))?;
        let out = {
            let bytes = slice.get_mapped_range().map_err(|e| format!("the image does not map: {e}"))?;
            bytemuck::cast_slice::<u8, u32>(&bytes).to_vec()
        };
        self.read.unmap();
        Ok(out)
    }
}

/// The pixels of each face an image shows (by the face's number).
pub fn pixels_by_face(image: &[u32]) -> HashMap<u32, u64> {
    let mut by: HashMap<u32, u64> = HashMap::new();
    for &id in image.iter().filter(|&&id| id > 0) {
        *by.entry(id - 1).or_default() += 1;
    }
    by
}

/// The share of the pixels that show a face whose face is listed (1 for an image without faces): K73's correct area
/// with pixels (`visibility.py`, `correct_areas`).
pub fn listed_share(pixels: &HashMap<u32, u64>, listed: &[u32]) -> f64 {
    let total: u64 = pixels.values().sum();
    if total == 0 {
        return 1.0;
    }
    let kept: u64 = listed.iter().filter_map(|f| pixels.get(f)).sum();
    kept as f64 / total as f64
}
