//! The window and its loop (docs/mimari/kabuk.md "3.", "5."): winit gives the events, every frame takes the core
//! thread's latest result, runs the panels and draws. The loop is ours and it never waits for the core.
//!
//! A script can drive the window instead of a person (T0.2b, T0.2c): `Script::Frame` loads a city (the standard scene
//! unless the command line says otherwise, T1.13; into the cells of `--cells`, T1.7d), plays, steps boxes spread over it in every frame of the core, takes views and prints what the
//! frames and the core's work took; `Script::Sequence` does so for a motion sequence played
//! to its end (T0.6b); `Script::Panic` makes the core thread panic, or the thread of a cell of a city in two cells;
//! `Script::Shot` loads a scene (a city, or a glb file), takes the view of a camera if one is given, compares it with
//! the GPU if asked, writes a frame to a file and ends.
//!
//! A glb file dropped on the window is opened as a new scene, as the Scene panel's "glb aç" opens it.
//!
//! The window's camera is the free one (`orbit.rs`), or the tet mesh camera of the last view while the panels look
//! through it: then the pointer does not move it, and it goes where the view's camera goes.
//!
//! The AI view (T3.4e; docs/mimari/yapay-zeka-gorusu.md): a model is loaded on the window's device while it runs, and
//! asked with the tet mesh camera the window looks through, or from outside with the camera of the frustum drawn;
//! looking through it, the training frame keeps the camera's image at 16:9 and darkens the rest of the scene.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use tetra::scenes::{City, CityLayout, MotionKind};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use crate::ai::{LoadedModel, Mode, ModelFolder};
use crate::gpu::{AiFrame, Backend, Frame, Gpu, Layers, Look, Timing, Unfitted};
use crate::infer::Measure;
use crate::log::{Entry, Tone};
use crate::measure::{mean, median, ms};
use crate::orbit::Orbit;
use crate::motion::Gap;
use crate::panels::{Action, Panels, Shown};
use crate::settings::Settings;
use crate::camera::CameraAsk;
use crate::draw::ViewCamera;
use crate::orbit::{EYE_NEAR, FAR, light_of, view_proj_of};
use crate::roam::{self, Keys};
use crate::session::{Cells, Eye, Request};
use crate::worker::{Command, Samples, Status, Worker};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    /// The measurement of the frame in a city of this many boxes.
    Frame { boxes: u32 },
    /// The measurement of the frame while the Motion panel plays a sequence of the core to its end.
    Sequence { kind: MotionKind },
    /// The core thread panics after a small city is loaded; with `cell`, the city is loaded into two cells and the
    /// thread of the second panics (K12; T1.7a).
    Panic { cell: bool },
    /// A frame of the scene the options describe, written to the capture file.
    Shot,
}

/// The tet mesh camera of a shot, from the command line: its eye (a vertex, a free eye's display position, or one of
/// the measurement's eyes), a look given by hand as two angles in degrees (else it looks at the centre), its vertical
/// angle in degrees and its aspect; whether the window looks through it, whether its view is compared with the GPU,
/// and whether the view follows the changes as it does for a person (a script takes only the views it asks for
/// otherwise).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotView {
    pub eye: Option<u32>,
    pub eye_at: Option<[f64; 3]>,
    pub measured: Option<Eye>,
    pub look: Option<(f64, f64)>,
    pub angle: f64,
    pub aspect: f64,
    pub through: bool,
    pub compare: bool,
    pub live: bool,
    /// Frames timed before the shot (T3.4c2): this many frames' intervals, then as many frames' model pass on the GPU.
    pub time_frames: u32,
}

impl Default for ShotView {
    fn default() -> Self {
        Self { eye: None, eye_at: None, measured: None, look: None, angle: 60.0, aspect: 1.78, through: false, compare: false, live: false, time_frames: 0 }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub backend: Option<Backend>,
    pub vsync: bool,
    /// A city of this many boxes loaded at the start, in this layout, and scene points built on it.
    pub boxes: Option<u32>,
    pub layout: CityLayout,
    pub points: u32,
    /// The layers that are on at the start and how they look, if not as the panels start.
    pub layers: Option<Layers>,
    pub look: Look,
    /// The free camera's distance as a factor of the distance that fits the cube.
    pub distance: f32,
    /// A shot's middle object is left out of the mesh by a step whose placement is made to fail (the tests' hook).
    pub out_of_mesh: bool,
    /// The camera a shot takes a view with.
    pub view: ShotView,
    pub script: Option<Script>,
    /// The file the last frame of a script is written to (PNG).
    pub capture: Option<PathBuf>,
    /// The threads the camera views trace their wedges on, the core thread one of them (`pool::default_threads` if
    /// not given).
    pub view_threads: Option<usize>,
    /// The Gap section's mode the command line asks for, off too; without one `Gap::at_start` gives it (K101).
    pub gap: Option<Gap>,
    /// A glb file opened at the start as the scene (the Scene panel's "glb aç"); with a city, or in the measurement of
    /// the frame, its objects are added to the city (the Objects panel's "glb ekle").
    pub glb: Option<PathBuf>,
    /// The cells a city is loaded into, as the City panel chooses them (T1.7a).
    pub cells: Cells,
    /// The largest buffer of the draw data in bytes, if it is below the device's (`--gpu-buffer-limit`; T1.31).
    pub buffer_limit: Option<u64>,
    /// The export of a visibility model (`tools/train/visibility.py --export`): the AI view's model at the start
    /// (T3.4e); its mode at the start, and whether its training frame is drawn.
    pub model: Option<PathBuf>,
    pub ai_mode: Mode,
    pub ai_frame: bool,
    /// Models a shot loads after its scene, in order, as the AI view's panel loads them (T3.4e).
    pub load_models: Vec<PathBuf>,
    /// The seed of the city loaded at the start.
    pub seed: u64,
    /// The AI view's threshold given by hand, instead of the first tier's.
    pub ai_threshold: Option<f32>,
    /// The milliseconds of a query a frame of the model's view may take (`--ai-budget`; K124), and whether a frame
    /// waits for its query (`--ai-wait`). A script's frames wait unless the budget is given.
    pub ai_budget: Option<f32>,
    pub ai_wait: bool,
    /// The general overlap scene of the training data with this many small bodies, loaded at the start as the Scene
    /// panel loads it (its seed `seed`), instead of a city (T3.4e3); and how many of them are concave (T3.4j).
    pub clutter: Option<u32>,
    pub concave: u32,
    /// The two panels start hidden, as their tabs hide them (`--hide-panels`).
    pub hide_panels: bool,
    /// The group of sections the panels start at (`--group`), by its key or its Turkish name without its accents.
    pub group: Option<String>,
    /// The language of the interface the window opens in (`--language`; K136), over the panels' file of a person's
    /// window; a script's window is English without it.
    pub language: Option<crate::lang::Lang>,
    /// A script opens its scene without the tet mesh, as a person's window does (`--no-mesh`; T1.38).
    pub no_mesh: bool,
    /// The window starts with the z-buffer camera (`--zbuffer`; T1.38b), where the free camera is unless a display
    /// position and a look (yaw, pitch in degrees) are given.
    pub zbuffer: bool,
    pub zbuffer_at: Option<[f64; 3]>,
    pub zbuffer_look: Option<(f64, f64)>,
}

/// What one frame took, in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
struct FrameSample {
    /// From the start of the frame before to the start of this one.
    interval: f64,
    /// Taking the core's result and copying it to the GPU buffers (0 in a frame without new data).
    upload: f64,
    uploaded: usize,
    /// The panels: egui's pass over them and their tessellation.
    panels: f64,
    wgpu: Timing,
}

/// The numbers the panels show: the last frames and the core's last work.
#[derive(Default)]
struct Numbers {
    intervals: VecDeque<f64>,
    last: FrameSample,
    upload: (f64, usize),
    steps: VecDeque<f64>,
    fill: Option<f64>,
    view: Option<f64>,
    /// The last comparison with the GPU: drawing the two images, reading them back and comparing them.
    compare: Option<f64>,
}

impl Numbers {
    fn frame(&mut self, sample: FrameSample, samples: &Samples) {
        self.intervals.push_back(sample.interval);
        if self.intervals.len() > 120 {
            self.intervals.pop_front();
        }
        self.last = sample;
        if sample.uploaded > 0 {
            self.upload = (sample.upload, sample.uploaded);
        }
        for &step in &samples.step {
            self.steps.push_back(step);
            if self.steps.len() > 20 {
                self.steps.pop_front();
            }
        }
        if let Some(&fill) = samples.fill.last() {
            self.fill = Some(fill);
        }
        if let Some(&view) = samples.view.last() {
            self.view = Some(view);
        }
    }

    /// The mean interval of the last frames in milliseconds, 0 before there is one.
    fn frame_ms(&self) -> f64 {
        if self.intervals.is_empty() { 0.0 } else { self.intervals.iter().sum::<f64>() / self.intervals.len() as f64 }
    }

    fn lines(&self, gpu: &Gpu) -> Vec<String> {
        let intervals: Vec<f64> = self.intervals.iter().copied().collect();
        let (frame, longest) = (mean(&intervals), intervals.iter().copied().fold(0.0, f64::max));
        let steps: Vec<f64> = self.steps.iter().copied().collect();
        let w = self.last.wgpu;
        let or_dash = |x: Option<f64>| x.map_or("-".to_string(), |x| format!("{x:.2}"));
        vec![
            tf!("frame {frame:.2} ms (longest {longest:.2}), {:.0} frames/s", "kare {frame:.2} ms (en uzun {longest:.2}), {:.0} kare/s", 1e3 / frame),
            tf!(
                "panels {:.2} ms; wgpu: acquire {:.2}, encode {:.2}, submit {:.2}, present {:.2} ms",
                "paneller {:.2} ms; wgpu: al {:.2}, kaydet {:.2}, gönder {:.2}, sun {:.2} ms",
                self.last.panels,
                w.acquire,
                w.encode,
                w.submit,
                w.present
            ),
            tf!(
                "core: step {} ms, draw data {} ms, view {} ms",
                "çekirdek: adım {} ms, çizim verisi {} ms, görüş {} ms",
                or_dash((!steps.is_empty()).then(|| mean(&steps))),
                or_dash(self.fill),
                or_dash(self.view)
            ),
            tf!(
                "upload {:.2} ms, {} bytes; GPU buffers {:.2} MB, buffer limit {:.0} MB",
                "yükleme {:.2} ms, {} bayt; GPU tamponları {:.2} MB, tampon sınırı {:.0} MB",
                self.upload.0,
                self.upload.1,
                gpu.buffer_bytes().iter().sum::<u64>() as f64 / 1e6,
                gpu.buffer_limit() as f64 / 1e6
            ),
            tf!("GPU comparison {} ms", "GPU karşılaştırması {} ms", or_dash(self.compare)),
            format!("{} ({:?})", gpu.info.name, gpu.info.backend),
        ]
    }
}

/// The frames of one phase of a script, the core's work in it, and the AI view's queries in it (T3.4e): the answers
/// read without waiting give their candidates and the model pass's GPU time (T3.4h1).
struct Phase {
    name: &'static str,
    frames: Vec<FrameSample>,
    core: Samples,
    asked: u64,
    candidates: Vec<f64>,
    model_ms: Vec<f64>,
}

/// The state of a script: the phase it is in, whether the phase's commands were sent, and what it recorded.
struct Driver {
    script: Script,
    phase: usize,
    entered: Instant,
    started: bool,
    phases: Vec<Phase>,
    /// The frames drawn after the core thread's panic was seen.
    after_panic: u32,
    /// The view of the last phase was asked for.
    viewed: bool,
    /// The draw data of the loaded city has come.
    mesh_seen: bool,
    /// What the load gave: the sizes of the city and its mesh digest.
    loaded: String,
    /// The steps sent of the phase whose boxes step together.
    steps: u32,
    /// The boxes of one quarter of the city, the steps sent of the phase they step together in, and the cells after
    /// it (T1.8c).
    crowd: Vec<u32>,
    crowd_steps: u32,
    crowd_cells: usize,
    /// The roaming phase (T1.32b): whether roaming was turned on, when the keys began to be held (the phase's seconds),
    /// where the free eye was then, and the line of what it did.
    roam_on: bool,
    roam_from: Option<(f64, [f64; 3])>,
    roamed: String,
    /// The walk of the roaming phase (T3.4h1): the intervals of the frames while the keys are held, and the AI view's
    /// queries when it began. The phase goes on until the core's views have caught up, at a frame a millisecond.
    walk: Vec<f64>,
    walk_asked: u64,
    /// A shot's timed frames (T3.4c2): their intervals, then the model pass's GPU times (ms).
    intervals: Vec<f64>,
    model_times: Vec<f64>,
    /// The spread answers that had ended when the timed frames began (K124).
    spreads_at: usize,
    /// The AI view's queries when the phase began, and the serial of the last answer a phase took.
    asked_at: u64,
    answer_seen: u64,
}

const SEQUENCE_PHASES: [&str; 4] = ["start", "load", "idle", "play the sequence"];
const FRAME_PHASES: [&str; 13] = [
    "start",
    "load",
    "idle",
    "play",
    "step 200 boxes in one cell",
    "step 200 boxes together",
    "view, roof",
    "through the roof's camera",
    "view, corner",
    "roam through the camera",
    "add a glb",
    "build: 500 points played",
    "vsync: idle, then a roof view",
];
/// The boxes the measurement of the frame steps together, spread over the city (`measure::spread`): the many bodies
/// of a frame of the core that the cells share (T1.7d; docs/mimari/sahne-hucreleri.md "9.").
const FRAME_BOXES: usize = 200;
/// The scene points the measurement of the frame builds and plays (the Build panel).
const FRAME_POINTS: u32 = 500;

/// How the panels were left, kept between runs (`settings.rs`): what the file holds, how the panels were last seen
/// and since when they have stood so. A change is written once it has stood a while: a dragged edge writes once.
struct Kept {
    written: Settings,
    seen: Settings,
    since: Instant,
}

/// How long a change of the panels stands before it is written.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(500);

struct Running {
    window: Arc<Window>,
    gpu: Gpu,
    egui: egui::Context,
    input: egui_winit::State,
    worker: Worker,
    orbit: Orbit,
    panels: Panels,
    status: Status,
    names: Vec<String>,
    numbers: Numbers,
    /// The arrays the GPU buffers did not hold when the log was last told of them (T1.31).
    unfit: Vec<Unfitted>,
    /// The pointer's last position and the buttons that drag the camera.
    pointer: [f32; 2],
    turning: bool,
    panning: bool,
    /// Roaming (T1.32b; docs/mimari/gezer-kamera.md "4."): the keys held, whether the right button looks, whether the
    /// mouse is caught (the cursor hidden at the scene's middle, the mouse looks without a button), and the mouse's
    /// motion since the last frame in pixels.
    keys: Keys,
    looking: bool,
    caught: bool,
    turn: [f64; 2],
    last_frame: Instant,
    /// The counts of the last draw data: edges, surface triangles; the curve subsegments if they were counted.
    drawn: [usize; 2],
    curves: Option<usize>,
    /// The camera of the last view, if there is one: where the window's camera stands while it looks through it.
    view_camera: Option<ViewCamera>,
    /// The line of the last comparison with the GPU, and whether it found a difference away from a boundary.
    compared: Option<(String, bool)>,
    /// The measurement of a turn of the free camera (the Statistics panel): the frames left and the intervals taken;
    /// its line.
    rotation: Option<(u32, Vec<f64>)>,
    rotation_line: Option<String>,
    /// The scene a script or the command line loads: a city and scene points on it; whether a shot leaves the middle
    /// object out of the mesh; the camera a shot takes a view with.
    scene: (City, u32),
    /// The glb file of the command line: opened instead of the city when no city is asked for, else added to it.
    glb: Option<PathBuf>,
    city_given: bool,
    out_of_mesh: bool,
    shot: ShotView,
    driver: Option<Driver>,
    capture: Option<PathBuf>,
    capture_now: bool,
    /// The next frame times the model's pass and waits for it, and the model is asked in every frame (a shot's timed
    /// frames).
    time_model_now: bool,
    ai_force: bool,
    load_models: Vec<PathBuf>,
    /// The general overlap scene a shot loads instead of a city: its small bodies (T3.4e3) and the concave ones.
    clutter: Option<u32>,
    concave: u32,
    /// The last exact view (T3.4e2), the exact views so far, and the model's answer and the exact view the AI view
    /// last measured.
    exact: Option<ExactView>,
    exact_views: u64,
    measured: Option<(u64, u64)>,
    /// The panels' settings between runs, in a window a person runs; none in a script, whose frames do not depend
    /// on how the panels were left.
    kept: Option<Kept>,
}

/// An exact view for the AI view (T3.4e2): its camera, the faces it sees with the shares of the screen they cover, and
/// its number.
struct ExactView {
    camera: ViewCamera,
    faces: Vec<(u32, f32)>,
    serial: u64,
}

struct App {
    options: Options,
    running: Option<Running>,
    error: Option<String>,
}

/// Asks the core thread for the view of one of the measurement's cameras.
fn view_from(worker: &mut Worker, eye: Eye) {
    worker.send(Command::Camera(CameraAsk::Measured(eye)));
    worker.send(Command::View);
}

/// Loads the AI view's model from an export's folder on the window's device (T3.4e): it takes the place of the one
/// before; an error leaves that one and goes to the panel's line and the log. The scenes it was trained by are read
/// before the device takes it: an export whose plan does not read is refused whole.
fn load_model(gpu: &mut Gpu, panels: &mut Panels, dir: &Path) -> Result<(), String> {
    if crate::levels::LevelsModel::is_export(dir) {
        let read = crate::levels::LevelsModel::load(dir).and_then(|model| Ok((model, crate::ai::Trained::of_export(dir)?)));
        return match read.and_then(|(model, trained)| gpu.set_levels_model(&model).map(|()| (model, trained))) {
            Ok((read_model, trained)) => {
                let model = LoadedModel::of_levels(dir, &read_model, trained);
                panels.log(
                    false,
                    [Entry::new(
                        Tone::Notice,
                        tf!(
                            "AI view: the multi-level reading model {} loaded ({} tiers, starting threshold {}).",
                            "Yapay zekâ görüşü: çok düzeyli okuyan model {} yüklendi ({} basamak, başlangıç eşiği {}).",
                            dir.display(),
                            model.tiers.len(),
                            model.threshold
                        ),
                    )],
                );
                panels.ai.took(model);
                Ok(())
            }
            Err(e) => {
                panels.log(false, [Entry::new(Tone::Caution, tf!("AI view: {} could not be loaded: {e}", "Yapay zekâ görüşü: {} yüklenemedi: {e}", dir.display()))]);
                panels.ai.refused(dir, e.clone());
                Err(e)
            }
        };
    }
    let read = crate::reader::ReaderModel::load(dir).and_then(|model| Ok((model, crate::ai::Trained::of_export(dir)?)));
    match read.and_then(|(model, trained)| gpu.set_model(&model).map(|()| (model, trained))) {
        Ok((read_model, trained)) => {
            let model = LoadedModel::of(dir, &read_model, trained);
            panels.log(
                false,
                [Entry::new(
                    Tone::Notice,
                    tf!(
                        "AI view: the reading model {} loaded ({} tiers, starting threshold {}).",
                        "Yapay zekâ görüşü: okuyan model {} yüklendi ({} basamak, başlangıç eşiği {}).",
                        dir.display(),
                        model.tiers.len(),
                        model.threshold
                    ),
                )],
            );
            panels.ai.took(model);
            Ok(())
        }
        Err(e) => {
            panels.log(false, [Entry::new(Tone::Caution, tf!("AI view: {} could not be loaded: {e}", "Yapay zekâ görüşü: {} yüklenemedi: {e}", dir.display()))]);
            panels.ai.refused(dir, e.clone());
            Err(e)
        }
    }
}

/// Opens the window and runs it until it is closed or its script ends.
pub fn run(options: Options) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App { options, running: None, error: None };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    app.error.map_or(Ok(()), Err)
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_some() {
            return;
        }
        match Running::new(event_loop, &self.options) {
            Ok(running) => self.running = Some(running),
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(run) = &mut self.running else { return };
        let consumed = run.input.on_window_event(&run.window, &event).consumed;
        match event {
            WindowEvent::CloseRequested => {
                run.keep_panels(true);
                event_loop.exit();
            }
            // A dropped file is opened as a new scene; its path stays in the field.
            WindowEvent::DroppedFile(path) => {
                run.panels.set_glb_path(&path);
                run.worker.send(Command::OpenGlb(path));
            }
            WindowEvent::Resized(size) => run.gpu.resize(size.width, size.height),
            // The roaming keys go to the tet mesh camera unless a text field takes the keyboard; a button or a box that
            // has the focus lets it go (Space would press it). A release always counts.
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    let down = event.state == ElementState::Pressed;
                    if code == KeyCode::Escape && down {
                        run.let_go();
                    } else if !down {
                        run.keys.set(code, false);
                    } else if (run.panels.roam || run.panels.zbuffer) && !run.egui.text_edit_focused() && run.keys.set(code, true) {
                        run.egui.memory_mut(|m| {
                            if let Some(id) = m.focused() {
                                m.surrender_focus(id);
                            }
                        });
                    }
                }
            }
            WindowEvent::Focused(false) => {
                run.let_go();
                (run.keys, run.looking, run.turning, run.panning) = (Keys::default(), false, false, false);
            }
            WindowEvent::RedrawRequested => {
                if run.frame() {
                    event_loop.exit();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let at = [position.x as f32, position.y as f32];
                let [dx, dy] = [at[0] - run.pointer[0], at[1] - run.pointer[1]];
                run.pointer = at;
                // Looking through the tet mesh camera or the z-buffer camera, the pointer does not move the free one;
                // a roaming look does not pan it.
                let free = run.through().is_none() && !run.panels.zbuffer;
                if run.turning && free {
                    run.orbit.rotate(dx, dy);
                }
                if run.panning && !run.looking && free {
                    run.orbit.pan(dx, dy, run.gpu.size()[1] as f32);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                // A press over the panels, or on the edge a drag widens one by, is theirs; a release always ends a drag.
                let on_edge = run.panels.at_edge(run.pointer[0] / run.egui.pixels_per_point());
                let down = state == ElementState::Pressed && !consumed && !on_edge;
                // The z-buffer camera roams as the roaming tet mesh camera does (T1.38b).
                let roam = run.panels.roam || run.panels.zbuffer;
                match button {
                    // Roaming and looking through the camera, or in the z-buffer camera, a click in the scene catches
                    // the mouse.
                    MouseButton::Left if down && ((run.panels.roam && run.panels.through) || run.panels.zbuffer) => run.catch(),
                    MouseButton::Left => run.turning = down && !run.caught,
                    // Roaming, the right button looks instead of panning.
                    MouseButton::Right if roam => run.looking = down,
                    MouseButton::Right | MouseButton::Middle => run.panning = down,
                    _ => {}
                }
                if !roam {
                    run.looking = false;
                }
            }
            // The z-buffer camera's speed by the wheel (T1.38b).
            WindowEvent::MouseWheel { delta, .. } if !consumed && run.panels.zbuffer => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / 50.0,
                };
                run.panels.z_speed = (run.panels.z_speed * roam::NOTCH.powf(notches)).clamp(0.001, 2.0);
            }
            // Roaming and looking through the camera (or looking with the right button), the wheel sets the speed.
            WindowEvent::MouseWheel { delta, .. } if !consumed && run.panels.roam && (run.panels.through || run.looking) => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / 50.0,
                };
                run.panels.speed = (run.panels.speed * roam::NOTCH.powf(notches)).clamp(0.001, 2.0);
            }
            WindowEvent::MouseWheel { delta, .. } if !consumed && run.through().is_none() => {
                run.orbit.zoom(match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
                });
            }
            _ => {}
        }
    }

    /// The mouse's raw motion turns a roaming look: with the right button held or the mouse caught.
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let Some(run) = &mut self.running else { return };
        if let DeviceEvent::MouseMotion { delta } = event
            && (run.panels.roam || run.panels.zbuffer)
            && (run.looking || run.caught)
        {
            run.turn = [run.turn[0] + delta.0, run.turn[1] + delta.1];
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(run) = &self.running {
            run.window.request_redraw();
        }
    }
}

impl Running {
    fn new(event_loop: &ActiveEventLoop, options: &Options) -> Result<Self, String> {
        let attributes = Window::default_attributes().with_title("Tetrahedral Renderer").with_inner_size(LogicalSize::new(1280.0, 800.0));
        let window = Arc::new(event_loop.create_window(attributes).map_err(|e| e.to_string())?);
        let mut gpu = Gpu::new(Arc::clone(&window), options.backend, options.vsync, options.buffer_limit)?;
        let egui = egui::Context::default();
        let input = egui_winit::State::new(egui.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, Some(gpu.device.limits().max_texture_dimension_2d as usize));
        let mut panels = Panels::new(options.vsync);
        // A person's window starts as the user chose (K137): the command line's choices come after.
        if options.script.is_none() {
            panels.start_window();
        }
        // A person's window opens with the panels as they were left.
        let kept = options.script.is_none().then(|| {
            let written = Settings::load(panels.settings()).unwrap_or_else(|| panels.settings());
            panels.apply(&written);
            Kept { seen: written.clone(), written, since: Instant::now() }
        });
        if let Some(language) = options.language {
            language.set();
        }
        if options.hide_panels {
            (panels.sections_open, panels.log_open) = (false, false);
        }
        if let Some(group) = &options.group {
            panels.show_group(group);
        }
        // A measurement times the statistics' pass over the mesh too: its section is in sight.
        if matches!(options.script, Some(Script::Frame { .. } | Script::Sequence { .. })) {
            panels.show_statistics();
        }
        panels.set_samples(crate::glb::SampleFolder::find());
        panels.ai.set_folder(ModelFolder::find());
        (panels.ai.mode, panels.ai.frame) = (options.ai_mode, options.ai_frame);
        // The model of the command line is loaded as the panel loads one; a script stops without it.
        if let Some(dir) = &options.model
            && let Err(e) = load_model(&mut gpu, &mut panels, dir)
            && options.script.is_some()
        {
            return Err(format!("--model: {e}"));
        }
        if let Some(threshold) = options.ai_threshold {
            panels.ai.set_threshold(threshold);
        }
        // A script's frames wait for their queries, as they did, unless it is given a budget (K124).
        panels.ai.wait = options.ai_wait || (options.script.is_some() && options.ai_budget.is_none());
        panels.ai.budget = options.ai_budget.unwrap_or(panels.ai.budget);
        panels.layers = options.layers.unwrap_or(panels.layers);
        if options.zbuffer {
            panels.set_window_camera(crate::panels::WindowCamera::Zbuffer);
            if let Some(at) = options.zbuffer_at {
                let (yaw, pitch) = options.zbuffer_look.unwrap_or((0.0, 0.0));
                panels.set_zbuffer_pose(at, yaw, pitch);
            }
        }
        panels.set_look(options.look);
        panels.set_cells(options.cells);
        let scene = (City::boxes(options.layout, options.boxes.unwrap_or(200).clamp(1, crate::panels::MAX_BOXES), options.seed), options.points);
        // The City panel shows the command line's city, as if chosen by hand.
        if options.boxes.is_some() {
            panels.set_city(scene.0);
        }
        // A script takes the views it asks for, and no others, unless it is told to follow as a person's window does.
        panels.live &= options.script.is_none() || options.view.live;
        let mut worker = Worker::with_view_threads(panels.fill_sent(), options.view_threads.unwrap_or_else(crate::pool::default_threads));
        worker.send(Command::Live(panels.live));
        // A person's window opens a new scene without its tet mesh, and "Build Tet Mesh" builds it; a script builds it at
        // once unless it is told otherwise (T1.38, K104).
        if options.script.is_none() || options.no_mesh {
            worker.send(Command::Meshless(true));
        }
        // A person's window opens with the envelope unless the command line says otherwise; a script with the gap off
        // (K101). The mode is given before the scene the command line loads.
        let gap = Gap::at_start(options.gap, options.script.is_some());
        if gap != Gap::Off {
            panels.set_gap(gap);
            worker.send(Command::Gap(gap));
        }
        // The cells of the city, as if chosen in the City panel before it is loaded.
        if options.cells != Cells::SINGLE {
            worker.send(Command::Cells(options.cells));
        }
        // The glb file's scene, or the city with the file's objects added to it; or the general overlap scene.
        match (&options.glb, options.boxes, options.script) {
            _ if options.clutter.is_some() && options.script.is_none() => worker.send(Command::Clutter { bodies: options.clutter.unwrap_or(0), concave: options.concave, seed: options.seed }),
            (Some(glb), None, None) => worker.send(Command::OpenGlb(glb.clone())),
            (glb, Some(_), None) => {
                worker.send(Command::City(scene.0));
                if let Some(glb) = glb {
                    worker.send(Command::AddGlb(glb.clone()));
                }
            }
            // A person's window without a scene on the command line opens the City panel's city and builds its tet
            // mesh, as "Create City" and "Build Tet Mesh" do (K137).
            (None, None, None) => {
                worker.send(Command::City(panels.city()));
                worker.send(Command::BuildMesh);
            }
            _ => {}
        }
        let driver = options.script.map(|script| Driver { script, phase: 0, entered: Instant::now(), started: false, phases: Vec::new(), after_panic: 0, viewed: false, mesh_seen: false, loaded: String::new(), steps: 0, crowd: Vec::new(), crowd_steps: 0, crowd_cells: 0, roam_on: false, roam_from: None, roamed: String::new(), walk: Vec::new(), walk_asked: 0, intervals: Vec::new(), model_times: Vec::new(), spreads_at: 0, asked_at: 0, answer_seen: 0 });
        let mut run = Self {
            orbit: Orbit::home(1.0),
            window,
            gpu,
            egui,
            input,
            worker,
            panels,
            status: Status::default(),
            names: Vec::new(),
            numbers: Numbers::default(),
            pointer: [0.0; 2],
            turning: false,
            panning: false,
            keys: Keys::default(),
            looking: false,
            caught: false,
            turn: [0.0; 2],
            last_frame: Instant::now(),
            drawn: [0; 2],
            curves: None,
            view_camera: None,
            compared: None,
            unfit: Vec::new(),
            rotation: None,
            rotation_line: None,
            scene,
            glb: options.glb.clone(),
            city_given: options.boxes.is_some(),
            out_of_mesh: options.out_of_mesh,
            shot: options.view,
            driver,
            capture: options.capture.clone(),
            capture_now: false,
            time_model_now: false,
            ai_force: false,
            load_models: options.load_models.clone(),
            clutter: options.clutter,
            concave: options.concave,
            exact: None,
            exact_views: 0,
            measured: None,
            kept,
        };
        run.orbit.fit(run.scene_aspect());
        // A measurement's camera stands closer: a city takes the middle of the cube.
        run.orbit.distance *= if matches!(options.script, Some(Script::Frame { .. })) { 0.4 } else { options.distance };
        Ok(run)
    }

    /// The pixels of the window the scene is drawn in: the whole window; the panels lie over it (paneller.md "1.").
    fn scene_size(&self) -> [u32; 2] {
        self.gpu.size().map(|pixels| pixels.max(1))
    }

    fn scene_aspect(&self) -> f32 {
        let [width, height] = self.scene_size();
        width as f32 / height as f32
    }

    /// The AI view frames the tet mesh camera (T3.4e): the view is on with its training frame and the window looks
    /// through the camera. The camera's aspect is then the frame's, from the first view on.
    fn framing(&self) -> bool {
        self.panels.framing(self.status.cells)
    }

    /// The width to height ratio of the tet mesh camera's image in the window: the training's 16:9 in the frame, else
    /// the window's.
    fn view_aspect(&self) -> f32 {
        if self.framing() { crate::labels::ASPECT as f32 } else { self.scene_aspect() }
    }

    /// The pixels the scene is drawn in (left, top, width, height): the window, or the training frame where the
    /// panels place it (`Panels::scene_rect`).
    fn scene_rect(&self) -> [u32; 4] {
        self.panels.scene_rect(self.status.cells, self.view_camera.is_some(), self.scene_size(), self.egui.pixels_per_point())
    }

    /// The tet mesh camera the window looks through, if the panels ask for it: while it roams without waiting for the
    /// views, the roaming eye as the panels have moved it (T1.32b); else the camera of the last view, if there is one.
    /// In the AI view's exact view and difference it is the last view's, as if "Görüşü bekle" were chosen (T3.4e2).
    fn through(&self) -> Option<ViewCamera> {
        // Without the mesh there is no tet mesh camera: the choice waits for the mesh (T1.38).
        if self.status.bare.is_some() {
            return None;
        }
        let roaming = if self.panels.ai.same_pose(self.status.cells) { None } else { self.panels.roam_camera(self.view_aspect()) };
        roaming.or(self.view_camera).filter(|_| self.panels.through)
    }

    /// The camera the AI view asks the model with (yapay-zeka-gorusu.md "3."), while it is on: the tet mesh camera the
    /// window looks through, with the image's aspect; from outside, the camera of the last view, whose frustum is drawn.
    /// The exact view and the difference ask with the last view's camera as it is (the same pose; T3.4e2).
    fn ai_camera(&self, through: Option<ViewCamera>) -> Option<ViewCamera> {
        if !self.panels.ai.active(self.status.cells) {
            return None;
        }
        // Without the tet mesh (T1.38c; agsiz-sahne.md "7."): the model is asked with the z-buffer camera where it was
        // left, looked through or not; the exact view and the difference need the mesh.
        if self.status.bare.is_some() {
            return if self.panels.ai.same_pose(self.status.cells) { None } else { self.panels.z_pose(self.view_aspect()) };
        }
        if self.panels.ai.same_pose(self.status.cells) {
            return self.view_camera;
        }
        match through {
            Some(c) => Some(ViewCamera { aspect: self.view_aspect(), ..c }),
            None => self.view_camera,
        }
    }

    /// Catches the mouse for a roaming look (docs/mimari/gezer-kamera.md "4."): the cursor is hidden and kept in the
    /// window; Windows does not lock it, so it is put back at the window's middle every frame.
    fn catch(&mut self) {
        if self.caught {
            return;
        }
        // A grab the platform refuses still leaves the cursor hidden and put back at the middle.
        let window = &self.window;
        let _ = window.set_cursor_grab(CursorGrabMode::Locked).or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
        window.set_cursor_visible(false);
        self.caught = true;
    }

    /// Lets the caught mouse go: the cursor shows and moves freely again.
    fn let_go(&mut self) {
        if self.caught {
            let _ = self.window.set_cursor_grab(CursorGrabMode::None);
            self.window.set_cursor_visible(true);
            self.caught = false;
        }
    }

    /// One frame. True when a script has ended and the window closes.
    fn frame(&mut self) -> bool {
        let now = Instant::now();
        let mut sample = FrameSample { interval: (now - self.last_frame).as_secs_f64() * 1e3, ..FrameSample::default() };
        self.last_frame = now;

        // The core's latest result: the drawing thread never waits for more.
        let t = Instant::now();
        let mut update = self.worker.take();
        if let Some(mesh) = &mut update.mesh {
            sample.uploaded = self.gpu.upload_mesh(mesh);
            self.gpu.upload_model_scene(mesh.model.take());
            self.drawn = [mesh.edge_count(), mesh.triangle_count()];
            self.curves = mesh.fill.segments.then_some(mesh.curves);
        }
        if let Some(view) = &mut update.view {
            self.gpu.upload_view(view);
            // The last comparison was of another view.
            (self.view_camera, self.compared) = (view.camera, None);
            // The faces the view sees, for the AI view's exact view, difference and measure (T3.4e2).
            self.exact = view.faces.take().zip(view.camera).map(|(faces, camera)| {
                self.exact_views += 1;
                ExactView { camera, faces, serial: self.exact_views }
            });
            let seen: Vec<u32> = self.exact.as_ref().map_or(Vec::new(), |e| e.faces.iter().map(|&(f, _)| f).collect());
            self.gpu.set_seen_faces(&seen);
        }
        if update.mesh.is_some() || update.view.is_some() {
            sample.upload = ms(t);
        }
        // The GPU oracle of the view: two images drawn off the screen, read back and compared.
        if let Some(oracle) = &update.oracle {
            let t = Instant::now();
            if let Some(images) = self.gpu.compare(oracle, crate::oracle::WIDTH) {
                let found = crate::oracle::compare(images.width, images.height, &images.surfaces, &images.cells);
                self.compared = Some((found.line(), found.inner > 0));
                self.numbers.compare = Some(ms(t));
            }
        }
        if let Some(names) = update.names {
            self.names = names;
        }
        if let Some(groups) = update.groups {
            self.panels.set_groups(&self.names, &groups);
        }
        if let Some(list) = update.list {
            self.panels.set_list(list);
        }
        if let Some(audit) = update.audit {
            self.panels.set_audit(audit);
        }
        if let Some(poses) = update.poses {
            self.panels.set_poses(poses);
        }
        self.panels.log(update.log_restart, update.log);
        // An array the GPU buffers do not hold leaves its layer undrawn (T1.31): the log tells it once, and again in a
        // new scene's log.
        if update.log_restart {
            self.unfit.clear();
        }
        let unfit = self.gpu.unfit();
        let same = |a: &Unfitted, b: &Unfitted| (a.label, a.why) == (b.label, b.why);
        let new: Vec<Entry> = unfit.iter().filter(|u| !self.unfit.iter().any(|v| same(u, v))).map(|u| Entry::new(Tone::Caution, u.text())).collect();
        if !self.unfit.is_empty() && unfit.is_empty() {
            self.panels.log(false, [Entry::new(Tone::Notice, t!("GPU: the arrays of every layer are in the buffers; the layers are drawn.", "GPU: bütün katmanların dizileri tamponlarda; katmanlar çiziliyor."))]);
        }
        self.panels.log(false, new);
        self.unfit = unfit;
        self.status = update.status;
        // A new scene, or an object removed: the selections follow.
        self.panels.follow(&self.status);

        // Roaming (T1.32b): the keys held and the mouse's motion move the free eye; the caught mouse stays at the
        // window's middle, and is let go when roaming or looking through the camera ends.
        let turn = std::mem::take(&mut self.turn);
        let idle = self.status.done == self.worker.sent;
        // The z-buffer camera takes the keys and the mouse while it is the window's (T1.38b); it starts where the
        // window's camera is. Without the mesh nothing moves the tet mesh camera.
        if self.panels.zbuffer {
            if self.panels.z_at.is_none() {
                let (eye, look) = match self.through() {
                    Some(c) => (c.eye, c.look),
                    None => (self.orbit.eye(), self.orbit.look()),
                };
                self.panels.place_zbuffer(eye.map(f64::from), look.map(f64::from));
            }
            self.panels.zbuffer_step(&self.keys, turn, (sample.interval / 1e3).min(roam::LONGEST_FRAME));
        } else if self.status.bare.is_none() {
            self.panels.roam_step(&self.status, idle, &self.keys, turn, sample.interval / 1e3);
        }
        if self.caught && !((self.panels.roam && self.panels.through) || self.panels.zbuffer) {
            self.let_go();
        }
        if self.caught {
            let [w, h] = self.scene_size().map(f64::from);
            let middle = winit::dpi::PhysicalPosition::new(w / 2.0, h / 2.0);
            let _ = self.window.set_cursor_position(middle);
        }

        let t = Instant::now();
        let numbers = self.numbers.lines(&self.gpu);
        let (mut commands, mut actions) = (Vec::new(), Vec::new());
        let raw = self.input.take_egui_input(&self.window);
        // Looking through the camera, its aspect is the window's, rounded (a camera is not sent for the noise of a
        // float), or the training frame's.
        let through_aspect = if self.framing() { crate::labels::ASPECT } else { (self.scene_aspect() as f64 * 1e4).round() / 1e4 };
        let ai_camera = self.ai_camera(self.through());
        let (frame_ms, viewed, pixels) = (self.numbers.frame_ms(), self.view_camera.is_some(), self.scene_size());
        let mut output = self.egui.run_ui(raw, |ui| {
            let shown = Shown {
                status: &self.status,
                names: &self.names,
                numbers: &numbers,
                curves: self.curves,
                idle: self.status.done == self.worker.sent,
                free_look: self.orbit.look(),
                through_aspect,
                ai_camera,
                ai_scene: self.gpu.model_has_scene(),
                ai_peek: self.gpu.model_answer().map(|a| &a.peek),
                ai_refuses: self.gpu.model_refuses(),
                compared: self.compared.as_ref(),
                rotation: self.rotation_line.as_deref(),
                frame_ms,
                viewed,
                pixels,
            };
            self.panels.show(ui, &shown, &mut commands, &mut actions);
        });
        self.input.handle_platform_output(&self.window, output.platform_output);
        let jobs = self.egui.tessellate(output.shapes, output.pixels_per_point);
        sample.panels = ms(t);

        for command in commands {
            self.worker.send(command);
        }
        // One step at a time: the sliders' pose goes when the core has carried out what was sent.
        if self.panels.pose_waits && self.status.done == self.worker.sent {
            self.worker.send(self.panels.slide());
            self.panels.pose_waits = false;
        }
        // The sequence's slider goes to its step once a frame, when the core has carried out what was sent.
        if self.panels.sequence_waits && self.status.done == self.worker.sent {
            self.worker.send(Command::SequenceTo(self.panels.sequence_at));
            self.panels.sequence_waits = false;
        }
        // The Build panel's slider goes to its step once a frame, when the core has carried out what was sent.
        if self.panels.build_waits && self.status.done == self.worker.sent {
            self.worker.send(Command::Build(crate::worker::Build::To(self.panels.build_at)));
            self.panels.build_waits = false;
        }
        // And one camera at a time: the latest inputs go when the core has carried out what was sent.
        if self.panels.camera_waits && self.status.done == self.worker.sent {
            self.worker.send(Command::Camera(self.panels.camera()));
            self.panels.camera_waits = false;
        }
        for action in actions {
            match action {
                Action::Fit => self.orbit.fit(self.scene_aspect()),
                Action::Vsync(vsync) => self.gpu.set_vsync(vsync),
                Action::MeasureRotation => {
                    self.rotation = Some((crate::panels::ROTATION_FRAMES, Vec::new()));
                    self.rotation_line = Some(t!("Measuring…", "Ölçülüyor…").into());
                }
                Action::LoadModel(dir) => {
                    let _ = load_model(&mut self.gpu, &mut self.panels, &dir);
                }
            }
        }
        // A turn of the free camera, a step a frame; its frames' times (the source project's `measureRotation`).
        if let Some((left, intervals)) = &mut self.rotation {
            if intervals.len() < crate::panels::ROTATION_FRAMES as usize && *left < crate::panels::ROTATION_FRAMES {
                intervals.push(sample.interval);
            }
            self.orbit.yaw += std::f32::consts::TAU / crate::panels::ROTATION_FRAMES as f32;
            *left -= 1;
            if *left == 0 {
                let (mean, longest) = (mean(intervals), intervals.iter().copied().fold(0.0, f64::max));
                self.rotation_line = Some(tf!(
                    "{} tets: frame mean {mean:.1} ms ({:.0} frames/s), longest {longest:.1} ms",
                    "{} tet: kare ortalama {mean:.1} ms ({:.0} kare/s), en uzun {longest:.1} ms",
                    self.status.tets,
                    1e3 / mean
                ));
                self.rotation = None;
            }
        }
        if self.driver.as_ref().is_some_and(|d| d.script != Script::Shot) {
            self.orbit.yaw += 0.4 * (sample.interval / 1e3) as f32;
        }

        // The window's camera: the free one, or the tet mesh camera of the last view with the image's aspect (the
        // window's, or the training frame's). The AI view asks its model with the tet mesh camera.
        let through = self.through();
        let zbuffer = self.panels.zbuffer_camera(self.scene_aspect());
        let (view_proj, eye, light) = match (zbuffer, through) {
            (Some(c), _) => (view_proj_of(c.eye, c.look, c.up, c.angle, c.aspect, crate::orbit::NEAR, FAR), c.eye, light_of(c.eye, c.look, c.up)),
            (None, Some(c)) => (view_proj_of(c.eye, c.look, c.up, c.angle, self.view_aspect(), EYE_NEAR, FAR), c.eye, light_of(c.eye, c.look, c.up)),
            (None, None) => (self.orbit.view_proj(self.scene_aspect()), self.orbit.eye(), self.orbit.light()),
        };
        // The window looks through the model's camera: the tet mesh camera, or without the mesh the z-buffer camera.
        let asked_through = through.is_some() || (self.status.bare.is_some() && zbuffer.is_some());
        let ai = self.ai_camera(through).map(|camera| AiFrame { camera, threshold: self.panels.ai.threshold(), shows: self.panels.ai.mode.shows(), faint: !asked_through, force: self.ai_force, spread: self.panels.ai.spread() });
        // From outside, the frustum of the z-buffer camera the model is asked with (a tet mesh camera's view has its own).
        let ai_frustum = ai.filter(|_| self.status.bare.is_some() && !asked_through).map(|a| a.camera);
        let [scene_left, scene_top, scene_width, scene_height] = self.scene_rect();
        let frame = Frame {
            view_proj,
            eye,
            light,
            layers: self.panels.layers,
            look: self.panels.look,
            through: through.is_some(),
            zbuffer: zbuffer.is_some(),
            ai,
            ai_frustum,
            scene_left,
            scene_top,
            scene_width,
            scene_height,
            jobs: &jobs,
            textures: &output.textures_delta,
            pixels_per_point: output.pixels_per_point,
            capture: self.capture_now,
            time_model: self.time_model_now,
        };
        if let Some((timing, image)) = self.gpu.render(&frame) {
            sample.wgpu = timing;
            if let (Some(image), Some(path)) = (image, &self.capture) {
                match crate::png::write(path, image.width, image.height, &image.rgba) {
                    Ok(()) => println!("the frame is in {}", path.display()),
                    Err(e) => eprintln!("{}: {e}", path.display()),
                }
                self.capture_now = false;
            }
        }
        // The frame took egui's textures (a frame not drawn drops them, as it always did); epaint asks for this.
        output.textures_delta.clear();
        self.measure();
        self.numbers.frame(sample, &update.samples);
        self.keep_panels(false);
        self.drive(sample, &update.samples, update.mesh.is_some())
    }

    /// Writes how the panels stand (`settings.rs`) once a change of them has stood a while, or at once (`now`: the
    /// window closes). A file that cannot be written is told in the log, once for that change.
    fn keep_panels(&mut self, now: bool) {
        let Some(kept) = &mut self.kept else { return };
        let stands = self.panels.settings();
        if stands != kept.seen {
            (kept.seen, kept.since) = (stands, Instant::now());
        }
        if kept.seen != kept.written && (now || kept.since.elapsed() >= SETTLE) {
            kept.written = kept.seen.clone();
            if let Err(why) = kept.seen.save() {
                self.panels.log(false, [Entry::new(Tone::Caution, tf!("The panels' state could not be written: {why}", "Panellerin durumu yazılamadı: {why}"))]);
            }
        }
    }

    /// The AI view's measure of the last exact view (yapay-zeka-gorusu.md "6."; T3.4e2): once the model's answer for
    /// the view's camera at the panel's threshold is read, the faces it lists against those the view sees, by
    /// `infer::Measure`; each answer and view once.
    fn measure(&mut self) {
        let (Some(answer), Some(exact)) = (self.gpu.model_answer(), &self.exact) else { return };
        if answer.camera != exact.camera || answer.threshold != self.panels.ai.threshold() || self.measured == Some((answer.serial, exact.serial)) {
            return;
        }
        let listed = &answer.peek.listed;
        let measure = Measure::of(answer.peek.faces_read as usize, listed.len(), exact.faces.iter().map(|&(f, a)| (f as usize, a)), |f| listed.binary_search(&(f as u32)).is_ok());
        self.measured = Some((answer.serial, exact.serial));
        self.panels.ai.measured(measure, exact.serial);
    }

    /// Moves the script on by a frame. True when it has ended.
    fn drive(&mut self, sample: FrameSample, samples: &Samples, new_mesh: bool) -> bool {
        let Some(driver) = &mut self.driver else { return false };
        let idle = self.status.done == self.worker.sent && self.status.busy.is_none();
        let elapsed = driver.entered.elapsed().as_secs_f64();
        let mut next = false;
        // The measurements record every frame of a phase and the core's work in it.
        let names: &[&'static str] = match driver.script {
            Script::Frame { .. } => &FRAME_PHASES,
            Script::Sequence { .. } => &SEQUENCE_PHASES,
            _ => &[],
        };
        if driver.phases.len() <= driver.phase && driver.phase < names.len() {
            driver.phases.push(Phase { name: names[driver.phase], frames: Vec::new(), core: Samples::default(), asked: 0, candidates: Vec::new(), model_ms: Vec::new() });
            driver.asked_at = self.gpu.model_asked();
        }
        if let Some(phase) = driver.phases.get_mut(driver.phase).filter(|_| driver.started) {
            phase.frames.push(sample);
            phase.core.load.extend(&samples.load);
            phase.core.step.extend(&samples.step);
            phase.core.view.extend(&samples.view);
            phase.core.fill.extend(&samples.fill);
            phase.core.stats.extend(&samples.stats);
            phase.asked = self.gpu.model_asked().saturating_sub(driver.asked_at);
            if let Some(answer) = self.gpu.model_answer().filter(|a| a.serial != driver.answer_seen) {
                driver.answer_seen = answer.serial;
                phase.candidates.push(answer.peek.faces_read as f64);
                phase.model_ms.extend(answer.peek.gpu_ms);
            }
        }
        match driver.script {
            Script::Sequence { kind } => {
                let first = !driver.started;
                driver.started = true;
                match driver.phase {
                    0 => next = elapsed > 1.0,
                    1 if first => self.worker.send(Command::Sequence(kind)),
                    1 => {
                        driver.mesh_seen |= new_mesh;
                        if idle && driver.mesh_seen && self.status.sequence.is_some() {
                            let s = &self.status;
                            driver.loaded = format!("{}: {} objects, {} triangles, {} tets; {}", kind.name(), s.objects, s.triangles, s.tets, s.sequence_line);
                            next = true;
                        }
                    }
                    2 => next = elapsed > 1.0,
                    3 if first => self.worker.send(Command::PlaySequence(Some(false))),
                    3 => next = idle && self.status.sequence.is_some_and(|s| !s.playing && s.at == s.steps),
                    4 if first => self.capture_now = self.capture.is_some() && self.gpu.can_capture(),
                    4 if !self.capture_now => {
                        let end = format!("{} steps of the world; {}", self.status.steps, self.status.sequence_line);
                        let line = format!("sequence {}
at its end: {end}", self.driver.as_ref().map_or("", |d| d.loaded.as_str()));
                        self.report(&line);
                        return true;
                    }
                    _ => {}
                }
            }
            Script::Frame { boxes } => {
                let first = !driver.started;
                driver.started = true;
                match driver.phase {
                    // The window's first frames (the pipelines, the first presents) are not the core's doing.
                    0 => next = elapsed > 1.0,
                    1 if first => {
                        self.worker.send(Command::City(City::boxes(self.scene.0.layout, boxes, 1)));
                        self.worker.send(Command::Digest);
                    }
                    1 => {
                        driver.mesh_seen |= new_mesh;
                        if idle && driver.mesh_seen && self.status.objects > 0 {
                            let s = &self.status;
                            let cells = if s.cells > 1 { format!(" into {} cells", s.cells) } else { String::new() };
                            driver.loaded = format!("{cells}: {} triangles, {} tets, {} edges, mesh digest {:016x}", s.triangles, s.tets, self.drawn[0], s.digest.unwrap_or(0));
                            next = true;
                        }
                    }
                    2 => next = elapsed > 2.0,
                    3 if first => self.worker.send(Command::Play(self.status.middle)),
                    3 if elapsed > 3.0 => {
                        self.worker.send(Command::Play(None));
                        next = true;
                    }
                    // The boxes of one quarter of the city step together, a step every frame of the core, for 3 s: in 2 x 2
                    // cells all of them are in the first cell, and its first step splits it (T1.8c; K31).
                    4 if first => {
                        let city = City::boxes(self.scene.0.layout, boxes, 1);
                        driver.crowd = crate::measure::crowded(&crate::session::city_objects(&city, crate::session::Up::Y), FRAME_BOXES);
                    }
                    4 if idle && elapsed < 3.0 => {
                        driver.crowd_steps += 1;
                        self.worker.send(Command::Poses(crate::measure::spread_step(&driver.crowd, driver.crowd_steps, crate::session::Up::Y)));
                    }
                    4 => {
                        next = idle && elapsed >= 3.0;
                        driver.crowd_cells = self.status.cells;
                    }
                    // Boxes spread over the city step together, a step every frame of the core, for 3 s: the core is
                    // sent the next step once it is idle, as the panels pace their requests.
                    5 if idle && elapsed < 3.0 => {
                        driver.steps += 1;
                        let boxes = crate::measure::spread(&crate::measure::boxes_of(self.names.iter().map(String::as_str)), FRAME_BOXES);
                        self.worker.send(Command::Poses(crate::measure::spread_step(&boxes, driver.steps, crate::session::Up::Y)));
                    }
                    5 => next = idle && elapsed >= 3.0,
                    6 if first => view_from(&mut self.worker, Eye::Roof),
                    // The window looks through the camera of the roof's view for a while.
                    7 if first => self.panels.set_through(true),
                    7 if elapsed > 2.0 => {
                        self.panels.set_through(false);
                        next = true;
                    }
                    8 if first => view_from(&mut self.worker, Eye::Corner),
                    6 | 8 => next = idle,
                    // The roaming camera (T1.32b; docs/mimari/gezer-kamera.md "4."): the street's camera, freed where it
                    // stands with the views following; the window looks through it while W is held and the mouse turns
                    // it 30° a second (300 pixels), for 3 s, as a person's keys and mouse would.
                    9 if first => {
                        view_from(&mut self.worker, Eye::Street);
                        self.worker.send(Command::Live(true));
                        self.panels.live = true;
                    }
                    9 if !driver.roam_on => {
                        if idle && !self.panels.camera_waits {
                            driver.roam_on = true;
                            self.panels.set_roam(true);
                            self.panels.set_through(true);
                        }
                    }
                    9 if driver.roam_from.is_none() => {
                        driver.roam_from = self.panels.free_at().map(|at| (elapsed, at));
                        driver.walk_asked = self.gpu.model_asked();
                    }
                    9 if driver.roam_from.is_some_and(|(t, _)| elapsed < t + 3.0) => {
                        driver.walk.push(sample.interval);
                        self.keys.forward = true;
                        self.turn = [self.turn[0] + 300.0 * sample.interval / 1e3, self.turn[1]];
                    }
                    9 => {
                        self.keys = Keys::default();
                        if idle && !self.panels.camera_waits {
                            let (from, to) = (driver.roam_from.map_or([0.0; 3], |(_, at)| at), self.panels.free_at().unwrap_or([0.0; 3]));
                            let mut walk = driver.walk.clone();
                            walk.sort_by(f64::total_cmp);
                            let at = |q: f64| walk.get(((walk.len().max(1) - 1) as f64 * q).round() as usize).copied().unwrap_or(f64::NAN);
                            driver.roamed = format!(
                                "\nroamed: the free eye from ({:.4}, {:.4}, {:.4}) to ({:.4}, {:.4}, {:.4}), {} views; {}\nthe walk (keys held): {} frames | frame ms: median {:.2}, 95th {:.2}, 99th {:.2}, longest {:.2} | the AI view's queries {}",
                                from[0], from[1], from[2], to[0], to[1], to[2], self.status.views, self.status.view,
                                walk.len(), at(0.5), at(0.95), at(0.99), at(1.0), self.gpu.model_asked() - driver.walk_asked
                            );
                            self.panels.set_through(false);
                            self.panels.set_roam(false);
                            self.panels.live = false;
                            self.worker.send(Command::Live(false));
                            next = true;
                        }
                    }
                    // The objects of a glb file added to the city, if one is given (the Objects panel's "glb ekle").
                    10 if first => {
                        if let Some(glb) = self.glb.clone() {
                            self.worker.send(Command::AddGlb(glb));
                        }
                    }
                    10 => next = idle,
                    // Scene points on the city, played from the base by the Build panel's "Oynat" to the end (a scene
                    // of cells refuses them).
                    11 if first => {
                        self.worker.send(Command::Scene { kind: tetra::scenes::SceneKind::Random, size: FRAME_POINTS, extra: 0 });
                        self.worker.send(Command::Build(crate::worker::Build::To(0)));
                        self.worker.send(Command::Build(crate::worker::Build::Play(true)));
                    }
                    11 => next = idle && !self.status.building && self.status.built == self.status.total,
                    12 if first => self.gpu.set_vsync(true),
                    12 if elapsed > 1.0 && !driver.viewed => {
                        driver.viewed = true;
                        view_from(&mut self.worker, Eye::Roof);
                    }
                    12 => next = elapsed > 2.0 && idle,
                    13 if first => self.capture_now = self.capture.is_some() && self.gpu.can_capture(),
                    13 if !self.capture_now => {
                        let added = if self.glb.is_some() { format!("\nglb added: {}", self.status.object_line) } else { String::new() };
                        let crowd = format!("\n{} steps of {} boxes of one quarter together, then {} cells", driver.crowd_steps, driver.crowd.len(), driver.crowd_cells);
                        let together = format!("{crowd}\n{} steps of {} boxes together, then {} cells", driver.steps, FRAME_BOXES.min(crate::measure::boxes_of(self.names.iter().map(String::as_str)).len()), self.status.cells);
                        let gap = crate::measure::gap_name(self.panels.gap());
                        let line = format!("city: {} {boxes} boxes{gap} loaded in bulk (y up){}{added}{together}{}", self.scene.0.layout.name(), driver.loaded, driver.roamed);
                        self.report(&line);
                        return true;
                    }
                    _ => {}
                }
            }
            Script::Shot => {
                driver.mesh_seen |= new_mesh;
                match driver.phase {
                    0 if !driver.started => {
                        driver.started = true;
                        match (&self.glb, self.city_given) {
                            _ if self.clutter.is_some() => self.worker.send(Command::Clutter { bodies: self.clutter.unwrap_or(0), concave: self.concave, seed: self.scene.0.seed }),
                            (Some(glb), false) => self.worker.send(Command::OpenGlb(glb.clone())),
                            (glb, _) => {
                                self.worker.send(Command::City(self.scene.0));
                                if let Some(glb) = glb {
                                    self.worker.send(Command::AddGlb(glb.clone()));
                                }
                            }
                        }
                        if self.scene.1 > 0 {
                            self.worker.send(Command::Scene { kind: tetra::scenes::SceneKind::Random, size: self.scene.1, extra: 0 });
                        }
                    }
                    // A glb file may leave no object: its line tells that it was opened.
                    0 if idle && driver.mesh_seen && (self.status.objects > 0 || !self.status.glb.is_empty()) => {
                        if let (true, Some(object)) = (self.out_of_mesh, self.status.middle) {
                            self.worker.send(Command::Requests(vec![crate::session::Request::FailNextStep { object, first: true, second: true }]));
                            self.worker.send(Command::Poses(crate::session::measured_step(object, 1, crate::session::Up::Y)));
                        }
                        next = true;
                    }
                    // The camera of the shot, set as a person sets it in the panel; the models to load, loaded as the
                    // AI view's panel loads them, with the scene there.
                    1 if !driver.started => {
                        driver.started = true;
                        for dir in std::mem::take(&mut self.load_models) {
                            let _ = load_model(&mut self.gpu, &mut self.panels, &dir);
                        }
                        let shot = self.shot;
                        match (shot.measured, shot.eye, shot.eye_at) {
                            (Some(eye), _, _) => self.worker.send(Command::Camera(CameraAsk::Measured(eye))),
                            (None, eye, Some(at)) => {
                                self.panels.set_camera(eye.unwrap_or(0), shot.look, shot.angle, shot.aspect);
                                self.panels.set_free_eye(at);
                            }
                            (None, Some(eye), None) => self.panels.set_camera(eye, shot.look, shot.angle, shot.aspect),
                            (None, None, None) => {}
                        }
                        self.panels.set_through(shot.through);
                    }
                    // A few frames for the panels to have sent what follows of it (the scene's aspect).
                    1 => next = idle && elapsed > 0.2 && !self.panels.camera_waits,
                    2 if !driver.started => {
                        driver.started = true;
                        if self.shot.measured.is_some() || self.shot.eye.is_some() || self.shot.eye_at.is_some() {
                            self.worker.send(Command::View);
                            if self.shot.compare {
                                self.worker.send(Command::Compare);
                            }
                        }
                    }
                    2 => next = idle && (!self.shot.compare || self.compared.is_some() || self.status.view_bad),
                    // A few frames for the data to be on the screen.
                    3 if elapsed > 0.3 && !driver.started => {
                        driver.started = true;
                        self.capture_now = self.shot.time_frames == 0 && self.capture.is_some() && self.gpu.can_capture();
                        self.ai_force = self.shot.time_frames > 0;
                    }
                    // The timed frames (T3.4c2, T3.4e): the intervals with the AI view on and its model asked every frame,
                    // then the model's pass waited for.
                    3 if driver.started && (driver.model_times.len() as u32) < self.shot.time_frames => {
                        let n = self.shot.time_frames;
                        let spread = self.panels.ai.active(self.status.cells) && self.panels.ai.spread().is_some();
                        if driver.intervals.is_empty() {
                            driver.spreads_at = self.gpu.model_spreads().len();
                        }
                        if (driver.intervals.len() as u32) < n {
                            driver.intervals.push(sample.interval);
                            self.time_model_now = !spread && driver.intervals.len() as u32 == n && self.panels.ai.active(self.status.cells);
                            // The queries spread over frames (K124): the model is asked again as each answer ends, and
                            // the answers that ended in the timed frames tell their frames and their time.
                            if spread && driver.intervals.len() as u32 == n {
                                let line = |name: &str, xs: &[f64], unit: &str| {
                                    let mut xs = xs.to_vec();
                                    xs.sort_by(f64::total_cmp);
                                    let at = |q: f64| xs.get(((xs.len().max(1) - 1) as f64 * q).round() as usize).copied().unwrap_or(f64::NAN);
                                    format!("{name}: {} | median {:.3}{unit} | 95% {:.3} | longest {:.3}", xs.len(), at(0.5), at(0.95), at(1.0))
                                };
                                let ended = &self.gpu.model_spreads()[driver.spreads_at.min(self.gpu.model_spreads().len())..];
                                println!("{}", line(&format!("frame intervals (the model's queries spread over frames, {} ms a frame)", self.panels.ai.budget), &driver.intervals, " ms"));
                                println!("{}", line("answers ended in them, frames each", &ended.iter().map(|s| s.0 as f64).collect::<Vec<_>>(), ""));
                                println!("{}", line("answers ended in them, from the query's start to its list", &ended.iter().map(|s| s.1).collect::<Vec<_>>(), " ms"));
                                driver.model_times.resize(n as usize, 0.0);
                                self.ai_force = false;
                                self.capture_now = self.capture.is_some() && self.gpu.can_capture();
                            }
                        } else {
                            driver.model_times.extend(self.gpu.model_ms().filter(|_| self.time_model_now));
                            if !self.time_model_now || driver.model_times.len() as u32 >= n {
                                let line = |name: &str, xs: &[f64]| {
                                    let mut xs = xs.to_vec();
                                    xs.sort_by(f64::total_cmp);
                                    let at = |q: f64| xs.get(((xs.len().max(1) - 1) as f64 * q).round() as usize).copied().unwrap_or(f64::NAN);
                                    format!("{name}: {} | median {:.3} ms | 95% {:.3} | longest {:.3}", xs.len(), at(0.5), at(0.95), at(1.0))
                                };
                                let asked = if self.panels.ai.active(self.status.cells) { " (the AI view's model asked every frame)" } else { "" };
                                println!("{}", line(&format!("frame intervals{asked}"), &driver.intervals));
                                if !driver.model_times.is_empty() {
                                    println!("{}", line("model pass on the GPU (timestamps, waited for)", &driver.model_times));
                                }
                                driver.model_times.resize(n as usize, 0.0);
                                (self.time_model_now, self.ai_force) = (false, false);
                                self.capture_now = self.capture.is_some() && self.gpu.can_capture();
                            }
                        }
                    }
                    3 if driver.started && !self.capture_now => {
                        let s = &self.status;
                        let scene = match (&self.glb, self.city_given) {
                            _ if self.clutter.is_some() => s.scene.clone(),
                            (Some(_), false) => s.glb.clone(),
                            (glb, _) => format!("{:?} {} boxes{}", self.scene.0.layout, self.scene.0.objects, if glb.is_some() { format!(" and {}", s.object_line) } else { String::new() }),
                        };
                        println!("{scene}, {} scene points: {} tets, {} vertices; drawn: {} edges, {} surface triangles, {} curve subsegments", self.scene.1, s.tets, s.vertices, self.drawn[0], self.drawn[1], self.curves.unwrap_or(0));
                        // A scene opened without its tet mesh (`--no-mesh`; T1.38): what the button's strip counts.
                        if let Some(b) = s.bare {
                            println!("without the tet mesh: {} nodes, {} objects, {} refused, {} triangles", b.nodes, b.inputs, b.refused, b.triangles);
                        }
                        for u in &self.unfit {
                            println!("not drawn: the {} array, {} bytes, the buffer limit {} bytes ({:?})", u.label, u.bytes, u.limit, u.why);
                        }
                        if let Some(camera) = s.camera.filter(|_| !s.view.is_empty()) {
                            println!("camera {camera:?}");
                            println!("view {}", s.view);
                        }
                        if let Some((line, _)) = &self.compared {
                            println!("{line}; {:.1} ms", self.numbers.compare.unwrap_or(f64::NAN));
                        }
                        // The AI view (T3.4e): the camera it asked with, its panel's line and the queries of the shot.
                        if self.panels.ai.loaded.is_some() {
                            let camera = self.ai_camera(self.through());
                            println!("AI view camera {camera:?}");
                            println!("AI view line: {}", self.panels.ai_line(s, camera, self.gpu.model_has_scene(), self.gpu.model_refuses(), self.gpu.model_answer().map(|a| &a.peek)).replace('\n', " | "));
                            println!("AI view: {} queries since the model was loaded", self.gpu.model_asked());
                            if let Some(answer) = self.gpu.model_answer() {
                                let hash = answer.peek.listed.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &f| (h ^ f as u64).wrapping_mul(0x100_0000_01b3));
                                println!("AI view list: {} faces, hash {hash:016x}", answer.peek.listed.len());
                            }
                            if let Some(m) = self.panels.ai.measure() {
                                println!("AI view measure: {} candidates | {} listed | {} visible | {} of them listed | precision {:.4} | recall {:.4} | correct area {:.6}", m.candidates, m.listed, m.visible, m.hits, m.precision(), m.recall(), m.correct);
                            }
                        }
                        return true;
                    }
                    _ => {}
                }
            }
            Script::Panic { cell } => match driver.phase {
                0 if !driver.started => {
                    driver.started = true;
                    if cell {
                        self.worker.send(Command::Cells(Cells([2, 1])));
                    }
                    self.worker.send(Command::City(City::boxes(CityLayout::Apart, 50, 1)));
                }
                0 => next = idle && self.status.objects > 0,
                1 if !driver.started => {
                    driver.started = true;
                    let whose = if cell { "the thread of its cell 1" } else { "the core thread" };
                    println!("a city of {} objects in {} cells is loaded; {whose} is asked to panic", self.status.objects, self.status.cells);
                    println!("a panic is recorded in {}", crate::record::paths().iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", or in "));
                    self.worker.send(if cell { Command::Requests(vec![Request::PanicInCell(1)]) } else { Command::Panic });
                }
                1 if self.status.panics > 0 => {
                    driver.after_panic += 1;
                    next = driver.after_panic > 60;
                }
                1 if self.worker.ended() => {
                    println!("the core thread ended and did not come back");
                    return true;
                }
                2 if !driver.started => {
                    driver.started = true;
                    println!("the panic was caught: the world was built again ({} objects) and {} frames were drawn after it", self.status.objects, driver.after_panic);
                    self.worker.send(Command::City(City::boxes(CityLayout::Apart, 50, 1)));
                }
                2 if idle && self.status.objects > 0 => {
                    println!("a city of {} objects is loaded again: {}", self.status.objects, self.status.city);
                    return true;
                }
                _ => {}
            },
        }
        if next {
            (driver.phase, driver.entered, driver.started) = (driver.phase + 1, Instant::now(), false);
        }
        false
    }

    /// Prints what the script's phases took, after a line of what was loaded.
    fn report(&self, loaded: &str) {
        let Some(driver) = &self.driver else { return };
        let [width, height] = self.gpu.size();
        let info = &self.gpu.info;
        println!("adapter: {} ({:?}; driver {} {}); window {width} x {height}, the scene over all of it", info.name, info.backend, info.driver, info.driver_info);
        let [mesh_bytes, view_bytes] = self.gpu.buffer_bytes();
        println!("{loaded}");
        println!(
            "GPU buffers: the mesh's edges and the surfaces {:.2} MB, the camera view {:.2} MB; a buffer of the draw data may have {} bytes",
            mesh_bytes as f64 / 1e6,
            view_bytes as f64 / 1e6,
            self.gpu.buffer_limit()
        );
        println!("phase | frames | frame ms: median, 95th, 99th, longest (which frame) | frames/s | panels ms | wgpu ms: acquire, encode, submit, present | uploads | upload ms, median | bytes an upload");
        for phase in &driver.phases {
            let of = |f: fn(&FrameSample) -> f64| -> Vec<f64> { phase.frames.iter().map(f).collect() };
            let intervals = of(|s| s.interval);
            let mut sorted = intervals.clone();
            sorted.sort_by(f64::total_cmp);
            let high = sorted.get(sorted.len() * 99 / 100).copied().unwrap_or(f64::NAN);
            let ninety_five = sorted.get(sorted.len() * 95 / 100).copied().unwrap_or(f64::NAN);
            let longest = (0..intervals.len()).max_by(|&a, &b| intervals[a].total_cmp(&intervals[b])).unwrap_or(0);
            let uploads: Vec<&FrameSample> = phase.frames.iter().filter(|s| s.uploaded > 0).collect();
            let upload_ms: Vec<f64> = uploads.iter().map(|s| s.upload).collect();
            println!(
                "{} | {} | {:.2}, {ninety_five:.2}, {high:.2}, {:.2} ({longest}) | {:.0} | {:.2} | {:.2}, {:.2}, {:.2}, {:.2} | {} | {:.3} | {}",
                phase.name,
                intervals.len(),
                median(&intervals),
                sorted.last().copied().unwrap_or(f64::NAN),
                1e3 / mean(&intervals),
                median(&of(|s| s.panels)),
                median(&of(|s| s.wgpu.acquire)),
                median(&of(|s| s.wgpu.encode)),
                median(&of(|s| s.wgpu.submit)),
                median(&of(|s| s.wgpu.present)),
                uploads.len(),
                median(&upload_ms),
                uploads.last().map_or(0, |s| s.uploaded)
            );
        }
        println!("phase | the core's ms, median (count): load | step | draw data | view | statistics");
        for phase in &driver.phases {
            let of = |xs: &[f64]| if xs.is_empty() { "-".to_string() } else { format!("{:.2} ({})", median(xs), xs.len()) };
            let c = &phase.core;
            println!("{} | {} | {} | {} | {} | {}", phase.name, of(&c.load), of(&c.step), of(&c.fill), of(&c.view), of(&c.stats));
        }
        // The AI view's model asked again only when its camera or threshold changed (T3.4e).
        if let Some(model) = &self.panels.ai.loaded {
            // The answers read without waiting are a sample of the queries; their GPU times are the model's pass, and
            // the core's views beside them are the exact view's (T3.4h1).
            let spread = |xs: &[f64], digits: usize| {
                let mut xs = xs.to_vec();
                xs.sort_by(f64::total_cmp);
                let at = |q: f64| xs[((xs.len() - 1) as f64 * q).round() as usize];
                if xs.is_empty() { "-".to_string() } else { format!("{:.digits$}, {:.digits$}, {:.digits$}", at(0.5), at(0.95), at(1.0)) }
            };
            println!("phase | frames | the AI view's queries ({}, {}) | answers read | candidates: median, 95th, most | model pass GPU ms: median, 95th, longest | the core's views | view ms: median, 95th, longest", model.name, self.panels.ai.mode.name());
            for phase in &driver.phases {
                let views = &phase.core.view;
                println!("{} | {} | {} | {} | {} | {} | {} | {}", phase.name, phase.frames.len(), phase.asked, phase.candidates.len(), spread(&phase.candidates, 0), spread(&phase.model_ms, 3), views.len(), spread(views, 2));
            }
        }
    }
}
