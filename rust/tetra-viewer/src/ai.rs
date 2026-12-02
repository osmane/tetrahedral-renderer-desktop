//! The AI view (T3.4e; K81; docs/mimari/yapay-zeka-gorusu.md): the reading model (T3.4r2, K123) loaded while the
//! window runs, asked with the tet mesh camera and drawn in the scene instead of the View panel's layers. Here: the
//! folder of models, the panel's state, its line and the rules it tells by (the training frame, what is outside the
//! training). The window loads the model (`app.rs`), the GPU asks it and draws its faces (`gpu.rs`, `reader.rs`).

use std::path::{Path, PathBuf};

use crate::dataset::Plan;
use crate::draw::ViewCamera;
use crate::gpu::AiShows;
use crate::infer::Measure;
use crate::lang::Text;
use crate::reader::{Peek, ReaderModel};
use crate::labels::{ANGLE_DEGREES, ASPECT, SceneSource};
use crate::motion::Gap;
use crate::widgets::Number;

/// The folder of models: each folder in it is an export (`tools/train/reader.py --export`; the earlier models'
/// exports of `visibility.py` are not the window's, K123). Git does not keep it.
pub const MODEL_DIR: &str = "models";
/// The gap of the training scenes (docs/mimari/model.md "1."): the envelope at w = 0.01.
pub const TRAINING_GAP: Gap = Gap::Envelope(0.01);
/// How far an aspect may be from the training's 16:9 and still be it: the Camera view panel's 1.78 is.
const ASPECT_SLACK: f64 = 0.005;

/// The exports of the models folder by name, and the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFolder {
    pub dir: PathBuf,
    pub models: Vec<String>,
}

impl ModelFolder {
    /// The folder looked for as the glb samples' is (`glb::SampleFolder`): from the working folder up, then from the
    /// executable's folder up; why there is none.
    pub fn find() -> Result<Self, String> {
        let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
        for dir in starts.iter().flatten().flat_map(|start| start.ancestors()) {
            let dir = dir.join(MODEL_DIR);
            if dir.is_dir() {
                return Self::read(&dir);
            }
        }
        Err(tf!(
            "no models folder: {MODEL_DIR}/ was found neither above the working folder nor above the executable's folder",
            "model klasörü yok: {MODEL_DIR}/ ne çalışma klasöründen ne yürütülebilirin klasöründen yukarıda bulundu"
        ))
    }

    /// The folders of a models folder that hold an export of the reading model, by name: its weights and its build
    /// (`reader.txt`). The earlier face and stream models' exports are not listed (K123).
    pub fn read(dir: &Path) -> Result<Self, String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut models: Vec<String> = entries
            .flatten()
            .filter(|e| ReaderModel::is_export(&e.path()) || crate::levels::LevelsModel::is_export(&e.path()))
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .collect();
        models.sort();
        Ok(Self { dir: dir.to_path_buf(), models })
    }

    pub fn path(&self, model: &str) -> PathBuf {
        self.dir.join(model)
    }
}

/// What the AI view shows (yapay-zeka-gorusu.md "4."): nothing (the layers), the faces the model lists, the faces the
/// last exact view sees, or both (the difference).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Model,
    Exact,
    Difference,
}

impl Mode {
    pub const CHOICES: [Mode; 4] = [Mode::Off, Mode::Model, Mode::Exact, Mode::Difference];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Off => t!("off", "kapalı"),
            Mode::Model => t!("model view", "model görüşü"),
            Mode::Exact => t!("exact view", "kesin görüş"),
            Mode::Difference => t!("difference", "fark"),
        }
    }

    /// The mode's word on the command line (`--ai-view`).
    pub fn word(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Model => "model",
            Mode::Exact => "exact",
            Mode::Difference => "diff",
        }
    }

    /// The faces the mode shows.
    pub fn shows(self) -> AiShows {
        match self {
            Mode::Off | Mode::Model => AiShows::Listed,
            Mode::Exact => AiShows::Seen,
            Mode::Difference => AiShows::Difference,
        }
    }
}

/// A model the window took: its folder's name and path, its tiers with their thresholds (none if no tier held), the
/// threshold it starts at without a tier (`reader.txt`), and the scenes it was trained by.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedModel {
    pub name: String,
    pub dir: PathBuf,
    pub tiers: Vec<(String, f32)>,
    pub threshold: f32,
    pub trained: Trained,
}

impl LoadedModel {
    pub fn of(dir: &Path, model: &ReaderModel, trained: Trained) -> Self {
        Self::named(dir, model.thresholds.clone(), model.threshold, trained)
    }

    /// A model of many levels the window took (T3.4t3).
    pub fn of_levels(dir: &Path, model: &crate::levels::LevelsModel, trained: Trained) -> Self {
        Self::named(dir, model.thresholds.clone(), model.threshold, trained)
    }

    fn named(dir: &Path, tiers: Vec<(String, f32)>, threshold: f32, trained: Trained) -> Self {
        let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
        Self { name, dir: dir.to_path_buf(), tiers, threshold, trained }
    }
}

/// A tier as the panel names it: `0.90/0.75` is "90% / 75%" (in Turkish "%90 / %75").
pub fn tier_name(tier: &str) -> String {
    tier.split('/').map(|x| x.parse::<f64>().map_or(x.to_string(), |x| tf!("{:.0}%", "%{:.0}", 100.0 * x))).collect::<Vec<_>>().join(" / ")
}

/// The training frame in a region of the window (pixels from the region's left edge and the window's top; the scene
/// has the whole window): the largest box of the training's aspect in its middle; left, top, width, height.
pub fn training_box(left: u32, width: u32, height: u32) -> [u32; 4] {
    let (w, h) = if width as f64 > height as f64 * ASPECT { ((height as f64 * ASPECT).round() as u32, height) } else { (width, (width as f64 / ASPECT).round() as u32) };
    let (w, h) = (w.clamp(1, width.max(1)), h.clamp(1, height.max(1)));
    [left + (width - w) / 2, (height - h) / 2, w, h]
}

/// What of the AI view's camera and scene is outside the model's training (yapay-zeka-gorusu.md "3."): the eye passes
/// through the walls (`labels::inside_an_object` keeps the training's eyes outside), the vertical angle (degrees) is
/// not 60°, the aspect not 16:9, the gap not the envelope at w = 0.01. The words of each, in that order.
pub fn outside_training(through_walls: bool, angle: f64, aspect: f64, gap: Gap) -> Vec<String> {
    let mut outside = Vec::new();
    if through_walls {
        outside.push(t!("the eye passes through walls (outside the bodies in training)", "göz duvardan geçiyor (eğitimde cisimlerin dışında)").to_string());
    }
    if (angle - ANGLE_DEGREES).abs() > 1e-3 {
        outside.push(tf!("angle {angle:.1}° (60° in training)", "açı {angle:.1}° (eğitimde 60°)"));
    }
    if (aspect - ASPECT).abs() > ASPECT_SLACK {
        outside.push(tf!("aspect {aspect:.3} (16:9 in training)", "en-boy {aspect:.3} (eğitimde 16:9)"));
    }
    if gap != TRAINING_GAP {
        outside.push(tf!("intersection gap {} ({} in training)", "kesişim yarığı {} (eğitimde {})", gap.name(), TRAINING_GAP.name()));
    }
    outside
}

/// Where a scene stands in the model's training (yapay-zeka-gorusu.md "7."; T3.4e3): a scene it trained on, one of a
/// session's fresh scenes its thresholds were chosen on (T3.4j), a test scene, another seed of a kind and size it has,
/// or outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Training,
    Fresh,
    Test,
    Unseen,
    Outside,
}

impl Place {
    pub fn name(self) -> &'static str {
        match self {
            Place::Training => t!("training scene", "eğitim sahnesi"),
            Place::Fresh => t!("fresh scene (chose the threshold)", "taze sahne (eşiği seçen)"),
            Place::Test => t!("test scene", "test sahnesi"),
            Place::Unseen => t!("unseen scene", "görülmemiş sahne"),
            Place::Outside => t!("outside the training", "eğitimin dışında"),
        }
    }
}

/// The scenes a model was trained by, each with its place and its name in the training data: the lines of its
/// export's `plan.txt` (`visibility.py --export`; yapay-zeka-gorusu.md "7."), a scene a line: the split (`train`,
/// `fresh` or `test`), the name (`<cell>-<seed>`) and the scene's words as `scenes.txt` has them. A model that went on
/// from another names that one's training and fresh scenes too (K87). An export without the file is of the first
/// plan (`Plan::default`; T3.4a).
#[derive(Clone, Debug, PartialEq)]
pub struct Trained {
    scenes: Vec<(Place, String, SceneSource)>,
}

impl Default for Trained {
    fn default() -> Self {
        Self::of_plan(&Plan::default())
    }
}

/// Two scenes of one kind and size: they differ by their seeds at most.
fn same_cell(a: &SceneSource, b: &SceneSource) -> bool {
    match (*a, *b) {
        (SceneSource::City(a), SceneSource::City(b)) => tetra::scenes::City { seed: b.seed, ..a } == b,
        (SceneSource::Clutter { bodies: a, concave: c, .. }, SceneSource::Clutter { bodies: b, concave: d, .. }) => (a, c) == (b, d),
        _ => false,
    }
}

impl Trained {
    /// The file of an export that names its scenes.
    pub const FILE: &str = "plan.txt";

    /// The training and test scenes of a plan of the first training data (T3.4a).
    pub fn of_plan(plan: &Plan) -> Self {
        let of = |split, place| plan.scenes(split).into_iter().map(move |(name, source)| (place, name, source));
        Self { scenes: of("train", Place::Training).chain(of("test", Place::Test)).collect() }
    }

    /// The scenes of a `plan.txt`.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut scenes = Vec::new();
        for (n, line) in text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty()) {
            let words: Vec<&str> = line.split_whitespace().collect();
            let place = match words[0] {
                "train" => Place::Training,
                "fresh" => Place::Fresh,
                "test" => Place::Test,
                split => return Err(format!("line {}: a scene's split is train, fresh or test: {split}", n + 1)),
            };
            let name = words.get(1).ok_or_else(|| format!("line {}: a scene has a name", n + 1))?;
            let source = SceneSource::of_words(&words[2..]).map_err(|e| format!("line {}: {e}", n + 1))?;
            scenes.push((place, name.to_string(), source));
        }
        if scenes.is_empty() { Err("it names no scene".into()) } else { Ok(Self { scenes }) }
    }

    /// The scenes an export names (`plan.txt`); the first plan's if it has no such file.
    pub fn of_export(dir: &Path) -> Result<Self, String> {
        let file = dir.join(Self::FILE);
        match std::fs::read_to_string(&file) {
            Ok(text) => Self::read(&text).map_err(|e| format!("{}: {e}", file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", file.display())),
        }
    }

    /// The place of a scene in the training: one of its scenes by its split, another seed of a kind and size it has
    /// (unseen), or outside it (another kind or size, a scene not loaded as one of the training data's, its objects
    /// changed since the load).
    pub fn place(&self, source: Option<&SceneSource>, changed: bool) -> Place {
        let Some(source) = source.filter(|_| !changed) else { return Place::Outside };
        match self.scenes.iter().find(|(_, _, s)| s == source) {
            Some(&(place, ..)) => place,
            None if self.scenes.iter().any(|(_, _, s)| same_cell(s, source)) => Place::Unseen,
            None => Place::Outside,
        }
    }

    /// A scene's name: the training data's (`city-3`, `clutter-1001`, `city1600-1000401`) for its kinds and sizes,
    /// else its words.
    pub fn name(&self, source: &SceneSource) -> String {
        let cell = self.scenes.iter().find(|(_, _, s)| same_cell(s, source)).and_then(|(_, name, _)| name.rsplit_once('-'));
        match (*source, cell) {
            (_, Some((cell, _))) => format!("{cell}-{}", source.seed()),
            (SceneSource::City(c), None) => tf!("{} city, {} boxes, seed {}", "{} şehir, {} kutu, tohum {}", crate::session::layout_name(c.layout), c.objects, c.seed),
            (SceneSource::Clutter { bodies, concave: 0, seed }, None) => tf!("mixed bodies, {bodies} bodies, seed {seed}", "karışık cisimler, {bodies} cisim, tohum {seed}"),
            (SceneSource::Clutter { bodies, concave, seed }, None) => {
                tf!("mixed bodies, {bodies} bodies ({concave} concave), seed {seed}", "karışık cisimler, {bodies} cisim ({concave} içbükey), tohum {seed}")
            }
        }
    }

    /// The scene's words in the AI view's line: its name and place, or why it is outside the training.
    pub fn line(&self, source: Option<&(SceneSource, bool)>) -> String {
        match source {
            None => tf!("Scene: {} (no city or mixed bodies of the training are loaded)", "Sahne: {} (eğitimin şehri ya da karışık cisimleri yüklenmedi)", Place::Outside.name()),
            Some((source, true)) => {
                tf!("Scene: {} · {} (the objects changed since they were loaded)", "Sahne: {} · {} (nesneler yüklendiğinden beri değişti)", self.name(source), Place::Outside.name())
            }
            Some((source, false)) => tf!("Scene: {} · {}", "Sahne: {} · {}", self.name(source), self.place(Some(source), false).name()),
        }
    }
}

/// What the AI view's panel shows besides its own state: the cells of the scene, the camera it asks the model with
/// and what of it is outside the training, whether the model has the scene's faces and why it cannot read them, the
/// last answer read, and whether the Camera view panel's views follow the changes.
pub struct AiShown<'a> {
    pub cells: usize,
    pub source: Option<&'a (SceneSource, bool)>,
    pub camera: Option<ViewCamera>,
    pub outside: &'a [String],
    pub scene: bool,
    pub refuses: Option<&'a str>,
    pub peek: Option<&'a Peek>,
    pub live: bool,
    /// The scene is without its tet mesh (T1.38c): the model is asked with the z-buffer camera.
    pub bare: bool,
}

/// The panel's state: the models folder, the path field, the model taken (and its name in the folder, if it is one of
/// the folder's) and the last load's error, the mode, the tier whose threshold is used (none: the slider's), the
/// threshold and whether the user gave it (a tier's button, the slider, the command line), whether the training frame is drawn and
/// whether it keeps clear of the panels (fitted between those in sight, not under them); whether a frame waits for its
/// query, and the milliseconds of a query a frame takes when it does not (K124; `spread`); the measure of the last
/// exact view, and the session's: each exact view's correct area once (T3.4e2), and the last exact view counted.
pub struct AiView {
    folder: Result<ModelFolder, String>,
    pub path: String,
    pub loaded: Option<LoadedModel>,
    listed: Option<String>,
    error: Option<String>,
    pub mode: Mode,
    tier: Option<usize>,
    threshold: f32,
    chosen: bool,
    pub frame: bool,
    pub clear: bool,
    pub wait: bool,
    pub budget: f32,
    measure: Option<Measure>,
    session: Vec<f64>,
    counted: Option<u64>,
}

impl Default for AiView {
    fn default() -> Self {
        Self { folder: Err(t!("models folder not looked for", "model klasörü aranmadı").into()), path: String::new(), loaded: None, listed: None, error: None, mode: Mode::Off, tier: Some(0), threshold: 0.5, chosen: false, frame: true, clear: true, wait: false, budget: BUDGET_MS, measure: None, session: Vec::new(), counted: None }
    }
}

/// The milliseconds of a query a frame takes on the GPU when the frames do not wait for their queries (K124): half
/// of a frame of a 60 Hz display.
pub const BUDGET_MS: f32 = 8.0;

/// The line's colour after a load the window refused.
const ERROR: egui::Color32 = egui::Color32::from_rgb(255, 107, 107);
/// The lines of the AI view without the tet mesh (T1.38c).
const BARE_EXACT: Text = Text::new(
    "A scene without its tet mesh: the exact view, the difference and the measure need the tet mesh; they open once it is built. The mode stays chosen.",
    "Ağsız sahne: kesin görüş, fark ve ölçü tet ağı ister; ağ kurulunca açılır. Kip seçili kalır.",
);
const BARE_FACES: Text = Text::new(
    "Without the mesh: the faces are the preprocessed surfaces, uncut; on touching or overlapping objects they can differ from the meshed scene's. The query is made with the z-buffer camera.",
    "Ağsız: yüzler kesişimsiz ön işlem yüzeyleridir; değen ya da örtüşen nesnelerde ağlı sahneninkinden ayrılabilir. Sorgu z-buffer'lı kamerayla.",
);
const FRAME_HINT: Text = Text::new(
    "Looking through the camera, the training's 16:9 box is drawn in the middle of the window and the rest is darkened; the tet mesh camera's aspect is the box's. Off, the aspect is the window's.",
    "Kameradan bakarken pencerenin ortasında eğitimin 16:9'luk kutusu çizilir ve kalanı karartılır; tet ağı kamerasının en-boyu kutununkidir. Kapalıyken en-boy pencereninkidir.",
);
const CLEAR_HINT: Text = Text::new(
    "On, the 16:9 box fits into what the open panels leave uncovered; with the panels hidden it spreads over the window. Off, the box is in the middle of the window and the open panels cover its sides.",
    "Açıkken 16:9'luk kutu, açık panellerin örtmediği alana sığar; paneller gizlenince pencereye yayılır. Kapalıyken kutu pencerenin ortasındadır ve açık paneller yanlarını örter.",
);
const THRESHOLD_HINT: Text = Text::new(
    "The threshold sets the list of every mode: of the faces read, those whose score reaches it are listed. The tiers' thresholds are from the model's thresholds.txt (a model whose tiers did not hold has none; the starting threshold is reader.txt's). The slider lets the tier's choice go.",
    "Eşik bütün kiplerin listesini birlikte belirler: okunan yüzlerden puanı eşiğe ulaşanlar listelenir. Basamakların eşikleri modelin thresholds.txt'sindendir (basamağı tutmayan modelde yoktur; başlangıç eşiği reader.txt'nindir). Kaydırıcı basamak seçimini bırakır.",
);
/// The line in a city of cells: the model is of a single world (yapay-zeka-gorusu.md "2.").
const CELLS_LINE: Text = Text::new(
    "Not usable in a city of cells: the model is of a single world. Choose 1 (single world) for \"cells\" in the City panel and create the city again.",
    "Hücreli şehirde kullanılamaz: model tek dünyalıdır. Şehir panelinde \"hücre\"yi 1 (tek dünya) seçip şehri yeniden kurun.",
);
const WAIT_HINT: Text = Text::new(
    "Off, a long query is spread over frames: the window stays fluid, the model view draws the last list that ended and the list lags behind the camera. On, each frame waits for its own query: the list is always the frame's camera's, and a frame lasts as long as the query. The exact view and difference modes always wait.",
    "Kapalıyken uzun süren sorgu karelere bölünür: pencere akıcı kalır, model görüşü son biten listeyi çizer ve liste kameranın gerisinden gelir. Açıkken her kare kendi sorgusunu bekler: liste her karede o karenin kamerasınındır, kare sorgu kadar sürer. Kesin görüş ve fark kipleri her zaman bekler.",
);
const BUDGET_HINT: Text = Text::new(
    "The most time a frame takes from the query on the graphics card. The smaller it is, the shorter the frame and the more frames an answer spreads over. A short query ends in one frame.",
    "Bir karenin sorgudan ekran kartında aldığı süre, en çok. Küçüldükçe kare kısalır, cevap daha çok kareye yayılır. Kısa sorgu tek karede biter.",
);
const RESET_HINT: Text = Text::new(
    "Clears the session's total: the correct areas taken once per exact view. A change of model or threshold clears it too.",
    "Oturumun toplamını siler: kesin görüş başına bir kez alınan doğru alanlar. Model ya da eşik değişince de silinir.",
);

impl AiView {
    pub fn set_folder(&mut self, folder: Result<ModelFolder, String>) {
        self.folder = folder;
    }

    /// A model the window took (`app.rs`): it takes the place of the one before. The tier chosen stays if the model has
    /// it; else a threshold the user gave (a tier's button, the slider, the command line) stays, and without one the
    /// threshold is the model's own (`reader.txt`). The first model starts at its first tier, or at its own threshold
    /// if it has no tier.
    pub fn took(&mut self, model: LoadedModel) {
        match self.tier.and_then(|k| model.tiers.get(k)) {
            Some(&(_, threshold)) => self.threshold = threshold,
            None => {
                self.tier = None;
                if !self.chosen {
                    self.threshold = model.threshold;
                }
            }
        }
        // The folder's list shows the model if it is one of the folder's, however it was given.
        let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b);
        self.listed = self.folder.as_ref().ok().and_then(|f| f.models.iter().find(|m| same(&f.path(m), &model.dir)).cloned());
        (self.loaded, self.error) = (Some(model), None);
        self.clear_measures();
    }

    /// The measure of an exact view (`app.rs`); the session counts each exact view once.
    pub fn measured(&mut self, measure: Measure, view: u64) {
        self.measure = Some(measure);
        if self.counted != Some(view) {
            (self.counted, _) = (Some(view), self.session.push(measure.correct));
        }
    }

    /// A new model or threshold, or "Reset the Measure": the session's measures start again.
    fn clear_measures(&mut self) {
        (self.measure, self.counted) = (None, None);
        self.session.clear();
    }

    /// A load the window refused: the model before stays, the line tells why.
    pub fn refused(&mut self, dir: &Path, error: String) {
        self.error = Some(tf!("{} could not be loaded: {error}", "{} yüklenemedi: {error}", dir.display()));
    }

    /// The measure of the last exact view, if one was taken.
    pub fn measure(&self) -> Option<Measure> {
        self.measure
    }

    /// The threshold of the list.
    pub fn threshold(&self) -> f32 {
        self.threshold
    }

    /// A threshold given by hand, as the slider gives it (the command line).
    pub fn set_threshold(&mut self, threshold: f32) {
        (self.tier, self.threshold, self.chosen) = (None, threshold, true);
        self.clear_measures();
    }

    /// The core thread fills the scene's faces for the model while a mode is on.
    pub fn wants_faces(&self) -> bool {
        self.loaded.is_some() && self.mode != Mode::Off
    }

    /// The mode draws instead of the layers: a model is taken, a mode is on and the scene is one world.
    pub fn active(&self, cells: usize) -> bool {
        self.wants_faces() && cells <= 1
    }

    /// The exact view and the difference ask the model with the last exact view's camera, and the window looks from it
    /// (yapay-zeka-gorusu.md "4."): the views of the moving eye are behind it.
    pub fn same_pose(&self, cells: usize) -> bool {
        self.active(cells) && matches!(self.mode, Mode::Exact | Mode::Difference)
    }

    /// The milliseconds of a query a frame may take when the frames do not wait for their queries (K124): the model's
    /// view spreads a long query over frames and draws the last list that ended. None: a frame waits for its query,
    /// as the exact view and the difference always do (their list is of the exact view's camera).
    pub fn spread(&self) -> Option<f64> {
        (self.mode == Mode::Model && !self.wait).then_some(self.budget.clamp(1.0, 50.0) as f64)
    }

    /// The training frame is drawn while the view is active and the window looks through the tet mesh camera.
    pub fn framed(&self, cells: usize, through: bool) -> bool {
        self.active(cells) && self.frame && through
    }

    /// The panel (yapay-zeka-gorusu.md "2."): the models folder's list and a path with "Load"; once a model is taken,
    /// the mode, the tiers and the slider of the threshold, the training frame; the line, in an area of fixed height.
    /// A model to load goes to `load`.
    pub fn show(&mut self, ui: &mut egui::Ui, shown: &AiShown, load: &mut Option<PathBuf>) {
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.label("Model");
            let models = self.folder.as_ref().map_or(&[][..], |f| f.models.as_slice());
            let text = self.listed.clone().unwrap_or_else(|| t!("Choose…", "Seçin…").into());
            let combo = ui.add_enabled_ui(self.folder.is_ok(), |ui| {
                egui::ComboBox::from_id_salt("ai model").selected_text(text).width(160.0).show_ui(ui, |ui| {
                    if models.is_empty() {
                        ui.weak(t!("no model in the folder", "klasörde model yok"));
                    }
                    for name in models {
                        if ui.selectable_label(self.listed.as_deref() == Some(name), name.as_str()).clicked() {
                            chosen = Some(name.clone());
                        }
                    }
                })
            });
            // The folder is read again as the list opens: a model exported while the window runs shows.
            if combo.inner.response.clicked()
                && let Ok(folder) = &self.folder
            {
                self.folder = ModelFolder::read(&folder.dir);
            }
        });
        if let (Some(name), Ok(folder)) = (chosen, &self.folder) {
            *load = Some(folder.path(&name));
        }
        ui.horizontal(|ui| {
            ui.label(t!("path", "yol"));
            let field = ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(190.0).hint_text(t!("the export's folder", "dışa yazımın klasörü")));
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let dir = crate::panels::file_of(&self.path);
            if (ui.add_enabled(dir.is_some(), egui::Button::new(t!("Load", "Yükle"))).clicked() || entered) && let Some(dir) = dir {
                *load = Some(dir);
            }
        });
        let mut reset = false;
        if let Some(model) = &self.loaded {
            ui.add_enabled_ui(shown.cells <= 1, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t!("Mode", "Kip"));
                    egui::ComboBox::from_id_salt("ai mode").selected_text(self.mode.name()).show_ui(ui, |ui| {
                        for mode in Mode::CHOICES {
                            ui.selectable_value(&mut self.mode, mode, mode.name());
                        }
                    });
                    ui.checkbox(&mut self.frame, t!("Training Frame", "Eğitimin çerçevesi")).on_hover_text(FRAME_HINT.get());
                });
                ui.add_enabled(self.frame, egui::Checkbox::new(&mut self.clear, t!("Frame Between the Panels", "Çerçeve panellerin arasında"))).on_hover_text(CLEAR_HINT.get());
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.wait, t!("Wait for the Query", "Sorguyu bekle")).on_hover_text(WAIT_HINT.get());
                    let budget = Number::new(&mut self.budget, 1.0..=50.0).step(1.0).max_decimals(1).suffix(" ms").text(t!("a frame", "kare başına"));
                    ui.add_enabled(!self.wait, budget).on_hover_text(BUDGET_HINT.get());
                });
                let before = self.threshold;
                ui.horizontal_wrapped(|ui| {
                    ui.label(t!("Threshold", "Eşik")).on_hover_text(THRESHOLD_HINT.get());
                    for (k, (tier, threshold)) in model.tiers.iter().enumerate() {
                        let hint = tf!("the tier's threshold {threshold:.4}", "basamağın eşiği {threshold:.4}");
                        if ui.selectable_label(self.tier == Some(k), tier_name(tier)).on_hover_text(hint).clicked() {
                            (self.tier, self.threshold, self.chosen) = (Some(k), *threshold, true);
                        }
                    }
                    if model.tiers.is_empty() {
                        ui.weak(t!("no tiers (they did not hold)", "basamak yok (tutmadı)"));
                    }
                });
                // No decimals are given: they would round the tier's threshold the field shows; and only what the user
                // gives is clamped (a threshold over 1 lists nothing).
                let field = Number::new(&mut self.threshold, 0.0..=1.0).step(0.01).keep().log_slider(1e-4).text(t!("threshold", "eşik"));
                if ui.add(field).on_hover_text(THRESHOLD_HINT.get()).changed() {
                    (self.tier, self.chosen) = (None, true);
                }
                reset = ui.button(t!("Reset the Measure", "Ölçüyü sıfırla")).on_hover_text(RESET_HINT.get()).clicked() || self.threshold != before;
            });
        }
        if reset {
            self.clear_measures();
        }
        let error = self.error.is_some();
        crate::panels::area(ui, "ai line", &self.line(shown), 8, error.then_some(ERROR));
    }

    /// The panel's line (yapay-zeka-gorusu.md "2."): a refused load; the model and the threshold; why the view cannot
    /// be on; what is outside the training; the last answer: what the model read, its passes, the list and the GPU time.
    pub fn line(&self, shown: &AiShown) -> String {
        let mut lines = Vec::new();
        if let Some(error) = &self.error {
            lines.push(error.clone());
        }
        let Some(model) = &self.loaded else {
            lines.push(t!("No model: choose one from the models/ folder or give the path of an export.", "Model yok: models/ klasöründen seçin ya da dışa yazımın yolunu verin.").into());
            return lines.join("\n");
        };
        let tier = self.tier.and_then(|k| model.tiers.get(k)).map_or(String::new(), |(t, _)| format!(" ({})", tier_name(t)));
        lines.push(tf!("{} · reading model · threshold {:.4}{tier}", "{} · okuyan model · eşik {:.4}{tier}", model.name, self.threshold));
        // Why the mode cannot be chosen, whatever it is (its controls are disabled in a city of cells).
        if shown.cells > 1 {
            lines.push(CELLS_LINE.get().into());
            return lines.join("\n");
        }
        if self.mode == Mode::Off {
            return lines.join("\n");
        }
        lines.push(model.trained.line(shown.source));
        // Without the tet mesh (T1.38c; agsiz-sahne.md "7."): the exact view, the difference and the measure need it;
        // the model's view asks with the z-buffer camera, and its faces are the objects' own, uncut.
        if shown.bare {
            if matches!(self.mode, Mode::Exact | Mode::Difference) {
                lines.push(BARE_EXACT.get().into());
                return lines.join("\n");
            }
            lines.push(BARE_FACES.get().into());
            if shown.camera.is_none() {
                lines.push(t!("The z-buffer camera is not placed: choose it in the strip over the scene; the query is made with it.", "Z-buffer'lı kamera yerleşmedi: sahnenin üst şeridinden seçin, sorgu onunla yapılır.").into());
                return lines.join("\n");
            }
        }
        if !shown.outside.is_empty() {
            lines.push(tf!("Outside the training: {}", "Eğitimin dışında: {}", shown.outside.join("; ")));
        }
        lines.push(match (shown.scene, shown.refuses, shown.camera, shown.peek) {
            (false, ..) => t!("Waiting for the scene's faces.", "Sahnenin yüzleri bekleniyor.").into(),
            (_, Some(why), ..) => tf!("The model cannot read this scene: {why}.", "Model bu sahneyi okuyamaz: {why}."),
            (_, _, None, _) => t!("No view of the tet mesh camera: no query is made.", "Tet ağı kamerasının görüşü yok: sorgu yapılmaz.").into(),
            (_, _, _, None) => t!("Waiting for the query's answer.", "Sorgunun cevabı bekleniyor.").into(),
            (_, _, _, Some(p)) if p.refused > 0 => tf!(
                "Query refused: a pass would have been {} rows, at most {} (faces read {}).",
                "Sorgu reddedildi: geçiş {} satır olurdu, en çok {} (okunan {} yüz).",
                p.refused,
                p.most,
                p.faces_read
            ),
            (_, _, _, Some(p)) => {
                // A query spread over frames (K124): the frames and the time from its start to its list, then its
                // parts' time on the GPU once they are read.
                let gpu = match (p.spread, p.gpu_ms) {
                    (Some((frames, ms)), gpu) => {
                        let gpu = gpu.map_or(String::new(), |ms| format!(" (GPU {ms:.2} ms)"));
                        tf!(" · in {frames} frames, {ms:.0} ms{gpu}", " · {frames} karede, {ms:.0} ms{gpu}")
                    }
                    (None, Some(ms)) => format!(" · GPU {ms:.2} ms"),
                    (None, None) => String::new(),
                };
                let share = 100.0 * p.triangles_read as f64 / p.triangles.max(1) as f64;
                tf!(
                    "Read {} faces, {} triangles ({share:.1}%) · {} passes · list {}{gpu}",
                    "Okunan {} yüz, {} üçgen (%{share:.1}) · {} geçiş · liste {}{gpu}",
                    p.faces_read,
                    p.triangles_read,
                    p.passes,
                    p.listed.len()
                )
            }
        });
        // The measure is of an exact view (yapay-zeka-gorusu.md "6."): the exact view and the difference ask the model
        // with its camera; the model's view only when the eye stands there.
        if matches!(self.mode, Mode::Exact | Mode::Difference) && !shown.live {
            lines.push(t!("Continuous refresh off: the exact view is taken when asked for.", "Sürekli yenileme kapalı: kesin görüş istenince alınır.").into());
        }
        if let Some(m) = &self.measure {
            let precision = if m.listed > 0 { format!("{:.3}", m.precision()) } else { "-".into() };
            lines.push(tf!(
                "Exact view: {} visible faces, {} in the list · precision {precision} · recall {:.3} · correct area {:.2}%",
                "Kesin görüş: {} görünen yüz, {} listede · kesinlik {precision} · yakalama {:.3} · doğru alan %{:.2}",
                m.visible,
                m.hits,
                m.recall(),
                100.0 * m.correct
            ));
        }
        if !self.session.is_empty() {
            let (mean, worst) = crate::infer::mean_and_worst(&mut self.session.clone());
            lines.push(tf!(
                "Session: {} views · mean correct area {:.2}% · mean of the worst 5% {:.2}% (first tier 90% / 75%)",
                "Oturum: {} görüş · doğru alan ortalaması %{:.2} · en kötü %5'in ortalaması %{:.2} (ilk basamak %90 / %75)",
                self.session.len(),
                100.0 * mean,
                100.0 * worst
            ));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tetra::scenes::{City, CityLayout};

    #[test]
    fn the_models_folder_lists_its_exports() {
        // A folder of five entries: two exports of the reading model (one with a name that sorts first), an earlier
        // face model's export (K123), one without weights and a folder of notes. Only the reading models are listed.
        let dir = std::env::temp_dir().join(format!("tetra-models-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (name, weights, build) in [("wide", true, true), ("big", true, true), ("yuz-o2", true, false), ("bare", false, true), ("notes", false, false)] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            if weights {
                std::fs::write(dir.join(name).join("weights.npy"), b"").unwrap();
            }
            if build {
                std::fs::write(dir.join(name).join(ReaderModel::FILE), "width 128\n").unwrap();
            }
        }
        std::fs::write(dir.join("readme.txt"), b"").unwrap();
        let folder = ModelFolder::read(&dir).unwrap();
        assert_eq!(folder.models, ["big", "wide"]);
        assert_eq!(folder.path("big"), dir.join("big"));
        // A model taken from the folder, by any path to it, is the list's choice; one from elsewhere is not.
        let mut view = AiView::default();
        view.set_folder(Ok(folder));
        let model = |dir: PathBuf| LoadedModel { name: "m".into(), dir, tiers: vec![("0.90/0.75".into(), 0.9)], threshold: 0.01, trained: Trained::default() };
        view.took(model(dir.join("notes").join("..").join("wide")));
        assert_eq!(view.listed.as_deref(), Some("wide"));
        view.took(model(dir.join("notes")));
        assert_eq!(view.listed, None);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(ModelFolder::read(&dir).is_err());
    }

    #[test]
    fn the_training_frame_is_16_to_9_in_the_middle() {
        // A wide scene: the full height, centred across; a tall one: the full width, centred down.
        assert_eq!(training_box(270, 1200, 600), [270 + 66, 0, 1067, 600]);
        assert_eq!(training_box(270, 680, 800), [270, 208, 680, 383]);
        // Exactly 16:9 fills it; a box of a pixel stays a pixel.
        assert_eq!(training_box(0, 1920, 1080), [0, 0, 1920, 1080]);
        assert_eq!(training_box(5, 1, 1), [5, 0, 1, 1]);
        for (width, height) in [(1200, 600), (680, 800), (1650, 1043), (333, 1000)] {
            let [_, _, w, h] = training_box(0, width, height);
            assert!(w <= width && h <= height && (w == width || h == height));
            assert!((w as f64 / h as f64 - ASPECT).abs() < 2.0 / h.min(w) as f64, "{width} x {height}: {w} x {h}");
        }
    }

    #[test]
    fn the_line_tells_what_is_outside_the_training() {
        // The training's camera and scene: nothing; the panel's 1.78 is 16:9.
        assert!(outside_training(false, 60.0, ASPECT, TRAINING_GAP).is_empty());
        assert!(outside_training(false, 60.0, 1.78, Gap::Envelope(0.01)).is_empty());
        let all = outside_training(true, 75.0, 0.85, Gap::Off);
        assert_eq!(
            all,
            ["the eye passes through walls (outside the bodies in training)", "angle 75.0° (60° in training)", "aspect 0.850 (16:9 in training)", "intersection gap off (envelope, w = 0.01 in training)"]
        );
        assert_eq!(outside_training(false, 60.0, ASPECT, Gap::Envelope(0.03)), ["intersection gap envelope, w = 0.03 (envelope, w = 0.01 in training)"]);
        // The line says it under the model's words, with the answer.
        let mut view = AiView { mode: Mode::Model, ..AiView::default() };
        view.took(LoadedModel { name: "buyuk-w003-s1".into(), dir: "models/buyuk-w003-s1".into(), tiers: vec![("0.90/0.75".into(), 0.3946), ("0.95/0.85".into(), 0.124)], threshold: 0.01, trained: Trained::default() });
        let camera = ViewCamera { eye: [0.0; 3], look: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0], angle: 1.0, aspect: 0.85 };
        let peek = Peek { faces_read: 190, triangles_read: 300, triangles: 1200, passes: 2, refused: 0, most: crate::reader::TOKENS_MOST as u32, listed: (0..31).collect(), gpu_ms: Some(0.45), spread: None };
        let city = (SceneSource::City(City::boxes(CityLayout::ApartFloor, 100, 3)), false);
        let shown = AiShown { cells: 1, source: Some(&city), camera: Some(camera), outside: &all[2..3], scene: true, refuses: None, peek: Some(&peek), live: true, bare: false };
        assert_eq!(
            view.line(&shown),
            "buyuk-w003-s1 · reading model · threshold 0.3946 (90% / 75%)\nScene: city-3 · training scene\nOutside the training: aspect 0.850 (16:9 in training)\nRead 190 faces, 300 triangles (25.0%) · 2 passes · list 31 · GPU 0.45 ms"
        );
        // A query refused for its rows says so; so does a scene the model cannot read.
        let refused = Peek { faces_read: 16_000, triangles_read: 30_000, triangles: 40_000, passes: 3, refused: 17_000, most: crate::reader::TOKENS_MOST as u32, listed: Vec::new(), gpu_ms: Some(0.1), spread: None };
        assert!(view.line(&AiShown { peek: Some(&refused), ..shown }).ends_with(&format!("\nQuery refused: a pass would have been 17000 rows, at most {} (faces read 16000).", crate::reader::TOKENS_MOST)));
        assert!(view.line(&AiShown { refuses: Some("too large"), ..shown }).ends_with("\nThe model cannot read this scene: too large."));
        // A query spread over frames (K124) tells its frames and the time to its list; its GPU time once it is read.
        let spread = Peek { spread: Some((24, 395.4)), gpu_ms: None, ..peek.clone() };
        assert!(view.line(&AiShown { peek: Some(&spread), ..shown }).ends_with("· list 31 · in 24 frames, 395 ms"));
        let summed = Peek { gpu_ms: Some(201.25), ..spread };
        assert!(view.line(&AiShown { peek: Some(&summed), ..shown }).ends_with("· list 31 · in 24 frames, 395 ms (GPU 201.25 ms)"));
        // The model's view spreads its queries unless it is told to wait; the exact view and the difference wait.
        assert_eq!(view.spread(), Some(BUDGET_MS as f64));
        view.wait = true;
        assert_eq!(view.spread(), None);
        (view.wait, view.budget) = (false, 0.2);
        assert_eq!(view.spread(), Some(1.0));
        for mode in [Mode::Off, Mode::Exact, Mode::Difference] {
            view.mode = mode;
            assert_eq!(view.spread(), None, "{mode:?}");
        }
        view.mode = Mode::Model;
        // A city of cells: the view cannot be on, and the line says why whatever the mode (its controls are disabled).
        assert!(view.line(&AiShown { cells: 4, ..shown }).ends_with(CELLS_LINE.en));
        assert!(!view.active(4) && view.active(1));
        view.mode = Mode::Off;
        assert!(view.line(&AiShown { cells: 4, ..shown }).ends_with(CELLS_LINE.en));
        assert!(!view.line(&AiShown { cells: 1, ..shown }).contains(CELLS_LINE.en));
        // Without the tet mesh (T1.38c): the model's view asks with the z-buffer camera and says its faces are uncut;
        // without that camera placed it asks nothing; the exact view and the difference wait for the mesh.
        view.mode = Mode::Model;
        let bare = AiShown { bare: true, ..shown };
        assert_eq!(
            view.line(&bare),
            format!(
                "buyuk-w003-s1 · reading model · threshold 0.3946 (90% / 75%)\nScene: city-3 · training scene\n{}\nOutside the training: aspect 0.850 (16:9 in training)\nRead 190 faces, 300 triangles (25.0%) · 2 passes · list 31 · GPU 0.45 ms",
                BARE_FACES.en
            )
        );
        assert!(view.line(&AiShown { camera: None, ..bare }).ends_with("The z-buffer camera is not placed: choose it in the strip over the scene; the query is made with it."));
        for mode in [Mode::Exact, Mode::Difference] {
            view.mode = mode;
            assert!(view.line(&bare).ends_with(BARE_EXACT.en), "{mode:?}");
        }
    }

    #[test]
    fn a_new_model_keeps_the_tier_and_a_refused_one_keeps_the_model() {
        let base = LoadedModel { name: "temel-32".into(), dir: "models/temel-32".into(), tiers: vec![("0.90/0.75".into(), 0.923), ("0.95/0.85".into(), 0.653)], threshold: 0.01, trained: Trained::default() };
        let two = LoadedModel { name: "iki-yuzlu-32".into(), dir: "models/iki-yuzlu-32".into(), tiers: vec![("0.90/0.75".into(), 0.395), ("0.95/0.85".into(), 0.124), ("0.99/0.95".into(), 0.0046)], threshold: 0.01, trained: Trained::default() };
        let mut view = AiView::default();
        view.took(base.clone());
        assert_eq!((view.tier, view.threshold), (Some(0), 0.923));
        view.tier = Some(1);
        view.took(two.clone());
        assert_eq!((view.tier, view.threshold), (Some(1), 0.124));
        // The third tier, chosen by its button, is not the base model's: the slider keeps its threshold.
        (view.tier, view.threshold, view.chosen) = (Some(2), 0.0046, true);
        view.took(base.clone());
        assert_eq!((view.tier, view.threshold), (None, 0.0046));
        view.refused(Path::new("models/none"), "no weights".into());
        assert_eq!(view.loaded.as_ref().map(|m| m.name.as_str()), Some("temel-32"));
        let shown = AiShown { cells: 1, source: None, camera: None, outside: &[], scene: false, refuses: None, peek: None, live: true, bare: false };
        assert!(view.line(&shown).starts_with("models/none could not be loaded: no weights\ntemel-32 · reading model · threshold 0.0046"));
        assert_eq!(tier_name("0.99/0.95"), "99% / 95%");
        // A model without a tier (none held) starts at its own threshold, unless one was given by hand; the next
        // such model takes its own too while none is given.
        let tierless = |threshold| LoadedModel { name: "buyuk-w003-s1".into(), dir: "models/buyuk-w003-s1".into(), tiers: Vec::new(), threshold, trained: Trained::default() };
        let mut fresh = AiView::default();
        fresh.took(tierless(0.01));
        assert_eq!((fresh.tier, fresh.threshold), (None, 0.01));
        fresh.took(tierless(0.02));
        assert_eq!(fresh.threshold, 0.02);
        fresh.set_threshold(0.3);
        fresh.took(tierless(0.01));
        assert_eq!(fresh.threshold, 0.3);
    }

    #[test]
    fn the_line_tells_where_the_scene_stands_in_the_training() {
        // T3.4e3 (yapay-zeka-gorusu.md "7."): the default plan's scenes by their seeds; the same kind and size with
        // another seed is unseen; another layout, size or kind, a scene loaded otherwise and changed objects are outside.
        let plan = Trained::default();
        let city = |layout, boxes, seed| SceneSource::City(City::boxes(layout, boxes, seed));
        let clutter = |bodies, seed| SceneSource::Clutter { bodies, concave: 0, seed };
        let place = |s: SceneSource| plan.place(Some(&s), false);
        let apart = CityLayout::ApartFloor;
        assert_eq!([1, 8].map(|seed| place(city(apart, 100, seed))), [Place::Training; 2]);
        assert_eq!([1, 32].map(|seed| place(clutter(32, seed))), [Place::Training; 2]);
        assert_eq!([1001, 1002].map(|seed| place(city(apart, 100, seed))), [Place::Test; 2]);
        assert_eq!([1001, 1002].map(|seed| place(clutter(32, seed))), [Place::Test; 2]);
        assert_eq!([place(city(apart, 100, 9)), place(city(apart, 100, 1003)), place(clutter(32, 33)), place(clutter(32, 999))], [Place::Unseen; 4]);
        assert_eq!([place(city(CityLayout::Apart, 100, 1)), place(city(apart, 99, 1)), place(clutter(31, 1)), place(clutter(8, 1001))], [Place::Outside; 4]);
        // The big city (K85) is the stream model's: outside the face model's plan, a kind of a plan that names it.
        assert_eq!(place(city(apart, 1600, 101)), Place::Outside);
        // A city with icospheres is no scene of the training data, whatever its boxes and seed.
        assert_eq!(place(SceneSource::City(City { spheres: 100, ..City::boxes(apart, 100, 1) })), Place::Outside);
        let streams = Trained::of_plan(&Plan { kinds: crate::dataset::Kind::ALL.to_vec(), ..Plan::default() });
        assert_eq!([101, 1101, 1].map(|seed| streams.place(Some(&city(apart, 1600, seed)), false)), [Place::Training, Place::Test, Place::Unseen]);
        assert_eq!([101, 1].map(|seed| streams.name(&city(apart, 1600, seed))), ["bigcity-101", "bigcity-1"]);
        assert_eq!(plan.place(None, false), Place::Outside);
        assert_eq!(plan.place(Some(&city(apart, 100, 1)), true), Place::Outside);
        // The line names the scene as the training data does.
        assert_eq!(plan.line(Some(&(clutter(32, 1001), false))), "Scene: clutter-1001 · test scene");
        assert_eq!(plan.line(Some(&(city(apart, 100, 5), true))), "Scene: city-5 · outside the training (the objects changed since they were loaded)");
        assert_eq!(plan.line(Some(&(clutter(8, 2), false))), "Scene: mixed bodies, 8 bodies, seed 2 · outside the training");
        assert!(plan.line(None).starts_with("Scene: outside the training"));
    }

    #[test]
    fn a_model_names_the_scenes_it_was_trained_by() {
        // T3.4j: the export's plan.txt, a line a scene as scenes.txt has it. The scenes of a session by their splits; a
        // seed the plan does not name is unseen in a cell it has, and the first plan's scenes are outside it.
        let text = "train city100-1000101 apart-floor 100 1000101 e0.01\ntrain city1600-1000401 apart-floor 1600 1000401 e0.01\ntrain clutter-1000501 clutter 32 1000501 e0.01 c8\n\
                    fresh city100-1000108 apart-floor 100 1000108 e0.01\nfresh clutter-1000532 clutter 32 1000532 e0.01 c8\n\ntest city1600-900000401 apart-floor 1600 900000401 e0.01\ntest clutter-900000502 clutter 32 900000502 e0.01 c8\n";
        let plan = Trained::read(text).unwrap();
        let city = |boxes, seed| SceneSource::City(City::boxes(CityLayout::ApartFloor, boxes, seed));
        let clutter = |bodies, concave, seed| SceneSource::Clutter { bodies, concave, seed };
        let place = |s: SceneSource| plan.place(Some(&s), false);
        assert_eq!([place(city(100, 1000101)), place(city(1600, 1000401)), place(clutter(32, 8, 1000501))], [Place::Training; 3]);
        assert_eq!([place(city(100, 1000108)), place(clutter(32, 8, 1000532))], [Place::Fresh; 2]);
        assert_eq!([place(city(1600, 900000401)), place(clutter(32, 8, 900000502))], [Place::Test; 2]);
        assert_eq!([place(city(100, 1)), place(city(1600, 7)), place(clutter(32, 8, 1))], [Place::Unseen; 3]);
        // Another size, the scene without its concave bodies, a scoring city: outside.
        assert_eq!([place(city(300, 1000201)), place(clutter(32, 0, 1000501)), place(clutter(200, 50, 901000801)), place(city(6400, 901000601))], [Place::Outside; 4]);
        assert_eq!(plan.line(Some(&(city(1600, 1000401), false))), "Scene: city1600-1000401 · training scene");
        assert_eq!(plan.line(Some(&(clutter(32, 8, 1000532), false))), "Scene: clutter-1000532 · fresh scene (chose the threshold)");
        assert_eq!(plan.line(Some(&(clutter(32, 8, 5), false))), "Scene: clutter-5 · unseen scene");
        assert_eq!(plan.line(Some(&(clutter(32, 0, 1), false))), "Scene: mixed bodies, 32 bodies, seed 1 · outside the training");
        assert_eq!(plan.line(Some(&(clutter(200, 50, 2), false))), "Scene: mixed bodies, 200 bodies (50 concave), seed 2 · outside the training");
        // The file's faults are told with their lines; an empty plan is one.
        for (bad, why) in [("train a apart-floor 100 x e0.01", "line 1: a scene's seed is a number"), ("\nold a clutter 1 1 e0.01", "line 2: a scene's split is train, fresh or test: old"), ("test a ring 1 1 e0.01", "line 1: the scene ring is neither"), ("train a clutter 32 1 e0.01 8", "line 1: the scene's fifth word is c<concave bodies>: 8"), ("train a apart-floor 100 1 e0.01 c2", "line 1: a city has no concave bodies"), ("train", "line 1: a scene has a name"), ("\n", "it names no scene")] {
            let error = Trained::read(bad).unwrap_err();
            assert!(error.starts_with(why), "{bad}: {error}");
        }
        // An export without the file is of the first plan; with it, of its lines; a file that does not read refuses.
        let dir = std::env::temp_dir().join(format!("tetra-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Trained::of_export(&dir), Ok(Trained::default()));
        std::fs::write(dir.join(Trained::FILE), text).unwrap();
        assert_eq!(Trained::of_export(&dir), Ok(plan));
        std::fs::write(dir.join(Trained::FILE), "train a").unwrap();
        assert!(Trained::of_export(&dir).unwrap_err().ends_with("plan.txt: line 1: a scene's objects is a number: "));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_session_counts_each_exact_view_once() {
        // T3.4e2: the measure of an exact view, read again for another answer of the same view, is counted once; a
        // new model starts the session again.
        let mut view = AiView { mode: Mode::Difference, ..AiView::default() };
        let model = LoadedModel { name: "m".into(), dir: "m".into(), tiers: vec![("0.90/0.75".into(), 0.4)], threshold: 0.01, trained: Trained::default() };
        view.took(model.clone());
        let m = |correct: f64| Measure { candidates: 10, listed: 4, visible: 5, hits: 3, correct };
        view.measured(m(0.9), 1);
        view.measured(m(0.9), 1);
        view.measured(m(0.5), 2);
        assert_eq!(view.session, [0.9, 0.5]);
        let shown = AiShown { cells: 1, source: None, camera: None, outside: &[], scene: true, refuses: None, peek: None, live: false, bare: false };
        let line = view.line(&shown);
        assert!(line.contains("Continuous refresh off: the exact view is taken when asked for."), "{line}");
        assert!(line.contains("Exact view: 5 visible faces, 3 in the list · precision 0.750 · recall 0.600 · correct area 50.00%"), "{line}");
        assert!(line.ends_with("Session: 2 views · mean correct area 70.00% · mean of the worst 5% 50.00% (first tier 90% / 75%)"), "{line}");
        view.took(model);
        assert!(view.session.is_empty() && view.measure.is_none());
        assert!(view.same_pose(1) && !view.same_pose(4));
        assert_eq!(Mode::CHOICES.map(Mode::word), ["off", "model", "exact", "diff"]);
    }
}
