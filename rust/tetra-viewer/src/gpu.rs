//! The GPU side of the viewer (docs/mimari/kabuk.md "3.", "6."): the wgpu device and surface, the buffers that take
//! the core's draw data as it comes, and the frame: a scene pass and the panels' pass. The drawing loop is ours; egui
//! is one pass of it.
//!
//! The layers are those of the source project's viewer (kaynak:docs/mimari/goruntuleyici.md "Sahne"), drawn in its
//! order: what is opaque first (the vertices, the cube, the surfaces' constraint edges), then what is
//! blended and writes no depth (the marked faces, the surfaces, the mesh's edges, the cells of a camera view), then
//! what is drawn over everything (the constraint segments and their points, the intersection curves, the lines of a
//! camera view). The cells of a split scene (T1.12) come last of the blended layers: the surfaces' depth is written
//! first, so the glass and the membranes behind a surface are hidden and those before it tint it.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use winit::window::Window;

use crate::draw::{ColorVertex, EDGE_WORDS, FRUSTUM_COLOR, Fill, MARKED_WORDS, MeshDraw, SEGMENT_WORDS, SURFACE_SEGMENT_WORDS, TRIANGLE_WORDS, ViewCamera, ViewDraw, cube_lines};
use crate::infer::SceneFaces;
use crate::lang::Text;
use crate::levels::{Faces, Levels, LevelsModel, LevelsScene};
use crate::reader::{Flight, Pace, Peek, Reader, ReaderCamera, ReaderModel, ReaderScene};
use crate::measure::ms;
use crate::oracle::{self, OracleDraw};
use crate::orbit::{Mat4, view_proj_reversed};

/// Samples per pixel of the scene pass.
const SAMPLES: u32 = 4;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The format of the GPU oracle's images: the four bytes of an id as they are.
const ORACLE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The background of the source project's viewer.
const BACKGROUND: wgpu::Color = wgpu::Color { r: 0.082, g: 0.094, b: 0.114, a: 1.0 };

/// The graphics API under wgpu, when the command line names one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Dx12,
    Vulkan,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: Mat4,
    eye: [f32; 4],
    light: [f32; 4],
    clip: [f32; 4],
    view: [f32; 4],
    modes: [u32; 4],
}

/// The layers of the scene pass the panels turn on and off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layers {
    /// The objects' surfaces, their constraint edges, and the objects out of the mesh.
    pub surfaces: bool,
    /// The edges of the mesh.
    pub edges: bool,
    /// The marked faces of the mesh.
    pub marked: bool,
    /// The constraint segments in the mesh by their status, and the Steiner and intersection points.
    pub constraints: bool,
    /// The intersection curves.
    pub curves: bool,
    /// The vertices of the mesh.
    pub vertices: bool,
    /// What the tet mesh camera sees.
    pub view: bool,
    /// The cells of a split scene: every cell's sub-box as glass in its colour, and the membranes' outlines (T1.12).
    /// The core fills them whatever the layers.
    pub cells: bool,
}

impl Layers {
    /// The arrays of the draw data the layers that are on draw from; the model's faces are the AI view's
    /// (`panels::Panels::fill`).
    pub fn fill(&self) -> Fill {
        Fill {
            edges: self.edges,
            marked: self.marked,
            segments: self.constraints || self.curves,
            vertices: self.vertices || self.constraints,
            surfaces: self.surfaces,
            model: false,
        }
    }
}

/// What the AI view draws in a frame instead of the layers (T3.4e; docs/mimari/yapay-zeka-gorusu.md "4.", "5."): the
/// camera the model is asked with (display coordinates), the threshold of its list, the faces shown (`AiShows`),
/// whether the faces it does not show are drawn faint (the outside look), whether the model is asked even if
/// nothing changed (a measurement's frames), and the milliseconds of a query a frame may take on the GPU if a long
/// query is to be spread over frames (K124; none: the frame waits for its query).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AiFrame {
    pub camera: ViewCamera,
    pub threshold: f32,
    pub shows: AiShows,
    pub faint: bool,
    pub force: bool,
    pub spread: Option<f64>,
}

/// The faces the AI view shows: those the model lists, those the last exact view sees, or both, coloured by what
/// they are (the shader's `ai.mode`: 0, 1, 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiShows {
    Listed = 0,
    Seen = 1,
    Difference = 2,
}

/// The last answer of the model's query read without waiting (T3.4e), the camera and threshold it was asked with,
/// its number among the answers read (a new number is a new answer), and the number of the flight it is of if its
/// query was spread over frames (K124).
#[derive(Clone, Debug, PartialEq)]
pub struct AiAnswer {
    pub peek: Peek,
    pub camera: ViewCamera,
    pub threshold: f32,
    pub serial: u64,
    pub flight: Option<u64>,
}

/// How the layers are drawn. Nothing here asks the core for anything: a change is a change of the next frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// The clip plane: its axis (0 x, 1 y, 2 z) and its place on it in display coordinates.
    pub clip: Option<(usize, f32)>,
    /// The edges by their degree (3 blue to 8 and more red) instead of one colour.
    pub edge_degree: bool,
    /// The marked faces by their object instead of their facet.
    pub marked_object: bool,
}

/// What a frame draws: the free camera, the layers, how they look, and the panels' triangles.
pub struct Frame<'a> {
    pub view_proj: Mat4,
    pub eye: [f32; 3],
    /// The direction to the light of the scene.
    pub light: [f32; 3],
    pub layers: Layers,
    pub look: Look,
    /// The window looks through the tet mesh camera: its frustum and its eye are not drawn.
    pub through: bool,
    /// The window looks through the z-buffer camera (T1.38b): the scene's faces are drawn opaque instead of the layers.
    pub zbuffer: bool,
    /// The frustum of the camera the AI view asks with, drawn from outside when no view of the tet mesh camera has one:
    /// the z-buffer camera's without the tet mesh (T1.38c).
    pub ai_frustum: Option<ViewCamera>,
    /// The AI view, if it is on: it draws the model's faces instead of the layers.
    pub ai: Option<AiFrame>,
    /// Time the model's pass on the GPU and wait for it (a measurement's frames only; `Gpu::model_ms`).
    pub time_model: bool,
    /// The pixels of the window the scene is drawn in: from the left edge and the top, across and down. The whole
    /// window (the panels lie over the scene), or the AI view's training frame in its middle (T3.4e).
    pub scene_left: u32,
    pub scene_top: u32,
    pub scene_width: u32,
    pub scene_height: u32,
    pub jobs: &'a [egui::ClippedPrimitive],
    pub textures: &'a egui::TexturesDelta,
    pub pixels_per_point: f32,
    /// Read the frame's pixels back (RGBA rows from the top).
    pub capture: bool,
}

/// The milliseconds a frame spent in wgpu, by call (K8: the load of the layer).
#[derive(Clone, Copy, Debug, Default)]
pub struct Timing {
    /// Surface::get_current_texture.
    pub acquire: f64,
    /// Recording the passes: the encoder, the buffers of the panels, the draw calls.
    pub encode: f64,
    /// CommandEncoder::finish and Queue::submit.
    pub submit: f64,
    /// Queue::present.
    pub present: f64,
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The two images of the GPU oracle (RGBA rows, an id a pixel): the surfaces by the depth buffer, and the cells.
pub struct Images {
    pub width: u32,
    pub height: u32,
    pub surfaces: Vec<u8>,
    pub cells: Vec<u8>,
}

/// What the GPU oracle's images are drawn with: its own uniforms (its camera), and the pipelines of a target of one
/// sample that takes the ids as they are.
struct Oracle {
    globals: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// The surfaces: what is nearest shows.
    surfaces: wgpu::RenderPipeline,
    /// The cells: in the order they come, without a depth test.
    cells: wgpu::RenderPipeline,
}

/// Why a buffer holds nothing of its array (T1.31): the array's bytes are more than the largest buffer of its use the
/// device takes, or the graphics card's memory did not give a buffer for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    Limit,
    Memory,
}

/// An array the GPU buffers do not hold, so its layer is not drawn: the layer as the View panel names it, the buffer,
/// the array's bytes, the buffer's limit and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unfitted {
    pub layer: Text,
    pub label: &'static str,
    pub bytes: u64,
    pub limit: u64,
    pub why: Unfit,
}

impl Unfitted {
    /// The warning of the log.
    pub fn text(&self) -> String {
        let mb = |bytes: u64| format!("{:.0} MB", bytes as f64 / 1e6);
        match self.why {
            Unfit::Limit => tf!(
                "GPU: the array of the layer \"{}\" ({}) is {}, over the buffer limit {}: the layer is not drawn.",
                "GPU: \"{}\" katmanının dizisi ({}) {}, tampon sınırı {}: katman çizilmiyor.",
                self.layer.get(),
                self.label,
                mb(self.bytes),
                mb(self.limit)
            ),
            Unfit::Memory => tf!(
                "GPU: the graphics card's memory did not give {2} to the array of the layer \"{0}\" ({1}): the layer is not drawn.",
                "GPU: ekran kartının belleği \"{}\" katmanının dizisine ({}) {} vermedi: katman çizilmiyor.",
                self.layer.get(),
                self.label,
                mb(self.bytes)
            ),
        }
    }
}

/// A buffer that is made again, larger, when its contents outgrow it, up to the largest buffer of its use the device
/// takes (`limit`, a multiple of 4; T1.31).
struct Growable {
    buffer: wgpu::Buffer,
    usage: wgpu::BufferUsages,
    label: &'static str,
    /// The layer it holds an array of, as the View panel names it.
    layer: Text,
    limit: u64,
}

impl Growable {
    /// `cap` is the largest buffer the command line allows (`--gpu-buffer-limit`), if it is below the device's.
    fn new(device: &wgpu::Device, label: &'static str, layer: Text, usage: wgpu::BufferUsages, cap: u64) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        let limits = device.limits();
        let mut limit = limits.max_buffer_size.min(cap);
        if usage.contains(wgpu::BufferUsages::STORAGE) {
            limit = limit.min(limits.max_storage_buffer_binding_size);
        }
        Self { buffer: Self::create(device, label, usage, 1024), usage, label, layer, limit: limit & !3 }
    }

    fn create(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
    }

    /// A buffer, or none if the graphics card's memory refuses it (an error of the device would end the process).
    fn try_create(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages, size: u64) -> Option<wgpu::Buffer> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let buffer = Self::create(device, label, usage, size);
        block_on(scope.pop()).is_none().then_some(buffer)
    }

    /// Copies the bytes to the buffer; true if a new buffer was made for them. Bytes over the limit, and bytes the
    /// card's memory gives no buffer for, leave the buffer as it was: its array is not drawn.
    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) -> Result<bool, Unfitted> {
        let len = bytes.len() as u64;
        let unfit = |why| Unfitted { layer: self.layer, label: self.label, bytes: len, limit: self.limit, why };
        if len > self.limit {
            return Err(unfit(Unfit::Limit));
        }
        let grown = len > self.buffer.size();
        if grown {
            // Half again as large, for the arrays that grow a little at each change, but not over the limit; a
            // buffer of the bytes alone if the card refuses that.
            let roomy = ((len * 3 / 2 + 3) & !3).min(self.limit);
            let exact = (len + 3) & !3;
            let sizes = if roomy > exact { vec![roomy, exact] } else { vec![exact] };
            self.buffer = sizes.into_iter().find_map(|size| Self::try_create(device, self.label, self.usage, size)).ok_or_else(|| unfit(Unfit::Memory))?;
        }
        if !bytes.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytes);
        }
        Ok(grown)
    }
}

/// An array a shader reads by index (positions, colours), with the bind group that holds it, and whether the buffer
/// holds it (the records that name it are drawn only then).
struct Stored {
    buffer: Growable,
    group: wgpu::BindGroup,
    holds: bool,
}

impl Stored {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, label: &'static str, layer: Text, cap: u64) -> Self {
        let buffer = Growable::new(device, label, layer, wgpu::BufferUsages::STORAGE, cap);
        let group = Self::group(device, layout, &buffer.buffer);
        Self { buffer, group, holds: true }
    }

    fn group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, buffer: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("stored"), layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }] })
    }

    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layout: &wgpu::BindGroupLayout, words: &[u32]) -> Result<(), Unfitted> {
        let written = self.buffer.write(device, queue, bytemuck::cast_slice(words));
        if written == Ok(true) {
            self.group = Self::group(device, layout, &self.buffer.buffer);
        }
        self.holds = written.is_ok();
        written.map(|_| ())
    }
}

/// The records of a layer, one an instance, and how many there are: none while the buffer does not hold them.
struct Records {
    buffer: Growable,
    count: u32,
}

impl Records {
    fn new(device: &wgpu::Device, label: &'static str, layer: Text, cap: u64) -> Self {
        Self { buffer: Growable::new(device, label, layer, wgpu::BufferUsages::VERTEX, cap), count: 0 }
    }

    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, words: &[u32], each: usize) -> Result<(), Unfitted> {
        let written = self.buffer.write(device, queue, bytemuck::cast_slice(words));
        self.count = if written.is_ok() { (words.len() / each) as u32 } else { 0 };
        written.map(|_| ())
    }

    /// Draws `corners` vertices an instance.
    fn draw(&self, pass: &mut wgpu::RenderPass, pipeline: &wgpu::RenderPipeline, corners: u32) {
        if self.count > 0 {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, self.buffer.buffer.slice(..));
            pass.draw(0..corners, 0..self.count);
        }
    }
}

/// The pipelines of the scene pass, by layer.
struct Pipelines {
    vertices: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    surface_edges: wgpu::RenderPipeline,
    creases: wgpu::RenderPipeline,
    marked: wgpu::RenderPipeline,
    triangles: wgpu::RenderPipeline,
    unmeshed: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    cells: wgpu::RenderPipeline,
    segments: wgpu::RenderPipeline,
    steiner: wgpu::RenderPipeline,
    curves: wgpu::RenderPipeline,
    overlay: wgpu::RenderPipeline,
    points: wgpu::RenderPipeline,
    /// The surfaces' depth alone, before the cells' glass.
    surface_depth: wgpu::RenderPipeline,
    /// The faces the visibility model lists (`vs_model`), drawn from the model's own buffers; those it does not list,
    /// faint (`vs_model_rest`).
    model: wgpu::RenderPipeline,
    model_rest: wgpu::RenderPipeline,
    /// The faces of the cells' glass that face the camera: one layer a cell on a ray.
    glass: wgpu::RenderPipeline,
    membranes: wgpu::RenderPipeline,
}

/// The faces of a scene from which a frame waits for the model's query before the next asks the surface for its
/// texture (`Gpu::render`; T3.4o). wgpu waits a second at most for that texture, and on Vulkan under Windows the
/// timeout of that wait loses the device (wgpu-hal 30.0.2 `acquire`: the acquisition's fence). A query of many
/// candidates takes longer than that (a tree of 531,360 triangles seen from afar: 1.2 s), and the queries follow one
/// another while the camera moves. The scenes of these phases (K7, K60: 10 to 20 thousand triangles) are below it:
/// their longest query is a small part of that second (38,409 candidates with a full attention: 129 ms), and their
/// frames do not wait: there the wait costs a frame ~0.3 ms (1.20 to 1.52 ms, 100 boxes).
const WAITED_FACES: usize = 20_000;

/// The share of a frame's budget from which a query is spread over frames (K124): one expected to take less goes
/// whole in its frame, and its list is that frame's.
const SPREAD_FROM: f64 = 0.5;

/// The GPU time of a flight's parts (K124): the flight's number, the time its parts were expected to take, the time
/// of those whose timestamps are read, the parts whose timestamps are on their way, whether the flight has ended and
/// whether a part went untimed (no timestamps, or no buffer free for them).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct FlightTime {
    flight: u64,
    predicted: f64,
    measured: f64,
    pending: u32,
    ended: bool,
    untimed: bool,
}

impl FlightTime {
    /// The flight's time on the GPU once it has ended and its parts are read, and whether it is measured: as
    /// expected if a part went untimed.
    fn total(&self) -> Option<(f64, bool)> {
        (self.ended && self.pending == 0).then_some(if self.untimed { (self.predicted, false) } else { (self.measured, true) })
    }
}

pub struct Gpu {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// The adapter and the API it is reached through.
    pub info: wgpu::AdapterInfo,
    /// Why the device is lost, once it is (wgpu tells it): a lost device draws nothing again.
    lost: Arc<Mutex<Option<String>>>,
    /// A query of the model over a scene of more than `WAITED_FACES` faces is in the frame last submitted: the next
    /// frame waits for it before it asks the surface for its texture (`render`).
    query_in_flight: bool,
    can_capture: bool,
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    globals: wgpu::Buffer,
    globals_group: wgpu::BindGroup,
    stored_layout: wgpu::BindGroupLayout,
    pipelines: Pipelines,
    cube: wgpu::Buffer,
    cube_vertices: u32,
    /// The lines of `Frame::ai_frustum`, written every frame that has one.
    ai_frustum: wgpu::Buffer,
    /// The mesh: its vertices' positions and the records of its layers.
    mesh_positions: Stored,
    edges: Records,
    marked: Records,
    segments: Records,
    flags: Records,
    /// The surfaces: their vertices' positions and the records of their layers.
    surface_positions: Stored,
    triangles: Records,
    surface_edges: Records,
    unmeshed: Records,
    creases: Records,
    cells: Growable,
    cell_vertices: u32,
    /// The lines of a camera view, then those of its frustum, then its eye (a point).
    lines: Growable,
    line_vertices: u32,
    frustum_vertices: u32,
    eye_points: u32,
    /// The cells of a split scene: their glass (triangles) and the membranes' outlines (lines).
    glass: Growable,
    glass_vertices: u32,
    membranes: Growable,
    membrane_vertices: u32,
    /// The arrays of the last draw data and of the last view that the buffers do not hold (T1.31).
    unfit: Vec<Unfitted>,
    view_unfit: Vec<Unfitted>,
    oracle: Oracle,
    panels: egui_wgpu::Renderer,
    /// The layout of the model's buffers (group 1: corners, triangles' faces, the list, the faces seen, the mode), the
    /// model, the scene's faces as the core thread last filled them (a model loaded later takes them; T3.4e) and the
    /// faces the last exact view sees (T3.4e2).
    model_layout: wgpu::BindGroupLayout,
    model: Option<Model>,
    /// The reading model of many levels (T3.4t3), in the place of `model` when it is the one loaded.
    levels: Option<LevelsInWindow>,
    model_faces: Option<SceneFaces>,
    model_seen: Vec<u32>,
    /// The scene's faces on buffers of their own for the z-buffer camera, made from `model_faces` when it first draws
    /// them (T1.38b).
    solid: Option<Solid>,
}

/// The reading model of many levels on the window's device (T3.4t3; okuyan-model-cikarim.md "9."): its inference, the
/// scene it has, the last query's camera and threshold, its answers. A query runs whole in the frame whose camera or
/// threshold changed, its turns waited for; its list goes to the faces' mask the faces are drawn by.
struct LevelsInWindow {
    inference: Levels,
    scene: Option<LevelsWindowScene>,
    /// Why the scene could not be read, if it could not.
    refused: Option<String>,
    last: Option<([f32; 11], f32)>,
    answer: Option<AiAnswer>,
    answers: u64,
    asked: u64,
    last_ms: Option<f64>,
}

/// A scene on the model of many levels: as it reads it, and the buffers its faces are drawn by (`model_layout`).
struct LevelsWindowScene {
    read: LevelsScene,
    shown: wgpu::Buffer,
    seen: wgpu::Buffer,
    mode: wgpu::Buffer,
    group: wgpu::BindGroup,
    triangles: u32,
    faces: usize,
}

/// The lines of a frustum drawn from outside (`frustum_lines`): four rays from the eye and the rim at their ends.
const AI_FRUSTUM_VERTICES: usize = 16;
/// How far the rays of a frustum drawn from outside reach, in display units (the cube is 1 wide).
const AI_FRUSTUM_REACH: f32 = 0.15;

/// The frustum of a camera as lines (T1.38c): the eye to the four corners of its image at `AI_FRUSTUM_REACH` along the
/// look, and the rim between them. A display transform of the camera, in the colour of the tet mesh camera's frustum.
pub fn frustum_lines(c: &ViewCamera) -> [ColorVertex; AI_FRUSTUM_VERTICES] {
    let unit = |v: [f32; 3]| {
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(f32::MIN_POSITIVE);
        v.map(|x| x / n)
    };
    let (look, up) = (unit(c.look), unit(c.up));
    let right = unit([look[1] * up[2] - look[2] * up[1], look[2] * up[0] - look[0] * up[2], look[0] * up[1] - look[1] * up[0]]);
    let h = (c.angle / 2.0).tan() * AI_FRUSTUM_REACH;
    let w = h * c.aspect;
    let corner = |sx: f32, sy: f32| [0, 1, 2].map(|k| c.eye[k] + AI_FRUSTUM_REACH * look[k] + sx * w * right[k] + sy * h * up[k]);
    let corners = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
    let v = |position| ColorVertex { position, color: FRUSTUM_COLOR };
    let mut lines = [v(c.eye); AI_FRUSTUM_VERTICES];
    for k in 0..4 {
        (lines[2 * k], lines[2 * k + 1]) = (v(c.eye), v(corners[k]));
        (lines[8 + 2 * k], lines[9 + 2 * k]) = (v(corners[k]), v(corners[(k + 1) % 4]));
    }
    lines
}

/// The scene's faces drawn opaque, with depth, for the z-buffer camera (T1.38b; docs/mimari/agsiz-sahne.md "6."): the
/// buffers the model's pipeline reads (`vs_model`) with every face in its list, so that every face shows in its hue
/// and light. No model is needed.
struct Solid {
    group: wgpu::BindGroup,
    triangles: u32,
}

/// The reading model on the window's device (T3.4r2, K123; T3.4e): its inference and the scene it has.
struct Model {
    inference: Reader,
    scene: Option<ModelScene>,
    /// The camera and threshold of the last query: the list stays while they do (yapay-zeka-gorusu.md "3."); the
    /// window's camera of it.
    last: Option<(ReaderCamera, f32)>,
    asked_with: Option<(ViewCamera, f32)>,
    /// A query ran whose answer is not copied to be read yet; what the copy being read was asked with; the last
    /// answer read and the answers read; the queries asked.
    peek_due: bool,
    peek_of: Option<(ViewCamera, f32)>,
    answer: Option<AiAnswer>,
    answers: u64,
    asked: u64,
    /// The GPU time of the pass of the last frame that timed it (ms).
    last_ms: Option<f64>,
    /// The query spread over frames (K124; docs/mimari/okuyan-model-cikarim.md "7."), if one is in flight, and the
    /// flights begun; how fast the card runs the model's parts; what each buffer of timestamps being read is of
    /// (the flight, the time its part was expected to take); the times of the last flights; the time the last query
    /// took on the GPU (a query expected to take a small share of a frame's budget goes whole); the frames and the
    /// time (ms) of each flight that ended, from its start to its list; the flight whose answer waits to be copied,
    /// and the one whose copy is being read.
    flight: Option<Flight>,
    flights: u64,
    pace: Pace,
    ticks: [Option<(u64, f64)>; 4],
    times: Vec<FlightTime>,
    cost: Option<f64>,
    spreads: Vec<(u32, f64)>,
    due_spread: Option<(u64, u32, f64)>,
    peek_spread: Option<(u64, u32, f64)>,
}

/// A scene on the model's buffers: its query's (its note written at its loading), the list that is drawn (the last
/// query's that ended: a query in flight writes its own, K124), the faces the last exact view sees as a mask, the AI
/// view's mode, and the bind group the faces are drawn by.
struct ModelScene {
    loaded: ReaderScene,
    shown: wgpu::Buffer,
    seen: wgpu::Buffer,
    mode: wgpu::Buffer,
    group: wgpu::BindGroup,
}

/// Runs a future of wgpu to its end: on a native target they are ready at once or after the driver's own wait.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::yield_now();
    }
}

/// How a layer meets the depth buffer.
#[derive(Clone, Copy)]
enum Depth {
    /// Hidden by what is nearer, and hides what is farther.
    Solid,
    /// Hidden by what is nearer; hides nothing (the blended layers).
    Tested,
    /// Drawn over everything.
    Over,
    /// Writes depth and no colour.
    Only,
}

impl Gpu {
    /// `buffer_cap` lowers the largest buffer of the draw data below the device's (`--gpu-buffer-limit`).
    pub fn new(window: Arc<Window>, backend: Option<Backend>, vsync: bool, buffer_cap: Option<u64>) -> Result<Self, String> {
        let backends = match backend {
            Some(Backend::Dx12) => wgpu::Backends::DX12,
            Some(Backend::Vulkan) => wgpu::Backends::VULKAN,
            None => wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
        };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let surface = instance.create_surface(Arc::clone(&window)).map_err(|e| e.to_string())?;
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| e.to_string())?;
        // The buffers of the draw data may be as large as the card takes (K8, T1.31): wgpu's defaults stop at 256 MiB
        // and 128 MiB, which a city of ~100,000 boxes passes; Direct3D 12 takes 2 GiB.
        let card = adapter.limits();
        // The buffers as large as the card takes them, and as many a shader as the reading model binds (T3.4r2).
        let required_limits = crate::reader::limits(&card);
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("tetra-viewer"),
            // Timestamps if the card has them: the model layer's pass is timed by them (T3.4c2).
            required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
            required_limits,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| e.to_string())?;
        let lost = Arc::new(Mutex::new(None));
        let told = Arc::clone(&lost);
        device.set_device_lost_callback(move |reason, message| *told.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{reason:?}: {message}")));

        let size = window.inner_size();
        let capabilities = surface.get_capabilities(&adapter);
        // The shaders and egui write colours as the screen takes them: a format without the sRGB conversion, if the
        // surface has one.
        let format = capabilities.formats.iter().copied().find(|f| !f.is_srgb()).or(capabilities.formats.first().copied()).ok_or("the surface has no format")?;
        let can_capture = capabilities.usages.contains(wgpu::TextureUsages::COPY_SRC) && matches!(format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm);
        let config = wgpu::SurfaceConfiguration {
            usage: if can_capture { wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::RENDER_ATTACHMENT },
            format,
            present_mode: Self::present_mode(vsync),
            desired_maximum_frame_latency: 2,
            view_formats: vec![],
            ..surface.get_default_config(&adapter, size.width.max(1), size.height.max(1)).ok_or("the adapter cannot draw to the window")?
        };
        surface.configure(&device, &config);
        let (msaa, depth) = Self::targets(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("scene"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/scene.wgsl").into()) });
        let buffer_layout = |label, visibility, ty| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility, ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }, count: None }],
            })
        };
        let globals_layout = buffer_layout("globals", wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT, wgpu::BufferBindingType::Uniform);
        let stored_layout = buffer_layout("stored", wgpu::ShaderStages::VERTEX, wgpu::BufferBindingType::Storage { read_only: true });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
        });
        let layout_of = |label, groups: &[Option<&wgpu::BindGroupLayout>]| device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: groups, immediate_size: 0 });
        // The uniforms alone, and with the positions the records name.
        let plain = layout_of("plain", &[Some(&globals_layout)]);
        let pulled = layout_of("pulled", &[Some(&globals_layout), Some(&stored_layout)]);
        // The AI view's buffers: the corners, each triangle's face, the list, the faces seen (bindings 1-4 of group 1)
        // and the mode (5).
        let model_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model"),
            entries: &[1, 2, 3, 4, 5].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: if binding == 5 { wgpu::BufferBindingType::Uniform } else { wgpu::BufferBindingType::Storage { read_only: true } },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let modelled = layout_of("modelled", &[Some(&globals_layout), Some(&model_layout)]);

        let pipeline = |label: &str, layout: &wgpu::PipelineLayout, entries: [&str; 2], buffer: wgpu::VertexBufferLayout, topology, depth: Depth, cull_mode| {
            let (compare, write, blend) = match depth {
                Depth::Solid | Depth::Only => (wgpu::CompareFunction::LessEqual, true, None),
                Depth::Tested => (wgpu::CompareFunction::LessEqual, false, Some(wgpu::BlendState::ALPHA_BLENDING)),
                Depth::Over => (wgpu::CompareFunction::Always, false, Some(wgpu::BlendState::ALPHA_BLENDING)),
            };
            let write_mask = if matches!(depth, Depth::Only) { wgpu::ColorWrites::empty() } else { wgpu::ColorWrites::ALL };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some(entries[0]), buffers: &[Some(buffer)], compilation_options: wgpu::PipelineCompilationOptions::default() },
                primitive: wgpu::PrimitiveState { topology, cull_mode, ..wgpu::PrimitiveState::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(compare),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, mask: !0, alpha_to_coverage_enabled: false },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entries[1]),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        // No vertex buffer: the instance is a triangle of the model's buffers.
        let modelled_pipeline = |label: &str, entry: &str, depth: Depth| {
            let (write, blend) = match depth {
                Depth::Tested => (false, Some(wgpu::BlendState::ALPHA_BLENDING)),
                _ => (true, None),
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&modelled),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some(entry), buffers: &[], compilation_options: wgpu::PipelineCompilationOptions::default() },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..wgpu::PrimitiveState::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, mask: !0, alpha_to_coverage_enabled: false },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_two_sided"),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        // A record per instance: its words are the attributes of the instance.
        let records = |words: usize, attributes: &'static [wgpu::VertexAttribute]| wgpu::VertexBufferLayout { array_stride: 4 * words as u64, step_mode: wgpu::VertexStepMode::Instance, attributes };
        const PAIR: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Uint32x2];
        const TRIPLE: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Uint32x3];
        const TRIANGLE: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Uint32x3, 1 => Uint32, 2 => Uint32];
        const SURFACE_TRIANGLE: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![0 => Uint32x3, 1 => Uint32, 2 => Uint32, 3 => Uint32];
        const FLAGS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Uint32];
        const COLORED: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
        let colored = || wgpu::VertexBufferLayout { array_stride: size_of::<ColorVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &COLORED };
        let (list, lines) = (wgpu::PrimitiveTopology::TriangleList, wgpu::PrimitiveTopology::LineList);
        let pipelines = Pipelines {
            vertices: pipeline("vertices", &pulled, ["vs_vertex", "fs_color"], records(1, &FLAGS), list, Depth::Solid, None),
            lines: pipeline("lines", &plain, ["vs_color", "fs_color"], colored(), lines, Depth::Solid, None),
            surface_edges: pipeline("surface edges", &pulled, ["vs_surface_edge", "fs_color"], records(SURFACE_SEGMENT_WORDS, &PAIR), lines, Depth::Solid, None),
            creases: pipeline("creases", &pulled, ["vs_crease", "fs_color"], records(2, &PAIR), lines, Depth::Solid, None),
            marked: pipeline("marked", &pulled, ["vs_marked", "fs_two_sided"], records(MARKED_WORDS, &TRIANGLE), list, Depth::Tested, None),
            triangles: pipeline("triangles", &pulled, ["vs_triangle", "fs_two_sided"], records(TRIANGLE_WORDS, &SURFACE_TRIANGLE), list, Depth::Tested, None),
            unmeshed: pipeline("unmeshed", &pulled, ["vs_unmeshed", "fs_hatched"], records(TRIANGLE_WORDS, &SURFACE_TRIANGLE), list, Depth::Tested, None),
            edges: pipeline("edges", &pulled, ["vs_edge", "fs_color"], records(EDGE_WORDS, &TRIPLE), lines, Depth::Tested, None),
            cells: pipeline("cells", &plain, ["vs_color", "fs_color"], colored(), list, Depth::Tested, None),
            segments: pipeline("segments", &pulled, ["vs_segment", "fs_color"], records(SEGMENT_WORDS, &TRIPLE), lines, Depth::Over, None),
            steiner: pipeline("steiner", &pulled, ["vs_steiner", "fs_color"], records(1, &FLAGS), list, Depth::Over, None),
            curves: pipeline("curves", &pulled, ["vs_curve", "fs_color"], records(SEGMENT_WORDS, &TRIPLE), lines, Depth::Over, None),
            overlay: pipeline("overlay", &plain, ["vs_color", "fs_color"], colored(), lines, Depth::Over, None),
            points: pipeline(
                "points",
                &plain,
                ["vs_point", "fs_color"],
                wgpu::VertexBufferLayout { array_stride: size_of::<ColorVertex>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &COLORED },
                list,
                Depth::Over,
                None,
            ),
            surface_depth: pipeline("surface depth", &pulled, ["vs_triangle", "fs_two_sided"], records(TRIANGLE_WORDS, &SURFACE_TRIANGLE), list, Depth::Only, None),
            model: modelled_pipeline("model", "vs_model", Depth::Solid),
            model_rest: modelled_pipeline("model rest", "vs_model_rest", Depth::Tested),
            glass: pipeline("glass", &plain, ["vs_color", "fs_color"], colored(), list, Depth::Tested, Some(wgpu::Face::Back)),
            membranes: pipeline("membranes", &plain, ["vs_color", "fs_color"], colored(), lines, Depth::Tested, None),
        };
        // The oracle's images: one sample, no blending, the ids written as they are.
        let id_pipeline = |label: &str, depth: Depth| {
            // The oracle's depth is turned round (`view_proj_reversed`): the larger is the nearer.
            let (compare, write) = match depth {
                Depth::Solid => (wgpu::CompareFunction::GreaterEqual, true),
                _ => (wgpu::CompareFunction::Always, false),
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&plain),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_id"), buffers: &[Some(colored())], compilation_options: wgpu::PipelineCompilationOptions::default() },
                primitive: wgpu::PrimitiveState { topology: list, cull_mode: None, ..wgpu::PrimitiveState::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(compare),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_id"),
                    targets: &[Some(wgpu::ColorTargetState { format: ORACLE_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let oracle_globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("oracle globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let oracle = Oracle {
            group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("oracle globals"),
                layout: &globals_layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: oracle_globals.as_entire_binding() }],
            }),
            globals: oracle_globals,
            surfaces: id_pipeline("oracle surfaces", Depth::Solid),
            cells: id_pipeline("oracle cells", Depth::Over),
        };

        let cube_lines = cube_lines();
        let cube = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cube"),
            size: size_of_val(&cube_lines[..]) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&cube, 0, bytemuck::cast_slice(&cube_lines));
        let ai_frustum = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ai frustum"),
            size: (AI_FRUSTUM_VERTICES * size_of::<ColorVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let panels = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions { msaa_samples: 1, ..egui_wgpu::RendererOptions::default() });
        // The layers as the View panel names them: an array's layer is not drawn while its buffer does not hold it.
        let cap = buffer_cap.unwrap_or(u64::MAX);
        let (mesh, surfaces, view, cells) = (
            Text::new("the mesh's layers", "ağın katmanları"),
            Text::new("Object Surfaces and Constraint Edges", "Nesne yüzeyleri ve kısıt kenarları"),
            Text::new("Camera Visibility", "Kamera görünürlüğü"),
            Text::new("Cells", "Hücreler"),
        );
        Ok(Self {
            info: adapter.get_info(),
            lost,
            query_in_flight: false,
            mesh_positions: Stored::new(&device, &stored_layout, "mesh positions", mesh, cap),
            edges: Records::new(&device, "edges", Text::new("Tet Edges", "Tet kenarları"), cap),
            marked: Records::new(&device, "marked faces", Text::new("Marked Faces", "İşaretli yüzler"), cap),
            segments: Records::new(&device, "segments", Text::new("Constraint Edges and Intersection Curves in the Mesh", "Ağdaki kısıt kenarları ve kesişim eğrileri"), cap),
            flags: Records::new(&device, "vertex flags", Text::new("Vertices and Steiner Points", "Köşeler ve ek noktalar"), cap),
            surface_positions: Stored::new(&device, &stored_layout, "surface positions", surfaces, cap),
            triangles: Records::new(&device, "triangles", surfaces, cap),
            surface_edges: Records::new(&device, "surface edges", surfaces, cap),
            unmeshed: Records::new(&device, "unmeshed", surfaces, cap),
            creases: Records::new(&device, "creases", surfaces, cap),
            cells: Growable::new(&device, "cells", view, wgpu::BufferUsages::VERTEX, cap),
            cell_vertices: 0,
            lines: Growable::new(&device, "view lines", view, wgpu::BufferUsages::VERTEX, cap),
            line_vertices: 0,
            frustum_vertices: 0,
            eye_points: 0,
            glass: Growable::new(&device, "cells' glass", cells, wgpu::BufferUsages::VERTEX, cap),
            glass_vertices: 0,
            membranes: Growable::new(&device, "membranes", cells, wgpu::BufferUsages::VERTEX, cap),
            membrane_vertices: 0,
            unfit: Vec::new(),
            view_unfit: Vec::new(),
            oracle,
            window,
            surface,
            device,
            queue,
            config,
            can_capture,
            msaa,
            depth,
            globals,
            globals_group,
            stored_layout,
            pipelines,
            cube,
            cube_vertices: cube_lines.len() as u32,
            ai_frustum,
            panels,
            model_layout,
            model: None,
            levels: None,
            model_faces: None,
            model_seen: Vec::new(),
            solid: None,
        })
    }

    /// The reading model on the window's device (T3.4r2, K123; T3.4e): it takes the place of the one before, and
    /// writes its note of the scene's faces the core thread last filled. An error leaves the model before as it was.
    pub fn set_model(&mut self, model: &ReaderModel) -> Result<(), String> {
        let adapter = format!("{} ({:?})", self.info.name, self.info.backend);
        let timestamps = self.device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let inference = Reader::on(&self.device, &self.queue, model, adapter, timestamps)?;
        self.levels = None;
        self.model = Some(Model {
            inference,
            scene: None,
            last: None,
            asked_with: None,
            peek_due: false,
            peek_of: None,
            answer: None,
            answers: 0,
            asked: 0,
            last_ms: None,
            flight: None,
            flights: 0,
            pace: Pace::default(),
            ticks: [None; 4],
            times: Vec::new(),
            cost: None,
            spreads: Vec::new(),
            due_spread: None,
            peek_spread: None,
        });
        self.load_model_scene();
        Ok(())
    }

    /// The reading model of many levels on the window's device (T3.4t3): it takes the place of the model before and
    /// reads the scene's faces the core thread last filled.
    pub fn set_levels_model(&mut self, model: &LevelsModel) -> Result<(), String> {
        let adapter = format!("{} ({:?})", self.info.name, self.info.backend);
        let inference = Levels::on(&self.device, &self.queue, model, adapter)?;
        self.model = None;
        self.levels = Some(LevelsInWindow { inference, scene: None, refused: None, last: None, answer: None, answers: 0, asked: 0, last_ms: None });
        self.load_model_scene();
        Ok(())
    }

    /// The scene's faces on the model of many levels: read in their reading order, the note written; and the buffers
    /// they are drawn by.
    fn load_levels_scene(&mut self) {
        let Some(levels) = &mut self.levels else { return };
        (levels.scene, levels.refused, levels.last, levels.answer) = (None, None, None, None);
        let Some(faces) = &self.model_faces else { return };
        match levels.inference.load(&Faces::of(faces), crate::pool::default_threads()) {
            Ok(read) => {
                let n = faces.faces();
                let face_of: Vec<u32> = (0..n).flat_map(|f| std::iter::repeat_n(f as u32, (faces.face_triangles[f + 1] - faces.face_triangles[f]) as usize)).collect();
                let filled = |label: &str, data: &[u8], usage: wgpu::BufferUsages| {
                    let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: data.len().max(16) as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                    self.queue.write_buffer(&b, 0, data);
                    b
                };
                let storage = wgpu::BufferUsages::STORAGE;
                let corners = filled("levels corners", bytemuck::cast_slice(&faces.corners), storage);
                let triangle_faces = filled("levels triangle faces", bytemuck::cast_slice(&face_of), storage);
                let shown = filled("levels shown", bytemuck::cast_slice(&vec![0u32; n.max(4)]), storage);
                let seen = filled("levels seen", bytemuck::cast_slice(&vec![0u32; n.max(4)]), storage);
                let mode = filled("levels mode", bytemuck::cast_slice(&[0u32; 4]), wgpu::BufferUsages::UNIFORM);
                let entries = [(1, &corners), (2, &triangle_faces), (3, &shown), (4, &seen), (5, &mode)].map(|(binding, b)| wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() });
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("levels"), layout: &self.model_layout, entries: &entries });
                levels.scene = Some(LevelsWindowScene { read, shown, seen, mode, group, triangles: face_of.len() as u32, faces: n });
            }
            Err(e) => levels.refused = Some(e),
        }
    }

    /// The GPU time of the model's pass in the last frame that timed it (`Frame::time_model`).
    pub fn model_ms(&self) -> Option<f64> {
        if let Some(levels) = &self.levels {
            return levels.last_ms;
        }
        self.model.as_ref().and_then(|m| m.last_ms)
    }

    /// The last answer of the model's query read without waiting: what it read, its list, its GPU time, and what it
    /// was asked with (T3.4e).
    pub fn model_answer(&self) -> Option<&AiAnswer> {
        if let Some(levels) = &self.levels {
            return levels.answer.as_ref();
        }
        self.model.as_ref().and_then(|m| m.answer.as_ref())
    }

    /// The frames and the time (ms) of each query spread over frames that has ended since the model was loaded, from
    /// its start to its list (K124).
    pub fn model_spreads(&self) -> &[(u32, f64)] {
        self.model.as_ref().map_or(&[], |m| m.spreads.as_slice())
    }

    /// The queries the model has been asked since it was loaded.
    pub fn model_asked(&self) -> u64 {
        if let Some(levels) = &self.levels {
            return levels.asked;
        }
        self.model.as_ref().map_or(0, |m| m.asked)
    }

    /// Whether the model has the scene's faces to answer for.
    pub fn model_has_scene(&self) -> bool {
        if let Some(levels) = &self.levels {
            return levels.scene.is_some();
        }
        self.model.as_ref().is_some_and(|m| m.scene.is_some())
    }

    /// Why the model cannot read the scene it has (too large for a pass; `ReaderScene::refused`), if it cannot.
    pub fn model_refuses(&self) -> Option<&str> {
        if let Some(levels) = &self.levels {
            return levels.refused.as_deref();
        }
        self.model.as_ref().and_then(|m| m.scene.as_ref()).and_then(|s| s.loaded.refused.as_deref())
    }

    /// The scene the model's list is of: its faces as the core thread filled them, or none.
    pub fn upload_model_scene(&mut self, faces: Option<SceneFaces>) {
        self.model_faces = faces.filter(|f| f.faces() > 0);
        self.solid = None;
        self.load_model_scene();
    }

    /// The scene's faces on buffers for the z-buffer camera (`Solid`): the corners, each triangle's face, every face
    /// listed, none seen, the model's view's mode.
    fn solid_of(&self, faces: &SceneFaces) -> Solid {
        let n = faces.faces();
        let face_of: Vec<u32> = (0..n).flat_map(|f| std::iter::repeat_n(f as u32, (faces.face_triangles[f + 1] - faces.face_triangles[f]) as usize)).collect();
        let filled = |label: &str, data: &[u8], usage: wgpu::BufferUsages| {
            let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: data.len().max(16) as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.queue.write_buffer(&b, 0, data);
            b
        };
        let storage = wgpu::BufferUsages::STORAGE;
        let buffers = [
            filled("solid corners", bytemuck::cast_slice(&faces.corners), storage),
            filled("solid triangle faces", bytemuck::cast_slice(&face_of), storage),
            filled("solid listed", bytemuck::cast_slice(&vec![1u32; n.max(4)]), storage),
            filled("solid seen", bytemuck::cast_slice(&vec![0u32; n.max(4)]), storage),
            filled("solid mode", bytemuck::cast_slice(&[0u32; 4]), wgpu::BufferUsages::UNIFORM),
        ];
        let entries: Vec<wgpu::BindGroupEntry> = buffers.iter().enumerate().map(|(k, b)| wgpu::BindGroupEntry { binding: k as u32 + 1, resource: b.as_entire_binding() }).collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("solid"), layout: &self.model_layout, entries: &entries });
        Solid { group, triangles: face_of.len() as u32 }
    }

    /// The faces the last exact view sees (T3.4e2): the AI view's exact view and difference show them.
    pub fn set_seen_faces(&mut self, faces: &[u32]) {
        self.model_seen = faces.to_vec();
        self.write_seen();
    }

    /// The faces seen as a mask on the scene's buffer; a face the scene has not is left out.
    fn write_seen(&self) {
        let (faces, buffer) = match (self.levels.as_ref().and_then(|l| l.scene.as_ref()), self.model.as_ref().and_then(|m| m.scene.as_ref())) {
            (Some(scene), _) => (scene.faces, &scene.seen),
            (None, Some(scene)) => (scene.loaded.faces(), &scene.seen),
            (None, None) => return,
        };
        let mut mask = vec![0u32; faces.max(1)];
        for &f in &self.model_seen {
            if let Some(m) = mask.get_mut(f as usize) {
                *m = 1;
            }
        }
        self.queue.write_buffer(buffer, 0, bytemuck::cast_slice(&mask));
    }

    /// The scene's faces on the model's buffers, its note written: a new scene is asked again and its answer read
    /// again.
    fn load_model_scene(&mut self) {
        if self.levels.is_some() {
            self.load_levels_scene();
            self.write_seen();
            return;
        }
        let (device, queue, layout) = (&self.device, &self.queue, &self.model_layout);
        let Some(model) = &mut self.model else { return };
        model.scene = self.model_faces.as_ref().map(|faces| {
            let loaded = model.inference.load(faces);
            let buffer = |label, size: usize, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size as u64, usage, mapped_at_creation: false });
            let shown = buffer("shown list", loaded.listed.size() as usize, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
            let seen = buffer("seen", 4 * loaded.faces().max(1), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
            let mode = buffer("ai mode", 16, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
            queue.write_buffer(&mode, 0, bytemuck::bytes_of(&[0u32; 4]));
            let entries = [(1, &loaded.corners), (2, &loaded.triangle_faces), (3, &shown), (4, &seen), (5, &mode)].map(|(binding, b)| wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("model"), layout, entries: &entries });
            ModelScene { loaded, shown, seen, mode, group }
        });
        (model.last, model.asked_with, model.peek_due, model.peek_of, model.answer) = (None, None, false, None, None);
        (model.flight, model.cost, model.due_spread, model.peek_spread) = (None, None, None, None);
        self.write_seen();
    }

    fn present_mode(vsync: bool) -> wgpu::PresentMode {
        if vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync }
    }

    /// The multisampled colour and depth targets of the scene pass.
    fn targets(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> (wgpu::TextureView, wgpu::TextureView) {
        let target = |label, format| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: config.width, height: config.height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: SAMPLES,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            texture.create_view(&wgpu::TextureViewDescriptor::default())
        };
        (target("scene colour", config.format), target("scene depth", DEPTH_FORMAT))
    }

    pub fn size(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    pub fn can_capture(&self) -> bool {
        self.can_capture
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || [width, height] == self.size() {
            return;
        }
        (self.config.width, self.config.height) = (width, height);
        self.surface.configure(&self.device, &self.config);
        (self.msaa, self.depth) = Self::targets(&self.device, &self.config);
    }

    pub fn set_vsync(&mut self, vsync: bool) {
        self.config.present_mode = Self::present_mode(vsync);
        self.surface.configure(&self.device, &self.config);
    }

    /// Copies the mesh's draw data to its buffers as it is. Returns the bytes copied. An array the buffers do not hold
    /// is not drawn, nor are the records that name the positions that are not held (`unfit`; T1.31).
    pub fn upload_mesh(&mut self, draw: &MeshDraw) -> usize {
        let (device, queue, layout) = (&self.device, &self.queue, &self.stored_layout);
        let mesh = |range: &std::ops::Range<usize>| &draw.mesh[range.clone()];
        let surface = |range: &std::ops::Range<usize>| &draw.surface[range.clone()];
        let written = [
            self.mesh_positions.write(device, queue, layout, mesh(&draw.positions)),
            self.edges.write(device, queue, mesh(&draw.edges), EDGE_WORDS),
            self.marked.write(device, queue, mesh(&draw.marked), MARKED_WORDS),
            self.segments.write(device, queue, mesh(&draw.segments), SEGMENT_WORDS),
            self.flags.write(device, queue, mesh(&draw.flags), 1),
            self.surface_positions.write(device, queue, layout, surface(&draw.surface_positions)),
            self.triangles.write(device, queue, surface(&draw.triangles), TRIANGLE_WORDS),
            self.surface_edges.write(device, queue, surface(&draw.surface_segments), SURFACE_SEGMENT_WORDS),
            self.unmeshed.write(device, queue, surface(&draw.unmeshed), TRIANGLE_WORDS),
            self.creases.write(device, queue, surface(&draw.creases), 2),
            self.glass.write(device, queue, bytemuck::cast_slice(&draw.glass)).map(|_| ()),
            self.membranes.write(device, queue, bytemuck::cast_slice(&draw.membranes)).map(|_| ()),
        ];
        self.unfit = written.into_iter().filter_map(Result::err).collect();
        if !self.mesh_positions.holds {
            for records in [&mut self.edges, &mut self.marked, &mut self.segments, &mut self.flags] {
                records.count = 0;
            }
        }
        if !self.surface_positions.holds {
            for records in [&mut self.triangles, &mut self.surface_edges, &mut self.unmeshed, &mut self.creases] {
                records.count = 0;
            }
        }
        let held = |array: &[ColorVertex], unfit: &[Unfitted], label| if unfit.iter().any(|u| u.label == label) { 0 } else { array.len() as u32 };
        (self.glass_vertices, self.membrane_vertices) = (held(&draw.glass, &self.unfit, "cells' glass"), held(&draw.membranes, &self.unfit, "membranes"));
        draw.buffer_bytes()
    }

    pub fn upload_view(&mut self, draw: &ViewDraw) {
        let cells = self.cells.write(&self.device, &self.queue, bytemuck::cast_slice(&draw.cells));
        self.cell_vertices = if cells.is_ok() { draw.cells.len() as u32 } else { 0 };
        let eye = draw.camera.map(|camera| ColorVertex { position: camera.eye, color: FRUSTUM_COLOR });
        let lines: Vec<ColorVertex> = draw.lines.iter().chain(&draw.frustum).chain(&eye).copied().collect();
        let written = self.lines.write(&self.device, &self.queue, bytemuck::cast_slice(&lines));
        (self.line_vertices, self.frustum_vertices, self.eye_points) = match written {
            Ok(_) => (draw.lines.len() as u32, draw.frustum.len() as u32, eye.is_some() as u32),
            Err(_) => (0, 0, 0),
        };
        self.view_unfit = [cells, written].into_iter().filter_map(Result::err).collect();
    }

    /// The arrays of the last draw data and the last view that the buffers do not hold, so their layers are not drawn.
    pub fn unfit(&self) -> Vec<Unfitted> {
        self.unfit.iter().chain(&self.view_unfit).copied().collect()
    }

    /// The largest buffer the draw data's records may have: the device's, or the command line's if it is lower.
    pub fn buffer_limit(&self) -> u64 {
        self.edges.buffer.limit
    }

    /// The bytes of the buffers that hold the draw data on the graphics card: the mesh and the surfaces, and the
    /// camera view.
    pub fn buffer_bytes(&self) -> [u64; 2] {
        let records = [&self.edges, &self.marked, &self.segments, &self.flags, &self.triangles, &self.surface_edges, &self.unmeshed, &self.creases];
        let stored = [&self.mesh_positions, &self.surface_positions];
        let mesh = records.iter().map(|r| r.buffer.buffer.size()).sum::<u64>() + stored.iter().map(|s| s.buffer.buffer.size()).sum::<u64>() + self.glass.buffer.size() + self.membranes.buffer.size();
        [mesh, self.cells.buffer.size() + self.lines.buffer.size()]
    }

    /// Draws a frame and presents it. None if the surface gave no texture (the window is hidden or was resized).
    pub fn render(&mut self, frame: &Frame) -> Option<(Timing, Option<Image>)> {
        let mut timing = Timing::default();
        let t = Instant::now();
        // A query still on the GPU is waited for before the surface is asked for its next texture, in a scene whose
        // queries may be long (`WAITED_FACES`).
        if std::mem::take(&mut self.query_in_flight) {
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        }
        let target = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(target) | wgpu::CurrentSurfaceTexture::Suboptimal(target) => target,
            other => {
                // A lost device gives no texture again: the window tells why and ends, as a panic does (K12), where it
                // would run on without drawing.
                if let Some(why) = self.lost.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    panic!("the GPU device is lost: {why}");
                }
                if matches!(other, wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost) {
                    self.surface.configure(&self.device, &self.config);
                }
                return None;
            }
        };
        timing.acquire = ms(t);

        let t = Instant::now();
        let scene = [frame.scene_width.min(self.config.width) as f32, frame.scene_height.min(self.config.height) as f32];
        let look = &frame.look;
        let globals = Globals {
            view_proj: frame.view_proj,
            eye: [frame.eye[0], frame.eye[1], frame.eye[2], 1.0],
            light: [frame.light[0], frame.light[1], frame.light[2], 0.0],
            clip: look.clip.map_or([-1.0, 0.0, 0.0, 0.0], |(axis, at)| [axis as f32, at, 0.0, 0.0]),
            view: [scene[0], scene[1], 0.0, 0.0],
            modes: [look.edge_degree as u32, look.marked_object as u32, 0, 0],
        };
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        if let Some(camera) = &frame.ai_frustum {
            self.queue.write_buffer(&self.ai_frustum, 0, bytemuck::cast_slice(&frustum_lines(camera)));
        }
        // The z-buffer camera's faces, made when it first draws a scene's (T1.38b).
        if frame.zbuffer && self.solid.is_none() {
            self.solid = self.model_faces.as_ref().map(|faces| self.solid_of(faces));
        }
        for (id, deltas) in &frame.textures.set {
            for delta in deltas {
                self.panels.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: self.size(), pixels_per_point: frame.pixels_per_point };
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let mut commands = self.panels.update_buffers(&self.device, &self.queue, &mut encoder, frame.jobs, &screen);
        // The model's list for the AI view's camera, on the GPU before the scene pass draws it: asked again only when
        // the camera or the threshold changed (a new model or scene asks anew; T3.4e), timed if the device can, and
        // its answer copied to be read without waiting. A query that may be long is spread over frames where the
        // view lets it (K124): the frame takes a part of it within its budget, and the list drawn is the last that
        // ended. A query in flight ends with the camera it began with; the next begins in the frame after.
        let mut peeked = false;
        let mut ticked = None;
        // The model of many levels: a query whole, its turns waited for, when the camera or the threshold changed.
        if let Some(ai) = &frame.ai
            && let Some(levels) = &mut self.levels
            && let Some(scene) = &levels.scene
            && let Some(faces) = &self.model_faces
        {
            let c = &ai.camera;
            self.queue.write_buffer(&scene.mode, 0, bytemuck::bytes_of(&[ai.shows as u32, 0, 0, 0]));
            let ask = (ReaderCamera::looking(c.eye, c.look, c.up, c.angle, c.aspect).0, ai.threshold);
            if ai.force || frame.time_model || levels.last != Some(ask) {
                levels.last = Some(ask);
                levels.asked += 1;
                match levels.inference.query(&Faces::of(faces), &scene.read, &ask.0, ask.1) {
                    Ok(answer) => {
                        let mut mask = vec![0u32; scene.faces.max(4)];
                        for &f in &answer.listed {
                            mask[f as usize] = 1;
                        }
                        self.queue.write_buffer(&scene.shown, 0, bytemuck::cast_slice(&mask));
                        levels.answers += 1;
                        levels.last_ms = Some(answer.ms);
                        let peek = Peek {
                            faces_read: answer.faces.len() as u32,
                            triangles_read: answer.born.len() as u32,
                            triangles: scene.triangles,
                            passes: answer.last + 1,
                            refused: 0,
                            most: answer.rows_most as u32,
                            listed: answer.listed,
                            gpu_ms: Some(answer.ms),
                            spread: None,
                        };
                        levels.answer = Some(AiAnswer { peek, camera: *c, threshold: ai.threshold, serial: levels.answers, flight: None });
                    }
                    Err(e) => levels.refused = Some(e),
                }
            }
        }
        if let Some(ai) = &frame.ai
            && let Some(model) = &mut self.model
            && let Some(scene) = &model.scene
        {
            let (c, loaded) = (&ai.camera, &scene.loaded);
            self.queue.write_buffer(&scene.mode, 0, bytemuck::bytes_of(&[ai.shows as u32, 0, 0, 0]));
            let ask = (ReaderCamera::looking(c.eye, c.look, c.up, c.angle, c.aspect), ai.threshold);
            let spread = ai.spread.filter(|_| !frame.time_model);
            // A frame that waits gives up the query in flight and asks its own.
            if spread.is_none() && model.flight.take().is_some() {
                model.last = None;
            }
            if model.flight.is_none() && (ai.force || frame.time_model || model.last != Some(ask)) {
                (model.last, model.asked_with, model.asked) = (Some(ask), Some((*c, ai.threshold)), model.asked + 1);
                let long = spread.is_some_and(|budget| model.cost.unwrap_or_else(|| model.inference.longest_ms(loaded, &model.pace)) > SPREAD_FROM * budget);
                if long {
                    // The answer of the query before, if it is not copied yet, is passed over: its buffers are the
                    // new query's.
                    (model.flight, model.flights, model.peek_due) = (Some(model.inference.flight(loaded, &ask.0, ask.1)), model.flights + 1, false);
                    model.times.push(FlightTime { flight: model.flights, ..FlightTime::default() });
                    if model.times.len() > 8 {
                        model.times.remove(0);
                    }
                } else {
                    model.inference.encode(&mut encoder, loaded, &ask.0, ask.1, true);
                    model.inference.resolve_timer(&mut encoder);
                    encoder.copy_buffer_to_buffer(&loaded.listed, 0, &scene.shown, 0, None);
                    (model.peek_due, model.due_spread) = (true, None);
                    self.query_in_flight = loaded.faces() > WAITED_FACES || loaded.triangles() as usize > WAITED_FACES;
                }
            }
            if let (Some(flight), Some(budget)) = (&mut model.flight, spread) {
                let advanced = model.inference.advance(&mut encoder, loaded, flight, &model.pace, budget, true);
                if let Some(time) = model.times.iter_mut().find(|t| t.flight == model.flights) {
                    time.predicted += advanced.predicted;
                    match advanced.timed.then(|| model.inference.copy_ticks(&mut encoder)).flatten() {
                        Some(k) => {
                            (model.ticks[k], ticked) = (Some((model.flights, advanced.predicted)), Some(k));
                            time.pending += 1;
                        }
                        // No timestamps, or no buffer free for them: the part's time is what was expected.
                        None => time.untimed |= advanced.predicted > 0.0,
                    }
                    time.ended = advanced.finished;
                }
                if advanced.finished {
                    encoder.copy_buffer_to_buffer(&loaded.listed, 0, &scene.shown, 0, None);
                    let spread = (flight.frames, flight.began.elapsed().as_secs_f64() * 1e3);
                    model.spreads.push(spread);
                    (model.peek_due, model.due_spread, model.flight) = (true, Some((model.flights, spread.0, spread.1)), None);
                }
            }
            if model.peek_due && model.inference.copy_peek(&mut encoder, loaded) {
                (model.peek_due, model.peek_of, model.peek_spread, peeked) = (false, model.asked_with, model.due_spread, true);
            }
        }
        let view = target.texture.create_view(&wgpu::TextureViewDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.msaa,
                    resolve_target: Some(&view),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(BACKGROUND), store: wgpu::StoreOp::Discard },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let left = frame.scene_left.min(self.config.width.saturating_sub(1)) as f32;
            let top = frame.scene_top.min(self.config.height.saturating_sub(1)) as f32;
            pass.set_viewport(left, top, scene[0].min(self.config.width as f32 - left), scene[1].min(self.config.height as f32 - top), 0.0, 1.0);
            pass.set_bind_group(0, &self.globals_group, &[]);
            self.draw_scene(&mut pass, &frame.layers, frame.through, frame.ai.as_ref(), frame.zbuffer, frame.ai_frustum.is_some());
        }
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("panels"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.panels.render(&mut pass.forget_lifetime(), frame.jobs, &screen);
        }
        let readback = (frame.capture && self.can_capture).then(|| self.copy_out(&mut encoder, &target.texture));
        timing.encode = ms(t);

        let t = Instant::now();
        commands.push(encoder.finish());
        self.queue.submit(commands);
        if let Some(model) = &self.model {
            if peeked && let Some(scene) = &model.scene {
                model.inference.map_peek(&scene.loaded);
            }
            if let Some(flight) = &model.flight {
                flight.map_rows();
            }
            if let Some(k) = ticked {
                model.inference.map_ticks(k);
            }
        }
        timing.submit = ms(t);
        for id in &frame.textures.free {
            self.panels.free_texture(id);
        }
        let image = readback.and_then(|buffer| self.read_back(&buffer));

        let t = Instant::now();
        self.window.pre_present_notify();
        self.queue.present(target);
        timing.present = ms(t);
        if let Some(model) = &mut self.model
            && let Some(scene) = &model.scene
        {
            if frame.time_model && frame.ai.is_some() {
                model.last_ms = model.inference.read_timer().ok().flatten();
            }
            // The parts of the flights whose timestamps have come: the pace learns from each.
            for (k, ms) in model.inference.take_ticks() {
                if let Some((flight, predicted)) = model.ticks[k].take() {
                    model.pace.learn(predicted, ms);
                    if let Some(time) = model.times.iter_mut().find(|t| t.flight == flight) {
                        (time.measured, time.pending) = (time.measured + ms, time.pending.saturating_sub(1));
                    }
                }
            }
            if let Some(peek) = model.inference.take_peek(&scene.loaded)
                && let Some((camera, threshold)) = model.peek_of
            {
                model.answers += 1;
                let spread = model.peek_spread.take();
                // A spread query's GPU time is its parts' (below), not the last part's the copy holds.
                let peek = Peek { spread: spread.map(|(_, frames, ms)| (frames, ms)), gpu_ms: peek.gpu_ms.filter(|_| spread.is_none()), ..peek };
                if spread.is_none() {
                    model.cost = peek.gpu_ms.or(model.cost);
                }
                model.answer = Some(AiAnswer { peek, camera, threshold, serial: model.answers, flight: spread.map(|(flight, ..)| flight) });
            }
            // The time of the last flight that ended, once its parts are read: the next query is spread by it, and the
            // answer of that flight tells it.
            if let Some((flight, (ms, measured))) = model.times.iter().rev().find_map(|t| t.total().map(|total| (t.flight, total))) {
                if model.flight.is_none() && flight == model.flights {
                    model.cost = Some(ms);
                }
                if measured && let Some(answer) = model.answer.as_mut().filter(|a| a.flight == Some(flight) && a.peek.gpu_ms.is_none()) {
                    answer.peek.gpu_ms = Some(ms);
                }
            }
        }
        Some((timing, image))
    }

    /// The layers that are on, in the order of the source project's viewer. Looking through the tet mesh camera,
    /// its frustum and its eye are left out. The AI view draws instead the cube, the model's faces (and, faint, the
    /// rest of the scene's faces from outside) and, from outside, the frustum and the eye of the tet mesh camera.
    fn draw_scene(&self, pass: &mut wgpu::RenderPass, layers: &Layers, through: bool, ai: Option<&AiFrame>, zbuffer: bool, ai_frustum: bool) {
        let p = &self.pipelines;
        let colored = |pass: &mut wgpu::RenderPass, pipeline, buffer: &wgpu::Buffer, vertices| {
            if vertices > 0 {
                pass.set_pipeline(pipeline);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..vertices, 0..1);
            }
        };
        // The z-buffer camera (T1.38b): the cube and the scene's faces, opaque, nearest first by the depth buffer.
        if ai.is_none() && zbuffer {
            colored(pass, &p.lines, &self.cube, self.cube_vertices);
            if let Some(solid) = &self.solid {
                pass.set_bind_group(1, &solid.group, &[]);
                pass.set_pipeline(&p.model);
                pass.draw(0..3, 0..solid.triangles);
            }
            return;
        }
        if let Some(ai) = ai {
            colored(pass, &p.lines, &self.cube, self.cube_vertices);
            if let Some(scene) = self.levels.as_ref().and_then(|l| l.scene.as_ref()) {
                pass.set_bind_group(1, &scene.group, &[]);
                pass.set_pipeline(&p.model);
                pass.draw(0..3, 0..scene.triangles);
                if ai.faint {
                    pass.set_pipeline(&p.model_rest);
                    pass.draw(0..3, 0..scene.triangles);
                }
            }
            if let Some(model) = &self.model
                && let Some(scene) = &model.scene
            {
                pass.set_bind_group(1, &scene.group, &[]);
                pass.set_pipeline(&p.model);
                pass.draw(0..3, 0..scene.loaded.triangles());
                if ai.faint {
                    pass.set_pipeline(&p.model_rest);
                    pass.draw(0..3, 0..scene.loaded.triangles());
                }
            }
            if ai_frustum {
                pass.set_pipeline(&p.overlay);
                pass.set_vertex_buffer(0, self.ai_frustum.slice(..));
                pass.draw(0..AI_FRUSTUM_VERTICES as u32, 0..1);
            }
            if !through {
                let first = self.line_vertices as u64 * size_of::<ColorVertex>() as u64;
                if self.frustum_vertices > 0 {
                    pass.set_pipeline(&p.overlay);
                    pass.set_vertex_buffer(0, self.lines.buffer.slice(first..));
                    pass.draw(0..self.frustum_vertices, 0..1);
                }
                self.draw_eye(pass);
            }
            return;
        }
        // Opaque: these write depth.
        pass.set_bind_group(1, &self.mesh_positions.group, &[]);
        if layers.vertices {
            self.flags.draw(pass, &p.vertices, 6);
        }
        colored(pass, &p.lines, &self.cube, self.cube_vertices);
        if layers.surfaces {
            pass.set_bind_group(1, &self.surface_positions.group, &[]);
            self.surface_edges.draw(pass, &p.surface_edges, 2);
            self.creases.draw(pass, &p.creases, 2);
        }
        // Blended: hidden by what is nearer, hiding nothing.
        if layers.marked {
            pass.set_bind_group(1, &self.mesh_positions.group, &[]);
            self.marked.draw(pass, &p.marked, 3);
        }
        if layers.surfaces {
            pass.set_bind_group(1, &self.surface_positions.group, &[]);
            self.triangles.draw(pass, &p.triangles, 3);
            self.unmeshed.draw(pass, &p.unmeshed, 3);
        }
        pass.set_bind_group(1, &self.mesh_positions.group, &[]);
        if layers.edges {
            self.edges.draw(pass, &p.edges, 2);
        }
        if layers.view {
            colored(pass, &p.cells, &self.cells.buffer, self.cell_vertices);
        }
        // The cells of a split scene: hidden behind the surfaces, tinting what is behind them.
        if layers.cells && self.glass_vertices > 0 {
            if layers.surfaces {
                pass.set_bind_group(1, &self.surface_positions.group, &[]);
                self.triangles.draw(pass, &p.surface_depth, 3);
                pass.set_bind_group(1, &self.mesh_positions.group, &[]);
            }
            colored(pass, &p.glass, &self.glass.buffer, self.glass_vertices);
            colored(pass, &p.membranes, &self.membranes.buffer, self.membrane_vertices);
        }
        // Over everything.
        if layers.constraints {
            self.segments.draw(pass, &p.segments, 2);
            self.flags.draw(pass, &p.steiner, 6);
        }
        if layers.curves {
            self.segments.draw(pass, &p.curves, 2);
        }
        if layers.view {
            let outside = if through { 0 } else { self.frustum_vertices };
            colored(pass, &p.overlay, &self.lines.buffer, self.line_vertices + outside);
            if !through {
                self.draw_eye(pass);
            }
        }
    }

    /// The eye of the tet mesh camera's view, a point drawn over everything.
    fn draw_eye(&self, pass: &mut wgpu::RenderPass) {
        if self.eye_points > 0 {
            let first = (self.line_vertices + self.frustum_vertices) as u64 * size_of::<ColorVertex>() as u64;
            pass.set_pipeline(&self.pipelines.points);
            pass.set_vertex_buffer(0, self.lines.buffer.slice(first..));
            pass.draw(0..6, 0..self.eye_points);
        }
    }

    /// Draws the two images of the GPU oracle off the screen (`oracle.rs`), `width` pixels across, and reads them
    /// back: the surfaces with the depth buffer, then the cells over each other, from the camera of the view.
    pub fn compare(&self, draw: &OracleDraw, width: u32) -> Option<Images> {
        let camera = &draw.camera;
        let [width, height] = oracle::size(width, camera.aspect);
        let globals = Globals { view_proj: view_proj_reversed(camera.eye, camera.look, camera.up, camera.angle, camera.aspect, oracle::NEAR, oracle::FAR), ..Globals::zeroed() };
        self.queue.write_buffer(&self.oracle.globals, 0, bytemuck::bytes_of(&globals));
        let extent = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let target = |label, format, usage| {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: extent, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        };
        let (ids, ids_view) = target("oracle ids", ORACLE_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let (_, depth_view) = target("oracle depth", DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let row = (4 * width).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("oracle") });
        // One image: the triangles drawn into the cleared target, and the target copied out.
        let mut image = |vertices: &[ColorVertex], pipeline: &wgpu::RenderPipeline| {
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("oracle triangles"),
                size: (size_of_val(vertices) as u64).max(size_of::<ColorVertex>() as u64),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.queue.write_buffer(&buffer, 0, bytemuck::cast_slice(vertices));
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("oracle"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &ids_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_bind_group(0, &self.oracle.group, &[]);
                if !vertices.is_empty() {
                    pass.set_pipeline(pipeline);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..vertices.len() as u32, 0..1);
                }
            }
            let out = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("oracle image"),
                size: row as u64 * height as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                ids.as_image_copy(),
                wgpu::TexelCopyBufferInfo { buffer: &out, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
                extent,
            );
            out
        };
        let surfaces = image(&draw.surfaces, &self.oracle.surfaces);
        let cells = image(&draw.cells, &self.oracle.cells);
        self.queue.submit([encoder.finish()]);
        let read = |buffer: &wgpu::Buffer| -> Option<Vec<u8>> {
            let slice = buffer.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            self.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
            let mapped = slice.get_mapped_range().ok()?;
            Some(mapped.chunks(row as usize).flat_map(|pixels| &pixels[..4 * width as usize]).copied().collect())
        };
        Some(Images { width, height, surfaces: read(&surfaces)?, cells: read(&cells)? })
    }

    fn padded_row(&self) -> u32 {
        (4 * self.config.width).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
    }

    /// Copies the frame's texture to a buffer that can be read on the CPU.
    fn copy_out(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture"),
            size: self.padded_row() as u64 * self.config.height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.padded_row()), rows_per_image: None } },
            wgpu::Extent3d { width: self.config.width, height: self.config.height, depth_or_array_layers: 1 },
        );
        buffer
    }

    /// Waits for the copy and reads its rows as RGBA.
    fn read_back(&self, buffer: &wgpu::Buffer) -> Option<Image> {
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let mapped = slice.get_mapped_range().ok()?;
        let swap = self.config.format == wgpu::TextureFormat::Bgra8Unorm;
        let mut rgba = Vec::with_capacity(4 * (self.config.width * self.config.height) as usize);
        for row in mapped.chunks(self.padded_row() as usize) {
            for pixel in row[..4 * self.config.width as usize].chunks(4) {
                rgba.extend(if swap { [pixel[2], pixel[1], pixel[0], 255] } else { [pixel[0], pixel[1], pixel[2], 255] });
            }
        }
        Some(Image { width: self.config.width, height: self.config.height, rgba })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frustum drawn from outside (T1.38c): four rays from the eye to the corners of the image at the reach along
    /// the look, the corners as wide as the angle and the aspect make them, and the rim closing them.
    #[test]
    fn a_frustum_from_outside_is_four_rays_and_their_rim() {
        let camera = ViewCamera { eye: [0.1, 0.2, 0.3], look: [0.0, 0.0, -2.0], up: [0.0, 1.0, 0.0], angle: std::f32::consts::FRAC_PI_2, aspect: 2.0 };
        let lines = frustum_lines(&camera);
        let corners: Vec<[f32; 3]> = (0..4).map(|k| lines[2 * k + 1].position).collect();
        for k in 0..4 {
            assert_eq!(lines[2 * k].position, camera.eye);
            assert_eq!((lines[8 + 2 * k].position, lines[9 + 2 * k].position), (corners[k], corners[(k + 1) % 4]));
        }
        let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
        // A right angle: the image is as high as twice the reach, twice as wide; the look is -z, right is +x.
        let r = AI_FRUSTUM_REACH;
        assert!(close(corners[0], [0.1 - 2.0 * r, 0.2 - r, 0.3 - r]), "{:?}", corners[0]);
        assert!(close(corners[2], [0.1 + 2.0 * r, 0.2 + r, 0.3 - r]), "{:?}", corners[2]);
        assert!(lines.iter().all(|v| v.color == FRUSTUM_COLOR));
    }
}
