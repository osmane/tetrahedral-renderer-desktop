//! The training data of the model (T3.4a, K75; docs/mimari/model.md "1."): the label records of the tet mesh camera
//! (`labels`) for the scenes of a plan, turned into numpy arrays (`.npy`, version 1.0, little-endian) that the training
//! tool reads without reading the record's text. A directory holds the arrays of a list of records, concatenated in
//! their order:
//!
//! - `scenes.txt`: a line a record: its index, name, scene words, objects, faces, triangles and frames.
//! - `scene_faces.npy` (i8, S + 1): the first face of each scene, then the face count.
//! - `face_object.npy` (i4, F), `face_facet.npy` (i4, F): the face's object within its scene and facet within its object.
//! - `face_normal.npy` (f4, F x 3): its unit outer normal.
//! - `face_triangles.npy` (i8, F + 1): the first triangle of each face, then the triangle count.
//! - `triangles.npy` (f4, T x 3 x 3): the corners of the faces' kept triangles in display coordinates, outward.
//! - `view_scene.npy` (i4, V): the view's scene; `view_camera.npy` (f4, V x 11): the eye (display coordinates), look,
//!   up, vertical angle (radians) and aspect; `view_flags.npy` (u1, V): 1 the view failed, 2 it has cells no witness
//!   ray resolved.
//! - `view_visible.npy` (i8, V + 1): the first visible face of each view, then the count.
//! - `visible_face.npy` (i4, N): a visible face (an index into the faces), ascending within a view;
//!   `visible_area.npy` (f4, N): the share of the screen its visible region covers; `visible_whole.npy` (u1, N): 1 if
//!   the whole face is seen.
//! - `face_open.npy` (u1, F): 1 if the face's object is open (a shell with a gap or an open input; the core's word,
//!   `Surface::is_open`): only such an object shows a face from behind to an eye outside the objects (T3.4j, K96).
//! - `view_kind.npy` (u1, V): the kind of the view's pose by its frame's segment (`POSE_KINDS`): 1 the streets, 2 the
//!   low flight, 3 from afar, 4 the roam's walk, 5 its random poses, 0 another.
//!
//! The data of the session training (T3.4j, K87; docs/mimari/oturumlu-egitim.md) is a `SessionPlan`'s: the scenes of a
//! session, of the fixed test or of the scoring, by cells of a kind and size (`Cell`), their seeds from the set and
//! the cell.
//!
//! Hidden faces are not written (K67): they are the faces of the scene a view does not list. The area of a visible
//! region is its rings projected onto the image plane of the camera as asked, by the shoelace formula, over the
//! screen's area: a display transformation of the record's corners. The parts of a view do not overlap on the screen,
//! so the areas of a view add up to 1 at most. The same records give the same bytes (K4).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use tetra::scenes::{City, CityLayout};

use crate::camera::display_of;
use crate::labels::{self, CLUTTER_BODIES, CameraPath, CornerRecord, FrameRecord, Record, SceneSource, Timing};
use crate::motion::Gap;

/// The gap mode of the training scenes: the envelope at w = 0.01 (K63).
pub const GAP: Gap = Gap::Envelope(0.01);

/// The seeds of the test scenes start after this one; those of the training scenes start at 1.
pub const TEST_SEEDS: u64 = 1000;

/// A kind of scene of the training data (K75): the apart city on a floor, the general overlap scene, or the stream
/// model's big city (K85): the apart city on a floor of `Plan::big_boxes`, deeply occluded, seen from its streets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    City,
    Clutter,
    BigCity,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::City, Kind::Clutter, Kind::BigCity];

    pub fn name(self) -> &'static str {
        match self {
            Kind::City => "city",
            Kind::Clutter => "clutter",
            Kind::BigCity => "bigcity",
        }
    }

    pub fn of(word: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == word)
    }

    /// The kind's place in a count by kind (`Plan::train`).
    pub fn index(self) -> usize {
        self as usize
    }

    /// The seeds of the kind's scenes start after this one (the test scenes' after `TEST_SEEDS` and this one). The
    /// big city's are moved by `BIG_SEEDS`: the generator draws a city's objects parcel by parcel from its seed, so a
    /// big city of seed 1 would have the first row of the stream's cities (seed 1) for its own (K85).
    pub fn seed_base(self) -> u64 {
        match self {
            Kind::BigCity => BIG_SEEDS,
            Kind::City | Kind::Clutter => 0,
        }
    }
}

/// The seeds of the big city's scenes are moved by this many (`Kind::seed_base`): its training scenes are
/// `bigcity-101` on, its test scenes `bigcity-1101` on.
pub const BIG_SEEDS: u64 = 100;

/// The scenes and views of the training data: the kinds, the boxes of a city, the small bodies of the general overlap
/// scene and the boxes of the big city, the training scenes of each kind (by `Kind::index`) and the test scenes of
/// every kind, the poses of a scene's path and the view threads. A city and a general overlap scene are seen along
/// their roam, a big city along its streets (`CameraPath::Streets`).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub kinds: Vec<Kind>,
    pub boxes: u32,
    pub bodies: u32,
    pub big_boxes: u32,
    pub train: [u64; 3],
    pub test: u64,
    pub poses: usize,
    pub threads: usize,
}

impl Default for Plan {
    /// K75: the two kinds of the face model, of the size of a city of 100 boxes, 2 test scenes of each, 300 poses a
    /// scene; 8 training cities and 32 training scenes of the general overlap scene (K77: its first tier did not carry
    /// to unseen scenes). The big city (K85) is the stream model's and is named with `kinds`: 1,600 boxes, 8 training
    /// scenes.
    fn default() -> Self {
        Plan { kinds: vec![Kind::City, Kind::Clutter], boxes: 100, bodies: CLUTTER_BODIES, big_boxes: 1600, train: [8, 32, 8], test: 2, poses: 300, threads: 10 }
    }
}

/// The two splits of the data.
pub const SPLITS: [&str; 2] = ["train", "test"];

impl Plan {
    /// The scenes of a split (`train` or `test`) by name (`<kind>-<seed>`): each kind's scenes in the order of their
    /// seeds, the kinds in the plan's order.
    pub fn scenes(&self, split: &str) -> Vec<(String, SceneSource)> {
        let mut out = Vec::new();
        for &kind in &self.kinds {
            let base = kind.seed_base();
            let seeds = if split == "test" { TEST_SEEDS + base + 1..=TEST_SEEDS + base + self.test } else { base + 1..=base + self.train[kind.index()] };
            for seed in seeds {
                let source = match kind {
                    Kind::City => SceneSource::City(City::boxes(CityLayout::ApartFloor, self.boxes, seed)),
                    Kind::Clutter => SceneSource::Clutter { bodies: self.bodies, concave: 0, seed },
                    Kind::BigCity => SceneSource::City(City::boxes(CityLayout::ApartFloor, self.big_boxes, seed)),
                };
                out.push((format!("{}-{seed}", kind.name()), source));
            }
        }
        out
    }

    /// The kind of the training data a scene is, if it is of a kind and size the plan has: an apart city on a floor
    /// of boxes only of the city's or the big city's boxes, or the general overlap scene of its small bodies.
    pub fn kind_of(&self, source: &SceneSource) -> Option<Kind> {
        let kind = match *source {
            SceneSource::City(c) if c.layout != CityLayout::ApartFloor || City::boxes(c.layout, c.objects, c.seed) != c => None,
            SceneSource::City(c) if c.objects == self.boxes => Some(Kind::City),
            SceneSource::City(c) if c.objects == self.big_boxes => Some(Kind::BigCity),
            SceneSource::City(_) => None,
            SceneSource::Clutter { bodies, concave: 0, .. } => (bodies == self.bodies).then_some(Kind::Clutter),
            SceneSource::Clutter { .. } => None,
        };
        kind.filter(|k| self.kinds.contains(k))
    }

    /// The path a scene of the plan is seen along: the big city's streets (K85), else the roam (T3.4a).
    pub fn path_of(&self, source: &SceneSource) -> CameraPath {
        match self.kind_of(source) {
            Some(Kind::BigCity) => CameraPath::Streets { poses: self.poses },
            _ => CameraPath::Roam { poses: self.poses },
        }
    }

    /// The record of a scene seen along its path (`path_of`) on the plan's view threads, without the cells (the
    /// training data; K68), and its times.
    pub fn record(&self, source: SceneSource) -> Result<(Vec<u8>, Timing), String> {
        let mut out = Vec::new();
        let timing = labels::export(source, GAP, &self.path_of(&source), self.threads, false, &mut out).map_err(|e| e.to_string())?;
        Ok((out, timing))
    }
}

/// A cell of the session training's data (T3.4j, K87): the apart city on a floor of so many boxes, or the general
/// overlap scene of so many small bodies, `concave` of them concave (K96). Its name is the first part of its scenes'
/// names and what the scores are told by: `city<boxes>`, `clutter` for the training data's bodies, `clutter<bodies>`
/// for another count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    City(u32),
    Clutter { bodies: u32, concave: u32 },
}

impl Cell {
    /// The cells of a session and of the fixed test (K87): cities of 100, 300, 500 and 1,600 boxes and the general
    /// overlap scene of 32 small bodies, 8 of them concave (K96).
    pub const SESSION: [Cell; 5] = [Cell::City(100), Cell::City(300), Cell::City(500), Cell::City(1600), Cell::Clutter { bodies: CLUTTER_BODIES, concave: CLUTTER_BODIES / 4 }];

    /// The cells that only score (K87): cities of 6,400 and 25,600 boxes and the general overlap scene of 200 small
    /// bodies, 50 of them concave (~9,000 triangles; K60).
    pub const SCORE: [Cell; 3] = [Cell::City(6400), Cell::City(25600), Cell::Clutter { bodies: 200, concave: 50 }];

    pub fn name(self) -> String {
        match self {
            Cell::City(boxes) => format!("city{boxes}"),
            Cell::Clutter { bodies: CLUTTER_BODIES, .. } => "clutter".into(),
            Cell::Clutter { bodies, .. } => format!("clutter{bodies}"),
        }
    }

    /// A cell of its name; the general overlap scene with a quarter of its small bodies concave.
    pub fn of(word: &str) -> Option<Cell> {
        let count = |digits: &str| digits.parse::<u32>().ok().filter(|&n| n >= 1);
        match (word.strip_prefix("city"), word.strip_prefix("clutter")) {
            (Some(boxes), _) => count(boxes).map(Cell::City),
            (_, Some("")) => Some(Cell::Clutter { bodies: CLUTTER_BODIES, concave: CLUTTER_BODIES / 4 }),
            (_, Some(bodies)) => count(bodies).map(|bodies| Cell::Clutter { bodies, concave: bodies / 4 }),
            _ => None,
        }
    }

    /// The cell's number in a seed (`SessionPlan::seed`), below 10,000: 1 to 8 for the cells of the sessions and of
    /// the scoring, each its own; another size by its count (two such sizes 4,000 apart share one).
    pub fn code(self) -> u64 {
        match self {
            Cell::City(100) => 1,
            Cell::City(300) => 2,
            Cell::City(500) => 3,
            Cell::City(1600) => 4,
            Cell::Clutter { bodies: CLUTTER_BODIES, .. } => 5,
            Cell::City(6400) => 6,
            Cell::City(25600) => 7,
            Cell::Clutter { bodies: 200, .. } => 8,
            Cell::City(boxes) => 1000 + boxes as u64 % 4000,
            Cell::Clutter { bodies, .. } => 5000 + bodies as u64 % 4000,
        }
    }

    pub fn source(self, seed: u64) -> SceneSource {
        match self {
            Cell::City(boxes) => SceneSource::City(City::boxes(CityLayout::ApartFloor, boxes, seed)),
            Cell::Clutter { bodies, concave } => SceneSource::Clutter { bodies, concave, seed },
        }
    }
}

/// A set of the session training's scenes: those of session k (1 to 899; three quarters train, a quarter is fresh and
/// chooses the threshold), the fixed test, or the scenes that only score.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    Session(u32),
    Test,
    Score,
}

/// The scenes and views of a set of the session training (T3.4j, K87): its cells, the scenes of a cell and the poses
/// of a scene (none: the set's own, `scenes_of` and `poses_of`), and the view threads.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionPlan {
    pub set: Set,
    pub cells: Vec<Cell>,
    pub scenes: Option<u64>,
    pub poses: Option<usize>,
    pub threads: usize,
}

impl SessionPlan {
    /// The set as K87 has it: the cells of a session or of the fixed test (`Cell::SESSION`), or those that only score
    /// (`Cell::SCORE`).
    pub fn new(set: Set) -> SessionPlan {
        let cells = if set == Set::Score { Cell::SCORE.to_vec() } else { Cell::SESSION.to_vec() };
        SessionPlan { set, cells, scenes: None, poses: None, threads: 10 }
    }

    /// The splits of the set's arrays: a session's training scenes and its fresh ones, the test, or the scoring.
    pub fn splits(&self) -> &'static [&'static str] {
        match self.set {
            Set::Session(_) => &["train", "fresh"],
            Set::Test => &["test"],
            Set::Score => &["score"],
        }
    }

    /// The scenes of a cell: the plan's count, or K87's: in a session 8 cities of a size and 32 general overlap
    /// scenes, in the test 2 of each cell; in the scoring one city of a size and 2 general overlap scenes.
    pub fn scenes_of(&self, cell: Cell) -> u64 {
        self.scenes.unwrap_or(match (self.set, cell) {
            (Set::Session(_), Cell::City(_)) => 8,
            (Set::Session(_), Cell::Clutter { .. }) => 32,
            (Set::Test, _) => 2,
            (Set::Score, Cell::City(_)) => 1,
            (Set::Score, Cell::Clutter { .. }) => 2,
        })
    }

    /// The poses of a scene: the plan's count, or K87's: 600 in a session, 300 in the test and in the scoring.
    pub fn poses_of(&self) -> usize {
        self.poses.unwrap_or(if matches!(self.set, Set::Session(_)) { 600 } else { 300 })
    }

    /// The seed of scene n (from 1, below 100) of a cell: the set's million (the session's number, 900 for the test,
    /// 901 for the scoring), the cell's hundred (`Cell::code`) and n. No two sets, cells or scenes share a seed: the
    /// generator draws a city's boxes parcel by parcel from the seed, so two sizes of one seed would start with the
    /// same boxes (docs/mimari/akis-modeli.md "12.").
    pub fn seed(&self, cell: Cell, n: u64) -> u64 {
        let set = match self.set {
            Set::Session(k) => k as u64,
            Set::Test => 900,
            Set::Score => 901,
        };
        set * 1_000_000 + cell.code() * 100 + n
    }

    /// The scenes of a split by name (`<cell>-<seed>`): each cell's in the order of their seeds, the cells in the
    /// plan's order. Of a session's scenes of a cell the last quarter (one at least of two or more) is fresh, the
    /// others train.
    pub fn scenes(&self, split: &str) -> Vec<(String, SceneSource)> {
        let mut out = Vec::new();
        for &cell in &self.cells {
            let count = self.scenes_of(cell).min(99);
            let fresh = if count >= 2 { (count / 4).max(1) } else { 0 };
            let numbers = match (self.set, split) {
                (Set::Session(_), "train") => 1..=count - fresh,
                (Set::Session(_), "fresh") => count - fresh + 1..=count,
                (Set::Test, "test") | (Set::Score, "score") => 1..=count,
                _ => continue,
            };
            for n in numbers {
                let seed = self.seed(cell, n);
                out.push((format!("{}-{seed}", cell.name()), cell.source(seed)));
            }
        }
        out
    }

    /// The path a scene of the set is seen along: the mix of K87 (`CameraPath::Mix`); a city that only scores along
    /// its streets (a view of all of such a city takes the tet camera minutes).
    pub fn path_of(&self, source: &SceneSource) -> CameraPath {
        let poses = self.poses_of();
        match (self.set, source) {
            (Set::Score, SceneSource::City(_)) => CameraPath::Streets { poses },
            _ => CameraPath::Mix { poses },
        }
    }

    /// The record of a scene seen along its path on the plan's view threads, without the cells, and its times.
    pub fn record(&self, source: SceneSource) -> Result<(Vec<u8>, Timing), String> {
        let mut out = Vec::new();
        let timing = labels::export(source, GAP, &self.path_of(&source), self.threads, false, &mut out).map_err(|e| e.to_string())?;
        Ok((out, timing))
    }
}

/// The kinds of pose of a view (`view_kind.npy`), by their numbers.
pub const POSE_KINDS: [&str; 6] = ["other", "streets", "flight", "far", "roam", "random"];

/// The kind of pose of a frame's segment (`POSE_KINDS`): the streets' looks, the low flight, from afar, the roam's
/// walk and its random poses (`labels::mix_poses`); 0 for another segment.
pub fn pose_kind(segment: &str) -> u8 {
    match segment {
        "ahead" | "side" | "around" => 1,
        "flight" => 2,
        "far" => 3,
        "roam" => 4,
        "random" => 5,
        _ => 0,
    }
}

/// A little-endian array: its numpy type, its shape and its bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Array {
    pub descr: &'static str,
    pub shape: Vec<usize>,
    pub bytes: Vec<u8>,
}

fn array<T: Copy, const N: usize>(descr: &'static str, values: &[T], shape: Vec<usize>, le: fn(T) -> [u8; N]) -> Array {
    Array { descr, shape, bytes: values.iter().flat_map(|&x| le(x)).collect() }
}

/// The file of an array: numpy's format 1.0, the header padded with spaces to a multiple of 64 bytes and ended by a
/// newline.
pub fn npy(a: &Array) -> Vec<u8> {
    let shape = match a.shape.as_slice() {
        [n] => format!("({n},)"),
        dims => format!("({})", dims.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(", ")),
    };
    let mut header = format!("{{'descr': '{}', 'fortran_order': False, 'shape': {shape}, }}", a.descr);
    let total = (10 + header.len() + 1).div_ceil(64) * 64;
    header.push_str(&" ".repeat(total - 11 - header.len()));
    header.push('\n');
    let mut out = Vec::with_capacity(total + a.bytes.len());
    out.extend_from_slice(b"\x93NUMPY\x01\x00");
    out.extend_from_slice(&(header.len() as u16).to_le_bytes());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(&a.bytes);
    out
}

/// The share of the screen a visible region covers: its rings (grid positions) projected onto the image plane of a
/// frame's camera as asked, the shoelace formula over all of them (holes run against the outline), over the screen's
/// area. NaN if a corner is not in front of the eye.
pub fn screen_area(frame: &FrameRecord, rings: &[Vec<CornerRecord>]) -> f64 {
    let unit = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|c| c / l)
    };
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let look = unit(frame.look);
    let right = unit(cross(look, frame.up));
    let up = cross(right, look);
    let tan = (frame.angle / 2.0).tan();
    let eye = frame.eye.map(|c| c as f64);
    let mut twice = 0.0;
    for ring in rings {
        let mut on_screen = Vec::with_capacity(ring.len());
        for c in ring {
            let d = [0, 1, 2].map(|k| c.position[k] - eye[k]);
            let z = dot(d, look);
            if z.is_nan() || z <= 0.0 {
                return f64::NAN;
            }
            on_screen.push([dot(d, right) / (z * tan * frame.aspect), dot(d, up) / (z * tan)]);
        }
        for (i, a) in on_screen.iter().enumerate() {
            let b = on_screen[(i + 1) % on_screen.len()];
            twice += a[0] * b[1] - b[0] * a[1];
        }
    }
    (twice / 2.0).abs() / 4.0
}

/// The faces a frame sees, by their place among the scene's faces (object o's facets start at `first[o]`, it has
/// `facets[o]`): the share of the screen each covers (`screen_area` summed over its parts) and whether it is seen
/// whole. The training data's (`arrays`) and the viewer's AI view's (T3.4e2). Err names a part bound to no face.
pub fn frame_faces(frame: &FrameRecord, first: &[usize], facets: &[usize]) -> Result<BTreeMap<usize, (f64, bool)>, String> {
    let mut seen: BTreeMap<usize, (f64, bool)> = BTreeMap::new();
    for part in &frame.parts {
        let o = part.object as usize;
        let face = first.get(o).map(|&f| f + part.facet as usize).filter(|_| facets.get(o).is_some_and(|&n| (part.facet as usize) < n));
        let face = face.ok_or_else(|| format!("a part sees facet {} of object {}, which the scene has not", part.facet, part.object))?;
        let e = seen.entry(face).or_insert((0.0, true));
        e.0 += screen_area(frame, &part.rings);
        e.1 &= part.whole;
    }
    Ok(seen)
}

/// The faces the session's last view of its single world sees, in the order of the visibility model's faces
/// (`infer::scene_faces_of`), each with the share of the screen it covers, as the training data has them: the frame of
/// the label record made in memory (`labels::view_frame`) and taken as `arrays` takes it (T3.4e2). None without a
/// frame the record can have.
pub fn view_faces(session: &crate::session::Session, spec: &crate::session::ViewSpec, scene: &crate::labels::Scene) -> Option<Vec<(u32, f32)>> {
    let frame = crate::labels::view_frame(session, spec, scene)?;
    let world = session.world();
    let facets: Vec<usize> = (0..world.objects().len() as u32).map(|o| world.representation(o).facets.len()).collect();
    let first: Vec<usize> = facets.iter().scan(0, |at, &n| Some(std::mem::replace(at, *at + n))).collect();
    let faces = frame_faces(&frame, &first, &facets).ok()?;
    Some(faces.into_iter().map(|(face, (area, _))| (face as u32, area as f32)).collect())
}

/// The counts of a directory's arrays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub scenes: usize,
    pub faces: usize,
    pub triangles: usize,
    pub views: usize,
    pub failed: usize,
    pub unresolved: usize,
    pub visible: usize,
}

/// The arrays of a directory by file name, the scenes' lines and the counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Dataset {
    pub files: Vec<(&'static str, Array)>,
    pub scenes: String,
    pub counts: Counts,
}

/// The arrays of a list of named records. Err names a part bound to no face of its scene.
pub fn arrays(records: &[(String, Record)]) -> Result<Dataset, String> {
    let (mut scene_faces, mut face_triangles, mut view_visible) = (vec![0i64], vec![0i64], vec![0i64]);
    let (mut face_object, mut face_facet, mut face_normal, mut triangles) = (Vec::new(), Vec::new(), Vec::new(), Vec::<f32>::new());
    let (mut view_scene, mut view_camera, mut view_flags) = (Vec::new(), Vec::<f32>::new(), Vec::new());
    let (mut visible_face, mut visible_area, mut visible_whole) = (Vec::new(), Vec::new(), Vec::new());
    let (mut face_open, mut view_kind) = (Vec::new(), Vec::new());
    let mut scenes = String::new();
    let mut counts = Counts::default();
    for (index, (name, record)) in records.iter().enumerate() {
        let base = face_object.len();
        let mut first = Vec::with_capacity(record.objects.len());
        for (o, object) in record.objects.iter().enumerate() {
            first.push(face_object.len() - base);
            let mut by_facet: Vec<Vec<usize>> = vec![Vec::new(); object.facets.len()];
            for (t, k) in object.kept.iter().enumerate() {
                by_facet.get_mut(k.2 as usize).ok_or_else(|| format!("{name}: object {o} keeps a triangle of facet {} it has not", k.2))?.push(t);
            }
            let open = object.is_open() as u8;
            for (f, (normal, _)) in object.facets.iter().enumerate() {
                face_open.push(open);
                face_object.push(o as i32);
                face_facet.push(f as i32);
                let n = normal.map(|c| c as f64);
                let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                face_normal.extend(n.map(|c| (c / length) as f32));
                for &t in &by_facet[f] {
                    for v in object.kept[t].0 {
                        triangles.extend(display_of(&object.welded[v as usize].0).map(|c| c as f32));
                    }
                }
                face_triangles.push((triangles.len() / 9) as i64);
            }
        }
        let faces = face_object.len() - base;
        scene_faces.push(face_object.len() as i64);
        let source_triangles: usize = record.objects.iter().map(|o| o.triangles.len()).sum();
        let concave = if record.concave > 0 { format!(" c{}", record.concave) } else { String::new() };
        let _ = writeln!(scenes, "{index} {name} {}{concave} objects {} faces {faces} triangles {source_triangles} frames {}", record.scene.join(" "), record.objects.len(), record.frames.len());
        for frame in &record.frames {
            view_scene.push(index as i32);
            view_kind.push(pose_kind(&frame.segment));
            let eye = display_of(&frame.eye);
            view_camera.extend([eye[0], eye[1], eye[2], frame.look[0], frame.look[1], frame.look[2], frame.up[0], frame.up[1], frame.up[2], frame.angle, frame.aspect].map(|c| c as f32));
            let flags = frame.failed.is_some() as u8 | (2 * !frame.unknown.is_empty() as u8);
            view_flags.push(flags);
            counts.failed += frame.failed.is_some() as usize;
            counts.unresolved += !frame.unknown.is_empty() as usize;
            let facets: Vec<usize> = record.objects.iter().map(|o| o.facets.len()).collect();
            for (face, (area, whole)) in frame_faces(frame, &first, &facets).map_err(|e| format!("{name}: {e}"))? {
                visible_face.push((base + face) as i32);
                visible_area.push(area as f32);
                visible_whole.push(whole as u8);
            }
            view_visible.push(visible_face.len() as i64);
        }
        counts.scenes += 1;
        counts.faces += faces;
        counts.views += record.frames.len();
    }
    counts.triangles = triangles.len() / 9;
    counts.visible = visible_face.len();
    let (s, f, t, v, n) = (counts.scenes, counts.faces, counts.triangles, counts.views, counts.visible);
    let files = vec![
        ("scene_faces.npy", array("<i8", &scene_faces, vec![s + 1], i64::to_le_bytes)),
        ("face_object.npy", array("<i4", &face_object, vec![f], i32::to_le_bytes)),
        ("face_facet.npy", array("<i4", &face_facet, vec![f], i32::to_le_bytes)),
        ("face_normal.npy", array("<f4", &face_normal, vec![f, 3], f32::to_le_bytes)),
        ("face_triangles.npy", array("<i8", &face_triangles, vec![f + 1], i64::to_le_bytes)),
        ("triangles.npy", array("<f4", &triangles, vec![t, 3, 3], f32::to_le_bytes)),
        ("view_scene.npy", array("<i4", &view_scene, vec![v], i32::to_le_bytes)),
        ("view_camera.npy", array("<f4", &view_camera, vec![v, 11], f32::to_le_bytes)),
        ("view_flags.npy", array("|u1", &view_flags, vec![v], u8::to_le_bytes)),
        ("view_visible.npy", array("<i8", &view_visible, vec![v + 1], i64::to_le_bytes)),
        ("visible_face.npy", array("<i4", &visible_face, vec![n], i32::to_le_bytes)),
        ("visible_area.npy", array("<f4", &visible_area, vec![n], f32::to_le_bytes)),
        ("visible_whole.npy", array("|u1", &visible_whole, vec![n], u8::to_le_bytes)),
        ("face_open.npy", array("|u1", &face_open, vec![f], u8::to_le_bytes)),
        ("view_kind.npy", array("|u1", &view_kind, vec![v], u8::to_le_bytes)),
    ];
    Ok(Dataset { files, scenes, counts })
}

/// The files of a directory's arrays and scenes' lines, written under `dir`; the bytes written and their FNV-1a 64
/// hash (over the files in order, each its name, then its bytes).
pub fn write_dir(data: &Dataset, dir: &Path) -> std::io::Result<(u64, u64)> {
    std::fs::create_dir_all(dir)?;
    let mut all = Vec::new();
    for (name, a) in &data.files {
        let bytes = npy(a);
        std::fs::write(dir.join(name), &bytes)?;
        all.extend_from_slice(name.as_bytes());
        all.extend_from_slice(&bytes);
    }
    std::fs::write(dir.join("scenes.txt"), &data.scenes)?;
    all.extend_from_slice(b"scenes.txt");
    all.extend_from_slice(data.scenes.as_bytes());
    Ok((all.len() as u64, labels::fnv64(&all)))
}

/// The header of a scene's row (`scene_row`).
pub const SCENE_HEADER: &str = "split | scene | objects | triangles | faces | frames | failed views | frames with unresolved cells | refused objects | refused steps | steps into objects | load ms | query ms: median | 95% | longest | sum | visible faces a view: median | 95% | record bytes | fnv-1a 64";

/// The row of a scene's record: its sizes, its views' failures, the load's and the queries' times, the visible faces
/// of a view and the record's bytes and hash.
pub fn scene_row(split: &str, name: &str, record: &Record, timing: &Timing, hash: u64) -> String {
    let triangles: usize = record.objects.iter().map(|o| o.triangles.len()).sum();
    let faces: usize = record.objects.iter().map(|o| o.facets.len()).sum();
    let unresolved = record.frames.iter().filter(|f| !f.unknown.is_empty()).count();
    let queries = labels::sorted(timing.queries.iter().copied());
    let visible = labels::sorted(record.frames.iter().map(|f| f.parts.len() as f64));
    format!(
        "{split} | {name} | {} | {triangles} | {faces} | {} | {} | {unresolved} | {} | {} | {} | {:.0} | {:.1} | {:.1} | {:.1} | {:.0} | {:.0} | {:.0} | {} | {hash:016x}",
        record.objects.len(),
        record.frames.len(),
        timing.failed,
        timing.refused_objects,
        timing.refused_steps,
        timing.inside_steps,
        timing.load,
        labels::quantile(&queries, 0.5),
        labels::quantile(&queries, 0.95),
        queries.last().copied().unwrap_or(f64::NAN),
        queries.iter().sum::<f64>(),
        labels::quantile(&visible, 0.5),
        labels::quantile(&visible, 0.95),
        timing.bytes
    )
}

/// The row of a split's arrays: the counts, the bytes and the hash of the directory, the milliseconds of their making.
pub fn split_row(split: &str, c: &Counts, bytes: u64, hash: u64, ms: f64) -> String {
    format!(
        "{split} arrays | scenes {} | faces {} | triangles {} | views {} (failed {}, with unresolved cells {}) | visible faces {} | {bytes} bytes | fnv-1a 64 {hash:016x} | {ms:.0} ms",
        c.scenes, c.faces, c.triangles, c.views, c.failed, c.unresolved, c.visible
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tetra::visibility::CornerKey;

    #[test]
    fn a_header_pads_to_64_bytes_and_ends_its_line() {
        for shape in [vec![0], vec![7], vec![12, 3], vec![5, 3, 3]] {
            let a = Array { descr: "<f4", bytes: vec![0; 4 * shape.iter().product::<usize>()], shape };
            let bytes = npy(&a);
            let header = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
            assert_eq!((10 + header) % 64, 0);
            assert_eq!(bytes[9 + header], b'\n');
            assert_eq!(bytes.len(), 10 + header + a.bytes.len());
            let text = std::str::from_utf8(&bytes[10..10 + header]).expect("an ascii header");
            assert!(text.starts_with("{'descr': '<f4', 'fortran_order': False, 'shape': ("), "{text}");
        }
    }

    #[test]
    fn a_square_before_the_eye_covers_its_share_of_the_screen() {
        // The eye at the origin looks along -z; a 90° vertical angle and an aspect of 1 see [-1, 1]^2 at z = -1. A
        // square of side 1 there covers a quarter of the screen, whichever way round its ring runs; a hole of side 0.5
        // run the other way takes a quarter of it.
        let frame = FrameRecord { segment: "s".into(), eye: [0; 3], look: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0], angle: std::f64::consts::FRAC_PI_2, aspect: 1.0, frustum: None, failed: None, parts: vec![], unknown: vec![] };
        let ring = |c: &[[f64; 2]]| c.iter().map(|p| CornerRecord { key: CornerKey::Vertex { object: 0, index: 0 }, position: [p[0] * 1e6, p[1] * 1e6, -1e6] }).collect::<Vec<_>>();
        let outline = ring(&[[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]);
        let back: Vec<_> = outline.iter().rev().copied().collect();
        let hole = ring(&[[-0.25, -0.25], [-0.25, 0.25], [0.25, 0.25], [0.25, -0.25]]);
        assert!((screen_area(&frame, std::slice::from_ref(&outline)) - 0.25).abs() < 1e-12);
        assert!((screen_area(&frame, &[back]) - 0.25).abs() < 1e-12);
        assert!((screen_area(&frame, &[outline.clone(), hole]) - 0.1875).abs() < 1e-12);
        let behind = ring(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]).into_iter().map(|mut c| {
            c.position[2] = 1e6;
            c
        });
        assert!(screen_area(&frame, &[behind.collect()]).is_nan());
    }
}
