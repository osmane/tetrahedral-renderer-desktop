//! The panels of the viewer (the source project's viewer is the reference of what each does:
//! kaynak:docs/mimari/goruntuleyici.md "Paneller"): Scene with its glb files (T0.7b) and City in its smallest form
//! (T0.2b) with the cells a city is loaded into (T1.7a), Objects (T0.7c), Motion (T0.6),
//! Camera view (T0.5) and View (T0.4) whole, the AI view (T3.4e; `ai.rs`), the numbers of the frame, and the warnings
//! and notifications in a panel of their own. A panel sends the core thread commands and shows the result lines it gets back; the options of View that
//! only change how a layer looks ask the core for nothing.
//!
//! The two panels lie over the scene, which has the whole window (docs/mimari/paneller.md): the sections on the
//! right, a method each (`section_*`), in groups with a tab each (`GROUPS`); the log on the left. A tab at a panel's
//! inner edge hides and shows it, and a drag of that edge widens it. A line over the scene tells the frame rate, the
//! eye and the core's work whether the panels are in sight or not. How the panels were left is kept between runs
//! (`settings.rs`). The numbers are `widgets::Number` fields.
//!
//! The user's preferences hold here too: a list and a status line keep a fixed height and scroll inside it, and an
//! operation does not change an option the user chose. The exceptions are those of the source project's viewer: the
//! angles of a camera that looks at the centre and the number of an eye that moves with its object follow the core
//! thread, a large city stops a view that follows, a new scene puts the Motion panel's object and sliders back to the
//! start, and the sliders show the pose that stands (after a refused step, while an object plays, after a step of a
//! sequence).

use std::path::{Path, PathBuf};

use tetra::scenes::{City, CityLayout, MotionKind, SceneKind};
use tetra::world::UpdateMode;

use crate::ai::{AiShown, AiView};
use crate::camera::{Aim, CameraAsk, EyeAsk, angles_of, look_of};
use crate::draw::{Fill, ViewCamera};
use crate::reader::Peek;
use crate::roam::{self, Keys};
use crate::glb::{Sample, SampleFolder};
use crate::gpu::{Layers, Look};
use crate::lang::{Lang, Text};
use crate::log::{Entry, Log};
use crate::motion::{Gap, REST, Sliders, mode_name};
use crate::objects::{ListLine, Look as LineLook};
use crate::session::{Cells, Eye, NodeGroup, layout_name};
use crate::settings::Settings;
use crate::widgets::{Number, chevron};
use crate::worker::{Build, Command, ObjectList, SEQUENCE_STEPS, Status};

/// The most boxes a city may have (K56): no budget of size, the bound of the city's numbers. Its object ids are u32
/// and a tiled city's tiles come before its boxes, so 2^30 boxes keep every id and parcel in range; memory and time
/// end the city long before (docs/mimari/buyuk-sehir.md).
pub const MAX_BOXES: u32 = 1 << 30;
/// The layers the viewer starts with: every layer but the cells' glass.
const LAYERS: Layers = Layers { surfaces: true, edges: true, marked: true, constraints: true, curves: true, vertices: true, view: true, cells: false };
/// The layers a person's window starts with (K137): the camera's visibility alone.
const WINDOW_LAYERS: Layers = Layers { surfaces: false, edges: false, marked: false, constraints: false, curves: false, vertices: false, view: true, cells: false };
/// The vertex a person's window starts the eye at (K138): a corner of the cube over the city, looking at the centre.
pub const WINDOW_EYE: u32 = 7;

/// The widths the two panels start with, in points: the sections' (its least: the rows of the sections and the tabs
/// of their groups fill it) and the log's; the least the log's edge is dragged to, and the most either's is.
const WIDTH: f32 = 352.0;
const LOG_WIDTH: f32 = 270.0;
const LOG_LEAST: f32 = 180.0;
const WIDEST: f32 = 640.0;
/// How opaque a panel is over the scene, of 255: the scene shows faintly through it.
const PANEL_ALPHA: u8 = 235;
/// A panel's tab: its size in points and how far below the window's top it stands.
const TAB: egui::Vec2 = egui::vec2(14.0, 30.0);
const TAB_TOP: f32 = 8.0;
/// The width of the strip of the groups' tabs at the sections panel's outer edge.
const GROUPS_WIDTH: f32 = 22.0;
/// How near a panel's inner edge (in points) a press is the edge's: a drag from there widens or narrows the panel.
const EDGE_GRAB: f32 = 6.0;
/// The least the panels in sight leave of the window (in pixels) for the AI view's training frame to be fitted
/// between them; with less, the frame has the window.
const LEAST_CLEAR: u32 = 160;
/// The line over the scene: how far it stands from the window's bottom and the panel's edge, and its padding.
const HUD_MARGIN: f32 = 8.0;
const HUD_PADDING: egui::Vec2 = egui::vec2(8.0, 3.0);

/// The sections of the right panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    City,
    Gap,
    View,
    Camera,
    Ai,
    Motion,
    Sequence,
    Objects,
    Scene,
    Build,
    Audit,
    Stats,
    Interface,
}

impl Section {
    const ALL: [Section; 13] = [
        Section::City,
        Section::Gap,
        Section::View,
        Section::Camera,
        Section::Ai,
        Section::Motion,
        Section::Sequence,
        Section::Objects,
        Section::Scene,
        Section::Build,
        Section::Audit,
        Section::Stats,
        Section::Interface,
    ];

    /// Whether the section works on the tet mesh: without it the section is closed, its choices kept, and its line tells
    /// why (T1.38; docs/mimari/agsiz-sahne.md "5.").
    fn needs_mesh(self) -> bool {
        matches!(self, Section::Camera | Section::Motion | Section::Build | Section::Audit | Section::Stats)
    }

    /// The title of its header in the language of now, and its key in the settings' file (and its header's id).
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Section::City => (t!("City", "Şehir"), "city"),
            Section::Gap => (t!("Intersection Gap", "Kesişim yarığı"), "gap"),
            Section::View => (t!("Display", "Görünüm"), "view"),
            Section::Camera => (t!("Camera View (Visibility)", "Kamera görüşü (görünürlük tespiti)"), "camera"),
            Section::Ai => (t!("AI View", "Yapay zekâ görüşü"), "ai"),
            Section::Motion => (t!("Motion", "Hareket"), "motion"),
            Section::Sequence => (t!("Motion Sequence", "Hareket dizisi"), "sequence"),
            Section::Objects => (t!("Objects", "Nesneler"), "objects"),
            Section::Scene => (t!("Scene", "Sahne"), "scene"),
            Section::Build => (t!("Build", "Kurma"), "build"),
            Section::Audit => (t!("Audit", "Denetim"), "audit"),
            Section::Stats => (t!("Statistics", "İstatistik"), "stats"),
            Section::Interface => (t!("Interface", "Arayüz"), "interface"),
        }
    }
}

/// The groups of the sections, each with its tab at the panel's outer edge (docs/mimari/paneller.md "2."): one group
/// is shown at a time. The first is the one a view is set up and looked at with: the gap mode stands in it, under
/// the city it is loaded with, as it holds for every scene's load and every step. Each has its name and its key on
/// the command line (`--group`); the Interface section is the last of the tools (K136).
const GROUPS: [(Text, &str, &[Section]); 3] = [
    (Text::new("View", "Görüş"), "view", &[Section::City, Section::Gap, Section::View, Section::Camera, Section::Ai]),
    (Text::new("Motion", "Hareket"), "motion", &[Section::Motion, Section::Sequence, Section::Objects]),
    (Text::new("Tools", "Araçlar"), "tools", &[Section::Scene, Section::Build, Section::Audit, Section::Stats, Section::Interface]),
];

const SCENES: [(SceneKind, Text); 6] = [
    (SceneKind::Random, Text::new("Random", "Rastgele")),
    (SceneKind::Grid, Text::new("Grid", "Izgara")),
    (SceneKind::Sphere, Text::new("On a Sphere", "Küre üstü")),
    (SceneKind::ExactSphere, Text::new("Integer Sphere", "Tamsayı küresi")),
    (SceneKind::Plane, Text::new("Plane", "Düzlem")),
    (SceneKind::Line, Text::new("Line", "Doğru")),
];

const LAYOUTS: [CityLayout; 6] =
    [CityLayout::Apart, CityLayout::ApartFloor, CityLayout::Grounded, CityLayout::Sunk, CityLayout::GroundedTiles, CityLayout::SunkTiles];

/// The greatest seed the panels take: the seeds of the session training's scenes (T3.4j; `dataset::SessionPlan::seed`)
/// run to nine digits.
pub const MAX_SEED: u64 = 999_999_999;
/// What the Scene panel's general overlap scene is (T3.4e3).
const CLUTTER_HINT: Text = Text::new(
    "The general overlap scene of the model's training data: small bodies (box, icosphere, cylinder, convex body in turn) and 2 large bodies (slab, rod), 1 neighbour on average. The first models were trained with 32 bodies, none concave, seeds 1–32, and tested with 1001 and 1002; in session training 8 of the 32 bodies are concave and the seeds are the session's (the AI view's line tells where the scene stands in the training). The intersection gap is its own section's choice (envelope in training, w = 0.01); building does not change it.",
    "Modelin eğitim verisindeki genel örtüşme sahnesi: küçük cisimler (kutu, ikosfer, silindir, dışbükey cisim sırayla) ve 2 büyük cisim (levha, çubuk), ortalama 1 komşu. İlk modellerin eğitiminde 32 cisim, içbükeysiz, tohum 1–32, testte 1001, 1002; oturumlu eğitimde 32 cismin 8'i içbükeydir, tohumlar oturumundur (yapay zekâ görüşünün satırı sahnenin eğitimdeki yerini yazar). Kesişim yarığı kendi bölümünün seçimidir (eğitimde zarf, w = 0,01); kurma onu değiştirmez.",
);
/// What the concave bodies of the general overlap scene are (T3.4j).
const CONCAVE_HINT: Text = Text::new(
    "How many of the small bodies are concave: L, U, stairs, holed frame and ring in turn, in place of the other bodies. 0 is the scene of the first training data; in session training it is a quarter of the bodies (8 of 32).",
    "Küçük cisimlerin kaçı içbükey: L, U, merdiven, delikli çerçeve ve halka sırayla, öbür cisimlerin yerine. 0 ilk eğitim verisinin sahnesidir; oturumlu eğitimde cisimlerin dörtte biridir (32'de 8).",
);

/// What "Solid" and "Envelope w" do, as the source project's panel tells it.
const SOLID_HINT: Text = Text::new(
    "The gapped shell parts inside a solid object do not enter the mesh; an eye inside it does not see them. The inside of a hollow object is transparent.",
    "Dolu nesnenin içinde kalan yarıklı kabuk parçaları ağa girmez; içindeki göz onları görmez. İçi boş nesnenin içi saydamdır.",
);
const WIDTH_HINT: Text = Text::new(
    "The selected object's own envelope width (world units): its gapped shell keeps this far from the walls. Empty, the mode's holds. It takes effect only in the envelope gap mode.",
    "Seçilen nesnenin kendi zarf genişliği (dünya birimi): yarıklı kabuğu duvarlarından bu kadar uzak kalır. Boşsa kipinki geçerlidir. Yalnız zarflı yarık kipinde etkilidir.",
);
const GROUP_HINT: Text = Text::new(
    "A node of the glb file is a group: each of its surfaces connected along their edges is a part, an object in the tet mesh. An object that does not come from a glb file is a group of its own.",
    "glb dosyasının bir düğümü bir gruptur: kenarlarından bağlı her yüzeyi bir parça, tet ağında bir nesnedir. glb'den gelmeyen nesne kendi başına bir gruptur.",
);
const PART_HINT: Text = Text::new(
    "The place among the group's accepted parts that are not removed; the part's name is on the right.",
    "Grubun kabul edilmiş ve çıkarılmamış parçaları içinde sıra; parçanın adı sağdadır.",
);

/// A group the Objects section offers to choose from (T1.34b; docs/mimari/girdi-parcalari.md "5."): a glb node with
/// the objects of its accepted parts in part order and the number of its parts, or an object of no group, alone.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    name: String,
    objects: Vec<u32>,
    parts: usize,
    glb: bool,
}

impl Choice {
    /// As the selector shows it: a group of more than one part by its name and parts, an object by its id and name.
    fn label(&self) -> String {
        match (self.parts, self.objects.as_slice()) {
            (1, [o]) => format!("{o}: {}", self.name),
            (parts, _) => tf!("{} ({parts} parts)", "{} ({parts} parça)", self.name),
        }
    }
}

/// The groups to choose from, in the order of their first objects: the glb groups, an object of none a group of its
/// own; and the choice and place of each object among them.
fn choices(names: &[String], groups: &[NodeGroup]) -> (Vec<Choice>, Vec<(u32, u32)>) {
    let n = names.len();
    let mut group_of = vec![u32::MAX; n];
    for (g, group) in groups.iter().enumerate() {
        for &o in group.objects.iter().flatten().filter(|&&o| (o as usize) < n) {
            group_of[o as usize] = g as u32;
        }
    }
    let (mut choices, mut choice_of, mut taken) = (Vec::new(), vec![(u32::MAX, 0); n], vec![false; groups.len()]);
    for o in 0..n as u32 {
        match group_of[o as usize] {
            u32::MAX => {
                choice_of[o as usize] = (choices.len() as u32, 0);
                choices.push(Choice { name: names[o as usize].clone(), objects: vec![o], parts: 1, glb: false });
            }
            g if !taken[g as usize] => {
                taken[g as usize] = true;
                let group = &groups[g as usize];
                let objects: Vec<u32> = group.objects.iter().flatten().copied().filter(|&x| (x as usize) < n).collect();
                for (k, &x) in objects.iter().enumerate() {
                    choice_of[x as usize] = (choices.len() as u32, k as u32);
                }
                choices.push(Choice { name: group.name.clone(), objects, parts: group.objects.len(), glb: true });
            }
            _ => {}
        }
    }
    (choices, choice_of)
}

/// The rows of the Objects panel's list and of the Audit panel's.
const LIST_ROWS: f32 = 10.0;
const AUDIT_ROWS: f32 = 6.0;

/// What the box count of the City panel allows (K56, T1.31).
const BOXES_HINT: Text = Text::new(
    "The box count has no limit. Memory and load time grow with the boxes; in a large city every change fills all the draw data again. The loaded city's triangles, tets and time are in the log, the GPU buffers and the buffer limit among the frame's numbers in Statistics. Measured limits: docs/mimari/buyuk-sehir.md.",
    "Kutu sayısının sınırı yok. Bellek ve yükleme süresi kutu sayısıyla büyür; büyük şehirde her değişiklik bütün çizim verisini yeniden doldurur. Yüklenen şehrin üçgen ve tet sayısı ile süresi kayıtta, GPU tamponları ve tampon sınırı İstatistik'in kare sayılarındadır. Ölçülen sınırlar: docs/mimari/buyuk-sehir.md.",
);

/// The scene size of the first phases and of Faz 3 in triangles (K7): a scene before its mesh past it has its counts
/// marked (T1.38d).
const SCENE_TRIANGLES: usize = 20_000;

/// The line of a section closed without the tet mesh, and what the button that builds it does (T1.38).
const NO_MESH: Text = Text::new(
    "Tet mesh not built: \"Build Tet Mesh\" at the top of the panel builds it.",
    "Tet ağı kurulmadı: panelin üstündeki \"Tet ağını kur\" ile kurulur.",
);
const BUILD_HINT: Text = Text::new(
    "Builds the scene's tet mesh: the objects enter the mesh in the Intersection Gap's mode, a city is loaded into the cells chosen in City. Once the mesh is built, Camera View, Motion, Build, Audit and Statistics open; later additions enter the mesh incrementally.",
    "Sahnenin tet ağını kurar: nesneler Kesişim yarığı'nın kipiyle ağa yerleşir, şehir Şehir'de seçili hücrelere yüklenir. Ağ kurulunca Kamera görüşü, Hareket, Kurma, Denetim ve İstatistik açılır; sonraki eklemeler ağa artımlı girer.",
);

/// What the gap mode does, as the source project's panel tells it.
const GAP_HINT: Text = Text::new(
    "On, an object cut across by an object loaded before it enters the mesh as an open shell gapped along the intersection; the intersection curve is no constraint. A gapped object is seen as an open wall in the camera view; its overlap is not reported. An open surface (plane) and a later object that touches or cuts it are placed with a gap even while the mode is off. Envelope: the gap opens enough to keep w (world units) away from the cutting surfaces and is triangulated from its boundary only. The choice holds while a scene is built and while objects move; it stays when the scene changes.",
    "Açıkken, kendinden önce yüklenen bir nesnenin enine kestiği nesne ağa kesişim boyunca yarıklı, açık bir kabuk olarak yerleşir; kesişim eğrisi kısıt olmaz. Yarıklı nesne kamera görüşünde açık duvar olarak görülür; örtüşmesi raporlanmaz. Açık yüzey (düzlem) ve ona değen ya da onu kesen sonraki nesne kip kapalıyken de yarıkla yerleşir. Zarf: yarık, kesen yüzeylerden w'den (dünya birimi) uzak kalacak kadar açılır ve yalnız sınırından üçgenlenir. Seçim sahne kurulurken de nesneler hareket ederken de geçerlidir; sahne değişince kalır.",
);

/// The Motion panel's sliders: their names and whether they translate (or turn).
const SLIDERS: [(Text, bool); 6] = [
    (Text::new("translate x", "öteleme x"), true),
    (Text::new("translate y", "öteleme y"), true),
    (Text::new("translate z", "öteleme z"), true),
    (Text::new("rotate x°", "dönme x°"), false),
    (Text::new("rotate y°", "dönme y°"), false),
    (Text::new("rotate z°", "dönme z°"), false),
];

/// What the panels ask of the window itself.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Fit,
    Vsync(bool),
    /// The free camera turns once round in `ROTATION_FRAMES` frames and their times are taken (the Statistics panel).
    MeasureRotation,
    /// The AI view's model from an export's folder (T3.4e): the window loads it on its device.
    LoadModel(PathBuf),
}

/// The frames of the measurement of a turn of the free camera.
pub const ROTATION_FRAMES: u32 = 120;

pub struct Panels {
    scene: usize,
    scene_size: u32,
    /// The general overlap scene of the training data the Scene panel loads (T3.4e3): its small bodies, how many of
    /// them are concave (T3.4j) and its seed.
    clutter_bodies: u32,
    clutter_concave: u32,
    clutter_seed: u64,
    /// The glb samples and their folder, or why there are none; the sample chosen last; the field of a file's path.
    samples: Result<SampleFolder, String>,
    sample: Option<usize>,
    pub glb_path: String,
    /// The Objects panel: the sample to add chosen last and the field of a file to add; the selected object, its solid
    /// mark and its own width as shown (the core thread's once it has carried out what was sent; the field keeps what
    /// is typed while it has the focus); the list, and whether it is shown from its top next.
    add_sample: Option<usize>,
    pub add_path: String,
    pub selected: u32,
    solid: bool,
    width: String,
    width_focus: bool,
    /// The groups the Objects section chooses among (T1.34b), the choice and place of each object among them, and the
    /// object of a glb group the core thread was last told is selected (`Command::Focus`; none for another object).
    choices: Vec<Choice>,
    choice_of: Vec<(u32, u32)>,
    focus_sent: Option<u32>,
    list: Vec<ListLine>,
    list_top: bool,
    /// The scene the selections were made in.
    scene_epoch: u64,
    /// The Audit panel's list of violations, and whether it is shown from its top next.
    audit: Vec<ListLine>,
    audit_top: bool,
    /// Whether the Statistics panel was open when the core thread was last told.
    stats_open: Option<bool>,
    /// The Build panel's slider and whether its step has not been sent yet (once a frame, one at a time).
    pub build_at: usize,
    pub build_waits: bool,
    layout: usize,
    pub boxes: u32,
    seed: u32,
    /// The cells the City panel loads a city into: its choice among `Cells::CHOICES`.
    cells: usize,
    /// The Motion section's update mode and the Gap section's mode; the object the Motion section moves and its sliders; the sliders of every object's
    /// pose as the core thread has them.
    mode: UpdateMode,
    gap: Gap,
    pub object: u32,
    pub sliders: Sliders,
    poses: Vec<Sliders>,
    /// The sliders moved and their pose has not been sent yet: one step is sent at a time.
    pub pose_waits: bool,
    /// The motion sequence to load; the step its slider is at and whether that has not been sent yet (once a frame,
    /// one at a time); whether playing stops at an overlap event.
    sequence: usize,
    pub sequence_at: u32,
    pub sequence_waits: bool,
    stop_at_event: bool,
    /// The tet mesh camera's inputs: the eye's vertex, the two angles of its look in degrees, whether it looks at the
    /// cube's centre instead (the angles then follow the core thread), its vertical angle in degrees and its aspect.
    eye: u32,
    yaw: f64,
    pitch: f64,
    centred: bool,
    angle: f64,
    aspect: f64,
    /// A random eye is asked for with this draw; the state of the draws.
    random: Option<u64>,
    draws: u64,
    /// The inputs changed and have not been sent yet: one camera is sent at a time.
    pub camera_waits: bool,
    /// The view follows the changes of the mesh and the camera.
    pub live: bool,
    /// The AI view (T3.4e): the model, its mode and threshold.
    pub ai: AiView,
    /// The arrays the core thread was last told to fill.
    filled: Fill,
    /// The window looks through the tet mesh camera, and the aspect the camera had before it did.
    pub through: bool,
    free_aspect: f64,
    /// Roaming (T1.32b; docs/mimari/gezer-kamera.md "4."): the eye is free and the keys and the mouse move it; whether
    /// the window looks from each view's camera while it looks through it; the speed in display units a second; a free
    /// eye asked for at a display position (the command line); where the free eye is, as the core thread last told it
    /// with the displacement not yet sent (the window's camera); that displacement.
    pub roam: bool,
    pub wait_view: bool,
    pub speed: f64,
    /// The free eye passes through the surfaces instead of stopping before them (T1.32c).
    pub through_walls: bool,
    /// The roaming z-buffer camera is the window's (T1.38b): where it stands in display units (none until the window
    /// gives it the camera it was looking through), its look's two angles in degrees and its speed a second.
    pub zbuffer: bool,
    pub z_at: Option<[f64; 3]>,
    pub z_yaw: f64,
    pub z_pitch: f64,
    pub z_speed: f64,
    /// The scene is without its tet mesh (T1.38), and the z-buffer camera's place the core thread was last told
    /// (`Command::Inside`; T1.38c).
    bare: bool,
    z_told: Option<[f64; 3]>,
    point: Option<[f64; 3]>,
    free_at: Option<[f64; 3]>,
    pending: [f64; 3],
    pub layers: Layers,
    pub look: Look,
    /// The clip plane's place on its axis, kept while the plane is off.
    clip_at: f32,
    pub vsync: bool,
    log: Log,
    /// Whether the right panel (the sections) and the left one (the log) are in sight: their tabs hide and show them.
    pub sections_open: bool,
    pub log_open: bool,
    /// The two panels' widths in points, as their edges were last dragged.
    sections_width: f32,
    log_width: f32,
    /// The group of sections shown (its place in `GROUPS`), and whether each section is open (by `Section as usize`).
    pub group: usize,
    section_open: [bool; Section::ALL.len()],
    /// The inner edges of the two panels in points as the last frame laid them out, the left one's and the right
    /// one's: the scene is clear between them.
    free: [f32; 2],
    /// The warnings that came while the log's panel was hidden: its tab counts them.
    unseen: usize,
}

/// What the panels show besides their own state.
pub struct Shown<'a> {
    pub status: &'a Status,
    pub names: &'a [String],
    /// The lines of the frame's numbers.
    pub numbers: &'a [String],
    /// The subsegments of intersection curves in the mesh, if the draw data counted them.
    pub curves: Option<usize>,
    /// The core thread has carried out everything sent: its status is of the panels as they are.
    pub idle: bool,
    /// The direction the free camera looks along, and the width to height ratio of the tet mesh camera while the window
    /// looks through it: the window's, or the AI view's training frame's (T3.4e).
    pub free_look: [f32; 3],
    pub through_aspect: f64,
    /// The AI view's camera, whether its model has the scene's faces and its last answer.
    pub ai_camera: Option<ViewCamera>,
    pub ai_scene: bool,
    pub ai_peek: Option<&'a Peek>,
    /// Why the reading model cannot read the scene, if it cannot (T3.4r2).
    pub ai_refuses: Option<&'a str>,
    /// The line of the last comparison with the GPU, and whether it found a difference away from a boundary.
    pub compared: Option<&'a (String, bool)>,
    /// The line of the last measurement of a turn of the free camera.
    pub rotation: Option<&'a str>,
    /// The mean interval of the last frames in milliseconds, 0 before there is one.
    pub frame_ms: f64,
    /// There is a camera of a last view to look through.
    pub viewed: bool,
    /// The window's size in pixels.
    pub pixels: [u32; 2],
}

/// The window's camera (T1.38b; docs/mimari/agsiz-sahne.md "6."): the free one about the scene (`orbit.rs`), the
/// roaming z-buffer camera, or the tet mesh camera's (the Camera view section's "Kameradan bak"). The strip over the
/// scene chooses among them, as Blender's 3D view's header does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCamera {
    Free,
    Zbuffer,
    Tet,
}

/// The kinds of the window's camera as the strip over the scene names them, with what each is.
const WINDOW_CAMERAS: [(WindowCamera, Text, Text); 3] = [
    (
        WindowCamera::Free,
        Text::new("Free", "Serbest"),
        Text::new(
            "A camera that turns about the scene: the left button turns it, the right or middle button pans, the wheel zooms",
            "Sahnenin çevresinde dönen kamera: sol tuş döndürür, sağ ya da orta tuş kaydırır, tekerlek yaklaştırır",
        ),
    ),
    (WindowCamera::Zbuffer, Text::new("Z-buffer Roam", "Z-buffer gezer"), Z_HELP),
    (
        WindowCamera::Tet,
        Text::new("Tet Camera", "Tet kamerası"),
        Text::new(
            "The view from the tet mesh camera's eye (Camera View's \"Look Through Camera\"): the visible parts drawn are tet mesh visibility",
            "Tet ağı kamerasının gözünden bakış (Kamera görüşü'nün \"Kameradan bak\"ı): çizilen görünen kısımlar tet ağı görünürlüğüdür",
        ),
    ),
];
const Z_HELP: Text = Text::new(
    "Surfaces are drawn opaque with the depth buffer (z-buffer); the eye is not tied to the tet mesh and passes through walls. A rendering, not tet mesh visibility.\n\
W S: forward, back · A D: left, right · E or Space: up · Q or C: down · Shift: 5 times faster\n\
The mouse looks while the right button is held · a click on the scene captures the mouse, Esc releases it · the wheel changes the speed",
    "Yüzeyler opak, derinlik tamponuyla çizilir (z-buffer); göz tet ağına bağlı değildir, duvardan geçer. Bir görüntülemedir, tet ağı görünürlüğü değildir.\n\
W S: ileri, geri · A D: sola, sağa · E ya da Boşluk: yukarı · Q ya da C: aşağı · Shift: 5 kat hızlı\n\
Sağ tuş basılıyken fare bakar · sahneye tıklama fareyi yakalar, Esc bırakır · tekerlek hızı değiştirir",
);

/// The kinds of the tet mesh camera's eye the Camera view section chooses among, each with what it is: at a vertex of
/// the mesh (index 0), or roaming (index 1; `Panels::roam`).
const EYES: [(Text, Text); 2] = [(Text::new("Vertex Eye", "Köşe gözü"), VERTEX_HELP), (Text::new("Roaming Eye", "Gezer göz"), ROAM_HELP)];
const EYE_HINT: Text = Text::new(
    "The kind of eye of the tet mesh camera that finds the visibility. The chosen kind's options are beside and below it; the look, the view angle and the view are common to every kind.",
    "Görünürlüğü tespit eden tet ağı kamerasının göz türü. Seçilen türün seçenekleri hemen yanında ve altındadır; bakış, görüş açısı ve görüş bütün türlerde ortaktır.",
);
const VERTEX_HELP: Text = Text::new(
    "The eye is at a vertex of the mesh: it is chosen by its number and, if the vertex is an object's, moves with the object. The visible parts are tet mesh visibility.",
    "Göz ağın bir köşesindedir: numarasıyla seçilir, köşesi bir nesneninse nesneyle birlikte taşınır. Görünen kısımlar tet ağı görünürlüğüdür.",
);

/// The controls of roaming, as the panel's hint tells them.
const ROAM_HELP: Text = Text::new(
    "The eye is a point free of the mesh (free eye); the visible parts are still tet mesh visibility.\n\
W S: forward, back along the look · A D: left, right · E or Space: up · Q or C: down · Shift: 5 times faster\n\
The mouse looks while the right button is held · looking through the camera, a click on the scene captures the mouse, Esc releases it · the wheel changes the speed",
    "Göz ağdan bağımsız bir noktadır (serbest göz); görünen kısımlar yine tet ağı görünürlüğüdür.\n\
W S: bakış yönünde ileri, geri · A D: sola, sağa · E ya da Boşluk: yukarı · Q ya da C: aşağı · Shift: 5 kat hızlı\n\
Sağ tuş basılıyken fare bakar · Kameradan bakarken sahneye tıklama fareyi yakalar, Esc bırakır · tekerlek hızı değiştirir",
);

/// The colours of a camera view, as the layer draws them.
const VIEW_LEGEND: [[(Text, [u8; 3]); 3]; 2] = [
    [
        (Text::new("eye and frustum", "göz ve frustum"), [255, 224, 102]),
        (Text::new("edge of the visible part", "görünen kısmın sınırı"), [255, 255, 255]),
        (Text::new("silhouette", "silüet"), [125, 249, 255]),
    ],
    [
        (Text::new("trace", "iz"), [255, 92, 138]),
        (Text::new("seen from outside (part colour)", "dıştan görülen (parça rengi)"), [71, 154, 235]),
        (Text::new("seen from inside (dark tone)", "içten görülen (koyu ton)"), [58, 89, 120]),
    ],
];
/// The colour of a line that tells of a failure, and of the overlaps line after a step with overlap events.
const ERROR: egui::Color32 = egui::Color32::from_rgb(255, 107, 107);
/// The colour of a warning of a surface or of the reader in the Objects panel's list (the log's).
const CAUTION: egui::Color32 = egui::Color32::from_rgb(255, 209, 102);
const EVENT: egui::Color32 = egui::Color32::from_rgb(255, 214, 10);

/// The constraint segments' colours by their status, as the layer draws them.
const LEGEND: [(Text, [u8; 3]); 5] = [
    (Text::new("present", "kendiliğinden"), [155, 229, 100]),
    (Text::new("R1", "R1"), [76, 201, 240]),
    (Text::new("R2", "R2"), [199, 125, 255]),
    (Text::new("split", "bölünmüş"), [255, 159, 28]),
    (Text::new("missing", "eksik"), [255, 59, 48]),
];

/// A row of colours with their names, in small letters: it keeps its height whatever the panel's width.
fn legend(ui: &mut egui::Ui, colors: &[(Text, [u8; 3])]) {
    let row = egui::vec2(ui.available_width(), ui.text_style_height(&egui::TextStyle::Small));
    ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(row);
        ui.spacing_mut().item_spacing.x = 3.0;
        for &(name, [r, g, b]) in colors {
            ui.colored_label(egui::Color32::from_rgb(r, g, b), "■");
            ui.small(name.get());
        }
    });
}

/// A status area: `rows` high whatever it holds; the text wraps, and a longer one scrolls inside.
pub(crate) fn area(ui: &mut egui::Ui, id: &str, text: &str, rows: usize, color: Option<egui::Color32>) {
    let size = egui::vec2(ui.available_width(), rows as f32 * ui.text_style_height(&egui::TextStyle::Body));
    ui.allocate_ui(size, |ui| {
        egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
            let text = egui::RichText::new(text);
            ui.add(egui::Label::new(match color {
                Some(color) => text.color(color),
                None => text,
            }).wrap());
        });
    });
}

/// A list of lines `rows` high whatever it holds; a longer one scrolls inside, from its top when `top` is set.
fn lines_area(ui: &mut egui::Ui, id: &str, lines: &[ListLine], rows: f32, top: bool) {
    grouped_lines_area(ui, id, lines, &[], rows, top, 0);
}

/// A line of a list in its look.
fn list_line(ui: &mut egui::Ui, line: &ListLine) {
    let text = egui::RichText::new(&line.text).small();
    let text = match line.look {
        LineLook::Plain => text,
        LineLook::Placement => text.weak(),
        LineLook::Caution => text.color(CAUTION),
        LineLook::Refused => text.color(ERROR),
        LineLook::Sum | LineLook::Group => text.strong(),
    };
    ui.add(egui::Label::new(text).wrap());
}

/// A list `rows` high whose glb groups open and close (T1.34b): the row of a group is a header, open at first in each
/// scene (`epoch`), over the lines of its parts; `focus`, the selected object's lines, goes under its group's row unless
/// they are there already.
fn grouped_lines_area(ui: &mut egui::Ui, id: &str, lines: &[ListLine], focus: &[ListLine], rows: f32, top: bool, epoch: u64) {
    let size = egui::vec2(ui.available_width(), rows * ui.text_style_height(&egui::TextStyle::Body));
    ui.allocate_ui(size, |ui| {
        let mut area = egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]);
        if top {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
            let mut k = 0;
            while k < lines.len() {
                let line = &lines[k];
                let Some(g) = line.group.filter(|_| line.look == LineLook::Group) else {
                    list_line(ui, line);
                    k += 1;
                    continue;
                };
                let end = k + 1 + lines[k + 1..].iter().take_while(|l| l.group == Some(g) && l.look != LineLook::Group).count();
                let parts = &lines[k + 1..end];
                let focused = focus.first().is_some_and(|f| f.group == Some(g) && !parts.iter().any(|p| p.text == f.text));
                let header = egui::CollapsingHeader::new(egui::RichText::new(&line.text).small().strong()).id_salt((id, epoch, g)).default_open(true);
                header.show(ui, |ui| {
                    for part in parts.iter().chain(if focused { focus } else { &[] }) {
                        list_line(ui, part);
                    }
                });
                k = end;
            }
        });
    });
}

/// The file a path field names: white space and the quotes a copied path comes with go.
pub(crate) fn file_of(field: &str) -> Option<PathBuf> {
    let path = field.trim().trim_matches('"');
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// A status line: one row high whatever it holds; longer text is cut and shown whole in its tooltip.
fn line(ui: &mut egui::Ui, text: &str) {
    line_in(ui, text, None);
}

/// A status line in a colour of its own.
fn line_in(ui: &mut egui::Ui, text: &str, color: Option<egui::Color32>) {
    let size = egui::vec2(ui.available_width(), ui.text_style_height(&egui::TextStyle::Body));
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(size);
        if !text.is_empty() {
            let rich = egui::RichText::new(text);
            ui.add(egui::Label::new(color.map_or(rich.clone(), |c| rich.color(c))).truncate()).on_hover_text(text);
        }
    });
}

/// The tab of a panel, as Blender's regions have one: a small button with an arrow at `at` (its top left corner)
/// that hides the panel while it is `open` and shows it otherwise. `side` is 1 for the panel on the right (its tab
/// stands left of it) and -1 for the one on the left. `unseen` warnings, which came while the panel was hidden,
/// colour the tab and are counted on its scene side (the left panel's: the log). True when it was clicked.
fn tab(ctx: &egui::Context, id: &str, at: egui::Pos2, open: bool, side: f32, unseen: usize) -> bool {
    let area = egui::Area::new(egui::Id::unique(id)).order(egui::Order::Foreground).fixed_pos(at).fade_in(false);
    area.show(ctx, |ui| {
        let count = (unseen > 0 && side < 0.0).then(|| {
            let text = if unseen > 99 { "99+".to_string() } else { unseen.to_string() };
            ui.painter().layout_no_wrap(text, egui::FontId::proportional(11.0), egui::Color32::BLACK)
        });
        let room = count.as_ref().map_or(0.0, |galley| galley.size().x + 8.0);
        let (rect, response) = ui.allocate_exact_size(TAB + egui::vec2(room, 0.0), egui::Sense::click());
        let hint = match (open, unseen) {
            (true, _) => t!("Hide Panel", "Paneli gizle").to_string(),
            (false, 0) => t!("Show Panel", "Paneli göster").to_string(),
            (false, n) => tf!("Show Panel: {n} unseen warnings", "Paneli göster: görülmemiş {n} uyarı"),
        };
        let response = response.on_hover_text(hint);
        let warned = egui::Color32::from_rgb(CAUTION.r(), CAUTION.g(), CAUTION.b());
        let (fill, arrow) = match (count.is_some(), response.hovered()) {
            (true, _) => (warned, egui::Color32::BLACK),
            (false, true) => (egui::Color32::from_rgba_unmultiplied(74, 80, 92, 240), egui::Color32::WHITE),
            (false, false) => (egui::Color32::from_rgba_unmultiplied(40, 44, 52, 220), egui::Color32::from_gray(190)),
        };
        // Rounded on the side away from the panel.
        let corners = if side > 0.0 { egui::CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 } } else { egui::CornerRadius { ne: 5, se: 5, nw: 0, sw: 0 } };
        ui.painter().rect_filled(rect, corners, fill);
        // The arrow points where a click sends the panel: to its edge of the window, or back into it.
        let arrow_at = egui::pos2(rect.left() + TAB.x / 2.0, rect.center().y);
        chevron(ui.painter(), arrow_at, if open { side } else { -side }, arrow);
        if let Some(galley) = count {
            let at = egui::pos2(rect.left() + TAB.x + 2.0, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, egui::Color32::BLACK);
        }
        response.clicked()
    })
    .inner
}

impl Panels {
    pub fn new(vsync: bool) -> Self {
        Self {
            scene: 0,
            scene_size: 500,
            clutter_bodies: crate::labels::CLUTTER_BODIES,
            clutter_concave: 0,
            clutter_seed: 1,
            samples: Err(t!("glb samples not looked for", "glb örnekleri aranmadı").into()),
            sample: None,
            glb_path: String::new(),
            add_sample: None,
            add_path: String::new(),
            selected: 0,
            solid: false,
            width: String::new(),
            width_focus: false,
            choices: Vec::new(),
            choice_of: Vec::new(),
            focus_sent: None,
            list: Vec::new(),
            list_top: false,
            scene_epoch: 0,
            build_at: 0,
            build_waits: false,
            audit: Vec::new(),
            audit_top: false,
            stats_open: None,
            layout: 0,
            boxes: 200,
            seed: 1,
            cells: 0,
            mode: UpdateMode::Local,
            gap: Gap::Off,
            object: 0,
            sliders: REST,
            poses: Vec::new(),
            pose_waits: false,
            sequence: 0,
            sequence_at: 0,
            sequence_waits: false,
            stop_at_event: true,
            // As the source project's viewer starts: cube corner 0 looks at the centre, and its view follows.
            eye: 0,
            yaw: 0.0,
            pitch: 0.0,
            centred: true,
            angle: 60.0,
            aspect: 1.78,
            random: None,
            draws: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |t| t.as_nanos() as u64 | 1),
            camera_waits: true,
            live: true,
            ai: AiView::default(),
            filled: Fill { model: false, ..LAYERS.fill() },
            through: false,
            free_aspect: 1.78,
            roam: false,
            wait_view: false,
            speed: roam::SPEED,
            through_walls: false,
            zbuffer: false,
            z_at: None,
            z_yaw: 0.0,
            z_pitch: 0.0,
            z_speed: roam::SPEED,
            bare: false,
            z_told: None,
            point: None,
            free_at: None,
            pending: [0.0; 3],
            layers: LAYERS,
            look: Look::default(),
            clip_at: 0.0,
            vsync,
            log: Log::default(),
            sections_open: true,
            log_open: true,
            sections_width: WIDTH,
            log_width: LOG_WIDTH,
            group: 0,
            section_open: [true; Section::ALL.len()],
            free: [0.0, f32::MAX],
            unseen: 0,
        }
    }

    /// The panels as a person's window starts them (K137; paneller.md "6."): the City panel's floored city of 200 boxes
    /// and seed 1, the camera's visibility the only layer, the vertex eye `WINDOW_EYE` looking at the centre (K138),
    /// and the window looking through it. A script starts as `new` does.
    pub fn start_window(&mut self) {
        (self.layout, self.boxes, self.seed) = (LAYOUTS.iter().position(|&l| l == CityLayout::ApartFloor).unwrap_or(0), 200, 1);
        self.layers = WINDOW_LAYERS;
        self.set_camera(WINDOW_EYE, None, 60.0, self.aspect);
        self.set_through(true);
    }

    /// The panels as they are kept between runs (`settings.rs`): the widths in whole points.
    pub fn settings(&self) -> Settings {
        let closed = Section::ALL.into_iter().filter(|s| !self.section_open[*s as usize]).map(|s| s.names().1.to_string()).collect();
        let language = Lang::now();
        Settings { sections_open: self.sections_open, log_open: self.log_open, sections_width: self.sections_width.round(), log_width: self.log_width.round(), group: self.group, closed, language }
    }

    /// The panels as they were left, in the language they were left in. What does not fit today's panels is brought
    /// to them: a width into its range, a group that is not there to the one shown; a section's key that is not known
    /// closes nothing.
    pub fn apply(&mut self, kept: &Settings) {
        kept.language.set();
        (self.sections_open, self.log_open) = (kept.sections_open, kept.log_open);
        (self.sections_width, self.log_width) = (kept.sections_width.clamp(WIDTH, WIDEST), kept.log_width.clamp(LOG_LEAST, WIDEST));
        self.group = if kept.group < GROUPS.len() { kept.group } else { self.group };
        for section in Section::ALL {
            self.section_open[section as usize] = !kept.closed.iter().any(|key| key == section.names().1);
        }
    }

    /// Shows the group of sections of a name (`--group`): its key (view, motion, tools), or its Turkish name in small
    /// letters without its accents (gorus, hareket, araclar); another name changes nothing.
    pub fn show_group(&mut self, name: &str) {
        let plain = |s: &str| s.to_lowercase().replace('ö', "o").replace('ü', "u").replace('ç', "c").replace('ş', "s").replace('ı', "i").replace('ğ', "g");
        self.group = GROUPS.iter().position(|(title, key, _)| *key == name || plain(title.tr) == plain(name)).unwrap_or(self.group);
    }

    /// Shows the group of the Statistics section, as its tab does: the numbers that take a pass over the mesh are
    /// asked for while that section is in sight (a measurement of the frame times the pass).
    pub fn show_statistics(&mut self) {
        self.group = GROUPS.iter().position(|(_, _, sections)| sections.contains(&Section::Stats)).unwrap_or(self.group);
    }

    /// Whether a place across the window (in points) is on the inner edge of a panel in sight: a press there is the
    /// panel's, whose edge a drag moves, and not the scene's.
    pub fn at_edge(&self, x: f32) -> bool {
        (self.log_open && (x - self.free[0]).abs() <= EDGE_GRAB) || (self.sections_open && (x - self.free[1]).abs() <= EDGE_GRAB)
    }

    /// The AI view frames the tet mesh camera (T3.4e): the view is on with its training frame and the window looks
    /// through the camera. The camera's aspect is then the frame's, from the first view on.
    pub fn framing(&self, cells: usize) -> bool {
        self.ai.framed(cells, self.through || self.asks_through_zbuffer())
    }

    /// Without the tet mesh the AI view asks its model with the z-buffer camera (T1.38c; agsiz-sahne.md "7."): the
    /// window looks through the model's camera while it looks through the z-buffer camera.
    fn asks_through_zbuffer(&self) -> bool {
        self.bare && self.zbuffer
    }

    /// The training frame is drawn: the AI view frames the camera and there is a camera to look through (`viewed`:
    /// the last view's; before the first view the window keeps the free camera).
    pub fn framed(&self, cells: usize, viewed: bool) -> bool {
        let roaming = !self.ai.same_pose(cells) && (self.roam_camera(1.0).is_some() || (self.asks_through_zbuffer() && self.z_at.is_some()));
        self.framing(cells) && (viewed || roaming)
    }

    /// The pixels the scene is drawn in (left, top, width, height) of a window of `pixels`: all of it, or the AI
    /// view's training frame. The frame is in the middle of the window, or of what the panels in sight leave of it
    /// while it keeps clear of them (`AiView::clear`; yapay-zeka-gorusu.md "3.").
    pub fn scene_rect(&self, cells: usize, viewed: bool, [width, height]: [u32; 2], pixels_per_point: f32) -> [u32; 4] {
        if !self.framed(cells, viewed) {
            return [0, 0, width, height];
        }
        let (left, span) = if self.ai.clear { self.clear_span(width, pixels_per_point) } else { (0, width) };
        crate::ai::training_box(left, span, height)
    }

    /// The pixels between the panels in sight (left, width) of a window `width` pixels wide; the whole window if
    /// they leave too little of it.
    fn clear_span(&self, width: u32, pixels_per_point: f32) -> (u32, u32) {
        let pixel = |points: f32| (points * pixels_per_point).round().clamp(0.0, width as f32) as u32;
        let (left, right) = (pixel(self.free[0]), pixel(self.free[1]));
        if right >= left + LEAST_CLEAR { (left, right - left) } else { (0, width) }
    }

    /// The line over the scene (docs/mimari/paneller.md "5."): the frame rate, the eye and where it is, the camera
    /// the window looks through, and what the core thread is doing.
    pub fn hud_line(&self, shown: &Shown) -> String {
        let status = shown.status;
        let rate = if shown.frame_ms > 0.0 { tf!("{:.0} fps", "{:.0} kare/s", 1e3 / shown.frame_ms) } else { t!("– fps", "– kare/s").to_string() };
        // Without the tet mesh there is no tet mesh camera: the window has the free one (T1.38).
        let eye = if status.bare.is_some() {
            t!("tet mesh not built", "tet ağı kurulmadı").to_string()
        } else if self.roam {
            let at = self.free_at.map_or(t!("waiting for its position", "konum bekleniyor").to_string(), |p| format!("{:.3}, {:.3}, {:.3}", p[0], p[1], p[2]));
            let wall = if status.camera.is_some_and(|c| c.at_wall) { t!(", at a wall", ", duvarın önünde") } else { "" };
            tf!("roaming eye {at}{wall}", "gezer göz {at}{wall}")
        } else {
            tf!("vertex eye {}", "köşe gözü {}", self.eye)
        };
        let look = match self.window_camera() {
            WindowCamera::Zbuffer => {
                let at = self.z_at.map_or(t!("waiting for its position", "konum bekleniyor").to_string(), |p| format!("{:.3}, {:.3}, {:.3}", p[0], p[1], p[2]));
                tf!("z-buffer roam {at}", "z-buffer gezer {at}")
            }
            WindowCamera::Tet if status.bare.is_none() => t!("through the camera", "kameradan bakış").to_string(),
            _ => t!("free camera", "serbest kamera").to_string(),
        };
        let busy = status.busy.map_or(String::new(), |busy| format!(" · {busy}"));
        format!("{rate} · {eye} · {look}{busy}")
    }

    /// The arrays the core thread fills: the layers' that are on, and the model's faces while the AI view is on.
    pub fn fill(&self) -> Fill {
        Fill { model: self.ai.wants_faces() || self.zbuffer, ..self.layers.fill() }
    }

    /// The arrays to fill as the core thread is told them at the start.
    pub fn fill_sent(&mut self) -> Fill {
        self.filled = self.fill();
        self.filled
    }

    /// What of the AI view's camera and scene is outside the model's training (`ai::outside_training`): the eye roams
    /// through the walls, the camera's angle and aspect, the Gap section's mode.
    /// Without the tet mesh the eye is the z-buffer camera's, which passes through the walls: instead of the roaming
    /// eye's choice the line tells when it stands inside an object, as the core thread found (`inside`; T1.38c).
    fn outside_training(&self, camera: Option<ViewCamera>, inside: bool) -> Vec<String> {
        let through_walls = !self.bare && self.roam && self.through_walls;
        let mut outside = camera.map_or(Vec::new(), |c| crate::ai::outside_training(through_walls, (c.angle as f64).to_degrees(), c.aspect as f64, self.gap));
        if self.bare && inside && camera.is_some() {
            outside.insert(0, t!("the eye inside a body (outside the bodies in training)", "göz bir cismin içinde (eğitimde cisimlerin dışında)").to_string());
        }
        outside
    }

    /// The AI view's line as its panel shows it (a script prints it).
    pub fn ai_line(&self, status: &Status, camera: Option<ViewCamera>, scene: bool, refuses: Option<&str>, peek: Option<&Peek>) -> String {
        let outside = self.outside_training(camera, status.inside);
        self.ai.line(&AiShown { cells: status.cells, source: status.source.as_ref(), camera, outside: &outside, scene, refuses, peek, live: self.live, bare: self.bare })
    }

    /// The glb samples the panels offer, or why there are none (`SampleFolder::find`).
    pub fn set_samples(&mut self, samples: Result<SampleFolder, String>) {
        self.samples = samples;
    }

    /// A file dropped on the window: its path goes in the field.
    pub fn set_glb_path(&mut self, path: &Path) {
        self.glb_path = path.display().to_string();
    }

    /// The file the field names: white space and the quotes a copied path comes with go.
    fn glb_file(&self) -> Option<PathBuf> {
        file_of(&self.glb_path)
    }

    /// The groups the Objects section chooses among, made again with the objects' names and the scene's glb groups.
    pub fn set_groups(&mut self, names: &[String], groups: &[NodeGroup]) {
        (self.choices, self.choice_of) = choices(names, groups);
    }

    /// The Objects panel's list as the core thread made it.
    pub fn set_list(&mut self, list: ObjectList) {
        self.list_top |= list.from_top;
        self.list = list.lines;
    }

    /// The selections follow the scene (kaynak:docs/mimari/goruntuleyici.md "Paneller"): a new scene puts the object
    /// selectors on its first object (the Motion panel's on a city's middle object) and the sliders at rest; an object
    /// change keeps them, unless their object was removed: then they go to the first object.
    pub fn follow(&mut self, status: &Status) {
        self.bare = status.bare.is_some();
        let first = (0..status.objects as u32).find(|o| !status.removed.contains(o)).unwrap_or(0);
        if status.scene_epoch != self.scene_epoch {
            self.scene_epoch = status.scene_epoch;
            self.z_told = None;
            self.new_scene(status.middle.unwrap_or(first));
            self.selected = first;
            return;
        }
        let gone = |o: u32| status.removed.contains(&o) || o as usize >= status.objects;
        if gone(self.selected) {
            self.selected = first;
        }
        if gone(self.object) {
            self.object = first;
        }
    }

    /// The Objects panel's list: ten rows high whatever it holds; a longer one scrolls inside. A new scene's list is
    /// shown from its top; a change's is left where it was scrolled.
    fn show_list(&mut self, ui: &mut egui::Ui, focus: &[ListLine]) {
        let top = std::mem::take(&mut self.list_top);
        grouped_lines_area(ui, "object list", &self.list, focus, LIST_ROWS, top, self.scene_epoch);
    }

    /// The Audit panel's list as the core thread made it: shown from its top.
    pub fn set_audit(&mut self, lines: Vec<ListLine>) {
        (self.audit, self.audit_top) = (lines, true);
    }

    /// The look the command line asks for.
    pub fn set_look(&mut self, look: Look) {
        self.clip_at = look.clip.map_or(self.clip_at, |(_, at)| at);
        self.look = look;
    }

    /// Entries of the log; a new scene starts it again.
    pub fn log(&mut self, restart: bool, entries: impl IntoIterator<Item = Entry>) {
        if restart {
            self.log.clear();
            self.unseen = 0;
        }
        let entries: Vec<Entry> = entries.into_iter().collect();
        // Hidden, the log's tab counts the warnings that come.
        if !self.log_open {
            self.unseen += entries.iter().filter(|entry| entry.tone.warning()).count();
        }
        self.log.add(entries);
    }

    /// The city the City panel describes.
    pub fn city(&self) -> City {
        City::boxes(LAYOUTS[self.layout], self.boxes, self.seed as u64)
    }

    /// The step the Motion panel's sliders ask for: the pose they give the selected object.
    pub fn slide(&self) -> Command {
        Command::Slide { object: self.object, sliders: self.sliders }
    }

    /// A new scene has new objects: the Motion panel goes to the given object at rest.
    pub fn new_scene(&mut self, object: u32) {
        (self.object, self.sliders, self.pose_waits) = (object, REST, false);
    }

    /// The gap mode the command line asks for.
    pub fn set_gap(&mut self, gap: Gap) {
        self.gap = gap;
    }

    /// The gap mode chosen in the Gap section.
    pub fn gap(&self) -> Gap {
        self.gap
    }

    /// The sliders of every object's pose as the core thread has them.
    pub fn set_poses(&mut self, poses: Vec<Sliders>) {
        self.poses = poses;
    }

    /// The warnings and notifications: a panel of their own, always shown, the newest entry first.
    pub fn show_log(&mut self, ui: &mut egui::Ui) {
        ui.heading(t!("Warnings and Notifications", "Uyarılar ve bildirimler"));
        ui.horizontal(|ui| {
            let (warnings, notices) = self.log.counts();
            ui.label(tf!("{warnings} warnings · {notices} notifications", "{warnings} uyarı · {notices} bildirim"));
            if ui.button(t!("Clear", "Temizle")).clicked() {
                self.log.clear();
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("log lines").auto_shrink([false, false]).show(ui, |ui| {
            if self.log.is_empty() {
                ui.weak(t!("No entries.", "Kayıt yok."));
            }
            for entry in self.log.entries() {
                let text = egui::RichText::new(&entry.text).small();
                let text = match entry.tone.color() {
                    Some([r, g, b]) => text.color(egui::Color32::from_rgb(r, g, b)),
                    None => text,
                };
                ui.add(egui::Label::new(text).wrap());
                ui.add_space(3.0);
            }
        });
    }

    /// The camera the Camera view panel describes. A random eye and a free eye's position are asked for once; while it
    /// roams the eye moves by the displacement not sent yet.
    pub fn camera(&mut self) -> CameraAsk {
        let eye = match (self.point.take(), self.roam) {
            (Some(at), _) => EyeAsk::Point(at),
            (None, true) => EyeAsk::Move { by: std::mem::take(&mut self.pending), through_walls: self.through_walls },
            (None, false) => self.random.take().map_or(EyeAsk::Vertex(self.eye), EyeAsk::Random),
        };
        let aim = if self.centred { Aim::Centre } else { Aim::Angles { yaw: self.yaw, pitch: self.pitch } };
        CameraAsk::Panel { eye, aim, angle: self.angle, aspect: self.aspect }
    }

    /// The cells the City panel loads the next city into, as if chosen by hand (the command line; the caller tells the
    /// core thread).
    pub fn set_cells(&mut self, cells: Cells) {
        self.cells = Cells::CHOICES.iter().position(|&c| c == cells).unwrap_or(0);
    }

    /// The city the City panel creates next, as if chosen by hand (the command line's `--city`, `--layout`, `--seed`):
    /// the panel shows the city the window loads.
    pub fn set_city(&mut self, city: City) {
        self.layout = LAYOUTS.iter().position(|&l| l == city.layout).unwrap_or(0);
        (self.boxes, self.seed) = (city.objects, city.seed.min(MAX_SEED) as u32);
    }

    /// The vertex the eye stands at, as its field chooses it: the look turns to the cube's centre, as for a random eye,
    /// and the view is taken from the eye so turned (the camera and its look go to the core thread in one ask).
    fn choose_eye(&mut self, eye: u32) {
        (self.eye, self.centred, self.camera_waits) = (eye, true, true);
    }

    /// The camera the command line asks for, as if the panel's inputs were set by hand.
    pub fn set_camera(&mut self, eye: u32, look: Option<(f64, f64)>, angle: f64, aspect: f64) {
        (self.eye, self.centred, self.angle, self.aspect, self.camera_waits) = (eye, look.is_none(), angle, aspect, true);
        (self.yaw, self.pitch) = look.unwrap_or((self.yaw, self.pitch));
    }

    /// Roaming on or off, as the panel's box sets it: on, the eye is freed where it stands; off, it goes back to the
    /// vertex of its number (T1.32b).
    pub fn set_roam(&mut self, on: bool) {
        (self.roam, self.pending, self.free_at, self.point, self.camera_waits) = (on, [0.0; 3], None, None, true);
    }

    /// Where the free eye is for the window, once the core thread has told it (T1.32b).
    pub fn free_at(&self) -> Option<[f64; 3]> {
        self.free_at.filter(|_| self.roam)
    }

    /// A free eye at a display position, as if roamed to by hand (the command line; T1.32b).
    pub fn set_free_eye(&mut self, at: [f64; 3]) {
        (self.roam, self.point, self.pending, self.free_at, self.camera_waits) = (true, Some(at), [0.0; 3], None, true);
    }

    /// One frame of roaming (docs/mimari/gezer-kamera.md "4."): once the core thread has carried out everything sent,
    /// the free eye is where it says with the displacement not yet sent; then the mouse's motion of the frame turns
    /// the look (and lets the centre go, as the sliders do) and the keys held move the eye for `dt` seconds. A change
    /// is sent as one camera at a time.
    pub fn roam_step(&mut self, status: &Status, idle: bool, keys: &Keys, turn: [f64; 2], dt: f64) {
        if !self.roam {
            return;
        }
        if idle && let Some(at) = status.camera.and_then(|c| c.free) {
            self.free_at = Some([0, 1, 2].map(|k| at[k] + self.pending[k]));
        }
        if turn != [0.0; 2] {
            (self.yaw, self.pitch) = roam::turned(self.yaw, self.pitch, turn[0], turn[1]);
            (self.centred, self.camera_waits) = (false, true);
        }
        let (yaw, pitch) = self.looking();
        let d = roam::displacement(keys, yaw, pitch, self.speed, dt);
        if d != [0.0; 3] {
            (0..3).for_each(|k| self.pending[k] += d[k]);
            if let Some(at) = &mut self.free_at {
                (0..3).for_each(|k| at[k] += d[k]);
            }
            self.camera_waits = true;
        }
    }

    /// The two angles the camera looks along: the panel's, or from the free eye at the centre while it looks there.
    fn looking(&self) -> (f64, f64) {
        match self.free_at {
            Some(at) if self.centred => angles_of(at.map(|c| -c)).unwrap_or((self.yaw, self.pitch)),
            _ => (self.yaw, self.pitch),
        }
    }

    /// The window's camera while it roams and looks through the tet mesh camera without waiting for the views: at the
    /// free eye as the panels have moved it, looking along the panel's look with its vertical angle. None before the
    /// core thread has told where the free eye is.
    pub fn roam_camera(&self, aspect: f32) -> Option<ViewCamera> {
        let at = self.free_at.filter(|_| self.roam && self.through && !self.wait_view)?;
        let (yaw, pitch) = self.looking();
        let (look, up) = look_of(yaw, pitch);
        let f = |v: [f64; 3]| v.map(|c| c as f32);
        Some(ViewCamera { eye: f(at), look: f(look), up: f(up), angle: self.angle.to_radians() as f32, aspect })
    }

    /// Looks through the tet mesh camera, or lets the free camera go. While the window looks through it the camera
    /// has the window's aspect; afterwards the aspect it had before.
    pub fn set_through(&mut self, through: bool) {
        if through {
            self.zbuffer = false;
        }
        if through != self.through {
            self.through = through;
            if through {
                self.free_aspect = self.aspect;
            } else {
                (self.aspect, self.camera_waits) = (self.free_aspect, true);
            }
        }
    }

    /// The window's camera (T1.38b).
    pub fn window_camera(&self) -> WindowCamera {
        match (self.zbuffer, self.through) {
            (true, _) => WindowCamera::Zbuffer,
            (false, true) => WindowCamera::Tet,
            (false, false) => WindowCamera::Free,
        }
    }

    /// The window's camera as the strip over the scene chooses it. The z-buffer camera keeps where it was left; the
    /// tet mesh camera is the Camera view section's "Kameradan bak", the same choice. The other panels' choices stay.
    pub fn set_window_camera(&mut self, kind: WindowCamera) {
        match kind {
            WindowCamera::Free => {
                self.zbuffer = false;
                self.set_through(false);
            }
            WindowCamera::Zbuffer => {
                self.set_through(false);
                self.zbuffer = true;
            }
            WindowCamera::Tet => self.set_through(true),
        }
    }

    /// The z-buffer camera stands where the window's camera is, looking along its look: the first time it is chosen.
    pub fn place_zbuffer(&mut self, eye: [f64; 3], look: [f64; 3]) {
        (self.z_yaw, self.z_pitch) = angles_of(look).unwrap_or((self.z_yaw, self.z_pitch));
        self.z_at = Some(eye);
    }

    /// One frame of the z-buffer camera (T1.38b): the mouse's motion turns its look, the keys held move it for `dt`
    /// seconds, as the roaming eye's do (`roam.rs`). The window's own: nothing goes to the core thread.
    pub fn zbuffer_step(&mut self, keys: &Keys, turn: [f64; 2], dt: f64) {
        let Some(at) = self.z_at.as_mut().filter(|_| self.zbuffer) else { return };
        if turn != [0.0; 2] {
            (self.z_yaw, self.z_pitch) = roam::turned(self.z_yaw, self.z_pitch, turn[0], turn[1]);
        }
        let d = roam::displacement(keys, self.z_yaw, self.z_pitch, self.z_speed, dt);
        (0..3).for_each(|k| at[k] += d[k]);
    }

    /// The z-buffer camera as the window draws from it, while it is the window's camera.
    pub fn zbuffer_camera(&self, aspect: f32) -> Option<ViewCamera> {
        self.z_pose(aspect).filter(|_| self.zbuffer)
    }

    /// The z-buffer camera where it was left, whether the window looks through it or not (the AI view asks with it
    /// without the tet mesh, T1.38c): its vertical angle is the Camera view section's (60° as the model was trained).
    pub fn z_pose(&self, aspect: f32) -> Option<ViewCamera> {
        let at = self.z_at?;
        let (look, up) = look_of(self.z_yaw, self.z_pitch);
        let f = |v: [f64; 3]| v.map(|c| c as f32);
        Some(ViewCamera { eye: f(at), look: f(look), up: f(up), angle: self.angle.to_radians() as f32, aspect })
    }

    /// The z-buffer camera at a display position looking along two angles in degrees, as given (the command line: a
    /// record's pose).
    pub fn set_zbuffer_pose(&mut self, at: [f64; 3], yaw: f64, pitch: f64) {
        (self.z_at, self.z_yaw, self.z_pitch) = (Some(at), yaw, pitch);
    }

    /// The next of the panel's random draws (xorshift): which vertex a random eye is.
    fn draw(&mut self) -> u64 {
        self.draws ^= self.draws << 13;
        self.draws ^= self.draws >> 7;
        self.draws ^= self.draws << 17;
        self.draws
    }

    /// The panels of a frame (docs/mimari/paneller.md): the sections on the right and the log on the left, both over
    /// the scene, which has the whole window. Each has a tab at its inner edge that hides and shows it; hidden, it
    /// leaves nothing but the tab at the window's edge. A drag of the edge widens the panel, and past its least width
    /// hides it. Under the panels the AI view's training frame is marked out; over the scene the line of `hud_line`.
    pub fn show(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>, actions: &mut Vec<Action>) {
        self.follow_camera(shown);
        // What marks the training frame out lies under the panels, and is known once they are laid out.
        let under = ui.painter().add(egui::Shape::Noop);
        let [r, g, b, _] = ui.visuals().panel_fill.to_array();
        let frame = egui::Frame::side_top_panel(ui.style()).fill(egui::Color32::from_rgba_unmultiplied(r, g, b, PANEL_ALPHA));
        // The tabs of the groups stand at the window's edge: the sections' panel has no margin there.
        let sections_frame = frame.inner_margin(egui::Margin { right: 0, ..frame.inner_margin });
        let (mut sections, mut log) = (self.sections_open, self.log_open);
        let mut stats = false;
        let right = egui::Panel::right("panels").resizable(true).drag_to_open(false).default_size(self.sections_width).size_range(WIDTH..=WIDEST).frame(sections_frame);
        let right = right.show_collapsible(ui, &mut sections, |ui| stats = self.sections(ui, shown, commands, actions));
        let left = egui::Panel::left("log").resizable(true).drag_to_open(false).default_size(self.log_width).size_range(LOG_LEAST..=WIDEST).frame(frame);
        let left = left.show_collapsible(ui, &mut log, |ui| self.show_log(ui));
        // An edge dragged past its panel's least width hides the panel.
        (self.sections_open, self.log_open) = (sections, log);
        // The widths as they stand once a drag has ended: a drag that hides a panel leaves its width as it was.
        if !ui.input(|i| i.pointer.any_down()) {
            if let (true, Some(panel)) = (self.sections_open, &right) {
                self.sections_width = panel.response.rect.width();
            }
            if let (true, Some(panel)) = (self.log_open, &left) {
                self.log_width = panel.response.rect.width();
            }
        }
        // A tab follows its panel's inner edge while the panel slides.
        let window = ui.ctx().content_rect();
        let right_edge = right.map_or(window.right(), |panel| panel.response.rect.left().clamp(window.left(), window.right()));
        let left_edge = left.map_or(window.left(), |panel| panel.response.rect.right().clamp(window.left(), window.right()));
        self.free = [left_edge, right_edge];
        if tab(ui.ctx(), "sections tab", egui::pos2(right_edge - TAB.x, window.top() + TAB_TOP), self.sections_open, 1.0, 0) {
            self.sections_open = !self.sections_open;
        }
        if tab(ui.ctx(), "log tab", egui::pos2(left_edge, window.top() + TAB_TOP), self.log_open, -1.0, self.unseen) {
            self.log_open = !self.log_open;
        }
        // In sight, the log has shown its warnings.
        if self.log_open {
            self.unseen = 0;
        }
        self.mark_frame(ui, shown, under);
        self.camera_strip(ui.ctx(), shown, window);
        self.show_hud(ui, shown, window);
        // The numbers that take a pass over the mesh are asked for only while their section is in sight.
        if self.stats_open != Some(stats) {
            self.stats_open = Some(stats);
            commands.push(Command::Stats(stats));
        }
        // Without the mesh the core tells whether the z-buffer camera's eye is inside an object, for the AI view's line
        // (T1.38c): one place at a time.
        if self.bare && self.ai.active(shown.status.cells) && shown.idle && self.z_at != self.z_told {
            self.z_told = self.z_at;
            commands.push(Command::Inside(self.z_at));
        }
        // The core fills the arrays of the layers that are on and of the AI view, and no others.
        if self.fill() != self.filled {
            self.filled = self.fill();
            commands.push(Command::Fill(self.filled));
        }
    }

    /// Marks the AI view's training frame out (T3.4e): the rest of the window is darkened and the frame outlined, in
    /// the shape kept for it under the panels.
    fn mark_frame(&self, ui: &egui::Ui, shown: &Shown, under: egui::layers::ShapeIdx) {
        let cells = shown.status.cells;
        if !self.framed(cells, shown.viewed) {
            return;
        }
        let scale = ui.ctx().pixels_per_point();
        let points = |[l, t, w, h]: [u32; 4]| egui::Rect::from_min_size(egui::pos2(l as f32 / scale, t as f32 / scale), egui::vec2(w as f32 / scale, h as f32 / scale));
        let (region, frame) = (points([0, 0, shown.pixels[0], shown.pixels[1]]), points(self.scene_rect(cells, shown.viewed, shown.pixels, scale)));
        let (min, max) = (region.min, region.max);
        let margins = [
            egui::Rect::from_min_max(min, egui::pos2(max.x, frame.min.y)),
            egui::Rect::from_min_max(egui::pos2(min.x, frame.max.y), max),
            egui::Rect::from_min_max(egui::pos2(min.x, frame.min.y), egui::pos2(frame.min.x, frame.max.y)),
            egui::Rect::from_min_max(egui::pos2(frame.max.x, frame.min.y), egui::pos2(max.x, frame.max.y)),
        ];
        let mut shapes: Vec<egui::Shape> = margins.into_iter().filter(|r| r.is_positive()).map(|r| egui::Shape::rect_filled(r, 0.0, egui::Color32::from_black_alpha(150))).collect();
        shapes.push(egui::Shape::rect_stroke(frame, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(110)), egui::StrokeKind::Outside));
        ui.painter().set(under, egui::Shape::Vec(shapes));
    }

    /// The strip of the window's camera over the scene (T1.38b; agsiz-sahne.md "6."), at the top left of what the panels
    /// leave of the window, right of the log's tab, as Blender's 3D view has its header: three buttons, the kind the
    /// window looks through pressed. Without the tet mesh the tet mesh camera cannot be chosen. In sight with the panels
    /// hidden too.
    fn camera_strip(&mut self, ctx: &egui::Context, shown: &Shown, window: egui::Rect) {
        let at = egui::pos2(self.free[0] + TAB.x + HUD_MARGIN, window.top() + TAB_TOP);
        if self.free[1] - at.x < 240.0 {
            return;
        }
        let current = self.window_camera();
        let mut chosen = None;
        egui::Area::new(egui::Id::unique("window camera")).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
            egui::Frame::new().fill(egui::Color32::from_black_alpha(150)).corner_radius(4.0).inner_margin(HUD_PADDING).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (kind, name, hint) in WINDOW_CAMERAS {
                        let open = kind != WindowCamera::Tet || shown.status.bare.is_none();
                        let pressed = current == kind && open;
                        let button = ui.add_enabled_ui(open, |ui| ui.selectable_label(pressed, name.get())).inner;
                        if button.on_hover_text(hint.get()).on_disabled_hover_text(t!("Tet mesh not built", "Tet ağı kurulmadı")).clicked() && !pressed {
                            chosen = Some(kind);
                        }
                    }
                });
            });
        });
        if let Some(kind) = chosen {
            self.set_window_camera(kind);
        }
    }

    /// The line over the scene, at the bottom of what the panels leave of the window: one row, cut where that part
    /// ends. It is painted, not a widget: the mouse over it is the scene's.
    fn show_hud(&self, ui: &egui::Ui, shown: &Shown, window: egui::Rect) {
        let room = self.free[1] - self.free[0] - 2.0 * (HUD_MARGIN + HUD_PADDING.x);
        if room < 60.0 {
            return;
        }
        let color = if shown.status.busy.is_some() { CAUTION } else { egui::Color32::from_gray(215) };
        let mut job = egui::text::LayoutJob::simple_singleline(self.hud_line(shown), egui::TextStyle::Small.resolve(ui.style()), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let galley = ui.painter().layout_job(job);
        let size = galley.size() + 2.0 * HUD_PADDING;
        let rect = egui::Rect::from_min_size(egui::pos2(self.free[0] + HUD_MARGIN, window.bottom() - HUD_MARGIN - size.y), size);
        ui.painter().rect_filled(rect, 4.0, egui::Color32::from_black_alpha(150));
        ui.painter().galley(rect.min + HUD_PADDING, galley, color);
    }

    /// The camera as the core thread has it, once it has carried out everything sent: the number of an eye that moved
    /// with its object, the angles of a look aimed at the centre, a measurement's camera, a view that a large city
    /// stopped following. Looking through the camera, its aspect is the window's (or the AI view's training frame's).
    /// Every frame, whether the Camera view section is in sight or not: a hidden panel still follows the window.
    fn follow_camera(&mut self, shown: &Shown) {
        let status = shown.status;
        if shown.idle && !self.camera_waits {
            if let Some(c) = status.camera {
                (self.yaw, self.pitch, self.centred, self.angle, self.aspect) = (c.yaw, c.pitch, c.centred, c.angle, c.aspect);
                // A free eye keeps the number it was freed from.
                if c.free.is_none() {
                    self.eye = c.eye;
                }
            }
            self.live = status.live;
        }
        if self.through && self.aspect != shown.through_aspect {
            (self.aspect, self.camera_waits) = (shown.through_aspect, true);
        }
    }

    /// The right panel: the tabs of the groups down its outer edge, the line of the core's work, and the sections of
    /// the group shown in a scroll area. True while the Statistics section's body is drawn.
    fn sections(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>, actions: &mut Vec<Action>) -> bool {
        let strip = egui::Frame::new().outer_margin(egui::Margin { left: 6, ..egui::Margin::ZERO });
        egui::Panel::right("groups").resizable(false).exact_size(GROUPS_WIDTH + 6.0).frame(strip).show_separator_line(false).show(ui, |ui| self.group_tabs(ui));
        line(ui, shown.status.busy.unwrap_or(""));
        self.mesh_strip(ui, shown, commands);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut stats = false;
                for &section in GROUPS[self.group].2 {
                    // Without the tet mesh a section that works on it is closed: its controls keep their choices.
                    let closed = shown.status.bare.is_some() && section.needs_mesh();
                    let (title, key) = section.names();
                    let header = egui::CollapsingHeader::new(title).id_salt(key).default_open(self.section_open[section as usize]).show(ui, |ui| {
                        // A fixed text: wrapped, it keeps its height.
                        if closed {
                            ui.add(egui::Label::new(egui::RichText::new(NO_MESH.get()).color(CAUTION)).wrap());
                        }
                        ui.add_enabled_ui(!closed, |ui| match section {
                            Section::City => self.section_city(ui, shown, commands),
                            Section::Gap => self.section_gap(ui, shown, commands),
                            Section::View => self.section_view(ui, shown, actions),
                            Section::Camera => self.section_camera(ui, shown, commands),
                            Section::Ai => self.section_ai(ui, shown, actions),
                            Section::Motion => self.section_motion(ui, shown, commands),
                            Section::Sequence => self.section_sequence(ui, shown, commands),
                            Section::Objects => self.section_objects(ui, shown, commands),
                            Section::Scene => self.section_scene(ui, shown, commands),
                            Section::Build => self.section_build(ui, shown, commands),
                            Section::Audit => self.section_audit(ui, shown, commands),
                            Section::Stats => self.section_stats(ui, shown, actions),
                            Section::Interface => self.section_interface(ui),
                        });
                    });
                    // As its header was last clicked: kept between runs.
                    self.section_open[section as usize] = !header.fully_closed();
                    stats |= section == Section::Stats && header.body_returned.is_some();
                }
                stats
            })
            .inner
    }

    /// The tet mesh's strip over the sections, in every group (T1.38; docs/mimari/agsiz-sahne.md "4.", "8."): without
    /// the mesh it tells so, counts the scene and has the button "Build Tet Mesh"; while the button's work runs it tells
    /// that; with the mesh it is one line of its tets.
    fn mesh_strip(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        match status.bare {
            Some(bare) => {
                let building = !shown.idle || status.busy.is_some();
                ui.label(egui::RichText::new(if building { t!("Building the tet mesh…", "Tet ağı kuruluyor…") } else { t!("Tet mesh not built", "Tet ağı kurulmadı") }).strong());
                // Past the scene size (K7) the counts are marked; the button does not ask again (K104).
                let big = bare.triangles > SCENE_TRIANGLES;
                let over = if big { t!(" · over the scene size (20 thousand triangles)", " · sahne boyunun (20 bin üçgen) üstünde") } else { "" };
                let counts = tf!("{} nodes · {} objects · {} refused · {} triangles{over}", "{} düğüm · {} nesne · {} ret · {} üçgen{over}", bare.nodes, bare.inputs, bare.refused, bare.triangles);
                line_in(ui, &counts, big.then_some(CAUTION));
                // The envelope's warning, in an area of fixed height: empty while it does not hold.
                let warning = bare.width.and_then(|w| crate::objects::envelope_text(w, &bare.envelope));
                area(ui, "envelope warning", warning.as_deref().unwrap_or(""), 2, Some(CAUTION));
                if ui.add_enabled(!building, egui::Button::new(t!("Build Tet Mesh", "Tet ağını kur"))).on_hover_text(BUILD_HINT.get()).clicked() {
                    commands.push(Command::BuildMesh);
                }
            }
            None => line(ui, &tf!("Tet mesh built · {} tets", "Tet ağı kurulu · {} tet", status.tets)),
        }
        ui.separator();
    }

    /// The tabs of the groups, down the sections panel's outer edge as Blender's sidebar has them: the names read
    /// upwards, and a click shows the group's sections.
    fn group_tabs(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(TAB_TOP);
        for (k, (name, _, sections)) in GROUPS.into_iter().enumerate() {
            let chosen = self.group == k;
            let color = if chosen { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
            let galley = ui.painter().layout_no_wrap(name.get().to_string(), egui::TextStyle::Button.resolve(ui.style()), color);
            let (rect, response) = ui.allocate_exact_size(egui::vec2(GROUPS_WIDTH, galley.size().x + 18.0), egui::Sense::click());
            let fill = match (chosen, response.hovered()) {
                (true, _) => ui.visuals().selection.bg_fill,
                (false, true) => ui.visuals().widgets.hovered.weak_bg_fill,
                (false, false) => ui.visuals().widgets.inactive.weak_bg_fill,
            };
            // Rounded on the side of the sections; the other is the window's edge.
            ui.painter().rect_filled(rect, egui::CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, fill);
            // Turned a quarter against the clock about its top left corner, the name reads upwards.
            let corner = egui::pos2(rect.center().x - galley.size().y / 2.0, rect.center().y + galley.size().x / 2.0);
            ui.painter().add(egui::epaint::TextShape::new(corner, galley, color).with_angle(-std::f32::consts::FRAC_PI_2));
            let titles: Vec<&str> = sections.iter().map(|section| section.names().0).collect();
            if response.on_hover_text(titles.join(", ")).clicked() {
                self.group = k;
            }
        }
    }

    /// The Scene section: the point scenes, the general overlap scene of the training data and a glb file as a new scene.
    fn section_scene(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("scene").selected_text(SCENES[self.scene].1.get()).show_ui(ui, |ui| {
                for (k, (_, name)) in SCENES.iter().enumerate() {
                    ui.selectable_value(&mut self.scene, k, name.get());
                }
            });
            ui.add(Number::new(&mut self.scene_size, 1..=20000).step(100.0).prefix(t!("size ", "boy ")));
            // The scene points are built on the scene's mesh: without it they wait for it (T1.38).
            let points = ui.add_enabled(status.bare.is_none(), egui::Button::new(t!("Build", "Kur"))).on_disabled_hover_text(NO_MESH.get());
            if points.clicked() {
                commands.push(Command::Scene { kind: SCENES[self.scene].0, size: self.scene_size, extra: 0 });
            }
        });
        // The general overlap scene of the training data (T3.4e3; docs/mimari/yapay-zeka-gorusu.md "7.").
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("Mixed bodies", "Karışık cisimler"));
            ui.add(Number::new(&mut self.clutter_bodies, 1..=512).prefix(t!("bodies ", "cisim ")));
            ui.add(Number::new(&mut self.clutter_concave, 0..=self.clutter_bodies).prefix(t!("concave ", "içbükey "))).on_hover_text(CONCAVE_HINT.get());
            ui.add(Number::new(&mut self.clutter_seed, 1..=MAX_SEED).prefix(t!("seed ", "tohum ")));
            if ui.button(t!("Create", "Oluştur")).on_hover_text(CLUTTER_HINT.get()).clicked() {
                commands.push(Command::Clutter { bodies: self.clutter_bodies, concave: self.clutter_concave, seed: self.clutter_seed });
            }
        });
        line(ui, &status.scene);
        // A glb file is a new scene: a sample of the repository's, or a file by its path or dropped on the
        // window. A sample is opened when it is chosen, again too.
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.label(t!("glb sample", "glb örneği"));
            let samples = self.samples.as_ref().map_or(&[][..], |f| f.samples.as_slice());
            let text = self.sample.and_then(|k| samples.get(k)).map_or(t!("Choose…", "Seçin…").to_string(), Sample::label);
            ui.add_enabled_ui(!samples.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("glb sample").selected_text(text).show_ui(ui, |ui| {
                    for (k, sample) in samples.iter().enumerate() {
                        if ui.selectable_label(self.sample == Some(k), sample.label()).clicked() {
                            chosen = Some(k);
                        }
                    }
                });
            });
        });
        if let (Some(k), Ok(folder)) = (chosen, &self.samples) {
            self.sample = Some(k);
            commands.push(Command::OpenGlb(folder.path(&folder.samples[k])));
        }
        ui.horizontal(|ui| {
            ui.label(t!("glb file", "glb dosyası"));
            let field = ui.add(egui::TextEdit::singleline(&mut self.glb_path).desired_width(150.0).hint_text(t!("path, or drop it on the window", "yol, ya da pencereye bırakın")));
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let file = self.glb_file();
            if (ui.add_enabled(file.is_some(), egui::Button::new(t!("Open", "Aç"))).clicked() || entered) && let Some(file) = file {
                commands.push(Command::OpenGlb(file));
            }
        });
        // Without samples the line tells why until a file is opened.
        let why = self.samples.as_ref().err().filter(|_| status.glb.is_empty());
        line_in(ui, why.unwrap_or(&status.glb), (status.glb_bad || why.is_some()).then_some(ERROR));
    }

    /// The City section: the city's layout, boxes and seed, and the cells it is loaded into.
    fn section_city(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("layout").selected_text(layout_name(LAYOUTS[self.layout])).show_ui(ui, |ui| {
                for (k, layout) in LAYOUTS.iter().enumerate() {
                    ui.selectable_value(&mut self.layout, k, layout_name(*layout));
                }
            });
            ui.add(Number::new(&mut self.boxes, 1..=MAX_BOXES).step(100.0).prefix(t!("boxes ", "kutu "))).on_hover_text(BOXES_HINT.get());
            ui.add(Number::new(&mut self.seed, 1..=MAX_SEED as u32).prefix(t!("seed ", "tohum ")));
        });
        // The cells of the next city (T1.7a): the core thread is told when the choice changes.
        ui.horizontal(|ui| {
            ui.label(t!("cells", "hücre"));
            let before = self.cells;
            egui::ComboBox::from_id_salt("cells").selected_text(Cells::CHOICES[self.cells].name()).show_ui(ui, |ui| {
                for (k, cells) in Cells::CHOICES.iter().enumerate() {
                    ui.selectable_value(&mut self.cells, k, cells.name());
                }
            });
            if self.cells != before {
                commands.push(Command::Cells(Cells::CHOICES[self.cells]));
            }
        });
        if ui.button(t!("Create City", "Şehri oluştur")).clicked() {
            commands.push(Command::City(self.city()));
        }
        line(ui, &status.city);
    }

    /// The Gap section (T0.6c; docs/mimari/hareket-paneli.md "7."): the gap mode every scene is loaded with and every
    /// step is taken in. Its line tells what the mode gave when it was last given to the scene, or why the scene
    /// refused it: a refusal stays in sight while the choice stays (T1.14c).
    fn section_gap(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        ui.horizontal(|ui| {
            ui.label(t!("Mode", "Kip")).on_hover_text(GAP_HINT.get());
            let gap = self.gap;
            let modes = egui::ComboBox::from_id_salt("gap").selected_text(self.gap.name()).width(170.0).show_ui(ui, |ui| {
                for choice in Gap::CHOICES {
                    ui.selectable_value(&mut self.gap, choice, choice.name());
                }
            });
            modes.response.on_hover_text(GAP_HINT.get());
            if self.gap != gap {
                commands.push(Command::Gap(self.gap));
            }
        });
        match &status.gap_refused {
            Some(refused) => line_in(ui, refused, Some(ERROR)),
            None => line(ui, &status.gap_line),
        }
    }

    /// The Objects section (T0.7c): a glb file added to the scene, the selected object, its mark and width, the list.
    fn section_objects(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        // A glb file added to the scene: a sample of the repository's, chosen (again too), or a file by its
        // path.
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.label(t!("Add glb sample", "glb örneği ekle"));
            let samples = self.samples.as_ref().map_or(&[][..], |f| f.samples.as_slice());
            let text = self.add_sample.and_then(|k| samples.get(k)).map_or(t!("Choose…", "Seçin…").to_string(), Sample::label);
            ui.add_enabled_ui(!samples.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("glb add sample").selected_text(text).show_ui(ui, |ui| {
                    for (k, sample) in samples.iter().enumerate() {
                        if ui.selectable_label(self.add_sample == Some(k), sample.label()).clicked() {
                            chosen = Some(k);
                        }
                    }
                });
            });
        });
        if let (Some(k), Ok(folder)) = (chosen, &self.samples) {
            self.add_sample = Some(k);
            commands.push(Command::AddGlb(folder.path(&folder.samples[k])));
        }
        ui.horizontal(|ui| {
            ui.label(t!("Add glb", "glb ekle"));
            let field = ui.add(egui::TextEdit::singleline(&mut self.add_path).desired_width(150.0).hint_text(t!("path", "yol")));
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let file = file_of(&self.add_path);
            if (ui.add_enabled(file.is_some(), egui::Button::new(t!("Add", "Ekle"))).clicked() || entered) && let Some(file) = file {
                commands.push(Command::AddGlb(file));
            }
        });
        let live: Vec<u32> = (0..status.objects as u32).filter(|o| !status.removed.contains(o)).collect();
        let own_width = |o: u32| status.widths.iter().find(|(x, _)| *x == o).map(|(_, w)| *w);
        // The selected object's mark and width as the core thread has them, once it has carried out what was
        // sent.
        if shown.idle {
            self.solid = status.solid.contains(&self.selected);
            if !self.width_focus {
                self.width = own_width(self.selected).map_or(String::new(), |w| w.to_string());
            }
        }
        ui.add_enabled_ui(!live.is_empty(), |ui| {
            // The group, and in a group of more than one part the part, by its place among those still there: no
            // selector lists the parts one by one (K102).
            let gone = |o: &u32| status.removed.contains(o);
            let (at, _) = self.choice_of.get(self.selected as usize).copied().unwrap_or((u32::MAX, 0));
            let mut picked = None;
            ui.horizontal(|ui| {
                ui.label(t!("Group", "Grup")).on_hover_text(GROUP_HINT.get());
                let text = if live.is_empty() { t!("No objects", "Nesne yok").to_string() } else { self.choices.get(at as usize).map_or(String::new(), Choice::label) };
                egui::ComboBox::from_id_salt("object").selected_text(text).width(200.0).show_ui(ui, |ui| {
                    for (k, choice) in self.choices.iter().enumerate() {
                        if let Some(&first) = choice.objects.iter().find(|o| !gone(o))
                            && ui.selectable_label(k as u32 == at, choice.label()).clicked()
                        {
                            picked = Some(first);
                        }
                    }
                });
            });
            if let Some(choice) = self.choices.get(at as usize).filter(|c| c.parts > 1) {
                let parts: Vec<u32> = choice.objects.iter().copied().filter(|o| !gone(o)).collect();
                let mut place = parts.iter().position(|&o| o == self.selected).unwrap_or(0) as u32;
                ui.horizontal(|ui| {
                    ui.label(t!("Part", "Parça")).on_hover_text(PART_HINT.get());
                    if ui.add(Number::new(&mut place, 0..=parts.len().saturating_sub(1) as u32)).changed() {
                        picked = parts.get(place as usize).copied();
                    }
                    ui.label(format!("/ {}  {}", parts.len(), shown.names.get(self.selected as usize).map_or("", String::as_str)));
                });
            }
            if let Some(o) = picked.filter(|&o| o != self.selected) {
                self.selected = o;
                self.solid = status.solid.contains(&self.selected);
                self.width = own_width(self.selected).map_or(String::new(), |w| w.to_string());
            }
            // Solid, the own width and removal change the mesh: without it they wait for it (T1.38).
            ui.add_enabled_ui(status.bare.is_none(), |ui| ui.horizontal(|ui| {
                if ui.checkbox(&mut self.solid, t!("Solid", "Dolu")).on_hover_text(SOLID_HINT.get()).on_disabled_hover_text(NO_MESH.get()).changed() {
                    commands.push(Command::Solid { object: self.selected, solid: self.solid });
                }
                ui.label(t!("Envelope w", "Zarf w")).on_hover_text(WIDTH_HINT.get());
                let field = ui.add(egui::TextEdit::singleline(&mut self.width).desired_width(60.0).hint_text(t!("the mode's", "kipinki")));
                self.width_focus = field.has_focus();
                // Enter or leaving the field gives the width; an empty one is the mode's. What is not a number
                // goes as one the core refuses, and the line tells why.
                if field.lost_focus() {
                    let text = self.width.trim().replace(',', ".");
                    let width = (!text.is_empty()).then(|| text.parse().unwrap_or(f64::NAN));
                    if width != own_width(self.selected) {
                        commands.push(Command::GapWidth { object: self.selected, width });
                    }
                }
                if ui.button(t!("Remove Object", "Nesneyi çıkar")).on_disabled_hover_text(NO_MESH.get()).clicked() {
                    commands.push(Command::RemoveObject(self.selected));
                }
            }));
        });
        // The core thread gives the lines of the selected object of a glb group for its group's row.
        let at = self.choice_of.get(self.selected as usize).map_or(u32::MAX, |c| c.0) as usize;
        let focus = self.choices.get(at).filter(|c| c.glb && !live.is_empty()).map(|_| self.selected);
        if focus != self.focus_sent {
            self.focus_sent = focus;
            commands.push(Command::Focus(focus));
        }
        line_in(ui, &status.object_line, status.object_bad.then_some(ERROR));
        self.show_list(ui, &status.focus);
    }

    /// The Motion section (T0.6): the update mode, the object moved and the sliders of its pose.
    fn section_motion(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        ui.horizontal(|ui| {
            ui.label(t!("Update", "Güncelleme"));
            let mode = self.mode;
            egui::ComboBox::from_id_salt("mode").selected_text(mode_name(self.mode)).show_ui(ui, |ui| {
                for choice in [UpdateMode::Local, UpdateMode::Rebuild] {
                    ui.selectable_value(&mut self.mode, choice, mode_name(choice));
                }
            });
            if self.mode != mode {
                commands.push(Command::Mode(self.mode));
            }
        });
        let playing = status.playing.is_some();
        ui.add_enabled_ui(status.objects > 0, |ui| {
            let last = status.objects.saturating_sub(1) as u32;
            self.object = self.object.min(last);
            let pose = |panels: &Self| panels.poses.get(panels.object as usize).copied().unwrap_or(REST);
            ui.horizontal(|ui| {
                let picked = ui.add(Number::new(&mut self.object, 0..=last).prefix(t!("object ", "nesne ")));
                if picked.changed() {
                    (self.sliders, self.pose_waits) = (pose(self), false);
                    if playing {
                        commands.push(Command::Play(None));
                    }
                }
                ui.label(shown.names.get(self.object as usize).map_or("", String::as_str));
            });
            // The sliders show the pose that stands once the core has carried out what was sent.
            if shown.idle && !self.pose_waits {
                self.sliders = pose(self);
            }
            // The translation spans 1.25 half edges of the cube about the rest pose. Only the user's input
            // is clamped and put on the grid (three decimals, half degrees): a pose shown as it is (a sequence's
            // step, beyond the span or between the grid's values) is no change, so it sends no step.
            let span = 1.25 * status.half.unwrap_or(0.5);
            let mut moved = false;
            for (k, (name, translates)) in SLIDERS.into_iter().enumerate() {
                let field = if translates {
                    Number::new(&mut self.sliders[k], -span..=span).step(0.01).fixed_decimals(3)
                } else {
                    Number::new(&mut self.sliders[k], -180.0..=180.0).grid(0.5).fixed_decimals(1)
                };
                moved |= ui.add(field.keep().slider().text(name.get())).changed();
            }
            ui.horizontal(|ui| {
                if ui.button(t!("Rest Pose", "Dinlenme pozu")).clicked() {
                    (self.sliders, moved) = (REST, true);
                    if playing {
                        commands.push(Command::Play(None));
                    }
                }
                if ui.button(if playing { t!("Pause", "Duraklat") } else { t!("Play", "Oynat") }).clicked() {
                    commands.push(Command::Play((!playing).then_some(self.object)));
                }
            });
            self.pose_waits |= moved;
        });
        line_in(ui, &status.motion, status.motion_bad.then_some(ERROR));
        area(ui, "overlaps line", &status.overlaps, 3, status.overlaps_event.then_some(EVENT));
    }

    /// The motion sequence section: the core's sequences, stepped and played.
    fn section_sequence(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        ui.horizontal(|ui| {
            // The core's sequences, by their names.
            egui::ComboBox::from_id_salt("sequence").selected_text(MotionKind::ALL[self.sequence].name()).show_ui(ui, |ui| {
                for (k, kind) in MotionKind::ALL.iter().enumerate() {
                    ui.selectable_value(&mut self.sequence, k, kind.name());
                }
            });
            if ui.button(t!("Load Sequence", "Diziyi yükle")).clicked() {
                commands.push(Command::Sequence(MotionKind::ALL[self.sequence]));
                self.sequence_waits = false;
            }
        });
        let loaded = status.sequence;
        let (at, steps, playing) = loaded.map_or((0, SEQUENCE_STEPS, false), |s| (s.at, s.steps, s.playing));
        if shown.idle && !self.sequence_waits {
            self.sequence_at = at;
        }
        ui.add_enabled_ui(loaded.is_some(), |ui| {
            ui.horizontal(|ui| {
                // The arrows are in the monospace font (Hack); the proportional one has none.
                for (by, text, hint) in [(-1, "◀", t!("One step back", "Bir adım geri")), (1, "▶", t!("One step forward", "Bir adım ileri"))] {
                    if ui.button(egui::RichText::new(text).monospace()).on_hover_text(hint).clicked() {
                        commands.push(Command::SequenceBy(by));
                        self.sequence_waits = false;
                    }
                }
                if ui.button(if playing { t!("Pause", "Duraklat") } else { t!("Play", "Oynat") }).clicked() {
                    commands.push(Command::PlaySequence((!playing).then_some(self.stop_at_event)));
                }
            });
            let step = Number::new(&mut self.sequence_at, 0..=steps).slider().text(t!("step", "adım")).suffix(format!(" / {steps}"));
            if ui.add(step).changed() {
                self.sequence_waits = true;
                if playing {
                    commands.push(Command::PlaySequence(None));
                }
            }
            if ui.checkbox(&mut self.stop_at_event, t!("Stop at an Overlap Event", "Örtüşme olayında dur")).changed() && playing {
                commands.push(Command::PlaySequence(Some(self.stop_at_event)));
            }
        });
        area(ui, "sequence line", &status.sequence_line, 2, status.sequence_bad.then_some(ERROR));
    }

    /// The Build section (T0.8): the scene points step by step.
    fn section_build(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        // The scene points step by step: a step back is the mesh built again from the base to it, a step
        // forward goes on without rebuilding (kaynak:docs/mimari/goruntuleyici.md "Adım adım kurma").
        let (built, total) = (status.built, status.total);
        if shown.idle && !self.build_waits {
            self.build_at = built;
        }
        ui.horizontal_wrapped(|ui| {
            let mut ask = |ui: &mut egui::Ui, text: &str, hint: &str, build: Build| {
                if ui.button(text).on_hover_text(hint).clicked() {
                    commands.push(Command::Build(build));
                    self.build_waits = false;
                }
            };
            ask(ui, t!("Reset", "Sıfırla"), t!("The base: the cube and the objects", "Taban: küp ve nesneler"), Build::To(0));
            ask(ui, "−1", t!("One step back: built again from the base", "Bir adım geri: tabandan yeniden kurulur"), Build::To(built.saturating_sub(1)));
            for n in [1, 10, 100] {
                ask(ui, &format!("+{n}"), t!("Forward: without building again", "İleri: yeniden kurmadan"), Build::Forward(n));
            }
            let (text, hint) = if status.building {
                (t!("Pause", "Duraklat"), t!("Stops", "Durdurur"))
            } else {
                (t!("Play", "Oynat"), t!("5 points a frame; from the start if at the end", "Karede 5 nokta; sondaysa baştan"))
            };
            ask(ui, text, hint, Build::Play(!status.building));
            ask(ui, t!("Go to End", "Sona git"), t!("All the scene points", "Bütün sahne noktaları"), Build::To(total));
        });
        ui.horizontal(|ui| {
            for (n, text) in [(1, t!("Random Flip", "Rastgele çevirme")), (100, "×100")] {
                let hint = t!("Valid random flips (2-3, 3-2, 4-4, edge removal); the next build drops them", "Geçerli rastgele çevirmeler (2-3, 3-2, 4-4, kenar kaldırma); sonraki kurma onları atar");
                if ui.button(text).on_hover_text(hint).clicked() {
                    commands.push(Command::Build(Build::Flips(n)));
                }
            }
        });
        let step = Number::new(&mut self.build_at, 0..=total).slider().text(t!("step", "adım")).suffix(format!(" / {total}"));
        if ui.add_enabled(total > 0, step).changed() {
            self.build_waits = true;
            if status.building {
                commands.push(Command::Build(Build::Play(false)));
            }
        }
        line(ui, &tf!("Step {built} / {total} · last operation: {}", "Adım {built} / {total} · son işlem: {}", status.last_op));
    }

    /// The Camera view section (T0.5): the visibility the tet mesh camera finds. The kind of its eye is chosen first: at
    /// a vertex of the mesh, or roaming free (T1.32b). The options of that kind follow, and only they; then what
    /// every kind has: the look, the frustum, the view and its lines.
    fn section_camera(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(t!("Kind", "Tür")).on_hover_text(EYE_HINT.get());
            let mut roam = self.roam;
            let kinds = egui::ComboBox::from_id_salt("eye kind").selected_text(EYES[roam as usize].0.get()).width(88.0).show_ui(ui, |ui| {
                for (kind, (name, hint)) in EYES.into_iter().enumerate() {
                    ui.selectable_value(&mut roam, kind == 1, name.get()).on_hover_text(hint.get());
                }
            });
            kinds.response.on_hover_text(EYES[self.roam as usize].1.get());
            // Roaming (T1.32b), the eye leaves its vertex where it stands; back at a vertex, it is that of its number.
            if roam != self.roam {
                self.set_roam(roam);
            }
            if self.roam {
                ui.add(Number::new(&mut self.speed, 0.001..=2.0).speed(0.002).step(0.01).max_decimals(3).prefix(t!("speed ", "hız ")).suffix(" /s"))
                    .on_hover_text(t!("Display units a second (the cube is 1 unit); the wheel changes it, Shift 5 times", "Saniyede görüntüleme birimi (küp 1 birim); tekerlek değiştirir, Shift 5 katı"));
            } else {
                // A number the mesh does not have stays as it is (the line tells of it): a new scene keeps the eye.
                let mut eye = self.eye;
                let field = Number::new(&mut eye, 0..=status.vertices.saturating_sub(1) as u32).keep().prefix(t!("vertex ", "köşe "));
                let hint = t!("The number of the mesh vertex the eye stands at; a new number turns the look to the centre", "Gözün durduğu ağ köşesinin numarası; yeni numara bakışı merkeze çevirir");
                if ui.add(field).on_hover_text(hint).changed() {
                    self.choose_eye(eye);
                    changed = true;
                }
                let hint = t!("One of the used vertices at random becomes the eye; the look turns to the centre", "Kullanılan köşelerden rastgele biri göz olur; bakış merkeze döner");
                if ui.button(t!("Random", "Rastgele")).on_hover_text(hint).clicked() {
                    (self.random, self.centred, changed) = (Some(self.draw()), true, true);
                }
            }
        });
        if self.roam {
            ui.horizontal(|ui| {
                ui.add_enabled(status.cells <= 1, egui::Checkbox::new(&mut self.through_walls, t!("Pass Through Walls", "Duvardan geç"))).on_hover_text(t!(
                    "The eye passes through surfaces and into objects; from inside, the inner faces are seen. Off, it stops before a surface and slides along it. In a city of cells the eye always passes",
                    "Göz yüzeylerden geçer ve nesnelerin içine girer; içeriden iç yüzler görülür. Kapalıyken yüzeyin önünde durur ve boyunca kayar. Hücreli şehirde göz her zaman geçer",
                ));
                ui.add_enabled(self.through, egui::Checkbox::new(&mut self.wait_view, t!("Wait for the View", "Görüşü bekle"))).on_hover_text(t!(
                    "Looking through the camera, the window looks from each view's camera: the image is a whole view at every moment, and it moves at the views' pace",
                    "Kameradan bakarken pencere her görüşün kamerasından bakar: görüntü her an tam bir görüştür, hareket görüşün hızındadır",
                ));
            });
            let at = self.free_at.map_or(t!("waiting for its position", "konum bekleniyor").to_string(), |p| tf!("at {:.4}, {:.4}, {:.4}", "konum {:.4}, {:.4}, {:.4}", p[0], p[1], p[2]));
            let wall = if status.camera.is_some_and(|c| c.at_wall) { t!(" · at a wall", " · duvarın önünde") } else { "" };
            let live = if self.live { "" } else { t!(" · continuous refresh off: a view is taken when asked for", " · sürekli yenileme kapalı: görüş istenince alınır") };
            line(ui, &format!("{at}{wall}{live}"));
        } else {
            ui.horizontal(|ui| {
                // The cameras of the measurements, each with its view: the corner sees the whole city.
                let hint = t!("The cameras the measurements set up: the eye is put at a mesh vertex and its view is taken", "Ölçümlerin kurduğu kameralar: göz bir ağ köşesine konur ve görüşü alınır");
                ui.label(t!("Measured Eye", "Ölçüm gözü")).on_hover_text(hint);
                for (eye, name) in [(Eye::Corner, t!("Corner", "Köşe")), (Eye::Roof, t!("Roof", "Çatı")), (Eye::Street, t!("Street", "Sokak"))] {
                    if ui.button(name).clicked() {
                        commands.extend([Command::Camera(CameraAsk::Measured(eye)), Command::View]);
                        (self.camera_waits, changed) = (false, false);
                    }
                }
            });
        }
        ui.separator();
        // Only what the user gives is put on the field's grid: shown, an angle given more finely (the command line's,
        // a record's pose) stays as it is and sends no camera (T3.4e3).
        let look = |value, most: f64, text| Number::new(value, -most..=most).grid(0.1).fixed_decimals(1).keep().slider().text(text);
        let yaw = ui.add(look(&mut self.yaw, 180.0, t!("look x°", "bakış x°")))
            .on_hover_text(t!("Horizontal angle: about the vertical (y) axis; 0 is the −z direction, 90 the +x direction", "Yatay açı: düşey (y) eksen çevresinde; 0 −z yönü, 90 +x yönü"));
        let pitch = ui.add(look(&mut self.pitch, 90.0, t!("look y°", "bakış y°")))
            .on_hover_text(t!("Vertical angle: up (+) or down (−) from the horizontal plane", "Dikey açı: yatay düzlemden yukarı (+) ya da aşağı (−)"));
        // A look given by hand stays until the centre or a random eye is asked for.
        if yaw.changed() | pitch.changed() {
            (self.centred, changed) = (false, true);
        }
        ui.horizontal(|ui| {
            let centre = ui.selectable_label(self.centred, t!("Look at Centre", "Merkeze bak"));
            let hint = t!(
                "Pressed, the look turns to the centre as the eye or the mesh changes; the look's fields and the free camera's direction let it go",
                "Basılıyken bakış, göz ya da ağ değiştikçe merkeze döner; bakış alanları ve serbest kameranın yönü bunu bırakır",
            );
            if centre.on_hover_text(hint).clicked() {
                (self.centred, changed) = (true, true);
            }
            if ui.add_enabled(!self.through, egui::Button::new(t!("Align to Free Camera", "Serbest kameranın yönünü al"))).clicked()
                && let Some(angles) = angles_of(shown.free_look.map(f64::from))
            {
                ((self.yaw, self.pitch), self.centred, changed) = (angles, false, true);
            }
        });
        ui.horizontal(|ui| {
            ui.label(t!("View angle°", "Görüş açısı°"));
            changed |= ui.add(Number::new(&mut self.angle, 1.0..=179.0).speed(0.5)).on_hover_text(t!("The frustum's vertical angle", "Frustumun dikey açısı")).changed();
            ui.label(t!("aspect", "en-boy"));
            let aspect = Number::new(&mut self.aspect, 0.1..=10.0).speed(0.01).step(0.01).max_decimals(4);
            changed |= ui.add_enabled(!self.through, aspect).on_disabled_hover_text(t!("Looking through the camera, the aspect is the window's", "Kameradan bakarken en-boy pencereninkidir")).changed();
        });
        if ui.checkbox(&mut self.live, t!("Refresh the Visibility Continuously", "Görünürlüğü sürekli yenile")).changed() {
            commands.push(Command::Live(self.live));
        }
        ui.horizontal(|ui| {
            if ui.selectable_label(self.through, if self.through { t!("Free Camera", "Serbest kamera") } else { t!("Look Through Camera", "Kameradan bak") }).clicked() {
                self.set_through(!self.through);
            }
            if ui.button(t!("Compare with the GPU", "GPU ile karşılaştır")).clicked() {
                commands.push(Command::Compare);
            }
        });
        self.camera_waits |= changed;
        for row in &VIEW_LEGEND {
            legend(ui, row);
        }
        area(ui, "view line", &status.view, 4, status.view_bad.then_some(ERROR));
        let (compared, differs) = shown.compared.map_or(("", false), |(text, differs)| (text.as_str(), *differs));
        area(ui, "compare line", compared, 2, differs.then_some(ERROR));
    }

    /// The AI view section (T3.4e; docs/mimari/yapay-zeka-gorusu.md "2."): it asks the window for nothing but a model
    /// to load; its mode draws instead of the View section's layers, which keep their choices.
    fn section_ai(&mut self, ui: &mut egui::Ui, shown: &Shown, actions: &mut Vec<Action>) {
        let status = shown.status;
        let outside = self.outside_training(shown.ai_camera, status.inside);
        let ai = AiShown { cells: status.cells, source: status.source.as_ref(), camera: shown.ai_camera, outside: &outside, scene: shown.ai_scene, refuses: shown.ai_refuses, peek: shown.ai_peek, live: self.live, bare: self.bare };
        let mut load = None;
        self.ai.show(ui, &ai, &mut load);
        actions.extend(load.map(Action::LoadModel));
    }

    /// The View section (T0.4): the layers and how they look.
    fn section_view(&mut self, ui: &mut egui::Ui, shown: &Shown, actions: &mut Vec<Action>) {
        ui.checkbox(&mut self.layers.edges, t!("Tet Edges", "Tet kenarları"));
        ui.checkbox(&mut self.layers.vertices, t!("Vertices", "Köşeler"));
        ui.checkbox(&mut self.layers.surfaces, t!("Object Surfaces and Constraint Edges", "Nesne yüzeyleri ve kısıt kenarları"));
        ui.checkbox(&mut self.layers.constraints, t!("Constraint Edges and Steiner Points in the Mesh", "Ağdaki kısıt kenarları ve ek noktalar"));
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.layers.curves, t!("Intersection Curves", "Kesişim eğrileri"));
            ui.colored_label(egui::Color32::from_rgb(255, 214, 10), "■");
            ui.label(shown.curves.map_or(String::new(), |n| n.to_string()));
        });
        ui.checkbox(&mut self.layers.marked, t!("Marked Faces", "İşaretli yüzler"));
        ui.checkbox(&mut self.layers.view, t!("Camera Visibility", "Kamera görünürlüğü"));
        // The cells of a split scene (T1.12): the core fills them whatever the layers; nothing to ask.
        ui.checkbox(&mut self.layers.cells, t!("Cells: Coloured Glass and Membranes", "Hücreler: renkli cam ve zarlar")).on_hover_text(t!(
            "In a scene of cells each cell's sub-box is half-transparent glass in its own colour, the membranes' edges lines",
            "Hücreli sahnede her hücrenin alt kutusu kendi renginde yarı saydam cam, zarların kenarları çizgi",
        ));
        legend(ui, &LEGEND);
        // From here on nothing asks the core: the next frame is drawn another way.
        let look = &mut self.look;
        let choice = |ui: &mut egui::Ui, id: &str, label: &str, text: &str, pick: &mut dyn FnMut(&mut egui::Ui)| {
            ui.horizontal(|ui| {
                ui.label(label);
                egui::ComboBox::from_id_salt(id).selected_text(text).show_ui(ui, |ui| pick(ui));
            });
        };
        let (object, part) = (t!("object", "nesne"), t!("part", "parça"));
        choice(ui, "marked colour", t!("Marked face colour", "İşaretli yüz rengi"), if look.marked_object { object } else { part }, &mut |ui| {
            ui.selectable_value(&mut look.marked_object, false, part);
            ui.selectable_value(&mut look.marked_object, true, object);
        });
        let (degree, one) = (t!("edge degree", "kenar derecesi"), t!("one colour", "tek renk"));
        choice(ui, "edge colour", t!("Edge colour", "Kenar rengi"), if look.edge_degree { degree } else { one }, &mut |ui| {
            ui.selectable_value(&mut look.edge_degree, false, one);
            ui.selectable_value(&mut look.edge_degree, true, degree);
        });
        let mut axis = look.clip.map(|(axis, _)| axis);
        let none = t!("none", "yok");
        choice(ui, "clip plane", t!("Clip plane", "Kesme düzlemi"), axis.map_or(none, |a| ["x", "y", "z"][a]), &mut |ui| {
            ui.selectable_value(&mut axis, None, none);
            for (k, name) in ["x", "y", "z"].into_iter().enumerate() {
                ui.selectable_value(&mut axis, Some(k), name);
            }
        });
        ui.add_enabled(axis.is_some(), Number::new(&mut self.clip_at, -0.5..=0.5).grid(0.005).step(0.005).max_decimals(3).slider().text(t!("position", "konum")));
        look.clip = axis.map(|axis| (axis, self.clip_at));
        ui.horizontal(|ui| {
            if ui.button(t!("Fit", "Sığdır")).clicked() {
                // The free camera again, as in the source project's viewer.
                self.set_window_camera(WindowCamera::Free);
                actions.push(Action::Fit);
            }
            if ui.checkbox(&mut self.vsync, t!("Vertical Sync", "Dikey eşleme")).changed() {
                actions.push(Action::Vsync(self.vsync));
            }
        });
    }

    /// The Audit section: the audit of the mesh as it is, on the core thread; a change of the mesh clears it.
    fn section_audit(&mut self, ui: &mut egui::Ui, shown: &Shown, commands: &mut Vec<Command>) {
        let status = shown.status;
        // The audit of the mesh as it is, on the core thread; a change of the mesh clears it.
        ui.horizontal(|ui| {
            for (level, hint) in [(1, t!("L1 on the whole mesh", "L1 bütün ağda")), (2, t!("L2: every rule", "L2: bütün kurallar"))] {
                if ui.button(format!("L{level}")).on_hover_text(hint).clicked() {
                    commands.push(Command::Audit(level));
                }
            }
        });
        line_in(ui, &status.audit_line, status.audit_bad.then_some(ERROR));
        let top = std::mem::take(&mut self.audit_top);
        lines_area(ui, "audit list", &self.audit, AUDIT_ROWS, top);
    }

    /// The Statistics section: the numbers of the mesh and of the frame.
    fn section_stats(&mut self, ui: &mut egui::Ui, shown: &Shown, actions: &mut Vec<Action>) {
        let status = shown.status;
        // A scene of cells sums its cells' meshes and names them (T1.7c2).
        let split = if status.cells > 1 { tf!("; {} cells", "; {} hücre", status.cells) } else { String::new() };
        line(
            ui,
            &tf!("{} objects, {} triangles, {} tets, {} vertices; step {}{split}", "{} nesne, {} üçgen, {} tet, {} köşe; adım {}{split}", status.objects, status.triangles, status.tets, status.vertices, status.steps),
        );
        // The numbers that take a pass over the mesh are taken on the core thread once the mesh is still.
        match &status.stats {
            Some(stats) => {
                line_in(ui, if status.stats_fresh { "" } else { t!("The numbers are taken again once the mesh stops.", "Sayılar ağ durunca yenilenir.") }, None);
                for (name, value) in stats.rows() {
                    line(ui, &format!("{name}: {value}"));
                }
            }
            None => line(ui, t!("The numbers are taken once the mesh stops.", "Sayılar ağ durunca hesaplanır.")),
        }
        // The frame and the core's last work (once the Ölçüm panel's).
        for text in shown.numbers {
            line(ui, text);
        }
        ui.horizontal(|ui| {
            let hint = t!("The free camera turns once round in 120 frames; the frame times are measured", "Serbest kamera 120 karede bir tur döner; kare süreleri ölçülür");
            if ui.button(t!("Measure the Frame Time", "Kare süresini ölç")).on_hover_text(hint).clicked() {
                self.set_through(false);
                actions.push(Action::MeasureRotation);
            }
        });
        line(ui, shown.rotation.unwrap_or(""));
    }

    /// The Interface section (K136; docs/mimari/paneller.md "8."): the language of the interface. The box is named in
    /// both languages, so that one who reads only the other finds it; a change of language changes no other choice.
    fn section_interface(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Language / Dil");
            let now = Lang::now();
            let mut chosen = now;
            egui::ComboBox::from_id_salt("language").selected_text(now.name()).show_ui(ui, |ui| {
                for lang in Lang::ALL {
                    ui.selectable_value(&mut chosen, lang, lang.name());
                }
            });
            if chosen != now {
                chosen.set();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::SequenceStatus;

    #[test]
    fn the_objects_are_chosen_by_group_and_part() {
        // Objects 1 and 3 are parts of a node with a refused part between them; 0 and 2 are of no node; a node whose
        // only part was refused offers nothing.
        let names: Vec<String> = ["box-0", "leaf/0", "box-2", "leaf/2"].map(String::from).to_vec();
        let groups = [NodeGroup { name: "leaf".into(), objects: vec![Some(1), None, Some(3)], turned: 0 }, NodeGroup { name: "lost".into(), objects: vec![None], turned: 0 }];
        let (choices, choice_of) = choices(&names, &groups);
        assert_eq!(choices.iter().map(Choice::label).collect::<Vec<_>>(), ["0: box-0", "leaf (3 parts)", "2: box-2"]);
        assert_eq!(choices[1].objects, [1, 3]);
        assert_eq!(choice_of, [(0, 0), (1, 0), (2, 0), (1, 1)]);
        // A node of one part is offered as an object.
        let one = [NodeGroup { name: "box-0".into(), objects: vec![Some(0)], turned: 0 }];
        assert_eq!(super::choices(&names[..1], &one).0[0].label(), "0: box-0");
    }

    /// What the panels are shown besides a status, in a window of 1280 by 800 points: nothing that asks for anything.
    fn shown<'a>(status: &'a Status, names: &'a [String]) -> Shown<'a> {
        Shown {
            status,
            names,
            numbers: &[],
            curves: None,
            idle: true,
            free_look: [0.0, 0.0, -1.0],
            through_aspect: 1.5,
            ai_camera: None,
            ai_scene: false,
            ai_peek: None,
            ai_refuses: None,
            compared: None,
            rotation: None,
            frame_ms: 0.0,
            viewed: false,
            pixels: [1280, 800],
        }
    }

    fn window() -> egui::RawInput {
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..egui::RawInput::default() }
    }

    /// The place of a section's group among the groups.
    fn group_of(section: Section) -> usize {
        GROUPS.iter().position(|(_, _, sections)| sections.contains(&section)).unwrap()
    }

    /// The panels drawn for some frames of a status, without a window: the commands they sent.
    fn frames(panels: &mut Panels, status: &Status, count: usize) -> Vec<Command> {
        let ctx = egui::Context::default();
        let names = vec!["a".to_string(), "b".to_string()];
        let (mut commands, mut actions) = (Vec::new(), Vec::new());
        for _ in 0..count {
            let shown = shown(status, &names);
            let mut output = ctx.run_ui(window(), |ui| panels.show(ui, &shown, &mut commands, &mut actions));
            // Nothing is painted: the font atlas need not go anywhere.
            output.textures_delta.clear();
        }
        commands
    }

    #[test]
    fn the_glb_controls_ask_nothing_until_used() {
        let mut panels = Panels::new(false);
        // A path copied with its quotes, as Windows copies one.
        panels.set_glb_path(Path::new(r#" "C:\scenes\box.glb" "#));
        assert_eq!(panels.glb_file(), Some(PathBuf::from(r"C:\scenes\box.glb")));
        panels.glb_path = "  ".into();
        assert_eq!(panels.glb_file(), None);
        // Drawn without samples and with them (the repository's, found from the working folder up), the Scene
        // section's controls send nothing: its group tells only that the Statistics section is in sight.
        let status = Status::default();
        panels.group = group_of(Section::Scene);
        assert!(matches!(frames(&mut panels, &status, 2)[..], [Command::Stats(true)]));
        panels.set_samples(SampleFolder::find());
        assert_eq!(panels.samples.as_ref().map(|f| f.samples.len()), Ok(23));
        assert!(frames(&mut panels, &status, 2).is_empty());
        // Nor do the Objects section's, in another group: there the Statistics section is out of sight.
        panels.group = group_of(Section::Objects);
        assert!(matches!(frames(&mut panels, &status, 2)[..], [Command::Stats(false)]));
        assert_eq!((panels.sample, panels.add_sample), (None, None));
    }

    #[test]
    fn the_ai_view_keeps_the_choices_of_the_other_panels() {
        // A model taken: turning the AI view on asks the core thread for the model's faces and for nothing else; off,
        // it stops asking for them. The View panel's layers and the Camera view panel's inputs stay as they were
        // (yapay-zeka-gorusu.md "2."; T3.4e1).
        let mut panels = Panels::new(false);
        let status = Status::default();
        assert_eq!(panels.group, group_of(Section::Ai), "the panels start at the AI view's group");
        assert!(matches!(frames(&mut panels, &status, 1)[..], [Command::Stats(false)]));
        panels.ai.took(crate::ai::LoadedModel { name: "m".into(), dir: "models/m".into(), tiers: vec![("0.90/0.75".into(), 0.394_599_7)], threshold: 0.01, trained: Default::default() });
        let inputs = |p: &Panels| ((p.layers, p.look), (p.eye, p.yaw, p.pitch, p.centred, p.angle, p.aspect, p.live, p.roam, p.wait_view, p.through, p.through_walls));
        let before = inputs(&panels);
        assert!(frames(&mut panels, &status, 2).is_empty());
        panels.ai.mode = crate::ai::Mode::Model;
        let on = frames(&mut panels, &status, 2);
        assert!(matches!(on[..], [Command::Fill(f)] if f == Fill { model: true, ..panels.layers.fill() }), "{on:?}");
        panels.ai.mode = crate::ai::Mode::Off;
        let off = frames(&mut panels, &status, 2);
        assert!(matches!(off[..], [Command::Fill(f)] if f == panels.layers.fill()), "{off:?}");
        assert!(inputs(&panels) == before);
        // The slider shows the tier's threshold as it is: drawn, it does not round it.
        assert_eq!(panels.ai.threshold(), 0.394_599_7);
    }

    #[test]
    fn a_look_given_finely_stays_as_it_is() {
        // T3.4e3: the Camera view panel's sliders do not put a look given by hand (a record's pose) on their steps
        // when they are drawn: the panel sends no other camera.
        let mut panels = Panels::new(false);
        panels.set_camera(0, Some((118.512_782_295_745_92, -11.248_422_604_966_622)), 60.0, 1.78);
        panels.camera_waits = false;
        let status = Status::default();
        frames(&mut panels, &status, 2);
        assert_eq!((panels.yaw, panels.pitch, panels.camera_waits), (118.512_782_295_745_92, -11.248_422_604_966_622, false));
    }

    #[test]
    fn a_hidden_panel_still_follows_the_window() {
        // Hidden by its tab, the right panel draws no section: the Statistics numbers are not asked for. The camera
        // the window looks through still takes the window's aspect, and the eye's kind keeps its options' choices.
        let mut panels = Panels::new(false);
        let status = Status::default();
        panels.group = group_of(Section::Stats);
        assert!(matches!(frames(&mut panels, &status, 4)[..], [Command::Stats(true)]));
        panels.sections_open = false;
        panels.camera_waits = false;
        panels.set_through(true);
        // The panel slides away over some frames; then nothing of it is drawn.
        let hidden = frames(&mut panels, &status, 60);
        assert!(matches!(hidden[..], [Command::Stats(false)]), "{hidden:?}");
        assert_eq!((panels.aspect, panels.camera_waits), (1.5, true));
        panels.sections_open = true;
        let back = frames(&mut panels, &status, 2);
        assert!(matches!(back[..], [Command::Stats(true)]), "{back:?}");
    }

    #[test]
    fn the_selections_follow_the_scene() {
        let mut panels = Panels::new(false);
        let mut status = Status { objects: 5, scene_epoch: 1, middle: Some(3), ..Status::default() };
        (panels.selected, panels.object, panels.sliders) = (4, 4, [0.5; 6]);
        // A new scene: the Objects panel on its first object, the Motion panel on the city's middle one, at rest.
        panels.follow(&status);
        assert_eq!((panels.selected, panels.object, panels.sliders), (0, 3, REST));
        // An object change keeps the selections; a removed object's selector goes to the first object left.
        (panels.selected, panels.object) = (2, 4);
        status.removed = vec![0, 4];
        panels.follow(&status);
        assert_eq!((panels.selected, panels.object), (2, 1));
        status.removed = vec![0, 2, 4];
        panels.follow(&status);
        assert_eq!((panels.selected, panels.object), (1, 1));
    }

    #[test]
    fn a_pose_shown_as_it_is_sends_no_step() {
        // A step of a sequence leaves poses beyond the translation's span and between the grid's values: shown, they
        // stay as they are and no step goes to the core.
        let mut panels = Panels::new(false);
        let status = Status {
            objects: 2,
            half: Some(0.5),
            sequence: Some(SequenceStatus { name: "balls-through", at: 37, steps: 100, playing: true }),
            ..Status::default()
        };
        let poses = vec![[1.234_567, -0.987_654, 0.000_123, 12.345, -97.25, 179.99], [0.1; 6]];
        panels.set_poses(poses.clone());
        panels.group = group_of(Section::Motion);
        assert_eq!(panels.group, group_of(Section::Sequence));
        let commands = frames(&mut panels, &status, 3);
        // The Statistics section, out of sight, says so once.
        assert!(matches!(commands[..], [Command::Stats(false)]), "{commands:?}");
        assert!(!panels.pose_waits && !panels.sequence_waits);
        assert_eq!((panels.sliders, panels.sequence_at), (poses[0], 37));
    }

    #[test]
    fn every_section_is_in_one_group() {
        let mut grouped: Vec<Section> = GROUPS.iter().flat_map(|(_, _, sections)| sections.iter().copied()).collect();
        assert_eq!(grouped.len(), Section::ALL.len());
        grouped.sort_by_key(|section| *section as usize);
        assert_eq!(grouped, Section::ALL, "each section once, and `Section::ALL` in the order of the enum");
        // The keys of the settings' file tell the sections apart.
        let mut keys: Vec<&str> = Section::ALL.iter().map(|section| section.names().1).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), Section::ALL.len());
    }

    #[test]
    fn the_gap_mode_has_its_section_under_the_city() {
        // The mode holds for a scene's load and for every step: it stands in the group the panels start at, under the
        // City section. Drawn with its line or with a refusal, the section asks for nothing and keeps the choice.
        assert_eq!(GROUPS[0].2[..2], [Section::City, Section::Gap]);
        let mut panels = Panels::new(false);
        panels.set_gap(Gap::Envelope(0.1));
        assert_eq!(panels.group, group_of(Section::Gap));
        let told = Status { gap_line: "envelope, w = 0.1 · gapped: 9 objects · 12.3 ms".into(), ..Status::default() };
        assert!(matches!(frames(&mut panels, &told, 2)[..], [Command::Stats(false)]));
        let refused = Status { gap_refused: Some("The chosen gap was not built in this scene (hucre-kapsam); the mesh is as the gap before it left it.".into()), ..told };
        assert!(frames(&mut panels, &refused, 2).is_empty());
        assert_eq!(panels.gap(), Gap::Envelope(0.1));
    }

    #[test]
    fn the_panels_are_kept_as_they_were_left() {
        // What the settings hold goes to the panels and comes back from them; drawn, a section stays as it was left.
        let mut panels = Panels::new(false);
        let new = panels.settings();
        assert_eq!(new, Settings { sections_open: true, log_open: true, sections_width: WIDTH, log_width: LOG_WIDTH, group: 0, closed: Vec::new(), language: Lang::En });
        // The language stays English: it is the whole process's, and the library's tests run in English (`lang.rs`).
        let left = Settings { sections_open: true, log_open: false, sections_width: 480.0, log_width: 200.0, group: group_of(Section::Motion), closed: vec!["motion".into(), "stats".into()], language: Lang::En };
        panels.apply(&left);
        assert_eq!(panels.settings(), left);
        frames(&mut panels, &Status::default(), 3);
        assert_eq!(panels.settings(), left, "the widths are the panels' and the closed section stays closed");
        assert!(!panels.section_open[Section::Motion as usize] && panels.section_open[Section::Sequence as usize]);
        // What does not fit today's panels is brought to them.
        panels.apply(&Settings { sections_width: 20.0, log_width: 9000.0, group: 7, closed: vec!["no such section".into()], ..left.clone() });
        assert_eq!(panels.settings(), Settings { sections_width: WIDTH, log_width: WIDEST, closed: Vec::new(), ..left });
    }

    #[test]
    fn the_logs_tab_counts_the_warnings_that_come_while_it_is_hidden() {
        let mut panels = Panels::new(false);
        let status = Status::default();
        let entries = || [Entry::new(crate::log::Tone::Notice, "loaded"), Entry::new(crate::log::Tone::Refused, "refused"), Entry::new(crate::log::Tone::Caution, "caution")];
        // In sight the log shows its warnings: none is counted.
        panels.log(false, entries());
        assert_eq!(panels.unseen, 0);
        panels.log_open = false;
        panels.log(false, entries());
        frames(&mut panels, &status, 2);
        assert_eq!(panels.unseen, 2, "the notification is not a warning");
        // A new scene starts the log and the count again; shown, the log has shown them.
        panels.log(true, [Entry::new(crate::log::Tone::Unmeshed, "out of the mesh")]);
        assert_eq!(panels.unseen, 1);
        panels.log_open = true;
        frames(&mut panels, &status, 1);
        assert_eq!(panels.unseen, 0);
    }

    #[test]
    fn the_training_frame_keeps_clear_of_the_panels() {
        // The AI view frames the camera: a model, a mode, the window looking through a view's camera.
        let mut panels = Panels::new(false);
        let status = Status::default();
        panels.ai.took(crate::ai::LoadedModel { name: "m".into(), dir: "models/m".into(), tiers: vec![("0.90/0.75".into(), 0.5)], threshold: 0.01, trained: Default::default() });
        let rect = |panels: &Panels| panels.scene_rect(1, true, [1280, 800], 1.0);
        assert_eq!(rect(&panels), [0, 0, 1280, 800], "without the view the scene has the window");
        panels.ai.mode = crate::ai::Mode::Model;
        panels.set_through(true);
        assert!(panels.framed(1, true) && !panels.framed(1, false) && !panels.framed(2, true));
        // Both panels in sight: the 16:9 box is fitted between their inner edges, which a press near them is on.
        frames(&mut panels, &status, 2);
        let (left, right) = (LOG_WIDTH as u32, 1280 - WIDTH as u32);
        assert_eq!(panels.free, [left as f32, right as f32]);
        assert!(panels.at_edge(left as f32 + 3.0) && panels.at_edge(right as f32 - 3.0) && !panels.at_edge(640.0));
        let width = right - left;
        let height = (width as f64 / crate::labels::ASPECT).round() as u32;
        assert_eq!(rect(&panels), [left, (800 - height) / 2, width, height]);
        // Left over the whole window, the panels cover its sides.
        panels.ai.clear = false;
        assert_eq!(rect(&panels), [0, 40, 1280, 720]);
        // The measurements' group is the Statistics section's.
        panels.show_statistics();
        assert_eq!(panels.group, group_of(Section::Stats));
        // Hidden, the panels leave the window to the frame, and their edges take no press.
        panels.ai.clear = true;
        (panels.sections_open, panels.log_open) = (false, false);
        frames(&mut panels, &status, 2);
        assert_eq!((panels.free, rect(&panels)), ([0.0, 1280.0], [0, 40, 1280, 720]));
        assert!(!panels.at_edge(0.0) && !panels.at_edge(1280.0));
        // A window the panels leave too little of: the frame has all of it.
        assert_eq!(Panels { free: [600.0, 700.0], ..Panels::new(false) }.clear_span(1280, 1.0), (0, 1280));
    }

    #[test]
    fn the_line_over_the_scene_tells_the_rate_the_eye_and_the_cores_work() {
        let mut panels = Panels::new(false);
        let names = Vec::new();
        let mut status = Status::default();
        assert_eq!(panels.hud_line(&shown(&status, &names)), "– fps · vertex eye 0 · free camera");
        // Roaming through the camera while the core works.
        panels.set_free_eye([0.45, 0.2, -0.125]);
        panels.set_through(true);
        status.busy = Some("loading the city");
        assert_eq!(panels.hud_line(&Shown { frame_ms: 2.0, ..shown(&status, &names) }), "500 fps · roaming eye waiting for its position · through the camera · loading the city");
        panels.free_at = Some([0.45, 0.2, -0.125]);
        status.busy = None;
        assert_eq!(panels.hud_line(&Shown { frame_ms: 2.0, ..shown(&status, &names) }), "500 fps · roaming eye 0.450, 0.200, -0.125 · through the camera");
        // Without the tet mesh there is no tet mesh camera; the choice to look through it stays (T1.38).
        status.bare = Some(crate::worker::BareStatus::default());
        assert_eq!(panels.hud_line(&Shown { frame_ms: 2.0, ..shown(&status, &names) }), "500 fps · tet mesh not built · free camera");
        assert!(panels.through && panels.roam);
    }

    /// The panels of a scene without its tet mesh (T1.38; docs/mimari/agsiz-sahne.md "5."): drawn in every group for a
    /// few frames, the sections that work on the mesh send nothing and keep their choices; a scene that changes from
    /// one with the mesh asks for nothing either.
    #[test]
    fn without_the_mesh_its_sections_are_closed_and_keep_their_choices() {
        let mut panels = Panels::new(false);
        panels.set_roam(true);
        panels.set_through(true);
        (panels.live, panels.through_walls, panels.object) = (false, true, 1);
        let mut status = Status { objects: 2, bare: Some(crate::worker::BareStatus { nodes: 1, inputs: 3, refused: 1, triangles: 24, ..Default::default() }), ..Status::default() };
        let before = (panels.roam, panels.through, panels.live, panels.through_walls, panels.eye, panels.angle, panels.object, panels.mode, panels.gap, panels.layers);
        for group in 0..GROUPS.len() {
            panels.group = group;
            let commands = frames(&mut panels, &status, 3);
            let asked: Vec<&Command> = commands.iter().filter(|c| !matches!(c, Command::Stats(_) | Command::Fill(_) | Command::Focus(_))).collect();
            // The camera the panels set up at the start waits: no tet mesh camera without the mesh.
            assert!(asked.iter().all(|c| matches!(c, Command::Camera(_))), "group {group}: {asked:?}");
        }
        assert_eq!(before, (panels.roam, panels.through, panels.live, panels.through_walls, panels.eye, panels.angle, panels.object, panels.mode, panels.gap, panels.layers));
        // With the mesh the strip is one line of its tets.
        status.bare = None;
        let commands = frames(&mut panels, &status, 2);
        assert!(!commands.iter().any(|c| matches!(c, Command::BuildMesh)));
    }

    /// The window's camera (T1.38b; agsiz-sahne.md "6."): the kinds are one choice with the Camera view section's
    /// "Kameradan bak", and a change of kind changes no other panel's choice. The z-buffer camera asks the core for the
    /// scene's faces, moves by the roaming keys without the core, and the line over the scene tells where it is.
    #[test]
    fn the_kind_of_the_windows_camera_keeps_the_other_choices() {
        let mut panels = Panels::new(false);
        panels.set_roam(true);
        (panels.live, panels.through_walls, panels.object, panels.eye) = (false, true, 1, 7);
        let others = |p: &Panels| (p.roam, p.live, p.through_walls, p.eye, p.angle, p.object, p.mode, p.gap, p.layers, p.yaw, p.pitch, p.speed);
        let before = others(&panels);
        assert_eq!(panels.window_camera(), WindowCamera::Free);
        assert!(!panels.fill().model);
        panels.set_window_camera(WindowCamera::Zbuffer);
        assert_eq!((panels.window_camera(), panels.through, panels.fill().model), (WindowCamera::Zbuffer, false, true));
        assert_eq!(panels.zbuffer_camera(1.5), None, "it stands nowhere until the window places it");
        panels.place_zbuffer([0.1, 0.2, 0.3], [0.0, 0.0, -1.0]);
        assert_eq!((panels.z_yaw, panels.z_pitch), (0.0, 0.0));
        let keys = Keys { forward: true, ..Keys::default() };
        panels.zbuffer_step(&keys, [0.0; 2], 0.1);
        let at = panels.z_at.unwrap();
        assert!((at[2] - (0.3 - 0.1 * roam::SPEED)).abs() < 1e-12 && at[0] == 0.1 && at[1] == 0.2, "{at:?}");
        let names = Vec::new();
        let status = Status::default();
        assert!(panels.hud_line(&shown(&status, &names)).ends_with(&format!("z-buffer roam 0.100, 0.200, {:.3}", at[2])));
        // "Look Through Camera" is the tet mesh camera; the z-buffer camera keeps where it was left.
        panels.set_through(true);
        assert_eq!((panels.window_camera(), panels.zbuffer_camera(1.5)), (WindowCamera::Tet, None));
        panels.set_window_camera(WindowCamera::Zbuffer);
        assert_eq!(panels.z_at, Some(at));
        panels.set_window_camera(WindowCamera::Free);
        assert_eq!((panels.window_camera(), panels.through, panels.zbuffer), (WindowCamera::Free, false, false));
        assert_eq!(others(&panels), before);
        // Drawn, the strip sends the core nothing.
        let commands = frames(&mut panels, &status, 2);
        assert!(commands.iter().all(|c| matches!(c, Command::Stats(_) | Command::Fill(_) | Command::Focus(_) | Command::Camera(_))), "{commands:?}");
    }

    /// The texts a frame painted, nested shapes too.
    fn painted(shapes: impl IntoIterator<Item = egui::Shape>, texts: &mut Vec<String>) {
        for shape in shapes {
            match shape {
                egui::Shape::Text(text) => texts.push(text.galley.text().to_string()),
                egui::Shape::Vec(inner) => painted(inner, texts),
                _ => {}
            }
        }
    }

    /// The City panel shows the city the command line loads: "Create City" makes the same city again.
    #[test]
    fn the_city_panel_shows_the_command_lines_city() {
        let mut panels = Panels::new(true);
        let city = City::boxes(CityLayout::ApartFloor, 400, 7);
        panels.set_city(city);
        assert_eq!(panels.city(), city);
    }

    /// A person's window starts as the user chose (K137, K138); a script's panels start as `new` gives them.
    #[test]
    fn a_persons_window_starts_with_the_floored_city_and_looks_through_the_vertex_eye() {
        let mut panels = Panels::new(true);
        assert_eq!((panels.layers, panels.window_camera(), panels.centred), (LAYERS, WindowCamera::Free, true));
        panels.start_window();
        assert_eq!(panels.city(), City::boxes(CityLayout::ApartFloor, 200, 1));
        assert_eq!(panels.layers, Layers { view: true, ..WINDOW_LAYERS });
        assert!(!(panels.layers.edges || panels.layers.vertices || panels.layers.surfaces || panels.layers.constraints || panels.layers.curves || panels.layers.marked || panels.layers.cells));
        assert_eq!((panels.eye, panels.centred, panels.angle), (7, true, 60.0));
        assert!(matches!(panels.camera(), CameraAsk::Panel { eye: EyeAsk::Vertex(7), aim: Aim::Centre, .. }));
        assert_eq!((panels.live, panels.vsync, panels.window_camera(), panels.look), (true, true, WindowCamera::Tet, Look::default()));
    }

    /// A new vertex number turns the look to the centre, even from a look given by hand, and the one ask that goes
    /// carries the eye and the centre together: the view is not taken along the old look.
    #[test]
    fn a_new_vertex_number_turns_the_look_to_the_centre() {
        let mut panels = Panels::new(true);
        panels.set_camera(0, Some((150.2, 30.4)), 60.0, 1.78);
        assert!(matches!(panels.camera(), CameraAsk::Panel { eye: EyeAsk::Vertex(0), aim: Aim::Angles { .. }, .. }));
        panels.camera_waits = false;
        panels.choose_eye(7);
        assert!(panels.camera_waits && panels.centred);
        assert!(matches!(panels.camera(), CameraAsk::Panel { eye: EyeAsk::Vertex(7), aim: Aim::Centre, .. }));
    }

    #[test]
    fn every_group_is_drawn_in_english_within_the_panels_width() {
        // K136: the language of a process that chose none is English. Every group with all its sections open, in a
        // window tall enough that nothing is scrolled out of sight, without the tet mesh and with it: no text drawn
        // has a letter of Turkish, and no row widens the right panel past its least width.
        assert_eq!(Lang::now(), Lang::En);
        let names = vec!["a".to_string(), "b".to_string()];
        let tall = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 6000.0))), ..egui::RawInput::default() };
        let turkish = ['ç', 'ğ', 'ı', 'ö', 'ş', 'ü', 'Ç', 'Ğ', 'İ', 'Ö', 'Ş', 'Ü', 'â'];
        for meshed in [false, true] {
            let status = Status { bare: (!meshed).then(crate::worker::BareStatus::default), ..Status::default() };
            for (group, (_, key, _)) in GROUPS.iter().enumerate() {
                let mut panels = Panels::new(false);
                panels.ai.took(crate::ai::LoadedModel { name: "m".into(), dir: "models/m".into(), tiers: vec![("0.90/0.75".into(), 0.5)], threshold: 0.01, trained: Default::default() });
                panels.group = group;
                let ctx = egui::Context::default();
                let (mut commands, mut actions, mut texts) = (Vec::new(), Vec::new(), Vec::new());
                for _ in 0..2 {
                    let mut output = ctx.run_ui(tall.clone(), |ui| panels.show(ui, &shown(&status, &names), &mut commands, &mut actions));
                    output.textures_delta.clear();
                    texts.clear();
                    painted(output.shapes.into_iter().map(|clipped| clipped.shape), &mut texts);
                }
                let what = format!("group {key} {}", if meshed { "meshed" } else { "without the mesh" });
                assert!(texts.len() > 20, "{what}: {texts:?}");
                let wrong: Vec<&String> = texts.iter().filter(|t| t.contains(&turkish[..]) && t.as_str() != "Language / Dil" && t.as_str() != Lang::Tr.name()).collect();
                assert!(wrong.is_empty(), "{what}: {wrong:?}");
                assert_eq!(panels.free[1], 1280.0 - WIDTH, "{what}: the right panel keeps its least width");
            }
        }
    }
}
