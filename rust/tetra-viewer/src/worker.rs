//! The core thread (docs/mimari/kabuk.md "5."; K7): the only owner of the world. The drawing thread sends it commands
//! and never touches the world; the core thread carries them out in the order they come, fills the draw data and
//! leaves the latest in a slot the drawing thread empties at the start of its frame. Drawing never waits for the
//! core: while a load or a view is running, the last finished result is drawn.
//!
//! The world is built on this thread and stays here; the threads of the camera views only read its mesh while a view
//! lends it to them (`pool.rs`). A city may be loaded into cells instead (T1.7a; `sectors.rs`): their worlds are this
//! thread's too and go to their own threads only while a plan of the ledger is carried out. A panic of the core is
//! caught here when the build unwinds, one on a cell's thread too: the world is dropped and a new one built, since a
//! world left half way cannot be trusted (docs/mimari/kabuk.md "7.").

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Instant;

use tetra::error::MeshError;
use tetra::scenes::{City, MotionKind, MotionScene, SceneKind, motion_scene};
use tetra::world::{ChangeReport, Pose, UpdateMode};

use crate::bare::{Bare, Batch, Load};
use crate::camera::{CameraAsk, CameraState, Scene, Tracked};
use crate::draw::{Fill, KeptPieces, MeshDraw, ViewDraw, bare_draw, mesh_draw, sectors_draw_on, view_draw};
use crate::glb::Parts;
use crate::log::{Entry, Tone};
use crate::measure::{ms, setup_requests};
use crate::motion::{Circle, Gap, Mean, REST, Sliders, cells_path, gap_text, mode_name, name as object_name, out_text, overlap_text, overlaps_line, overlaps_words, path_name, placement_entries, pose_of, scene_of, sliders_of, step_entries, unmeshed_text};
use crate::objects::{ListLine, Look, bare_cautions, bare_list, bare_object_lines, envelope_text, cautions, cell_cautions, cell_list, change_text, list, live, load_text, refusal_lines, turned_cautions, unmeshed_entries};
use crate::oracle::{OracleDraw, oracle_draw};
use crate::sectors::Sectors;
use crate::session::{Cells, Done, NodeGroup, Request, Session, Up, ViewSpec, city_objects, middle_among, middle_named, middle_object};

/// The objects of a city above which loading it stops a view that follows (the rule of the source project's viewer):
/// a view of the whole of such a city takes over a second, and the core would be that long behind every change.
pub const CITY_LIVE_VIEW: usize = 400;
/// A scene's refusals in the log, at most: the rest are counted in one entry.
const LOG_FEW: usize = 8;
/// The steps of a motion sequence the Motion panel loads.
pub const SEQUENCE_STEPS: u32 = 100;
/// The scene points the Build panel's "Oynat" processes every frame of the core.
pub const PLAY_POINTS: usize = 5;
/// How long the mesh stays still before the Statistics panel's numbers are taken (T0.8c): a pass over the whole mesh
/// (~0.1 s on the 1,600 boxes) waits while the mesh changes, so that steps and drags go on at their pace.
pub const STATS_QUIET: std::time::Duration = std::time::Duration::from_millis(200);

/// What the Build panel asks for (kaynak:docs/mimari/goruntuleyici.md "Adım adım kurma").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    /// Step n: the mesh built again from the base with the first n scene points (Sıfırla, −1, the slider, Sona git).
    To(usize),
    /// The next scene points without rebuilding (+1, +10, +100).
    Forward(usize),
    /// Plays forward from where it is (from the base at the end), `PLAY_POINTS` points every frame of the core, to the
    /// end; false stops it.
    Play(bool),
    /// Random flips of the mesh.
    Flips(u32),
}

/// What the drawing thread asks of the core thread.
#[derive(Clone, Debug)]
pub enum Command {
    /// Requests of the session carried out in order, as they are (a refused one is logged).
    Requests(Vec<Request>),
    /// A city loaded as a new scene (the City panel), into the cells chosen last (`Cells`).
    City(City),
    /// The cells the next cities are loaded into (the City panel; T1.7a): one is the single world.
    Cells(Cells),
    /// A point scene built on the world's base (the Scene panel).
    Scene { kind: SceneKind, size: u32, extra: u32 },
    /// The general overlap scene of the training data loaded as a new scene (the Scene panel; T3.4e3): as many small
    /// bodies (`labels::training_clutter`), so many of them concave (T3.4j; all of them at most), the seed; the
    /// panel's gap mode before the objects.
    Clutter { bodies: u32, concave: u32, seed: u64 },
    /// A glb file opened as a new scene (the Scene panel's "glb örneği" and "glb aç", a file dropped on the window): the
    /// core thread reads it.
    OpenGlb(PathBuf),
    /// Whether a new scene opens without its tet mesh (T1.38; docs/mimari/agsiz-sahne.md "2.", "9."): a glb file
    /// opened, a city and the general overlap scene. A person's window and `--no-mesh` ask for it; a script and a test
    /// build the mesh at once, as a new core thread does.
    Meshless(bool),
    /// "Build Tet Mesh": the tet mesh of the scene opened without it, by the calls of today's loads in the order the
    /// scene was opened and added to (`Core::build_mesh`).
    BuildMesh,
    /// The z-buffer camera's eye in display coordinates while the AI view asks with it in a scene without its mesh
    /// (T1.38c): the status tells whether it is inside an object (`Status::inside`).
    Inside(Option<[f64; 3]>),
    /// The Build panel: a step of the scene points, playing them, random flips.
    Build(Build),
    /// The Audit panel: the audit of the mesh at a level (1: L1 on the whole mesh, 2: L2).
    Audit(u8),
    /// Whether the Statistics panel is open: its numbers are taken while it is, once the mesh is still.
    Stats(bool),
    /// The objects of a glb file added to the scene (the Objects panel's "glb örneği ekle" and "glb ekle"): the world's
    /// mapping stays. The core thread reads it.
    AddGlb(PathBuf),
    /// Removes an object (the Objects panel's "Nesneyi çıkar").
    RemoveObject(u32),
    /// The object of a glb group the Objects panel has selected, none for another (T1.34b): the status has its lines,
    /// which the list shows under the row of its group (`Status::focus`).
    Focus(Option<u32>),
    /// Marks an object solid or hollow (the Objects panel's "Dolu").
    Solid { object: u32, solid: bool },
    /// An object's own width of the envelope in world units, or the mode's with none (the Objects panel's "Zarf w").
    GapWidth { object: u32, width: Option<f64> },
    /// One step: the poses of the objects that move, as they are (a script's, a test's).
    Poses(Vec<(u32, Pose)>),
    /// One step of the Motion panel's sliders: the pose they give the object (`motion::pose_of`).
    Slide { object: u32, sliders: Sliders },
    /// Moves the object along the circle of the source project's panel, a step every frame of the core, until `None`
    /// (`motion::Circle`).
    Play(Option<u32>),
    /// The update mode of the steps and the object changes from now on, in this world and the next ones.
    Mode(UpdateMode),
    /// The gap mode (`motion::Gap`) of this world and the next ones: a new scene is given it once it is loaded.
    Gap(Gap),
    /// A motion sequence of the core loaded as a new scene (`tetra::scenes::motion_scene`, `SEQUENCE_STEPS` steps): its
    /// objects in the rebuild mode, then its scene points in the panel's mode.
    Sequence(MotionKind),
    /// The loaded sequence goes to a step (0: every object at rest), or by some steps from where it is.
    SequenceTo(u32),
    SequenceBy(i32),
    /// Plays the sequence a step every frame of the core from where it is (from the start at its end) to its end;
    /// with `true` it stops at a step with an overlap event too. `None` stops it.
    PlaySequence(Option<bool>),
    /// The tet mesh camera (the Camera view panel). Its view is taken at the end of the core's frame if it follows.
    Camera(CameraAsk),
    /// Whether the view follows: it is taken again after every change of the mesh or of the camera.
    Live(bool),
    /// The view of the camera as it is, taken at the end of this frame of the core whether it follows or not.
    View,
    /// The GPU oracle's draw data of the camera's view (`oracle.rs`); the view is taken first if the last one is not
    /// of the mesh and the camera as they are.
    Compare,
    /// The arrays of the draw data that are filled from now on: those of the layers that are on.
    Fill(Fill),
    /// The mesh digest is put in the status.
    Digest,
    /// Panics on the core thread: the test of what a panic of the core does to the application.
    Panic,
}

impl Command {
    /// The command in a line, for the record of a panic (K12): as it is, a list of requests by its first ones.
    pub fn brief(&self) -> String {
        match self {
            Command::Requests(requests) => {
                let first: Vec<String> = requests.iter().take(4).map(Request::brief).collect();
                format!("Requests({}: {}{})", requests.len(), first.join(", "), if requests.len() > 4 { ", ..." } else { "" })
            }
            other => format!("{other:?}"),
        }
    }
}

/// What the panels show of the world, copied every time it changes.
#[derive(Clone, Debug, Default)]
pub struct Status {
    /// Commands carried out: the panels pace their requests by it.
    pub done: u64,
    /// What the core is working on now, if it is.
    pub busy: Option<&'static str>,
    pub playing: Option<u32>,
    pub objects: usize,
    /// The scene points processed and all of them; whether the Build panel plays; the last line of the operation log.
    pub built: usize,
    pub total: usize,
    pub building: bool,
    pub last_op: String,
    /// The number of the scene: a new world or a glb file opened gives a new one.
    pub scene_epoch: u64,
    /// The scene as the training data names one, a city or the general overlap scene, if it was loaded so, and whether
    /// its objects changed since (the AI view's line; T3.4e3).
    pub source: Option<(crate::labels::SceneSource, bool)>,
    /// The objects removed from the scene, those marked solid, and those with a width of their own (ascending).
    pub removed: Vec<u32>,
    pub solid: Vec<u32>,
    pub widths: Vec<(u32, f64)>,
    pub triangles: usize,
    /// The tets and the vertices of the mesh, of the cells' meshes summed in a scene of cells.
    pub tets: usize,
    pub vertices: usize,
    pub steps: u32,
    /// The cells of the scene: 1 for a single world.
    pub cells: usize,
    /// The object on the middle parcel of the loaded city.
    pub middle: Option<u32>,
    /// The half edge of the cube in world units, once the world has a mapping: the span of the translation sliders.
    pub half: Option<f64>,
    /// The lines of the object the Objects panel has selected, if it is a part of a glb group (`Command::Focus`): the
    /// list shows them under the group's row (T1.34b).
    pub focus: Vec<ListLine>,
    /// The result lines of the panels; whether the glb line tells of a refusal or of a file not read.
    pub scene: String,
    pub glb: String,
    pub glb_bad: bool,
    pub city: String,
    /// The Objects panel's result line and whether it tells of a refusal.
    pub object_line: String,
    pub object_bad: bool,
    /// The Audit panel's line and whether it found an error.
    pub audit_line: String,
    pub audit_bad: bool,
    /// The Statistics panel's numbers, whether they are of the mesh as it is, and the mesh's version.
    pub stats: Option<crate::stats::MeshStats>,
    pub stats_fresh: bool,
    pub mesh_version: u64,
    /// The Motion panel's result line and whether it tells of a refusal; its overlaps line and whether the step had
    /// overlap events.
    pub motion: String,
    pub motion_bad: bool,
    /// The gap mode the scene refused, while the panel's choice stays (T1.14c): shown under the choice until a mode is
    /// taken or a new scene comes.
    pub gap_refused: Option<String>,
    /// The Gap section's line: the mode and the objects with a gap when the mode was last given to the scene (chosen
    /// in the section, with the time it took, or after a load); empty when nothing was told of it.
    pub gap_line: String,
    pub overlaps: String,
    pub overlaps_event: bool,
    /// The loaded motion sequence, and its result line and whether it tells of a refusal.
    pub sequence: Option<SequenceStatus>,
    pub sequence_line: String,
    pub sequence_bad: bool,
    /// The line of the last view, or (`view_bad`) why there is none.
    pub view: String,
    pub view_bad: bool,
    /// Views taken so far.
    pub views: u64,
    /// The tet mesh camera as it is now, and whether its view follows the changes.
    pub camera: Option<CameraState>,
    pub live: bool,
    /// The mesh digest when it was last asked for (`Command::Digest`), and the objects that had a gap then.
    pub digest: Option<u64>,
    pub digest_gapped: Vec<u32>,
    /// Worlds built again after a panic.
    pub panics: u32,
    /// The scene before its tet mesh, while it is one (T1.38): what the button and the sections closed without the mesh
    /// tell of it.
    pub bare: Option<BareStatus>,
    /// The z-buffer camera's eye last told (`Command::Inside`) is inside an object of the scene before its mesh.
    pub inside: bool,
}

/// The scene before its tet mesh as the panels show it (T1.38; docs/mimari/agsiz-sahne.md "8."): its glb nodes, its
/// inputs (a node's parts, a city's objects) and those preparation refused, and the triangles of the objects kept.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BareStatus {
    pub nodes: usize,
    pub inputs: usize,
    pub refused: usize,
    pub triangles: usize,
    /// The envelope's warning (T1.38d): the Gap section's width while it is the envelope, and the open objects kept,
    /// those small beside it, and the width suggested (`bare::Envelope`).
    pub width: Option<f64>,
    pub envelope: crate::bare::Envelope,
}

/// A loaded motion sequence as the panel shows it: its name, the step it is at of its steps, and whether it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SequenceStatus {
    pub name: &'static str,
    pub at: u32,
    pub steps: u32,
    pub playing: bool,
}

/// The Objects panel's list (`objects::list`), and whether it is shown from its top: a new scene's is, a change's is
/// left where it was scrolled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectList {
    pub lines: Vec<ListLine>,
    pub from_top: bool,
}

/// Durations in milliseconds, gathered since the drawing thread last took them.
#[derive(Clone, Debug, Default)]
pub struct Samples {
    pub load: Vec<f64>,
    pub step: Vec<f64>,
    pub view: Vec<f64>,
    /// Filling the draw data.
    pub fill: Vec<f64>,
    /// The Statistics panel's pass over the mesh.
    pub stats: Vec<f64>,
}

/// What the drawing thread takes at the start of a frame: the newest draw data if there is any it has not seen.
#[derive(Default)]
pub struct Update {
    pub mesh: Option<MeshDraw>,
    pub view: Option<ViewDraw>,
    /// What the GPU oracle draws its two images from, when a comparison was asked for.
    pub oracle: Option<OracleDraw>,
    pub names: Option<Vec<String>>,
    /// The glb groups of the scene (`Session::groups`), sent with the names.
    pub groups: Option<Vec<NodeGroup>>,
    /// The Objects panel's list, when it was made again.
    pub list: Option<ObjectList>,
    /// The Audit panel's list of violations, when it was made again.
    pub audit: Option<Vec<ListLine>>,
    /// The sliders of every object's pose, when they changed: as the panel set them, or as a step of a sequence or a
    /// refused step left them.
    pub poses: Option<Vec<Sliders>>,
    /// A new scene: the log starts again with `log`.
    pub log_restart: bool,
    pub log: Vec<Entry>,
    pub samples: Samples,
    pub status: Status,
}

/// What the two threads share: the commands on their way to the core, and the core's latest results.
#[derive(Default)]
struct Slot {
    commands: VecDeque<Command>,
    /// The drawing thread has gone: the core thread ends.
    closed: bool,
    mesh: Option<MeshDraw>,
    view: Option<ViewDraw>,
    oracle: Option<OracleDraw>,
    names: Option<Vec<String>>,
    groups: Option<Vec<NodeGroup>>,
    list: Option<ObjectList>,
    audit: Option<Vec<ListLine>>,
    poses: Option<Vec<Sliders>>,
    log_restart: bool,
    log: Vec<Entry>,
    samples: Samples,
    status: Status,
}

#[derive(Default)]
struct Shared {
    slot: Mutex<Slot>,
    /// Wakes the core thread: a command came, or the draw data was taken.
    wake: Condvar,
}

impl Shared {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The drawing thread's handle of the core thread. Dropping it tells the thread to end, which it does after the
/// command it is carrying out; nothing waits for that, so a window closes at once while a long view is running.
pub struct Worker {
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
    /// Commands sent.
    pub sent: u64,
}

impl Worker {
    /// The core thread with the default number of view threads (`pool::default_threads`).
    pub fn spawn(fill: Fill) -> Self {
        Self::with_view_threads(fill, crate::pool::default_threads())
    }

    /// The core thread, whose camera views trace their wedges on `view_threads` threads, itself one of them.
    pub fn with_view_threads(fill: Fill, view_threads: usize) -> Self {
        let shared = Arc::new(Shared::default());
        let core = Arc::clone(&shared);
        let thread = std::thread::Builder::new().name("core".into()).spawn(move || run(core, fill, view_threads)).expect("the core thread starts");
        Self { shared, thread, sent: 0 }
    }

    pub fn send(&mut self, command: Command) {
        self.shared.slot().commands.push_back(command);
        self.sent += 1;
        self.shared.wake.notify_one();
    }

    /// Empties the slot: a lock held for a few moves.
    pub fn take(&self) -> Update {
        let mut slot = self.shared.slot();
        let update = Update {
            mesh: slot.mesh.take(),
            view: slot.view.take(),
            oracle: slot.oracle.take(),
            names: slot.names.take(),
            groups: slot.groups.take(),
            list: slot.list.take(),
            audit: slot.audit.take(),
            poses: slot.poses.take(),
            log_restart: std::mem::take(&mut slot.log_restart),
            log: std::mem::take(&mut slot.log),
            samples: std::mem::take(&mut slot.samples),
            status: slot.status.clone(),
        };
        drop(slot);
        if update.mesh.is_some() {
            // A playing core waits for its last draw data to be taken.
            self.shared.wake.notify_one();
        }
        update
    }

    /// Whether the core thread has ended (a panic that aborts takes the process with it instead).
    pub fn ended(&self) -> bool {
        self.thread.is_finished()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.slot().closed = true;
        self.shared.wake.notify_one();
    }
}

/// What the core plays, a step every frame of the core.
#[derive(Clone, Copy, Debug)]
enum Playing {
    /// An object along its circle, at a frame of it.
    Object { object: u32, circle: Circle, frame: u32 },
    /// The loaded sequence, to its end; whether it stops at a step with an overlap event.
    Sequence { stop_at_event: bool },
    /// The scene points, to the end.
    Build,
}

/// A loaded motion sequence and the step it is at.
struct Sequence {
    scene: MotionScene,
    at: u32,
}

/// What the core thread does next.
enum Next {
    Command(Command),
    /// A step of what plays.
    Play,
    /// The Statistics panel's numbers.
    Stats,
}

/// The state of the core thread.
struct Core {
    session: Session,
    /// The threads its views trace their wedges on (`pool.rs`).
    view_threads: usize,
    shared: Arc<Shared>,
    fill: Fill,
    city: Option<City>,
    /// The cells the next city is loaded into.
    cells: Cells,
    playing: Option<Playing>,
    /// The Motion section's update mode and the Gap section's mode, which every new world is given; the times of the last steps.
    mode: UpdateMode,
    gap: Gap,
    mean: Mean,
    /// The sliders of every object's pose (`Update::poses`), and whether they changed since the slot last had them.
    sliders: Vec<Sliders>,
    sliders_changed: bool,
    sequence: Option<Sequence>,
    /// The tet mesh camera, its eye held across the changes of the mesh; whether its view follows them; whether a
    /// view is owed at the end of this frame anyway (`Command::View`).
    camera: Option<Tracked>,
    live: bool,
    view_asked: bool,
    compare_asked: bool,
    /// The worlds built so far, and what the draw data in the slot was filled from.
    epoch: u64,
    drawn: Option<(u64, u64, u32, Fill)>,
    /// The cells' pieces of the draw data of a scene of cells (T1.15c): a cell that did not change is not filled again.
    kept: KeptPieces,
    /// What the last view was taken of (the world, its mesh, its step and the camera), and whether the window has a
    /// view to draw.
    viewed: Option<(u64, u64, u32, CameraState)>,
    shown: bool,
    names_of: Option<(u64, usize)>,
    /// The object the Objects panel has selected (`Command::Focus`).
    focus: Option<u32>,
    /// What the last audit was of (the world, its mesh and its step): a change of the mesh clears its line and list.
    audited: Option<(u64, u64, u32)>,
    /// Whether the Statistics panel is open, and what its numbers were taken of.
    stats_wanted: bool,
    stats_of: Option<(u64, u64, u32)>,
    /// What a frame of the label record needs of the scene, and what it was made of (the AI view's faces; T3.4e2).
    frame_scene: Option<((u64, u64, u32), crate::labels::Scene)>,
    /// The scene as the training data names it, with the world's steps and objects when it was loaded (T3.4e3).
    source: Option<(crate::labels::SceneSource, u32, usize)>,
    /// Whether new scenes open without their tet mesh (`Command::Meshless`), and the scene that did, until its mesh is
    /// built (T1.38).
    meshless: bool,
    bare: Option<Bare>,
    /// The mesh of the scene before its mesh is being built: the work's words are the button's.
    building_mesh: bool,
    /// The scenes so far: the panels' selections follow a new one (`Status::scene_epoch`). Building the mesh of a
    /// scene is no new scene, though its world is.
    scene: u64,
    status: Status,
}

fn run(shared: Arc<Shared>, fill: Fill, view_threads: usize) {
    let mut core = Core {
        session: Session::with_view_threads(1, view_threads),
        view_threads,
        shared: Arc::clone(&shared),
        fill,
        city: None,
        cells: Cells::SINGLE,
        playing: None,
        mode: UpdateMode::Local,
        gap: Gap::Off,
        mean: Mean::default(),
        sliders: Vec::new(),
        sliders_changed: false,
        sequence: None,
        camera: None,
        live: false,
        view_asked: false,
        compare_asked: false,
        epoch: 0,
        drawn: None,
        kept: KeptPieces::default(),
        viewed: None,
        shown: false,
        focus: None,
        names_of: None,
        audited: None,
        stats_wanted: false,
        stats_of: None,
        frame_scene: None,
        source: None,
        meshless: false,
        bare: None,
        building_mesh: false,
        scene: 0,
        status: Status { audit_line: crate::stats::NOT_AUDITED.get().into(), cells: 1, ..Status::default() },
    };
    core.refresh();
    loop {
        // Idle, the thread sleeps until a command comes. Playing, it goes on, but not ahead of the drawing thread: it
        // sleeps while its last draw data is still in the slot.
        // The Statistics panel's numbers wait until the mesh has been still for `STATS_QUIET`: only then does the thread
        // wait with a time limit (a short one would be rounded up to the timer's step on Windows).
        let next = {
            let mut slot = shared.slot();
            loop {
                if let Some(command) = slot.commands.pop_front() {
                    break Next::Command(command);
                }
                if slot.closed {
                    return;
                }
                if core.playing.is_some() && slot.mesh.is_none() {
                    break Next::Play;
                }
                if core.stats_due() {
                    let (back, waited) = shared.wake.wait_timeout(slot, STATS_QUIET).unwrap_or_else(|e| e.into_inner());
                    slot = back;
                    if waited.timed_out() && slot.commands.is_empty() && !slot.closed {
                        break Next::Stats;
                    }
                    continue;
                }
                slot = shared.wake.wait(slot).unwrap_or_else(|e| e.into_inner());
            }
        };
        let work = AssertUnwindSafe(|| match next {
            Next::Command(command) => core.turn(Some(command)),
            Next::Play => core.turn(None),
            Next::Stats => core.stats(),
        });
        if let Err(panic) = catch_unwind(work) {
            let message = panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default();
            core.recover(&message);
        }
    }
}

impl Core {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.shared.slot()
    }

    fn log(&self, tone: Tone, text: String) {
        self.slot().log.push(Entry::new(tone, text));
    }

    /// A new scene: the log starts again.
    fn restart_log(&self) {
        let mut slot = self.slot();
        slot.log.clear();
        slot.log_restart = true;
    }

    /// A new scene has come (a new world, or a glb file opened in this one): its objects are new, nothing plays, the
    /// Motion panel's lines are empty, and the world takes the panel's update mode.
    fn new_world(&mut self) {
        (self.epoch, self.scene) = (self.epoch + 1, self.scene + 1);
        (self.city, self.playing, self.sequence, self.source, self.bare) = (None, None, None, None, None);
        (self.status.sequence_line, self.status.sequence_bad) = (String::new(), false);
        (self.sliders, self.sliders_changed) = (Vec::new(), true);
        (self.status.motion, self.status.motion_bad, self.status.overlaps, self.status.overlaps_event) = (String::new(), false, String::new(), false);
        (self.status.gap_refused, self.status.gap_line, self.status.inside) = (None, String::new(), false);
        (self.status.object_line, self.status.object_bad) = (t!("No change.", "Değişiklik yok.").into(), false);
        self.show_list(Vec::new(), true);
        let _ = self.session.handle(Request::SetMode(self.mode));
    }

    /// The Objects panel's list from now on.
    fn show_list(&self, lines: Vec<ListLine>, from_top: bool) {
        self.slot().list = Some(ObjectList { lines, from_top });
    }

    fn busy(&mut self, what: Option<&'static str>) {
        // Building the mesh, the loads it makes are the button's work.
        let what = if self.building_mesh { what.map(|_| t!("building the tet mesh", "tet ağı kuruluyor")) } else { what };
        self.status.busy = what;
        self.slot().status.busy = what;
    }

    /// One frame of the core: the commands that wait, in order, or a step of the played object; then the draw data
    /// and the view, if the mesh changed.
    fn turn(&mut self, first: Option<Command>) {
        match first {
            Some(first) => {
                self.command(first);
                loop {
                    let next = self.slot().commands.pop_front();
                    match next {
                        Some(next) => self.command(next),
                        None => break,
                    }
                }
            }
            None => self.play(),
        }
        self.refresh();
    }

    fn command(&mut self, command: Command) {
        // Counted when it is taken up: the drawing thread sees the count only after the turn.
        self.status.done += 1;
        crate::record::command(command.brief());
        match command {
            Command::Requests(requests) if !matches!(requests.first(), Some(Request::NewWorld { .. })) && self.meshless_refuses(t!("Requests", "İstekler")) => {}
            Command::Requests(requests) => {
                self.busy(Some(t!("handling the requests", "istekler işleniyor")));
                let mut renewed = false;
                for request in requests {
                    let new = matches!(request, Request::NewWorld { .. });
                    if let Err(e) = self.session.handle(request) {
                        self.log(Tone::Refused, tf!("refused: {e}", "ret: {e}"));
                    }
                    if new {
                        self.new_world();
                        renewed = true;
                    }
                }
                if renewed {
                    self.apply_gap(false);
                }
            }
            Command::Cells(cells) => self.cells = cells,
            Command::City(city) if self.meshless => {
                let started = Instant::now();
                self.open_bare(Load::City(city), Batch { label: String::new(), parts: Parts { inputs: city_objects(&city, Up::Y), ..Parts::default() } }, started);
            }
            Command::City(city) => self.load_city(city),
            Command::Scene { .. } if self.meshless_refuses(t!("Point scene", "Nokta sahnesi")) => {}
            Command::Scene { kind, size, extra } => {
                self.busy(Some(t!("building the scene", "sahne kuruluyor")));
                let t = Instant::now();
                self.status.scene = match self.session.handle(Request::PointScene { kind, size, extra }) {
                    Ok(Done::Points(n)) => tf!("{n} points; {:.0} ms", "{n} nokta; {:.0} ms", ms(t)),
                    Ok(_) => String::new(),
                    Err(e) => e.to_string(),
                };
            }
            Command::OpenGlb(path) => {
                self.busy(Some(t!("loading the glb", "glb yükleniyor")));
                let started = Instant::now();
                let (label, read) = (file_label(&path), read_glb(&path).map(|glb| glb.parts()));
                match read {
                    Ok(parts) if self.meshless => self.open_bare(Load::Glb { label: label.clone(), unread: None }, Batch { label, parts }, started),
                    Err(e) if self.meshless => self.open_bare(Load::Glb { label: label.clone(), unread: Some(e) }, Batch { label, parts: Parts::default() }, started),
                    read => self.open_glb(&label, read),
                }
            }
            Command::Clutter { bodies, concave, seed } if self.meshless => {
                let started = Instant::now();
                let concave = concave.min(bodies);
                let inputs = tetra::scenes::clutter_scene_with(&crate::labels::training_clutter(bodies, seed), concave);
                self.open_bare(Load::Clutter { bodies, concave, seed }, Batch { label: String::new(), parts: Parts { inputs, ..Parts::default() } }, started);
            }
            Command::Clutter { bodies, concave, seed } => self.load_clutter(bodies, concave.min(bodies), seed),
            Command::Meshless(on) => self.meshless = on,
            Command::Inside(at) => self.status.inside = self.bare.as_ref().zip(at).is_some_and(|(bare, at)| bare.inside(at)),
            Command::BuildMesh => self.build_mesh(),
            Command::Build(_) if self.meshless_refuses(t!("Build", "Kurma")) => {}
            Command::Build(ask) => self.build(ask),
            Command::Stats(open) => self.stats_wanted = open,
            Command::Audit(_) if self.meshless_refuses(t!("Audit", "Denetim")) => {}
            Command::Audit(level) => {
                self.busy(Some(t!("auditing the mesh", "ağ denetleniyor")));
                // A scene of cells audits every cell's mesh (T1.7c2).
                let (line, bad, lines) = match self.session.sectors() {
                    Some(cells) => crate::stats::cells_audit_words(level, &cells.worlds().iter().map(|w| tetra::audit::audit(w.mesh(), level)).collect::<Vec<_>>()),
                    None => crate::stats::audit_words(level, &tetra::audit::audit(self.session.world().mesh(), level)),
                };
                self.audited = Some(self.now());
                (self.status.audit_line, self.status.audit_bad) = (line, bad);
                self.slot().audit = Some(lines);
            }
            Command::AddGlb(path) => self.add_glb(&path),
            Command::RemoveObject(_) | Command::Solid { .. } | Command::GapWidth { .. } if self.meshless_refuses(t!("Objects", "Nesneler")) => {}
            Command::RemoveObject(object) => self.remove_object(object),
            Command::Focus(object) => self.focus = object,
            Command::Solid { object, solid } => {
                let text = if solid { t!("solid", "dolu") } else { t!("hollow", "içi boş") };
                self.mark(object, Request::SetSolid { objects: vec![object], solid }, text.into());
            }
            Command::GapWidth { object, width } => {
                // As the source project's panel writes a width: in Turkish with a decimal comma.
                let text = width.map_or(t!("the mode's w", "w kipinki").into(), |w| format!("w = {}", crate::lang::decimal(w)));
                self.mark(object, Request::SetGapWidth { object, width }, text);
            }
            Command::Poses(_) | Command::Slide { .. } | Command::Play(_) if self.meshless_refuses(t!("Motion", "Hareket")) => {}
            Command::Poses(poses) => {
                if self.step(&poses, None) {
                    for (object, pose) in poses {
                        self.set_sliders(object, sliders_of(&pose));
                    }
                }
            }
            Command::Slide { object, sliders } => {
                self.slide(object, sliders);
            }
            Command::Play(object) => {
                let sliders = |o: u32| self.sliders.get(o as usize).copied().unwrap_or(REST);
                let circle = match self.session.sectors() {
                    Some(cells) => object.filter(|&o| (o as usize) < cells.ledger().objects().len()).map(|o| (o, Circle::around(cells.scene(), cells.centre(o), sliders(o)))),
                    None => object.and_then(|o| Some((o, Circle::new(self.session.world(), o, sliders(o))?))),
                };
                self.playing = circle.map(|(object, circle)| Playing::Object { object, circle, frame: 0 });
            }
            Command::Sequence(kind) => self.load_sequence(kind),
            Command::SequenceTo(k) => {
                self.stop_sequence();
                self.sequence_to(k as i64);
            }
            Command::SequenceBy(by) => {
                self.stop_sequence();
                if let Some(at) = self.sequence.as_ref().map(|s| s.at) {
                    self.sequence_to(at as i64 + by as i64);
                }
            }
            Command::PlaySequence(None) => self.stop_sequence(),
            Command::PlaySequence(Some(stop_at_event)) => {
                let Some(sequence) = &self.sequence else { return };
                // At its end it starts again from the start.
                if sequence.at as usize >= sequence.scene.steps.len() && !matches!(self.playing, Some(Playing::Sequence { .. })) {
                    self.sequence_to(0);
                }
                self.playing = Some(Playing::Sequence { stop_at_event });
            }
            // Without the mesh the mode waits for it: the button's load takes it before the objects (K54).
            Command::Gap(gap) if self.bare.is_some() => {
                self.gap = gap;
                self.status.gap_refused = None;
                self.status.gap_line = tf!("{}; applied once the tet mesh is built", "{}; tet ağı kurulunca uygulanır", gap.name());
                self.log(Tone::Notice, tf!("Intersection gap: {}; applied once the tet mesh is built", "Kesişim yarığı: {}; tet ağı kurulunca uygulanır", gap.name()));
                if let Some(caution) = self.envelope_caution() {
                    self.slot().log.push(caution);
                }
            }
            Command::Gap(gap) => {
                self.gap = gap;
                self.apply_gap(true);
            }
            Command::Mode(mode) => {
                self.mode = mode;
                let _ = self.session.handle(Request::SetMode(mode));
                self.mean.clear();
                let text = tf!("Update mode: {}", "Güncelleme kipi: {}", mode_name(mode));
                (self.status.motion, self.status.motion_bad) = (format!("{text}."), false);
                self.log(Tone::Notice, text);
            }
            // Without the mesh there is no tet mesh camera: the panels' camera waits for the mesh as it was.
            Command::Camera(_) | Command::View | Command::Compare if self.bare.is_some() => {}
            Command::Camera(ask) => match Tracked::new(eye_scene(&self.session), self.city.as_ref(), self.epoch, ask, self.camera.as_ref()) {
                Ok(camera) => self.camera = Some(camera),
                // The camera stays as it was. The line tells why until the next view; the log keeps it.
                Err(why) => {
                    self.log(Tone::Caution, tf!("Camera view: {why}", "Kamera görüşü: {why}"));
                    (self.status.view, self.status.view_bad) = (why, true);
                }
            },
            Command::Live(live) => self.live = live,
            Command::View => self.view_asked = true,
            Command::Compare => self.compare_asked = true,
            // The AI view turned on takes a view: its exact view needs the faces the view sees (T3.4e2).
            Command::Fill(fill) => {
                self.view_asked |= fill.model && !self.fill.model && self.viewed.is_some();
                self.fill = fill;
            }
            Command::Digest => match self.session.sectors() {
                // A scene of cells: the digest of the cells' digests.
                Some(cells) => (self.status.digest, self.status.digest_gapped) = (Some(cells.digest()), cells.ledger().gapped().to_vec()),
                None => {
                    let world = self.session.world();
                    (self.status.digest, self.status.digest_gapped) = (Some(world.mesh().digest()), world.gapped());
                }
            },
            Command::Panic => panic!("the panic asked for by the panels"),
        }
    }

    /// One step of the world, timed: the Motion panel's result line and overlaps line, and the log; a step of the
    /// sequence (`of_sequence`, the sequence's step) its line too. Whether it was applied.
    fn step(&mut self, poses: &[(u32, Pose)], of_sequence: Option<u32>) -> bool {
        let t = Instant::now();
        let done = self.session.handle(Request::SetPoses(poses.to_vec()));
        let took = ms(t);
        if self.session.sectors().is_some() {
            return self.cells_step(done, took);
        }
        let world = self.session.world();
        let at = world.report().map_or("?".to_string(), |r| r.step.to_string());
        match (done, world.report()) {
            (Ok(_), Some(report)) => {
                let mean = self.mean.add(took);
                let rest = format!("{} · {took:.1} ms{mean}{}{}", path_name(report.path()), out_text(world, report), gap_text(world, &world.gapped(), self.gap));
                let line = tf!("Step {at} · {rest}", "Adım {at} · {rest}");
                let (overlaps, event) = overlaps_line(world, report);
                let label = of_sequence.map_or(tf!("Step {at}", "Adım {at}"), |k| tf!("Sequence step {k}", "Dizi adımı {k}"));
                let entries = step_entries(world, &label, report);
                if let Some(k) = of_sequence {
                    (self.status.sequence_line, self.status.sequence_bad) = (tf!("Step {k} · {rest}", "Adım {k} · {rest}"), false);
                }
                let mut slot = self.slot();
                slot.samples.step.push(took);
                slot.log.extend(entries);
                drop(slot);
                (self.status.motion, self.status.motion_bad, self.status.overlaps, self.status.overlaps_event) = (line, false, overlaps, event);
                true
            }
            (done, _) => {
                let e = done.err().map_or_else(|| "?".to_string(), |e| e.to_string());
                let rule = e.split(':').next().unwrap_or("").to_string();
                match of_sequence {
                    Some(k) => {
                        self.log(Tone::Refused, tf!("Sequence step {k} · refused; the mesh did not change. {e}", "Dizi adımı {k} · ret, ağ değişmedi. {e}"));
                        (self.status.sequence_line, self.status.sequence_bad) = (tf!("Step {k}: refused ({took:.1} ms): {rule}", "Adım {k}: ret ({took:.1} ms): {rule}"), true);
                    }
                    None => {
                        self.log(Tone::Refused, tf!("Step {at} · refused; the mesh did not change. {e}", "Adım {at} · ret, ağ değişmedi. {e}"));
                        (self.status.motion, self.status.motion_bad) = (tf!("Refused ({took:.1} ms): {rule}", "Ret ({took:.1} ms): {rule}"), true);
                    }
                }
                false
            }
        }
    }

    /// A step of a scene of cells (T1.7a; a scene of cells has no sequence): the Motion panel's result line tells the
    /// step, the farthest of the cells' paths, the time with the mean, the objects out of the mesh, the cells that
    /// worked and the transfers; its overlaps line and the log have the joined overlaps and events. Whether it was
    /// applied.
    fn cells_step(&mut self, done: Result<Done, MeshError>, took: f64) -> bool {
        let cells = self.session.sectors().expect("a scene of cells");
        let ledger = cells.ledger();
        match done {
            Ok(_) => {
                let carried = cells.carried();
                let at = ledger.steps();
                let mean = self.mean.add(took);
                let path = cells_path(carried.paths.iter().flatten().copied());
                let gapped = gap_text(ledger, ledger.gapped(), self.gap);
                let line = tf!(
                    "Step {at} · {path} · {took:.1} ms{mean}{}{gapped}{}",
                    "Adım {at} · {path} · {took:.1} ms{mean}{}{gapped}{}",
                    unmeshed_text(ledger, ledger.unmeshed()),
                    cells_text(cells)
                );
                let (overlaps, event) = overlaps_words(ledger, ledger.overlaps(), &carried.events);
                let entries = cells_entries(cells, &tf!("Step {at}", "Adım {at}"), &carried.events);
                let mut slot = self.slot();
                slot.samples.step.push(took);
                slot.log.extend(entries);
                drop(slot);
                (self.status.motion, self.status.motion_bad, self.status.overlaps, self.status.overlaps_event) = (line, false, overlaps, event);
                true
            }
            Err(e) => {
                let at = ledger.steps() + 1;
                self.log(Tone::Refused, tf!("Step {at} · refused; the mesh did not change. {e}", "Adım {at} · ret, ağ değişmedi. {e}"));
                (self.status.motion, self.status.motion_bad) = (tf!("Refused ({took:.1} ms): {}", "Ret ({took:.1} ms): {}", e.rule), true);
                false
            }
        }
    }

    /// The names of the objects, by id.
    fn names(&self) -> Vec<String> {
        if let Some(bare) = &self.bare {
            return bare.names();
        }
        let objects = self.session.sectors().map_or(self.session.world().objects(), |cells| cells.ledger().objects());
        objects.iter().map(|o| o.name.clone()).collect()
    }

    /// An object's name, in the world or in the ledger of a scene of cells.
    fn object_name(&self, object: u32) -> String {
        match self.session.sectors() {
            Some(cells) => object_name(cells.ledger(), object).to_string(),
            None => object_name(self.session.world(), object).to_string(),
        }
    }

    /// The lines of the object the Objects panel has selected, in its glb group (`Status::focus`); none for an object of
    /// no group, or one removed.
    fn focus_lines(&self) -> Vec<ListLine> {
        if let Some(bare) = &self.bare {
            let Some((object, group)) = self.focus.filter(|&o| (o as usize) < bare.len()).and_then(|o| Some((o, bare.group_of(o)?))) else { return Vec::new() };
            return bare_object_lines(bare, object).into_iter().map(|l| l.in_group(group)).collect();
        }
        let Some((object, group)) = self.focus.and_then(|o| Some((o, self.session.group_of(o)?))) else { return Vec::new() };
        let lines = match self.session.sectors() {
            Some(cells) => crate::objects::cell_object_lines(cells, object),
            None if (object as usize) < self.session.world().objects().len() && !self.session.world().is_removed(object) => crate::objects::object_lines(self.session.world(), object),
            None => Vec::new(),
        };
        lines.into_iter().map(|l| l.in_group(group)).collect()
    }

    /// The Objects panel's list (`objects::list`; in a scene of cells `objects::cell_list`).
    fn object_list(&self, extra: Vec<ListLine>, placed: Option<&[u32]>) -> Vec<ListLine> {
        match self.session.sectors() {
            Some(cells) => cell_list(cells, self.session.groups(), extra, placed),
            None => list(self.session.world(), self.session.groups(), extra, placed),
        }
    }

    /// The sliders of an object's pose; the panel gets them with the next update.
    fn set_sliders(&mut self, object: u32, sliders: Sliders) {
        if let Some(s) = self.sliders.get_mut(object as usize) {
            *s = sliders;
        }
        self.sliders_changed = true;
    }

    /// A step with the pose the sliders give an object. A refused one leaves the sliders at the pose that stands: the
    /// panel gets them back.
    fn slide(&mut self, object: u32, sliders: Sliders) -> bool {
        let applied = self.step(&[(object, pose_of(&sliders))], None);
        if applied {
            self.set_sliders(object, sliders);
        } else {
            self.sliders_changed = true;
        }
        applied
    }

    /// The next step of what plays: an object goes `PLAY_TURN` degrees further along its circle (a refused step stops
    /// it), or the sequence goes to its next step (its end stops it, and so does an overlap event if asked).
    fn play(&mut self) {
        crate::record::played();
        match self.playing {
            Some(Playing::Object { object, circle, frame }) => {
                self.playing = Some(Playing::Object { object, circle, frame: frame + 1 });
                if !self.slide(object, circle.at(frame + 1)) {
                    self.playing = None;
                }
            }
            Some(Playing::Build) => {
                self.build_request(Request::Advance(PLAY_POINTS));
                let world = self.session.world();
                if world.built() >= world.scene_len() {
                    self.playing = None;
                }
            }
            Some(Playing::Sequence { stop_at_event }) => {
                let Some(at) = self.sequence.as_ref().map(|s| s.at) else { return self.playing = None };
                let events = self.sequence_to(at as i64 + 1);
                let end = self.sequence.as_ref().is_none_or(|s| s.at as usize >= s.scene.steps.len());
                if end || (events && stop_at_event) {
                    self.playing = None;
                }
            }
            None => {}
        }
    }

    /// The gap mode and the objects that have a gap now: the words of the Gap section's line, of the result line and
    /// of the log.
    fn gap_state(&self) -> String {
        let world = self.session.world();
        match self.session.sectors() {
            Some(cells) => format!("{}{}", self.gap.name(), gap_text(cells.ledger(), cells.ledger().gapped(), self.gap)),
            None => format!("{}{}", self.gap.name(), gap_text(world, &world.gapped(), self.gap)),
        }
    }

    /// Gives the world the panel's gap mode (`World::set_gap_mode`): every object is looked at again, the mesh and the
    /// surfaces are drawn anew and the camera's eye is followed by its key. A choice (`chosen`) is told in the Gap
    /// section's line, the result line, the overlaps line and the log; a new scene is given the mode once it is loaded (as
    /// tools/test/fixtures/yarik.txt was written) and tells only of a mode that is on. A city takes the mode before its
    /// objects (B-11, T1.29): then the core changes nothing here and the log tells of the mode. A glb file opened takes
    /// it before its objects too and does not come here (`open_glb`).
    fn apply_gap(&mut self, chosen: bool) {
        if !chosen && self.gap == Gap::Off {
            return;
        }
        let (level, width) = self.gap.mode();
        let t = Instant::now();
        let done = self.session.handle(Request::SetGap { level, width });
        let took = ms(t);
        self.mean.clear();
        let world = self.session.world();
        let state = self.gap_state();
        let text = tf!("Intersection gap: {state}", "Kesişim yarığı: {state}");
        match done {
            Ok(_) => {
                self.status.gap_refused = None;
                self.status.gap_line = if chosen { format!("{state} · {took:.1} ms") } else { state };
                if chosen {
                    (self.status.motion, self.status.motion_bad) = (format!("{text} · {took:.1} ms"), false);
                    if let Some(cells) = self.session.sectors() {
                        let ledger = cells.ledger();
                        let overlaps = ledger.overlaps();
                        self.status.overlaps = if overlaps.is_empty() {
                            t!("No overlap", "Örtüşme yok").into()
                        } else {
                            tf!("Overlaps: {}", "Örtüşmeler: {}", overlaps.iter().map(|o| overlap_text(ledger, o)).collect::<Vec<_>>().join(", "))
                        };
                        self.status.overlaps_event = false;
                    } else if world.report().is_some() {
                        let overlaps = world.overlaps();
                        self.status.overlaps = if overlaps.is_empty() {
                            t!("No overlap", "Örtüşme yok").into()
                        } else {
                            tf!("Overlaps: {}", "Örtüşmeler: {}", overlaps.iter().map(|o| overlap_text(world, o)).collect::<Vec<_>>().join(", "))
                        };
                        self.status.overlaps_event = false;
                    }
                }
                self.log(Tone::Notice, text);
            }
            Err(e) => {
                (self.status.motion, self.status.motion_bad) = (tf!("Intersection gap: {}: refused: {}", "Kesişim yarığı: {}: ret: {}", self.gap.name(), e.rule), true);
                self.status.gap_refused = Some(tf!(
                    "The chosen gap was not built in this scene ({}); the mesh is as the gap before it left it.",
                    "Seçilen yarık bu sahnede kurulmadı ({}); ağ yarığın önceki hâlindedir.",
                    e.rule
                ));
                self.log(Tone::Refused, tf!("Intersection gap: {} could not be built; the mesh did not change. {e}", "Kesişim yarığı: {} kurulamadı, ağ değişmedi. {e}", self.gap.name()));
            }
        }
    }

    /// Opens a glb file as a new scene with its mesh (kaynak:web/js/panels.js `loadGlb`; the mesh's button opens a
    /// file's so): the objects go, the file's are loaded in one call on the cube in the rebuild mode with the world's
    /// scene points after them, then the panel's mode comes back. A file that is not read (`read` tells why) leaves the
    /// scene empty. Each node is split into its parts, the objects (K102). The result line counts the nodes, the objects,
    /// the accepted and the refused ones and the turned parts; the log starts again with the load, the refusals (a few,
    /// then counted by their rule), the turned parts, the surfaces' warnings and the reader's.
    fn open_glb(&mut self, label: &str, read: Result<Parts, String>) {
        self.busy(Some(t!("loading the glb", "glb yükleniyor")));
        let t = Instant::now();
        let _ = self.session.handle(Request::ClearObjects);
        let (mut entries, mut extra) = (Vec::new(), Vec::new());
        // The world keeps its gap mode; the empty world that a scene of cells leaves takes the panel's here, before the
        // objects (B-11, T1.29). The same mode changes nothing.
        let (level, width) = self.gap.mode();
        if let Err(e) = self.session.handle(Request::SetGap { level, width }) {
            entries.push(Entry::new(Tone::Refused, tf!("Intersection gap: {} could not be built; the mesh did not change. {e}", "Kesişim yarığı: {} kurulamadı, ağ değişmedi. {e}", self.gap.name())));
        }
        let line = match read {
            Err(e) => {
                entries.push(Entry::new(Tone::Refused, tf!("{label}: could not be read: {e}", "{label}: okunamadı: {e}")));
                (tf!("{label}: could not be read: {e}", "{label}: okunamadı: {e}"), true)
            }
            Ok(parts) => {
                let names: Vec<String> = parts.inputs.iter().map(|o| o.name.clone()).collect();
                let warnings = parts.warnings.clone();
                let groups: Vec<(String, usize)> = parts.groups.iter().map(|g| (g.name.clone(), g.turned())).collect();
                let _ = self.session.handle(Request::SetMode(UpdateMode::Rebuild));
                let refused = match self.session.add_glb(parts) {
                    Ok(Done::Objects { refused, .. }) => refused,
                    _ => Vec::new(),
                };
                let _ = self.session.handle(Request::SetMode(self.mode));
                let load = ms(t);
                self.slot().samples.load.push(load);
                let turned = groups.iter().map(|g| g.1).sum();
                let unmeshed = self.session.world().unmeshed().len();
                let summary = tf!("{}; placement {load:.0} ms", "{}; yerleşme {load:.0} ms", load_text(groups.len(), names.len(), refused.len(), turned, unmeshed));
                entries.push(Entry::new(Tone::Notice, tf!("{label} loaded: {summary}", "{label} yüklendi: {summary}")));
                let refused_any = !refused.is_empty();
                let refused = refusal_lines(&names, &refused);
                entries.extend(refused.iter().map(|r| Entry::new(Tone::Refused, r.clone())));
                entries.extend(turned_cautions(groups.iter().map(|(name, turned)| (name.as_str(), *turned))));
                let world = self.session.world();
                entries.extend(unmeshed_entries(world));
                entries.extend(cautions(world, live(world)));
                entries.extend(warnings.iter().map(|w| Entry::new(Tone::Caution, format!("{label}: {w}"))));
                // The list has the refusals and the reader's warnings after the objects.
                extra.extend(refused.iter().map(|r| ListLine::new(r.clone(), Look::Refused)));
                extra.extend(warnings.iter().map(|w| ListLine::new(tf!("warning: {w}", "uyarı: {w}"), Look::Caution)));
                (format!("{label}: {summary}"), refused_any)
            }
        };
        self.new_world();
        // The world kept its gap mode through the load: the Gap section's line tells it while there is one to tell.
        let state = self.gap_state();
        if state != Gap::Off.name() {
            self.status.gap_line = state;
        }
        ((self.status.glb, self.status.glb_bad), self.status.city) = (line, String::new());
        let world = self.session.world();
        self.status.motion = if live(world).next().is_none() {
            t!("No objects.", "Nesne yok.").into()
        } else {
            tf!("Step {}; the objects at rest.", "Adım {}; nesneler dinlenme pozunda.", world.steps())
        };
        self.show_list(list(world, self.session.groups(), extra, None), true);
        self.restart_log();
        self.slot().log.extend(entries);
    }

    /// A city loaded as a new scene, with its mesh (the City panel; the mesh's button builds a city's so): into the cells
    /// chosen last, with the Gap section's mode before its objects (B-11, T1.29).
    fn load_city(&mut self, city: City) {
        self.busy(Some(t!("loading the city", "şehir yükleniyor")));
        let t = Instant::now();
        let (mut line, mut objects, mut refusals) = (String::new(), 0, Vec::new());
        // The panel's gap mode comes before the objects, as the measurements load a city (B-11, T1.29): the
        // shells are built once, with the objects. In the source project's viewer the world keeps its mode.
        let requests = setup_requests(&city, Up::Y, self.cells, self.gap);
        let names: Vec<String> = requests.iter().flat_map(|r| match r {
            Request::AddObjects(objects) => objects.iter().map(|o| o.name.clone()).collect(),
            _ => Vec::new(),
        }).collect();
        // The city is loaded by the local mode's path whatever the panel's mode, as in the source project's
        // viewer: an empty world is not rebuilt. The panel's mode comes after. A refused gap mode is told
        // after the load, by `apply_gap`.
        for request in requests {
            let gap = matches!(request, Request::SetGap { .. });
            match self.session.handle(request) {
                Ok(Done::Objects { accepted, refused }) => {
                    objects = accepted.len() + refused.len();
                    line = tf!("{objects} objects: {} accepted, {} refused", "{objects} nesne: {} kabul, {} ret", accepted.len(), refused.len());
                    refusals = refused;
                }
                Ok(_) => {}
                Err(_) if gap => {}
                Err(e) => line = e.to_string(),
            }
        }
        let load = ms(t);
        self.new_world();
        self.city = Some(city);
        self.source = Some((crate::labels::SceneSource::City(city), self.now().2, self.object_count()));
        self.slot().samples.load.push(load);
        // A scene of cells tells how many hold it and how many objects more than one does.
        let split = self.session.sectors().map_or(String::new(), |cells| tf!("; {} cells, {} objects in more than one cell", "; {} hücre, {} nesne birden çok hücrede", cells.cells(), cells.held_twice()));
        self.status.city = format!("{line}{split}; {load:.0} ms");
        // The log tells the size of the mesh too, so a large city's cost is seen whole (T1.31).
        let (triangles, tets) = match self.session.sectors() {
            Some(cells) => (cells.ledger().objects().iter().map(|o| o.triangles.len()).sum::<usize>(), cells.tets()),
            None => (self.session.world().objects().iter().map(|o| o.triangles.len()).sum(), self.session.world().mesh().tet_count()),
        };
        (self.status.glb, self.status.glb_bad) = (String::new(), false);
        self.status.motion = t!("Step 0; the objects at rest.", "Adım 0; nesneler dinlenme pozunda.").into();
        self.restart_log();
        let layout = crate::session::layout_name(city.layout);
        self.log(
            Tone::Notice,
            tf!(
                "City ({layout}, {} boxes, seed {}) loaded: {line}; placement {load:.0} ms{split}; {triangles} triangles, {tets} tets",
                "Şehir ({layout}, {} kutu, tohum {}) yüklendi: {line}; yerleşme {load:.0} ms{split}; {triangles} üçgen, {tets} tet",
                city.objects,
                city.seed
            ),
        );
        // A scene's refusals in the log, at most a few; the rest are counted. The list has them all.
        let refusals: Vec<String> = refusals.iter().map(|(k, e)| tf!("{}: refused: {e}", "{}: reddedildi: {e}", names[*k])).collect();
        for r in refusals.iter().take(LOG_FEW) {
            self.log(Tone::Refused, r.clone());
        }
        if refusals.len() > LOG_FEW {
            self.log(Tone::Refused, tf!("{} more refused", "{} ret daha var", refusals.len() - LOG_FEW));
        }
        self.show_list(self.object_list(refusals.into_iter().map(|r| ListLine::new(r, Look::Refused)).collect(), None), true);
        // The mode is the scene's already: the core changes nothing, the log tells of it (or of its refusal).
        self.apply_gap(false);
        // A view of a city this large is asked for by the box: the one exception to the options being the
        // user's that the source project's viewer makes here.
        if objects > CITY_LIVE_VIEW && self.live {
            self.live = false;
            self.drop_view(
                tf!(
                    "View not taken: continuous refresh was turned off in a city of {objects} objects; it is taken once the box is checked.",
                    "Görüş hesaplanmadı: {objects} nesneli şehirde sürekli yenileme kapatıldı; kutuyu işaretleyince hesaplanır."
                ),
                false,
            );
            self.log(
                Tone::Notice,
                tf!(
                    "Camera view: \"Refresh the Visibility Continuously\" turned off; in a city of {objects} objects a view is over the core frame's budget. Once the box is checked the view is taken.",
                    "Kamera görüşü: \"Görünürlüğü sürekli yenile\" kapatıldı; {objects} nesneli şehirde bir görüş çekirdek karesinin bütçesini aşar. Kutu işaretlenince görüş hesaplanır."
                ),
            );
        }
    }

    /// The objects of the scene, removed ones too: the world's, or the cells' ledger's.
    fn object_count(&self) -> usize {
        self.session.sectors().map_or_else(|| self.session.world().objects().len(), |cells| cells.ledger().objects().len())
    }

    /// The general overlap scene of the training data as a new scene (yapay-zeka-gorusu.md "7."; T3.4e3): its objects
    /// loaded by the training data's requests (`measure::objects_requests`) with the Gap section's mode, which the
    /// load does not change; the panel's update mode after. `concave` of its small bodies are concave (T3.4j, K96;
    /// with none it is the scene of the first training data, bit for bit). The Scene panel's line and the log tell the
    /// load.
    fn load_clutter(&mut self, bodies: u32, concave: u32, seed: u64) {
        self.busy(Some(t!("building the mixed bodies", "karışık cisimler kuruluyor")));
        let t = Instant::now();
        let objects = tetra::scenes::clutter_scene_with(&crate::labels::training_clutter(bodies, seed), concave);
        let names: Vec<String> = objects.iter().map(|o| o.name.clone()).collect();
        let (mut refused, mut gap_refused) = (Vec::new(), None);
        for request in crate::measure::objects_requests(seed, objects, self.gap) {
            let gap = matches!(request, Request::SetGap { .. });
            match self.session.handle(request) {
                Ok(Done::Objects { refused: r, .. }) => refused = r,
                Err(e) if gap => gap_refused = Some(e),
                _ => {}
            }
        }
        let load = ms(t);
        self.new_world();
        self.source = Some((crate::labels::SceneSource::Clutter { bodies, concave, seed }, self.now().2, self.object_count()));
        self.slot().samples.load.push(load);
        let summary = tf!("{} objects, {} accepted, {} refused; placement {load:.0} ms", "{} nesne, {} kabul, {} ret; yerleşme {load:.0} ms", names.len(), names.len() - refused.len(), refused.len());
        let concave_words = if concave > 0 { tf!(", {concave} concave", ", {concave} içbükey") } else { String::new() };
        self.status.scene = tf!("Mixed bodies ({bodies} bodies{concave_words}, seed {seed}): {summary}", "Karışık cisimler ({bodies} cisim{concave_words}, tohum {seed}): {summary}");
        ((self.status.glb, self.status.glb_bad), self.status.city) = ((String::new(), false), String::new());
        self.status.motion = t!("Step 0; the objects at rest.", "Adım 0; nesneler dinlenme pozunda.").into();
        self.restart_log();
        let world = self.session.world();
        let triangles: usize = world.objects().iter().map(|o| o.triangles.len()).sum();
        self.log(
            Tone::Notice,
            tf!(
                "Mixed bodies ({bodies} small bodies{concave_words}, seed {seed}) loaded: {summary}; {triangles} triangles, {} tets",
                "Karışık cisimler ({bodies} küçük cisim{concave_words}, tohum {seed}) yüklendi: {summary}; {triangles} üçgen, {} tet",
                world.mesh().tet_count()
            ),
        );
        if let Some(e) = gap_refused {
            self.log(Tone::Refused, tf!("Intersection gap: {} could not be built. {e}", "Kesişim yarığı: {} kurulamadı. {e}", self.gap.name()));
        }
        let refused: Vec<ListLine> = refused.iter().map(|(k, e)| ListLine::new(tf!("{}: refused: {e}", "{}: reddedildi: {e}", names[*k]), Look::Refused)).collect();
        self.show_list(self.object_list(refused, None), true);
        self.apply_gap(false);
    }

    /// The Gap section's width while its mode is the envelope.
    fn envelope_width(&self) -> Option<f64> {
        match self.gap {
            Gap::Envelope(w) => Some(w),
            _ => None,
        }
    }

    /// The envelope's warning of the scene before its mesh, if it holds (T1.38d): a caution of the log.
    fn envelope_caution(&self) -> Option<Entry> {
        let (bare, w) = (self.bare.as_ref()?, self.envelope_width()?);
        envelope_text(w, &bare.envelope(w)).map(|text| Entry::new(Tone::Caution, text))
    }

    /// Whether the scene is without its tet mesh, so that the work `what` needs is refused; the log tells it. The panels
    /// close that work while there is no mesh: a script's or a test's command comes here.
    fn meshless_refuses(&self, what: &str) -> bool {
        if self.bare.is_some() {
            self.log(Tone::Refused, tf!("{what}: tet mesh not built; \"Build Tet Mesh\" builds it.", "{what}: tet ağı kurulmadı; \"Tet ağını kur\" kurar."));
        }
        self.bare.is_some()
    }

    /// Opens a scene without its tet mesh (T1.38; docs/mimari/agsiz-sahne.md "2.", "3."): the scene before goes as the
    /// first call of its load takes it (a glb file clears the objects and keeps the scene points, a city and the overlap
    /// scene start a new world of their seed), the objects are prepared with the mapping the mesh will be built with
    /// (`bare::prepare_load`), drawn, listed and counted, and the log starts again with what the preparation found.
    /// "Build Tet Mesh" builds the mesh (`build_mesh`). The lines tell the opening's time since `started` (a file's
    /// reading and splitting into parts, a scene's objects made, the preparation) and the preparation's own, which the
    /// button's load does again.
    fn open_bare(&mut self, load: Load, first: Batch, started: Instant) {
        self.busy(Some(t!("preparing the scene", "sahne hazırlanıyor")));
        let t = Instant::now();
        let clear = match load {
            Load::Glb { .. } => Request::ClearObjects,
            Load::City(city) => Request::NewWorld { seed: city.seed },
            Load::Clutter { seed, .. } => Request::NewWorld { seed },
        };
        let _ = self.session.handle(clear);
        let names: Vec<String> = first.parts.inputs.iter().map(|o| o.name.clone()).collect();
        let warnings = first.parts.warnings.clone();
        let groups: Vec<(String, usize)> = first.parts.groups.iter().map(|g| (g.name.clone(), g.turned())).collect();
        let (bare, taken) = Bare::new(load.clone(), first);
        let (took, opened) = (ms(t), ms(started));
        let times = tf!("opening {opened:.0} ms, preprocessing {took:.0} ms", "açılış {opened:.0} ms, ön işlem {took:.0} ms");
        self.new_world();
        if self.shown {
            self.drop_view(String::new(), false);
        }
        let refused = refusal_lines(&names, &taken.refused);
        let triangles = bare.triangles();
        let counts = tf!("{} objects, {} accepted, {} refused", "{} nesne, {} kabul, {} ret", names.len(), taken.kept, taken.refused.len());
        let concave_words = |concave: u32| if concave > 0 { tf!(", {concave} concave", ", {concave} içbükey") } else { String::new() };
        let mut entries = Vec::new();
        match &load {
            Load::Glb { label, unread: Some(e) } => {
                entries.push(Entry::new(Tone::Refused, tf!("{label}: could not be read: {e}", "{label}: okunamadı: {e}")));
                ((self.status.glb, self.status.glb_bad), self.status.city) = ((tf!("{label}: could not be read: {e}", "{label}: okunamadı: {e}"), true), String::new());
            }
            Load::Glb { label, unread: None } => {
                let turned = groups.iter().map(|g| g.1).sum();
                let summary = format!("{}; {times}", load_text(groups.len(), names.len(), taken.refused.len(), turned, 0));
                entries.push(Entry::new(Tone::Notice, tf!("{label} opened, tet mesh not built: {summary}; {triangles} triangles", "{label} açıldı, tet ağı kurulmadı: {summary}; {triangles} üçgen")));
                ((self.status.glb, self.status.glb_bad), self.status.city) = ((tf!("{label}: {summary}; tet mesh not built", "{label}: {summary}; tet ağı kurulmadı"), !taken.refused.is_empty()), String::new());
            }
            Load::City(city) => {
                let layout = crate::session::layout_name(city.layout);
                entries.push(Entry::new(
                    Tone::Notice,
                    tf!(
                        "City ({layout}, {} boxes, seed {}) opened, tet mesh not built: {counts}; {times}; {triangles} triangles",
                        "Şehir ({layout}, {} kutu, tohum {}) açıldı, tet ağı kurulmadı: {counts}; {times}; {triangles} üçgen",
                        city.objects,
                        city.seed
                    ),
                ));
                self.status.city = tf!("{counts}; {times}; tet mesh not built", "{counts}; {times}; tet ağı kurulmadı");
                (self.status.glb, self.status.glb_bad) = (String::new(), false);
            }
            Load::Clutter { bodies, concave, seed } => {
                let what = tf!("Mixed bodies ({bodies} bodies{}, seed {seed})", "Karışık cisimler ({bodies} cisim{}, tohum {seed})", concave_words(*concave));
                entries.push(Entry::new(Tone::Notice, tf!("{what} opened, tet mesh not built: {counts}; {times}; {triangles} triangles", "{what} açıldı, tet ağı kurulmadı: {counts}; {times}; {triangles} üçgen")));
                self.status.scene = tf!("{what}: {counts}; {times}; tet mesh not built", "{what}: {counts}; {times}; tet ağı kurulmadı");
                ((self.status.glb, self.status.glb_bad), self.status.city) = ((String::new(), false), String::new());
            }
        }
        entries.extend(refused.iter().map(|r| Entry::new(Tone::Refused, r.clone())));
        entries.extend(turned_cautions(groups.iter().map(|(name, turned)| (name.as_str(), *turned))));
        entries.extend(bare_cautions(&bare, 0..bare.len() as u32));
        let label = if let Load::Glb { label, .. } = &load { label.as_str() } else { "" };
        entries.extend(warnings.iter().map(|w| Entry::new(Tone::Caution, format!("{label}: {w}"))));
        // The list has the refusals and the reader's warnings after the objects.
        let mut extra: Vec<ListLine> = refused.into_iter().map(|r| ListLine::new(r, Look::Refused)).collect();
        extra.extend(warnings.iter().map(|w| ListLine::new(tf!("warning: {w}", "uyarı: {w}"), Look::Caution)));
        self.show_list(bare_list(&bare, extra), true);
        self.status.motion = String::new();
        if self.gap != Gap::Off {
            self.status.gap_line = tf!("{}; applied once the tet mesh is built", "{}; tet ağı kurulunca uygulanır", self.gap.name());
        }
        self.bare = Some(bare);
        entries.extend(self.envelope_caution());
        self.slot().samples.load.push(opened);
        self.restart_log();
        self.slot().log.extend(entries);
    }

    /// Adds the parts of a glb file to the scene before its mesh (T1.38; docs/mimari/agsiz-sahne.md "3."): prepared with
    /// its mapping, an object outside the cube refused (`cerceve-disi`); the button adds them after the first load's
    /// objects, as the Objects panel adds a file to a mesh. The result line, the log and the list tell it.
    fn add_bare(&mut self, label: String, parts: Parts) {
        let t = Instant::now();
        let names: Vec<String> = parts.inputs.iter().map(|o| o.name.clone()).collect();
        let warnings = parts.warnings.clone();
        let groups: Vec<(String, usize)> = parts.groups.iter().map(|g| (g.name.clone(), g.turned())).collect();
        let bare = self.bare.as_mut().expect("a scene before its mesh");
        let first = bare.len() as u32;
        let taken = bare.add(Batch { label: label.clone(), parts });
        let took = ms(t);
        let turned: usize = groups.iter().map(|g| g.1).sum();
        let line = tf!(
            "{label}: {} nodes, {} objects added{}{}; preprocessing {took:.1} ms; tet mesh not built",
            "{label}: {} düğüm, {} nesne eklendi{}{}; ön işlem {took:.1} ms; tet ağı kurulmadı",
            groups.len(),
            taken.kept,
            if taken.refused.is_empty() { String::new() } else { tf!(", {} refused", ", {} ret", taken.refused.len()) },
            if turned == 0 { String::new() } else { tf!("; flipped {turned}", "; yönü çevrilen {turned}") }
        );
        (self.status.object_line, self.status.object_bad) = (line.clone(), !taken.refused.is_empty());
        let refused = refusal_lines(&names, &taken.refused);
        let bare = self.bare.as_ref().expect("a scene before its mesh");
        let mut entries = vec![Entry::new(Tone::Notice, line)];
        entries.extend(refused.iter().map(|r| Entry::new(Tone::Refused, r.clone())));
        entries.extend(turned_cautions(groups.iter().map(|(name, turned)| (name.as_str(), *turned))));
        entries.extend(bare_cautions(bare, first..bare.len() as u32));
        entries.extend(warnings.iter().map(|w| Entry::new(Tone::Caution, format!("{label}: {w}"))));
        let lines = bare_list(bare, refused.into_iter().map(|r| ListLine::new(r, Look::Refused)).collect());
        self.show_list(lines, false);
        entries.extend(self.envelope_caution());
        self.slot().samples.load.push(took);
        self.slot().log.extend(entries);
    }

    /// "Build Tet Mesh" (T1.38; docs/mimari/agsiz-sahne.md "4."): the scene before its mesh is loaded by the calls of
    /// today's loads, in the order it was opened and added to: the first load as the Scene or City panel loads it with
    /// its mesh (a city into the cells chosen now; the Gap section's mode before the objects), then each file added as
    /// the Objects panel adds one to a mesh. The mesh is that of the same loads made with the mesh (tests/same_mesh.rs);
    /// the log, the lines and the list are theirs. The scene stays the panels' (its number does not change), so their
    /// selections stay.
    fn build_mesh(&mut self) {
        let Some(bare) = self.bare.take() else { return };
        let scene = self.scene;
        self.building_mesh = true;
        self.busy(Some(t!("building the tet mesh", "tet ağı kuruluyor")));
        let (load, batches) = bare.into_batches();
        let mut batches = batches.into_iter();
        let first = batches.next().map(|b| b.parts).unwrap_or_default();
        match load {
            Load::Glb { label, unread } => self.open_glb(&label, unread.map_or(Ok(first), Err)),
            Load::City(city) => self.load_city(city),
            Load::Clutter { bodies, concave, seed } => self.load_clutter(bodies, concave, seed),
        }
        for batch in batches {
            self.add_parts(&batch.label, batch.parts);
        }
        self.building_mesh = false;
        self.scene = scene;
    }

    /// Adds the objects of a glb file to the scene (kaynak:web/js/panels.js `addGlb`): the world's mapping stays, the
    /// update mode's path places them among the objects and the scene points, and an object outside the cube is refused
    /// (`cerceve-disi`). A file that is not read changes nothing. Each node is split into its parts, the objects (K102).
    /// The result line tells the nodes, the added and the refused objects, the turned parts and the change.
    fn add_glb(&mut self, path: &Path) {
        self.busy(Some(t!("adding the glb", "glb ekleniyor")));
        let label = file_label(path);
        match read_glb(path) {
            Ok(glb) if self.bare.is_some() => self.add_bare(label, glb.parts()),
            Ok(glb) => self.add_parts(&label, glb.parts()),
            Err(e) => {
                let text = tf!("{label}: could not be read: {e}", "{label}: okunamadı: {e}");
                (self.status.object_line, self.status.object_bad) = (text.clone(), true);
                self.log(Tone::Refused, text);
            }
        }
    }

    /// Adds the parts of a glb file to the mesh (`add_glb`; the mesh's button adds a file's so).
    fn add_parts(&mut self, label: &str, parts: Parts) {
        self.busy(Some(t!("adding the glb", "glb ekleniyor")));
        self.playing = None;
        let t = Instant::now();
        let names: Vec<String> = parts.inputs.iter().map(|o| o.name.clone()).collect();
        let warnings = parts.warnings.clone();
        let groups: Vec<(String, usize)> = parts.groups.iter().map(|g| (g.name.clone(), g.turned())).collect();
        let refused = match self.session.add_glb(parts) {
            Ok(Done::Objects { refused, .. }) => refused,
            _ => Vec::new(),
        };
        let took = ms(t);
        self.slot().samples.load.push(took);
        let added = names.len() - refused.len();
        let turned: usize = groups.iter().map(|g| g.1).sum();
        let refused_count = refused.len();
        let refused = refusal_lines(&names, &refused);
        // The ids the added objects took: the last ones.
        let objects = self.session.sectors().map_or(self.session.world().objects().len(), |cells| cells.ledger().objects().len()) as u32;
        let accepted: Vec<u32> = (objects - added as u32..objects).collect();
        let world = self.session.world();
        let report = world.change().filter(|_| added > 0).cloned();
        let summary = tf!(
            "{label}: {} nodes, {added} objects added{}{}",
            "{label}: {} düğüm, {added} nesne eklendi{}{}",
            groups.len(),
            if refused_count == 0 { String::new() } else { tf!(", {refused_count} refused", ", {refused_count} ret") },
            if turned == 0 { String::new() } else { tf!("; flipped {turned}", "; yönü çevrilen {turned}") }
        );
        let line = match (self.session.sectors(), report.as_ref()) {
            (Some(cells), _) => format!("{summary} · {took:.1} ms{}", cells_text(cells)),
            (None, Some(r)) => format!("{summary} · {}", change_text(world, r, took)),
            (None, None) => summary.clone(),
        };
        (self.status.object_line, self.status.object_bad) = (line.clone(), refused_count > 0);
        let mut caution: Vec<Entry> = refused.iter().map(|r| Entry::new(Tone::Refused, r.clone())).collect();
        caution.extend(turned_cautions(groups.iter().map(|(name, turned)| (name.as_str(), *turned))));
        caution.extend(warnings.iter().map(|w| Entry::new(Tone::Caution, format!("{label}: {w}"))));
        let extra = refused.into_iter().map(|r| ListLine::new(r, Look::Refused)).collect();
        if self.session.sectors().is_some() {
            self.cells_changed(&tf!("Addition ({label})", "Ekleme ({label})"), &accepted, extra, caution);
        } else {
            self.changed(&tf!("Addition ({label})", "Ekleme ({label})"), report, extra, caution);
        }
        self.log(Tone::Notice, line);
    }

    /// After objects were added to a scene of cells (T1.7c2), as `changed`: the sequence ends, the list is made again
    /// with the lines of the added objects and left where it was scrolled, and the log takes the warnings given, those
    /// of the added objects (from their homes), the objects out of the mesh and the components that went down from the
    /// first rung in a cell.
    fn cells_changed(&mut self, at: &str, added: &[u32], extra: Vec<ListLine>, mut warnings: Vec<Entry>) {
        self.end_sequence();
        let lines = self.object_list(extra, Some(added));
        let cells = self.session.sectors().expect("a scene of cells");
        warnings.extend(cell_cautions(cells, added.iter().copied()));
        let mut entries = cells_entries(cells, at, &[]);
        entries.extend(warnings);
        self.show_list(lines, false);
        self.slot().log.extend(entries);
    }

    /// Removes an object (kaynak `object-remove`): its id stays, empty; the neighbours whose representations it changes
    /// are placed again.
    fn remove_object(&mut self, object: u32) {
        self.busy(Some(t!("removing the object", "nesne çıkarılıyor")));
        let name = self.object_name(object);
        self.playing = None;
        let t = Instant::now();
        let done = self.session.handle(Request::RemoveObject(object));
        let took = ms(t);
        match done {
            Ok(_) => {
                let world = self.session.world();
                let report = world.change().cloned();
                let line = tf!("{name} removed · {}", "{name} çıkarıldı · {}", report.as_ref().map_or(String::new(), |r| change_text(world, r, took)));
                (self.status.object_line, self.status.object_bad) = (line.clone(), false);
                self.changed(&tf!("Removal ({name})", "Çıkarma ({name})"), report, Vec::new(), Vec::new());
                self.log(Tone::Notice, line);
            }
            Err(e) => self.object_refused(&name, &e.to_string()),
        }
    }

    /// The solid mark or the own width of an object (`text` says which; kaynak `object-solid`, `object-width`): the
    /// shells beside it or its own are built again. The line tells the objects with a gap and the time.
    fn mark(&mut self, object: u32, request: Request, text: String) {
        self.busy(Some(t!("marking the object", "nesne işaretleniyor")));
        let name = self.object_name(object);
        let t = Instant::now();
        let done = self.session.handle(request);
        let took = ms(t);
        match done {
            Ok(_) => {
                let gapped = match self.session.sectors() {
                    Some(cells) => gap_text(cells.ledger(), cells.ledger().gapped(), self.gap),
                    None => gap_text(self.session.world(), &self.session.world().gapped(), self.gap),
                };
                let text = format!("{name}: {text}{gapped}");
                (self.status.object_line, self.status.object_bad) = (format!("{text} · {took:.1} ms"), false);
                self.log(Tone::Notice, text);
            }
            Err(e) => self.object_refused(&name, &e.to_string()),
        }
    }

    /// A refused object change: the world is as it was.
    fn object_refused(&mut self, name: &str, e: &str) {
        (self.status.object_line, self.status.object_bad) = (tf!("{name}: refused: {e}", "{name}: ret: {e}"), true);
        self.log(Tone::Refused, tf!("{name}: refused; the mesh did not change. {e}", "{name}: ret, ağ değişmedi. {e}"));
    }

    /// After an object change (kaynak `changed`): the sequence ends, the list is made again and left where it was
    /// scrolled, and the log takes the change's entries (`at` names it), the warnings given and those of the objects
    /// it placed. The other objects keep their poses.
    fn changed(&mut self, at: &str, report: Option<ChangeReport>, extra: Vec<ListLine>, mut warnings: Vec<Entry>) {
        self.end_sequence();
        let placed = report.as_ref().map_or(Vec::new(), |r| r.affected.clone());
        let lines = self.object_list(extra, Some(&placed));
        let world = self.session.world();
        warnings.extend(cautions(world, live(world).filter(|o| placed.contains(o))));
        let mut entries = report.map_or(Vec::new(), |r| placement_entries(world, at, &r.unmeshed, &r.components, &[]));
        entries.extend(warnings);
        self.show_list(lines, false);
        self.slot().log.extend(entries);
    }

    /// The world, its mesh's version and its step: what a view, an audit and the numbers are of. In a scene of cells,
    /// the sum of the cells' versions and the ledger's step.
    fn now(&self) -> (u64, u64, u32) {
        if let Some(bare) = &self.bare {
            return (self.epoch, bare.version, 0);
        }
        match self.session.sectors() {
            Some(cells) => (self.epoch, cells.version(), cells.ledger().steps()),
            None => {
                let world = self.session.world();
                (self.epoch, world.mesh().mesh_version, world.steps())
            }
        }
    }

    /// The Statistics panel is open, nothing plays and its numbers are not of the mesh as it is.
    fn stats_due(&self) -> bool {
        self.stats_wanted && self.bare.is_none() && self.playing.is_none() && self.stats_of != Some(self.now())
    }

    /// The Statistics panel's numbers: a pass over the mesh, once it is still (`tetra::inspect::stats_json`); in a
    /// scene of cells over every cell's mesh (T1.7c2).
    fn stats(&mut self) {
        self.busy(Some(t!("taking the numbers", "sayılar hesaplanıyor")));
        let stats = match self.session.sectors() {
            Some(cells) => crate::stats::MeshStats::of_cells(cells),
            None => crate::stats::MeshStats::of(self.session.world()),
        };
        self.stats_of = Some(self.now());
        (self.status.busy, self.status.stats_fresh) = (None, true);
        let took = stats.took;
        self.status.stats = Some(stats);
        let mut slot = self.slot();
        slot.samples.stats.push(took);
        slot.status = self.status.clone();
    }

    /// The Build panel's asks (kaynak:web/js/panels.js `goTo`, `forward`, `play`, `world.flips`): a step, a rebuild up
    /// to it; forward, without one; a flip stops playing.
    fn build(&mut self, ask: Build) {
        self.busy(Some(t!("building the mesh", "ağ kuruluyor")));
        let total = self.session.world().scene_len();
        match ask {
            Build::To(n) => {
                self.stop_building();
                self.build_request(Request::Build(Some(n.min(total))));
            }
            Build::Forward(n) => {
                self.build_request(Request::Advance(n));
                if self.session.world().built() >= total {
                    self.stop_building();
                }
            }
            Build::Play(false) => self.stop_building(),
            Build::Play(true) => {
                if self.session.world().built() >= total {
                    self.build_request(Request::Build(Some(0)));
                }
                self.playing = Some(Playing::Build);
            }
            Build::Flips(n) => {
                self.stop_building();
                self.build_request(Request::Flips(n));
            }
        }
    }

    /// A request of the Build panel; a refusal goes to the log.
    fn build_request(&mut self, request: Request) {
        if let Err(e) = self.session.handle(request) {
            self.log(Tone::Refused, tf!("refused: {e}", "ret: {e}"));
        }
    }

    fn stop_building(&mut self) {
        if matches!(self.playing, Some(Playing::Build)) {
            self.playing = None;
        }
    }

    /// The loaded sequence ends: an object change leaves its poses behind.
    fn end_sequence(&mut self) {
        self.stop_sequence();
        self.sequence = None;
        (self.status.sequence_line, self.status.sequence_bad) = (String::new(), false);
    }

    fn stop_sequence(&mut self) {
        if matches!(self.playing, Some(Playing::Sequence { .. })) {
            self.playing = None;
        }
    }

    /// Loads a motion sequence as a new scene: a world of its seed, its objects in one call in the rebuild mode (as
    /// tools/test/fixtures/hareket.txt was written), then its random scene points in the panel's mode.
    fn load_sequence(&mut self, kind: MotionKind) {
        self.busy(Some(t!("loading the sequence", "dizi yükleniyor")));
        let t = Instant::now();
        let scene = motion_scene(kind, SEQUENCE_STEPS);
        let _ = self.session.handle(Request::NewWorld { seed: scene.seed });
        self.new_world();
        let mut line = String::new();
        let requests = [
            Request::SetMode(UpdateMode::Rebuild),
            Request::AddObjects(scene.objects.clone()),
            Request::SetMode(self.mode),
            Request::PointScene { kind: SceneKind::Random, size: scene.points, extra: 0 },
        ];
        let mut refusals = Vec::new();
        for request in requests {
            match self.session.handle(request) {
                Ok(Done::Objects { refused, .. }) => refusals = refused,
                Ok(_) => {}
                Err(e) => line = format!(" ({e})"),
            }
        }
        let load = ms(t);
        self.slot().samples.load.push(load);
        let summary = tf!(
            "{} objects, {} scene points, {} steps; built in {load:.0} ms{line}",
            "{} nesne, {} sahne noktası, {} adım; kurma {load:.0} ms{line}",
            scene.objects.len(),
            scene.points,
            scene.steps.len()
        );
        let name = kind.name();
        (self.status.sequence_line, self.status.sequence_bad) = (format!("{name}: {summary}"), !line.is_empty() || !refusals.is_empty());
        (self.status.glb, self.status.glb_bad, self.status.city) = (String::new(), false, String::new());
        self.status.motion = t!("Step 0; the objects at rest.", "Adım 0; nesneler dinlenme pozunda.").into();
        self.restart_log();
        self.log(Tone::Notice, tf!("Sequence {name} loaded: {summary}", "{name} dizisi yüklendi: {summary}"));
        for (_, r) in refusals.iter().take(LOG_FEW) {
            self.log(Tone::Refused, tf!("refused: {r}", "reddedildi: {r}"));
        }
        self.show_list(scene.objects.iter().enumerate().map(|(k, o)| ListLine::new(format!("{k}: {}", o.name), Look::Plain)).collect(), true);
        self.sequence = Some(Sequence { scene, at: 0 });
        self.apply_gap(false);
    }

    /// The loaded sequence goes to step k (clamped to its steps): the poses of its step k, every object at rest at 0.
    /// Every step gives the poses of all the objects that move, so any step is reached at once. Whether the step was
    /// applied with overlap events; after it the sliders show every object's pose.
    fn sequence_to(&mut self, k: i64) -> bool {
        let Some(sequence) = &mut self.sequence else { return false };
        let steps = sequence.scene.steps.len();
        sequence.at = k.clamp(0, steps as i64) as u32;
        let at = sequence.at;
        let poses: Vec<(u32, Pose)> = match at {
            0 => (0..sequence.scene.objects.len() as u32).map(|o| (o, Pose::REST)).collect(),
            k => sequence.scene.steps[k as usize - 1].clone(),
        };
        if !self.step(&poses, Some(at)) {
            return false;
        }
        let world = self.session.world();
        let sliders: Vec<Sliders> = world.poses().iter().map(sliders_of).collect();
        let events = world.report().is_some_and(|r| !r.events.is_empty());
        (self.sliders, self.sliders_changed) = (sliders, true);
        events
    }

    /// The camera follows the mesh, and its view is taken if it is owed: asked for, or following and not of the mesh
    /// and the camera as they are now. The changes of one frame of the core give one view.
    fn look(&mut self) {
        let (asked, compare) = (std::mem::take(&mut self.view_asked), std::mem::take(&mut self.compare_asked));
        // Without the mesh there is no tet mesh camera and no view (T1.38).
        if self.bare.is_some() {
            self.status.camera = None;
            return;
        }
        let (epoch, version, steps) = self.now();
        // A scene of cells takes its view through the membranes, its camera's eye in the cells' numbering (T1.7c).
        let Some(camera) = &mut self.camera else { return };
        let (state, spec) = camera.settle(eye_scene(&self.session), self.epoch);
        self.status.camera = Some(state);
        let now = (epoch, version, steps, state);
        // A comparison is of a view of the mesh as it is: the session has none after any other request.
        let held = self.session.viewed().is_some() || self.session.cells_viewed().is_some();
        let stale = self.viewed != Some(now) || (compare && !held);
        if asked || ((self.live || compare) && stale) {
            self.viewed = Some(now);
            // A free eye is named by its display position (T1.32b).
            let eye = match state.free {
                Some(p) => tf!("free eye ({:.4}, {:.4}, {:.4})", "serbest göz ({:.4}, {:.4}, {:.4})", p[0], p[1], p[2]),
                None => state.eye.to_string(),
            };
            self.take_view(&eye, spec);
        } else if self.shown && self.viewed.is_some_and(|of| of.0 != self.epoch) {
            // A view of a world that is gone is not left on the screen, and neither is its line (a line that tells
            // why a camera was refused stays).
            let line = if self.status.view_bad { std::mem::take(&mut self.status.view) } else { String::new() };
            self.drop_view(line, self.status.view_bad);
        }
        // Without a view of the camera as it is there is nothing to compare: the line already tells why.
        if let Some(draw) = (compare && self.shown && self.viewed == Some(now)).then(|| oracle_draw(&self.session)).flatten() {
            self.slot().oracle = Some(draw);
        }
    }

    /// The view of a camera on the mesh as it is; its result line, as the source project's panel writes it. Without a
    /// view (the eye is gone, the core refuses the camera) the line tells why and nothing is drawn.
    fn take_view(&mut self, eye: &str, spec: Result<ViewSpec, String>) {
        self.busy(Some(t!("taking the view", "görüş hesaplanıyor")));
        let t = Instant::now();
        let asked = spec.as_ref().ok().copied();
        let view = spec.and_then(|spec| self.session.handle(Request::View(spec)).map_err(|e| e.to_string()));
        let took = ms(t);
        self.status.views += 1;
        // The AI view measures its model against the faces the view sees (T3.4e2): they go with the view's drawing.
        let faces = asked.filter(|_| view.is_ok() && self.fill.model).and_then(|spec| self.view_faces(&spec));
        match (view, view_draw(&self.session).map(|draw| ViewDraw { faces, ..draw })) {
            (Ok(Done::View(stats)), Some(draw)) => {
                let (c, f) = (draw.counts, stats.flood);
                self.status.view = tf!(
                    "{eye}: {} visible parts ({} from inside), {} rings, {} visible cells; {} candidates, {} silhouettes, {} traces, {} witness rays; flood {} tets; {took:.1} ms",
                    "{eye}: {} görünen parça ({} içten), {} halka, {} görünen hücre; {} aday, {} silüet, {} iz, {} tanık ışını; taşkın {} tet; {took:.1} ms",
                    stats.visible_facets, c.inner, c.rings, c.cells, f.candidates, f.silhouettes, stats.traces, stats.witnesses, f.reached
                );
                self.show_view(took, draw);
            }
            // A view through the membranes tells the single world's words and the cells' own: the cells that hold the
            // eye, the ghost beams and the handovers of the wedges (docs/mimari/sahne-hucreleri.md "6.5").
            (Ok(Done::CellsView(stats)), Some(draw)) => {
                let (c, f) = (draw.counts, stats.flood);
                self.status.view = tf!(
                    "{eye}: {} visible parts ({} from inside), {} rings, {} visible cells; {} candidates, {} silhouettes, {} traces, {} witness rays; flood {} tets; {} cells ({} at the eye), {} ghost bundles, {} hand-overs; {took:.1} ms",
                    "{eye}: {} görünen parça ({} içten), {} halka, {} görünen hücre; {} aday, {} silüet, {} iz, {} tanık ışını; taşkın {} tet; {} hücre (gözde {}), {} hayalet demet, {} devir; {took:.1} ms",
                    stats.visible_facets, c.inner, c.rings, c.cells, f.candidates, f.silhouettes, stats.traces, stats.witnesses, f.reached, self.session.sectors().map_or(1, |c| c.cells()), f.eye_cells, stats.ghosts, stats.handed
                );
                self.show_view(took, draw);
            }
            (Err(why), _) => self.drop_view(format!("{eye}: {why}"), true),
            (Ok(_), _) => self.drop_view(String::new(), false),
        }
    }

    /// The faces the last view of the single world sees, with the share of the screen each covers
    /// (`dataset::view_faces`; yapay-zeka-gorusu.md "6."); what the record needs of the scene is kept while the mesh
    /// stays. None in a scene of cells.
    fn view_faces(&mut self, spec: &ViewSpec) -> Option<Vec<(u32, f32)>> {
        if self.session.sectors().is_some() {
            return None;
        }
        let now = self.now();
        if self.frame_scene.as_ref().is_none_or(|(of, _)| *of != now) {
            self.frame_scene = Some((now, crate::labels::Scene::of(self.session.world())));
        }
        crate::dataset::view_faces(&self.session, spec, &self.frame_scene.as_ref()?.1)
    }

    /// A view is drawn from now on.
    fn show_view(&mut self, took: f64, draw: ViewDraw) {
        (self.status.view_bad, self.shown) = (false, true);
        let mut slot = self.slot();
        slot.samples.view.push(took);
        slot.view = Some(draw);
    }

    /// Nothing is drawn of a view from now on; the line tells why.
    fn drop_view(&mut self, line: String, bad: bool) {
        (self.status.view, self.status.view_bad, self.shown) = (line, bad, false);
        self.slot().view = Some(ViewDraw::default());
    }

    /// Fills the draw data if the mesh changed since the slot's was filled, takes the view that is owed, and copies
    /// the status to the slot.
    fn refresh(&mut self) {
        let now = self.now();
        if self.drawn != Some((now.0, now.1, now.2, self.fill)) {
            // A scene of cells draws the meshes of its cells and every object from its home (T1.7b), each cell's piece
            // on the pool and only the cells that changed (T1.15).
            let t = Instant::now();
            let draw = match (&self.bare, self.session.sectors()) {
                (Some(bare), _) => bare_draw(bare, self.fill),
                (None, Some(cells)) => {
                    let mut draw = sectors_draw_on(cells, self.fill, Some(self.session.view_threads().pool()), &mut self.kept);
                    draw.apply_surface_colors(self.session.surface_colors());
                    draw
                }
                (None, None) => {
                    self.kept = KeptPieces::default();
                    let mut draw = mesh_draw(self.session.world(), self.fill);
                    draw.apply_surface_colors(self.session.surface_colors());
                    draw
                }
            };
            let took = ms(t);
            let mut slot = self.slot();
            slot.samples.fill.push(took);
            slot.mesh = Some(draw);
            drop(slot);
            self.drawn = Some((now.0, now.1, now.2, self.fill));
        }
        self.look();
        // The audit is of the mesh it was run on.
        if self.audited.is_some_and(|of| of != (now.0, now.1, now.2)) {
            self.audited = None;
            (self.status.audit_line, self.status.audit_bad) = (crate::stats::NOT_AUDITED.get().into(), false);
            self.slot().audit = Some(Vec::new());
        }
        self.status.busy = None;
        self.status.live = self.live;
        self.status.playing = match self.playing {
            Some(Playing::Object { object, .. }) => Some(object),
            _ => None,
        };
        let playing = matches!(self.playing, Some(Playing::Sequence { .. }));
        self.status.sequence = self.sequence.as_ref().map(|s| SequenceStatus { name: s.scene.kind.name(), at: s.at, steps: s.scene.steps.len() as u32, playing });
        self.status.building = matches!(self.playing, Some(Playing::Build));
        self.status.stats_fresh = self.stats_of == Some(now);
        self.status.scene_epoch = self.scene;
        self.status.mesh_version = now.1;
        self.status.steps = now.2;
        let width = self.envelope_width();
        self.status.bare = self.bare.as_ref().map(|bare| BareStatus { nodes: bare.nodes(), inputs: bare.inputs(), refused: bare.inputs() - bare.len(), triangles: bare.triangles(), width, envelope: bare.envelope(width.unwrap_or(0.0)) });
        let objects = match (&self.bare, self.session.sectors()) {
            // A scene before its mesh: its objects, no mesh and no scene points (T1.38).
            (Some(bare), _) => {
                self.status.cells = 1;
                (self.status.built, self.status.total, self.status.last_op) = (0, 0, String::new());
                (self.status.removed, self.status.solid, self.status.widths) = (Vec::new(), Vec::new(), Vec::new());
                self.status.triangles = bare.triangles();
                (self.status.tets, self.status.vertices) = (0, 0);
                self.status.middle = match bare.load {
                    Load::City(city) => middle_named(bare.len(), |o| Some(bare.input(o).name.as_str()), &city),
                    _ => None,
                };
                self.status.half = None;
                bare.len()
            }
            (None, Some(cells)) => {
                let ledger = cells.ledger();
                self.status.cells = cells.cells();
                (self.status.built, self.status.total, self.status.last_op) = (0, 0, String::new());
                (self.status.removed, self.status.solid, self.status.widths) = (Vec::new(), Vec::new(), Vec::new());
                self.status.triangles = ledger.objects().iter().map(|o| o.triangles.len()).sum();
                (self.status.tets, self.status.vertices) = (cells.tets(), cells.vertices());
                self.status.middle = self.city.as_ref().and_then(|city| middle_among(ledger.objects(), |_| false, city));
                self.status.half = Some(cells.scene().1);
                ledger.objects().len()
            }
            (None, None) => {
                let world = self.session.world();
                self.status.cells = 1;
                (self.status.built, self.status.total) = (world.built(), world.scene_len());
                self.status.last_op = world.mesh().log.last().map_or(String::new(), |entry| entry.text());
                self.status.removed = (0..world.objects().len() as u32).filter(|&o| world.is_removed(o)).collect();
                self.status.solid = world.solid();
                self.status.widths = live(world).filter_map(|o| Some((o, world.gap_width(o)?))).collect();
                self.status.triangles = world.objects().iter().map(|o| o.triangles.len()).sum();
                (self.status.tets, self.status.vertices) = (world.mesh().tet_count(), world.mesh().vertices.len());
                self.status.middle = self.city.as_ref().and_then(|city| middle_object(world, city));
                self.status.half = scene_of(world).map(|s| s.1);
                world.objects().len()
            }
        };
        self.status.objects = objects;
        // A scene of the training data's names stays so while its objects stand as they were loaded.
        self.status.source = match &self.bare {
            Some(bare) => bare.source(),
            None => self.source.map(|(source, steps, count)| (source, now.2 != steps || objects != count || !self.status.removed.is_empty())),
        };
        let new_names = (self.names_of != Some((self.epoch, objects))).then(|| (self.names(), self.bare.as_ref().map_or(self.session.groups(), Bare::groups).to_vec()));
        self.names_of = Some((self.epoch, objects));
        self.status.focus = self.focus_lines();
        // New objects stand at rest.
        if self.sliders.len() != objects {
            self.sliders.resize(objects, REST);
            self.sliders_changed = true;
        }
        let poses = std::mem::take(&mut self.sliders_changed).then(|| self.sliders.clone());
        let mut slot = self.slot();
        slot.status = self.status.clone();
        if let Some((names, groups)) = new_names {
            (slot.names, slot.groups) = (Some(names), Some(groups));
        }
        if poses.is_some() {
            slot.poses = poses;
        }
    }

    /// After a panic the world is not trusted: a new one takes its place and the panels are told.
    fn recover(&mut self, message: &str) {
        self.session = Session::with_view_threads(1, self.view_threads);
        self.building_mesh = false;
        self.new_world();
        (self.view_asked, self.compare_asked) = (false, false);
        self.drawn = None;
        self.status.panics += 1;
        // The commands that were waiting go with the world they were meant for.
        let dropped: Vec<Command> = self.slot().commands.drain(..).collect();
        self.status.done += dropped.len() as u64;
        let line = tf!("panic: {message}; the world was built again", "panik: {message}; dünya yeniden kuruldu");
        (self.status.scene, self.status.city, self.status.view, self.status.glb, self.status.object_line) = (String::new(), line.clone(), String::new(), String::new(), String::new());
        self.log(Tone::Refused, line);
        self.apply_gap(false);
        self.refresh();
    }
}

/// The log's entries of a plan of the cells (`at` names it; T1.7c2), in the single world's words
/// (`motion::placement_entries`): the objects out of the mesh after it and the overlap events, joined by the ledger;
/// then each cell's components that went down from the first rung, with the cell named.
fn cells_entries(cells: &Sectors, at: &str, events: &[tetra::world::OverlapEvent]) -> Vec<Entry> {
    let ledger = cells.ledger();
    let mut entries = placement_entries(ledger, at, ledger.unmeshed(), &[], events);
    for (c, component) in &cells.carried().components {
        entries.extend(placement_entries(ledger, &tf!("{at} · cell {c}", "{at} · hücre {c}"), &[], std::slice::from_ref(component), &[]));
    }
    entries
}

/// What a camera's eye is a vertex of: the session's world, or its cells.
fn eye_scene(session: &Session) -> Scene<'_> {
    session.sectors().map_or(Scene::World(session.world()), Scene::Cells)
}

/// What the cells did in the last plan, for the result lines: the cells that had orders of all of them, a change of the
/// split (T1.8b), and the transfers.
fn cells_text(cells: &Sectors) -> String {
    let c = cells.carried();
    let mut text = tf!(" · {}/{} cells", " · {}/{} hücre", c.worked(), cells.cells());
    if let Some((before, after)) = c.split {
        text += &tf!(" · split: {before} → {after} cells, {} objects built", " · bölme: {before} → {after} hücre, {} nesne kuruldu", c.built);
    }
    if c.entered + c.left + c.again > 0 {
        text += &tf!(" · transfer: {} in, {} out", " · aktarım: {} giriş, {} çıkış", c.entered, c.left);
        if c.again > 0 {
            text += &tf!(", {} added again", ", {} yeniden ekleme", c.again);
        }
    }
    text
}

/// A file as the lines and the log name it: its name.
fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// A glb file read on the core thread.
fn read_glb(path: &Path) -> Result<crate::glb::Glb, String> {
    std::fs::read(path).map_err(|e| e.to_string()).and_then(|bytes| crate::glb::read(&bytes))
}
