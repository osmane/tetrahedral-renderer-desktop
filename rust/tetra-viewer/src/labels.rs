//! The label record of the tet mesh camera (T3.1; docs/mimari/etiket-kaydi.md): a city is loaded as the window loads
//! it, an eye walks a camera path, the view of every pose is taken, and what each view sees is written to a text
//! record. The scene is written once: its objects' source triangles with their poses, and the representations whose
//! vertices and facets the visible parts name. Each frame holds the eye, the frustum and the visible parts, each bound
//! to its object's facet and so to the facet's source triangles: the seen side, the owners, the rings with their corner
//! keys and whether the whole facet is seen. Cells no witness ray could resolve are written apart, and a view that
//! fails is marked. Hidden facets are not written (K67): they are the scene's facets that no part names.
//!
//! The visible cells (convex polygons whose union is a part) are written only when asked: they are the draw data of
//! the paths B and C in the measurement of the speed gap (T3.2), not training data (K68).
//!
//! The record holds no times: the same input gives the same bytes on any number of view threads (K4). The reader
//! (`read`) gives the record back and `inputs` the inputs of the drawing paths A, B and C (docs/mimari/noral-gorunurluk.md
//! "4.").
//!
//! The scene is a city or, for the model's training data (T3.4a, K75; docs/mimari/model.md "1."), the general overlap
//! scene of the size of a city of 100 boxes (`SceneSource`). The roam (`CameraPath::Roam`) is the path of the training
//! data: a walk and random poses from the scene's seed. The stream model's big city (K85) is seen along its streets
//! (`CameraPath::Streets`): a street-level walk from the scene's seed.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::time::Instant;

use tetra::error::MeshError;
use tetra::grid::{Point, from_display};
use tetra::rng::Rng;
use tetra::scenes::{City, CityLayout, Clutter, clutter_scene_with};
use tetra::surface::Surface;
use tetra::visibility::{Cell, CornerKey, PlaneKey, Source, Visibility, owner_sides, seen_owner};
use tetra::world::World;

use crate::camera::{display_of, look_of};
use crate::measure::{WALK_POSES, load_objects_with, load_with, ms, stream_poses, walk_poses};
use crate::motion::Gap;
use crate::session::{Done, Request, Session, Up, ViewSpec};

/// The large bodies of the general overlap scene of the training data (T3.4a, K75); a body meets one other on the mean.
/// With 32 small bodies it has ~1,500 triangles, the size of a city of 100 boxes.
pub const CLUTTER_LARGE: u32 = 2;

/// The small bodies of the general overlap scene of the training data.
pub const CLUTTER_BODIES: u32 = 32;

/// The general overlap scene of the training data with `bodies` small bodies (`CLUTTER_LARGE` large ones, a neighbour
/// on the mean).
pub fn training_clutter(bodies: u32, seed: u64) -> Clutter {
    Clutter { bodies, large: CLUTTER_LARGE, neighbours: 1.0, seed }
}

/// The scene of a record: a city, or the general overlap scene of the training data (`training_clutter`) with
/// `concave` of its small bodies concave (T3.4j, K96; `tetra::scenes::clutter_scene_with`). The scene line names it: a
/// city by its layout, boxes and seed; the other as `clutter`, its small bodies and seed, and after the gap mode
/// `c<concave>` if it has concave bodies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SceneSource {
    City(City),
    Clutter { bodies: u32, concave: u32, seed: u64 },
}

impl From<&City> for SceneSource {
    fn from(city: &City) -> Self {
        SceneSource::City(*city)
    }
}

impl SceneSource {
    /// The first three words of the scene line: the layout, the objects counted (boxes or small bodies) and the seed.
    pub fn words(&self) -> (&'static str, u32, u64) {
        match *self {
            SceneSource::City(c) => (c.layout.name(), c.objects, c.seed),
            SceneSource::Clutter { bodies, seed, .. } => ("clutter", bodies, seed),
        }
    }

    /// The concave bodies among the small ones of the general overlap scene; none in a city.
    pub fn concave(&self) -> u32 {
        match *self {
            SceneSource::City(_) => 0,
            SceneSource::Clutter { concave, .. } => concave,
        }
    }

    pub fn seed(&self) -> u64 {
        self.words().2
    }

    /// The scene of a scene line's words, as the record and `scenes.txt` write them: the layout (or `clutter`), the
    /// objects counted and the seed (`words`), then the gap mode, which is not the scene's, and `c<concave>` if the
    /// general overlap scene has concave bodies. A city is one of boxes only: the line names no other.
    pub fn of_words(words: &[&str]) -> Result<SceneSource, String> {
        let number = |k: usize, what: &str| words.get(k).and_then(|w| w.parse::<u64>().ok()).ok_or_else(|| format!("a scene's {what} is a number: {}", words.join(" ")));
        let (objects, seed) = (number(1, "objects")?.min(u32::MAX as u64) as u32, number(2, "seed")?);
        let concave = match words.get(4) {
            None => 0,
            Some(word) => word.strip_prefix('c').and_then(|n| n.parse().ok()).ok_or_else(|| format!("the scene's fifth word is c<concave bodies>: {word}"))?,
        };
        match (words[0], CityLayout::EVERY.into_iter().find(|l| l.name() == words[0])) {
            ("clutter", _) => Ok(SceneSource::Clutter { bodies: objects, concave, seed }),
            (_, Some(layout)) if concave == 0 => Ok(SceneSource::City(City::boxes(layout, objects, seed))),
            (_, Some(_)) => Err(format!("a city has no concave bodies: {}", words.join(" "))),
            (layout, None) => Err(format!("the scene {layout} is neither a city nor the general overlap scene")),
        }
    }

    /// The scene loaded in a new session with the gap mode before the objects: a city as the window loads it (y up;
    /// `measure::load_with`), the general overlap scene as its measurements do (`measure::load_objects_with`). With
    /// the milliseconds of the load and the objects refused.
    pub fn load(&self, gap: Gap) -> (Session, f64, usize) {
        match *self {
            SceneSource::City(c) => load_with(&c, Up::Y, gap),
            SceneSource::Clutter { bodies, concave, seed } => load_objects_with(seed, clutter_scene_with(&training_clutter(bodies, seed), concave), gap),
        }
    }
}

/// The version of the record's format (the first line). Version 3 (T3.4j) ends an object's line with `open` or
/// `closed`, the core's word on its representation (`Surface::is_open`), and may end the scene line with the concave
/// bodies; the reader reads version 2 too.
pub const VERSION: u32 = 3;

/// The camera of every frame: a vertical angle of 60° and an aspect of 16 / 9 (the panel's; 1920 x 1080).
pub const ANGLE_DEGREES: f64 = 60.0;
pub const ASPECT: f64 = 16.0 / 9.0;

/// A pose of a camera path: its segment, the eye's target in display coordinates (the cube is [-0.5, 0.5]^3) and the
/// two angles of its look in degrees (`camera::look_of`).
#[derive(Clone, Debug, PartialEq)]
pub struct PathPose {
    pub segment: String,
    pub at: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
}

/// The camera path of an export: the recorded walk of the roaming camera with `per` poses a segment
/// (docs/mimari/gezer-kamera.md "6."), the streaming path along the streets (T3.6; `measure::stream_poses`), the roam
/// of the training data (`roam_poses`), the street-level walk of the stream model's big city (`street_poses`), or
/// the mix of the session training (`mix_poses`; T3.4j, K87), or poses given by name. The walk, the streaming path and
/// the streets need a city.
#[derive(Clone, Debug, PartialEq)]
pub enum CameraPath {
    Walk { per: usize },
    Stream,
    Roam { poses: usize },
    Streets { poses: usize },
    Mix { poses: usize },
    Poses { name: String, poses: Vec<PathPose> },
}

impl CameraPath {
    /// The recorded walk as `--measure-walk` takes it: 75 poses a segment.
    pub const WALK: CameraPath = CameraPath::Walk { per: WALK_POSES / 4 };
}

/// Poses of a text: a line is `x y z yaw pitch` (display coordinates and degrees, as `--eye-at` and `--look`) and an
/// optional segment name without spaces; empty lines and those from `#` on are skipped.
pub fn path_of_text(text: &str) -> Result<Vec<PathPose>, String> {
    let mut poses = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let numbers: Option<Vec<f64>> = words.iter().take(5).map(|w| w.parse().ok().filter(|x: &f64| x.is_finite())).collect();
        match (numbers.as_deref(), words.get(5..)) {
            (Some(&[x, y, z, yaw, pitch]), Some(rest)) if rest.len() <= 1 => {
                poses.push(PathPose { segment: rest.first().unwrap_or(&"path").to_string(), at: [x, y, z], yaw, pitch })
            }
            _ => return Err(format!("line {}: a pose is x y z yaw pitch and an optional segment: {line}", n + 1)),
        }
    }
    if poses.is_empty() {
        return Err("the path has no pose".into());
    }
    Ok(poses)
}

/// The roam of the training data (T3.4a; docs/mimari/model.md "1."): `poses` targets from `seed` about the box from
/// `lo` to `hi` (display coordinates; its largest side s), within the box grown by s / 20 on every side. The first
/// half is a walk: from above the middle of the box, a step of s / 100 a pose along the look, the heading turned by up
/// to 8° and the pitch by up to 4° (within ±40°) a pose at random, and by up to 6° and 3° more towards the box's centre
/// the farther the eye is from it (none within 0.15 s, all from 0.5 s on), turned back where a step would leave the
/// grown box. The rest are random: a target uniform in the grown box looking at a point uniform in the box (the pitch
/// within ±60°). The export steps every eye from the last towards its target, so the eyes stay out of the objects; the
/// first one is above them all.
pub fn roam_poses(lo: [f64; 3], hi: [f64; 3], seed: u64, poses: usize) -> Vec<PathPose> {
    let side = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
    let centre = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
    let (outer_lo, outer_hi) = (lo.map(|c| c - side / 20.0), hi.map(|c| c + side / 20.0));
    // The heading and the pitch of a look along d, in degrees (`camera::look_of` the other way).
    let heading = |d: [f64; 3]| {
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(f64::MIN_POSITIVE);
        (d[0].atan2(-d[2]).to_degrees(), (d[1] / length).clamp(-1.0, 1.0).asin().to_degrees())
    };
    let turn = |from: f64, to: f64| (to - from + 540.0).rem_euclid(360.0) - 180.0;
    let mut rng = Rng::new(seed ^ 0x7e7a_0a3d_5eed);
    let mut u = move || rng.unit_f64();
    let mut out = Vec::with_capacity(poses);
    let mut at = [centre[0], outer_hi[1], centre[2]];
    let (mut yaw, mut pitch) = (360.0 * u() - 180.0, -20.0);
    for _ in 0..poses / 2 {
        out.push(PathPose { segment: "roam".into(), at, yaw, pitch });
        let to = [0, 1, 2].map(|k| centre[k] - at[k]);
        let far = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt() / side;
        let pull = ((far - 0.15) / 0.35).clamp(0.0, 1.0);
        let (yaw_in, pitch_in) = heading(to);
        yaw = (yaw + 16.0 * u() - 8.0 + pull * turn(yaw, yaw_in).clamp(-6.0, 6.0) + 180.0).rem_euclid(360.0) - 180.0;
        pitch = (pitch + 8.0 * u() - 4.0 + pull * (pitch_in - pitch).clamp(-3.0, 3.0)).clamp(-40.0, 40.0);
        let (look, _) = look_of(yaw, pitch);
        let next = [0, 1, 2].map(|k| at[k] + side / 100.0 * look[k]);
        if (0..3).any(|k| next[k] < outer_lo[k] || next[k] > outer_hi[k]) {
            yaw = (yaw + 360.0).rem_euclid(360.0) - 180.0;
            pitch = -pitch;
        } else {
            at = next;
        }
    }
    for _ in poses / 2..poses {
        let at = [0, 1, 2].map(|k| outer_lo[k] + (outer_hi[k] - outer_lo[k]) * u());
        let aim = [0, 1, 2].map(|k| lo[k] + (hi[k] - lo[k]) * u());
        let (yaw, pitch) = heading([0, 1, 2].map(|k| aim[k] - at[k]));
        out.push(PathPose { segment: "random".into(), at, yaw, pitch: pitch.clamp(-60.0, 60.0) });
    }
    out
}

/// The street-level walk's step a pose, in the generator's units (4 times the streaming path's `STREAM_SPEED`).
pub const STREET_STEP: f64 = 1.0;

/// The street-level walk's heights: uniform between these (the streaming path's is 1.5).
pub const STREET_HEIGHTS: [f64; 2] = [1.0, 2.0];

/// The street-level walk's eye keeps at most this far to a side of the parcel border it walks (the objects keep
/// `MARGIN` = 0.5 inside their parcels).
pub const STREET_SIDE: f64 = 0.25;

/// The street-level walk's pitch: uniform within this many degrees up or down.
pub const STREET_PITCH: f64 = 10.0;

/// The street-level walk of the stream model's big city (T3.4f6, K85; docs/mimari/akis-modeli.md "12."): `poses`
/// targets from `seed` along the streets of a city loaded as the window loads it. In the generator's frame (z up, a
/// parcel `PARCEL` wide, the parcel borders the streets): from a crossing inside the city (not on its edge) drawn at
/// random, heading along one of its streets, a step of `STREET_STEP` a pose; at every crossing it goes on (weight 2)
/// or turns left or right (1 each) among the ways that stay inside, and turns back only where none does. Each pose
/// is `STREET_SIDE` at most to a side of the street's middle, at a height between `STREET_HEIGHTS`, its pitch within
/// `STREET_PITCH`; it looks `ahead` (40%: along the heading, within 20°), to a `side` (40%: 90° left or right, within
/// 20°) or `around` (20%: any way). Its segment names the look. The export steps every eye from the last towards its
/// target. None for a city under 3 x 3 parcels or without a mapping.
pub fn street_poses(session: &Session, city: &City, seed: u64, poses: usize) -> Option<Vec<PathPose>> {
    use tetra::scenes::PARCEL;
    const HEADINGS: [[i64; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];
    let map = session.world().map()?;
    let at = |g: [f64; 3]| map.to_grid(Up::Y.turn(g)).ok().map(|p| display_of(&p));
    let (columns, rows) = (city.columns() as i64, city.objects.div_ceil(city.columns()).max(1) as i64);
    if columns < 3 || rows < 3 {
        return None;
    }
    // The yaw of each heading in display coordinates (`camera::look_of` the other way).
    let middle = [columns as f64 * PARCEL / 2.0, rows as f64 * PARCEL / 2.0, 1.5];
    let yaws: Vec<f64> = HEADINGS
        .iter()
        .map(|h| {
            let (a, b) = (at(middle)?, at([middle[0] + h[0] as f64, middle[1] + h[1] as f64, middle[2]])?);
            Some((b[0] - a[0]).atan2(-(b[2] - a[2])).to_degrees())
        })
        .collect::<Option<_>>()?;
    let inside = |c: [i64; 2]| (1..columns).contains(&c[0]) && (1..rows).contains(&c[1]);
    let next = |c: [i64; 2], h: usize| [c[0] + HEADINGS[h][0], c[1] + HEADINGS[h][1]];
    // The heading at crossing c coming along h: on, left or right by their weights among those that stay inside,
    // else back.
    let choose = |rng: &mut Rng, c: [i64; 2], h: usize| {
        let ways: Vec<(usize, u64)> = [(h, 2), ((h + 1) % 4, 1), ((h + 3) % 4, 1)].into_iter().filter(|&(w, _)| inside(next(c, w))).collect();
        if ways.is_empty() {
            return (h + 2) % 4;
        }
        let mut r = rng.below(ways.iter().map(|w| w.1).sum());
        for &(w, weight) in &ways {
            if r < weight {
                return w;
            }
            r -= weight;
        }
        unreachable!("r is below the weights' sum")
    };
    let mut rng = Rng::new(seed ^ 0x57_4ee7_5eed);
    let mut crossing = [1 + rng.below(columns as u64 - 1) as i64, 1 + rng.below(rows as u64 - 1) as i64];
    let first = rng.below(4) as usize;
    let mut heading = choose(&mut rng, crossing, first);
    let mut along = 0.0;
    let mut out = Vec::with_capacity(poses);
    for _ in 0..poses {
        let h = HEADINGS[heading].map(|c| c as f64);
        let side = STREET_SIDE * (2.0 * rng.unit_f64() - 1.0);
        let height = STREET_HEIGHTS[0] + (STREET_HEIGHTS[1] - STREET_HEIGHTS[0]) * rng.unit_f64();
        let g = [crossing[0] as f64 * PARCEL + along * h[0] - side * h[1], crossing[1] as f64 * PARCEL + along * h[1] + side * h[0], height];
        let (r, jitter) = (rng.unit_f64(), 40.0 * rng.unit_f64() - 20.0);
        let (segment, turn) = if r < 0.4 {
            ("ahead", jitter)
        } else if r < 0.8 {
            ("side", if rng.below(2) == 0 { 90.0 } else { -90.0 } + jitter)
        } else {
            ("around", 360.0 * rng.unit_f64() - 180.0)
        };
        let pitch = STREET_PITCH * (2.0 * rng.unit_f64() - 1.0);
        out.push(PathPose { segment: segment.into(), at: at(g)?, yaw: (yaws[heading] + turn + 180.0).rem_euclid(360.0) - 180.0, pitch });
        along += STREET_STEP;
        while along >= PARCEL {
            along -= PARCEL;
            crossing = next(crossing, heading);
            heading = choose(&mut rng, crossing, heading);
        }
    }
    Some(out)
}

/// The low flight's heights over the plane the objects stand on, in the generator's units: uniform between these. The
/// tallest box is 25 high, so the eye is over every roof.
pub const FLIGHT_HEIGHTS: [f64; 2] = [26.0, 40.0];

/// The low flight's pitch: uniform between these degrees, looking down.
pub const FLIGHT_PITCH: [f64; 2] = [-50.0, -5.0];

/// The low flight over a city (T3.4j, K87; docs/mimari/oturumlu-egitim.md "2."): `poses` independent poses from
/// `seed`, each at a place uniform over the city's parcels, at a height between `FLIGHT_HEIGHTS` over the plane the
/// objects stand on, heading any way and pitched down between `FLIGHT_PITCH`. Every pose is over the roofs, so the
/// export places its eye there without a step. None without a mapping.
pub fn flight_poses(session: &Session, city: &City, seed: u64, poses: usize) -> Option<Vec<PathPose>> {
    use tetra::scenes::PARCEL;
    let map = session.world().map()?;
    let at = |g: [f64; 3]| map.to_grid(Up::Y.turn(g)).ok().map(|p| display_of(&p));
    let (width, length) = (city.columns() as f64 * PARCEL, city.objects.div_ceil(city.columns()).max(1) as f64 * PARCEL);
    let mut rng = Rng::new(seed ^ 0xf1_1647_5eed);
    (0..poses)
        .map(|_| {
            let g = [width * rng.unit_f64(), length * rng.unit_f64(), FLIGHT_HEIGHTS[0] + (FLIGHT_HEIGHTS[1] - FLIGHT_HEIGHTS[0]) * rng.unit_f64()];
            let yaw = 360.0 * rng.unit_f64() - 180.0;
            let pitch = FLIGHT_PITCH[0] + (FLIGHT_PITCH[1] - FLIGHT_PITCH[0]) * rng.unit_f64();
            Some(PathPose { segment: "flight".into(), at: at(g)?, yaw, pitch })
        })
        .collect()
}

/// A far pose keeps this share of the box's largest side away from the box on an axis at least, and looks at a point
/// of the box's middle half.
pub const FAR_GAP: f64 = 0.2;

/// The eye of a far pose stays this far inside the cube's faces (display units; the cube is [-0.5, 0.5]^3).
pub const FAR_INSIDE: f64 = 0.02;

/// The poses from afar (T3.4j, K87; docs/mimari/oturumlu-egitim.md "2."): `poses` independent poses from `seed`
/// outside the box from `lo` to `hi` (display coordinates; its largest side s), each uniform in the cube shrunk by
/// `FAR_INSIDE` but not in the box grown by `FAR_GAP` s on every side, and not below `floor` (the height of the plane
/// a city's objects stand on; a scene without an up axis has none). It looks at a point uniform in the box's middle
/// half. The scene fills half the cube, so the farthest eye is at the cube's faces (K57): about one and a half sides
/// of the scene from its middle. An eye outside the grown box is outside every object: the export places it without a
/// step.
pub fn far_poses(lo: [f64; 3], hi: [f64; 3], floor: Option<f64>, seed: u64, poses: usize) -> Vec<PathPose> {
    let side = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
    let (near_lo, near_hi) = (lo.map(|c| c - FAR_GAP * side), hi.map(|c| c + FAR_GAP * side));
    let reach = 0.5 - FAR_INSIDE;
    let mut rng = Rng::new(seed ^ 0xfa4a_5eed);
    let mut out = Vec::with_capacity(poses);
    while out.len() < poses {
        let at = [0; 3].map(|_| reach * (2.0 * rng.unit_f64() - 1.0));
        let aim = [0, 1, 2].map(|k| lo[k] + (hi[k] - lo[k]) * (0.25 + 0.5 * rng.unit_f64()));
        if (0..3).all(|k| at[k] > near_lo[k] && at[k] < near_hi[k]) || floor.is_some_and(|y| at[1] < y) {
            continue;
        }
        let d = [0, 1, 2].map(|k| aim[k] - at[k]);
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(f64::MIN_POSITIVE);
        let (yaw, pitch) = (d[0].atan2(-d[2]).to_degrees(), (d[1] / length).clamp(-1.0, 1.0).asin().to_degrees());
        out.push(PathPose { segment: "far".into(), at, yaw, pitch: pitch.clamp(-80.0, 80.0) });
    }
    out
}

/// The shares of a city's poses in the mix of the session training (K87): the streets, the low flight and from afar;
/// the rest is the roam (a walk and random poses).
pub const MIX_STREETS: f64 = 0.40;
pub const MIX_FLIGHT: f64 = 0.30;
pub const MIX_FAR: f64 = 0.15;

/// The poses of a scene of the session training (T3.4j, K87; docs/mimari/oturumlu-egitim.md "2."), from the scene's
/// seed, and for each whether the export places its eye at it (true) or steps there from the last eye (false). A city
/// of 3 x 3 parcels at least: the streets (`MIX_STREETS` of the poses; `street_poses`), the low flight (`MIX_FLIGHT`;
/// `flight_poses`), from afar (`MIX_FAR`; `far_poses`, not below the plane its objects stand on) and the roam (the
/// rest; `roam_poses`). Another scene: from afar (`MIX_FAR`) and the roam. The first pose of the streets and of the
/// roam and every pose of the flight and from afar are placed: each is outside every object where it is put (a
/// crossing of streets, over the roofs, outside the scene's box). None without an object or a mapping.
pub fn mix_poses(session: &Session, source: &SceneSource, poses: usize) -> Option<(Vec<PathPose>, Vec<bool>)> {
    let seed = source.seed();
    let (lo, hi) = display_box(session.world())?;
    let share = |x: f64| (x * poses as f64).round() as usize;
    let mut out = Vec::with_capacity(poses);
    let mut placed = Vec::with_capacity(poses);
    let streets = match *source {
        SceneSource::City(city) => street_poses(session, &city, seed, share(MIX_STREETS)).map(|walk| (city, walk)),
        SceneSource::Clutter { .. } => None,
    };
    let mut floor = None;
    if let Some((city, walk)) = streets {
        placed.extend((0..walk.len()).map(|n| n == 0));
        out.extend(walk);
        let flight = flight_poses(session, &city, seed, share(MIX_FLIGHT))?;
        placed.extend(flight.iter().map(|_| true));
        out.extend(flight);
        let map = session.world().map()?;
        floor = map.to_grid(Up::Y.turn([0.0, 0.0, 0.0])).ok().map(|p| display_of(&p)[1]);
    }
    let far = far_poses(lo, hi, floor, seed, share(MIX_FAR).min(poses - out.len()));
    placed.extend(far.iter().map(|_| true));
    out.extend(far);
    let roam = roam_poses(lo, hi, seed, poses - out.len());
    placed.extend((0..roam.len()).map(|n| n == 0));
    out.extend(roam);
    Some((out, placed))
}

/// The box of a world's objects in display coordinates: the least and the greatest corner of their representations'
/// vertices; none without an object.
pub fn display_box(world: &World) -> Option<([f64; 3], [f64; 3])> {
    let mut b: Option<([f64; 3], [f64; 3])> = None;
    for o in (0..world.objects().len() as u32).filter(|&o| !world.is_removed(o)) {
        for p in &world.representation(o).vertices {
            let d = display_of(p);
            let (lo, hi) = b.get_or_insert((d, d));
            for k in 0..3 {
                lo[k] = lo[k].min(d[k]);
                hi[k] = hi[k].max(d[k]);
            }
        }
    }
    b
}

/// A gap mode as the record names it: off, a level, or e<width>.
pub fn gap_word(gap: Gap) -> String {
    match gap {
        Gap::Off => "off".into(),
        Gap::Level(d) => d.to_string(),
        Gap::Envelope(w) => format!("e{w}"),
    }
}

/// The times of an export in milliseconds: the city's load, the scene's writing, and by frame the eye's step, the view
/// (the tet mesh camera's query) and the frame's writing; the bytes written and the frames whose view failed.
#[derive(Clone, Debug, Default)]
pub struct Timing {
    pub load: f64,
    pub scene: f64,
    pub steps: Vec<f64>,
    pub queries: Vec<f64>,
    pub writes: Vec<f64>,
    pub flush: f64,
    pub bytes: u64,
    pub failed: u32,
    /// Eye steps the core refused: the eye stayed where it was.
    pub refused_steps: u32,
    /// Objects the load refused.
    pub refused_objects: u32,
    /// Eye steps of a roam refused because they ended inside an object: the eye stayed where it was.
    pub inside_steps: u32,
}

/// Whether a grid point is inside an object: the parity of the crossings of a ray from it with the object's source
/// triangles at its pose, in world coordinates (f64), for the objects whose box holds it. The source surfaces are
/// closed; the kept triangles of a body that crosses others are not (the envelope's slit), and the owner sets of the
/// mesh leave such bodies out (docs/mimari/model.md "1."). The roam's choice of poses, not a label: the labels are the
/// tet camera's. False without a mapping.
pub fn inside_an_object(world: &World, p: &Point) -> bool {
    let Some(map) = world.map() else { return false };
    let half = (tetra::grid::S / 2) as f64;
    let q = [0, 1, 2].map(|k| (p[k] as f64 - half) / map.scale + map.center[k]);
    let objects = (0..world.objects().len() as u32).filter(|&o| !world.is_removed(o)).map(|o| {
        let input = &world.objects()[o as usize];
        (std::borrow::Cow::Owned(world.poses()[o as usize].apply(&input.positions, world.centre(o))), input.triangles.as_slice())
    });
    inside_among(objects, q)
}

/// Whether a point in world coordinates is inside one of `objects` (their positions in world coordinates and their
/// triangles), as `inside_an_object` finds it: the parity of a ray's crossings, for the objects whose box holds the
/// point. The scene before its tet mesh asks it of its objects at rest (T1.38c).
pub fn inside_among<'a>(mut objects: impl Iterator<Item = (std::borrow::Cow<'a, [[f64; 3]]>, &'a [[u32; 3]])>, q: [f64; 3]) -> bool {
    const RAY: [f64; 3] = [0.5773, 0.5774, 0.5775];
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    objects.any(|(v, triangles)| {
        let holds = (0..3).all(|k| v.iter().any(|w| w[k] <= q[k]) && v.iter().any(|w| w[k] >= q[k]));
        // Moller-Trumbore: the ray q + t RAY, t > 0, meets the triangle inside it.
        let crossings = triangles.iter().filter(|t| {
            let [a, b, c] = t.map(|i| v[i as usize]);
            let (e1, e2) = (sub(b, a), sub(c, a));
            let h = cross(RAY, e2);
            let det = dot(e1, h);
            if det == 0.0 {
                return false;
            }
            let s = sub(q, a);
            let (u, w) = (dot(s, h) / det, dot(RAY, cross(s, e1)) / det);
            u >= 0.0 && w >= 0.0 && u + w <= 1.0 && dot(e2, cross(s, e1)) / det > 0.0
        });
        holds && crossings.count() % 2 == 1
    })
}

/// A writer that counts the bytes it passes on.
struct Counted<'a> {
    out: &'a mut dyn Write,
    bytes: u64,
}

impl Write for Counted<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.out.write(buf)?;
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// The record of a scene seen along a camera path, written to `out` (docs/mimari/etiket-kaydi.md). The scene is loaded
/// as the window loads it (`SceneSource::load`: y up, the gap mode before the objects) and its views are taken on
/// `threads` view threads. The eye of the first pose is put where the pose says; every later one steps from the last
/// towards its pose and stops before a surface it meets (`Visibility::step_eye`; docs/mimari/gezer-kamera.md "5."), so
/// the eyes stay out of the objects as the roaming camera's do. Fails on a scene without a mapping, a walk without a
/// middle object, a walk, a streaming path or the streets outside a city, a streaming path in a city under 10 x 10
/// parcels, the streets in one under 3 x 3, a path without a pose, and on the writer's errors. `cells`: the visible
/// cells of every part are written too.
pub fn export(source: impl Into<SceneSource>, gap: Gap, path: &CameraPath, threads: usize, cells: bool, out: &mut dyn Write) -> io::Result<Timing> {
    let source = source.into();
    let invalid = |m: &str| io::Error::new(io::ErrorKind::InvalidInput, m.to_string());
    let mut timing = Timing::default();
    let t = Instant::now();
    let (mut session, _, refused) = source.load(gap);
    timing.load = ms(t);
    timing.refused_objects = refused as u32;
    session.set_view_threads(threads);
    let city = match source {
        SceneSource::City(c) => Some(c),
        SceneSource::Clutter { .. } => None,
    };
    let mut placed = Vec::new();
    let (name, poses) = match path {
        CameraPath::Mix { poses } => {
            let (mix, at) = mix_poses(&session, &source, *poses).ok_or_else(|| invalid("the mix needs an object"))?;
            placed = at;
            ("mix".to_string(), mix)
        }
        CameraPath::Walk { per } => {
            let city = city.ok_or_else(|| invalid("the walk needs a city"))?;
            let walk = walk_poses(&session, &city, *per).ok_or_else(|| invalid("the walk needs a city with a middle object"))?;
            ("walk".to_string(), walk.into_iter().map(|(segment, at, yaw, pitch)| PathPose { segment: segment.replace(' ', "-"), at, yaw, pitch }).collect())
        }
        CameraPath::Stream => {
            let city = city.ok_or_else(|| invalid("the streaming path needs a city"))?;
            let route = stream_poses(&session, &city).ok_or_else(|| invalid("the streaming path needs a city of 10 x 10 parcels at least"))?;
            ("stream".to_string(), route.into_iter().map(|(segment, at, yaw, pitch)| PathPose { segment: segment.into(), at, yaw, pitch }).collect())
        }
        CameraPath::Roam { poses } => {
            let (lo, hi) = display_box(session.world()).ok_or_else(|| invalid("the roam needs an object"))?;
            ("roam".to_string(), roam_poses(lo, hi, source.seed(), *poses))
        }
        CameraPath::Streets { poses } => {
            let city = city.ok_or_else(|| invalid("the streets need a city"))?;
            let walk = street_poses(&session, &city, source.seed(), *poses).ok_or_else(|| invalid("the streets need a city of 3 x 3 parcels at least"))?;
            ("streets".to_string(), walk)
        }
        CameraPath::Poses { name, poses } => (name.clone(), poses.clone()),
    };
    if poses.is_empty() {
        return Err(invalid("the path has no pose"));
    }
    if poses.iter().any(|p| p.segment.contains(char::is_whitespace)) || name.contains(char::is_whitespace) {
        return Err(invalid("the names of a path and of its segments have no spaces"));
    }
    let mut out = Counted { out, bytes: 0 };
    let t = Instant::now();
    let world = session.world();
    let scene = Scene::of(world);
    let mut text = String::new();
    scene_text(world, &source, gap, cells, &mut text).map_err(|()| invalid("the scene has no mapping"))?;
    let _ = writeln!(text, "path {name} {}", poses.len());
    out.write_all(text.as_bytes())?;
    timing.scene = ms(t);
    let mut sight = Visibility::new(source.seed());
    let mut eye = from_display(poses[0].at);
    // The roam and the streets keep their eyes out of the objects: where bodies cross, the envelope's slit lets a step
    // through into one (T3.4b; docs/mimari/model.md "1."), and such a step is refused.
    let keep_out = matches!(path, CameraPath::Roam { .. } | CameraPath::Streets { .. } | CameraPath::Mix { .. });
    for (n, pose) in poses.iter().enumerate() {
        let target = from_display(pose.at);
        if n > 0 && placed.get(n) == Some(&true) {
            // A pose of the mix that is put where it says (`mix_poses`): outside every object by its making; one that
            // is not is refused as a step into an object is.
            if inside_an_object(session.world(), &target) {
                timing.inside_steps += 1;
            } else {
                eye = target;
            }
        } else if n > 0 {
            let t = Instant::now();
            let step = sight.step_eye(session.world().mesh(), eye, target);
            timing.steps.push(ms(t));
            match step {
                Ok(step) if keep_out && inside_an_object(session.world(), &step.at) => timing.inside_steps += 1,
                Ok(step) => eye = step.at,
                Err(_) => timing.refused_steps += 1,
            }
        }
        let (look, up) = look_of(pose.yaw, pose.pitch);
        let spec = ViewSpec { eye: tetra::visibility::Eye::Point(eye), look, up, angle: ANGLE_DEGREES.to_radians(), aspect: ASPECT };
        let t = Instant::now();
        let view = session.handle(Request::View(spec));
        timing.queries.push(ms(t));
        let t = Instant::now();
        text.clear();
        let view = view.and_then(|done| match done {
            Done::View(_) => Ok(()),
            other => Err(MeshError::new("kamera-gecersiz", format!("a view answered {other:?}"))),
        });
        timing.failed += view.is_err() as u32;
        frame_text(n, &pose.segment, &eye, &spec, view, &session, &scene, cells, &mut text);
        out.write_all(text.as_bytes())?;
        timing.writes.push(ms(t));
    }
    let t = Instant::now();
    out.write_all(format!("done {} {}\n", poses.len(), timing.failed).as_bytes())?;
    out.flush()?;
    timing.flush = ms(t);
    timing.bytes = out.bytes;
    Ok(timing)
}

/// The record of a city with objects left out, seen from frames of the city's record again (T3.4g2, T3.4g3;
/// docs/mimari/dikkat-tanisi.md): the city's objects as the window loads them (y up) but those at the places of
/// `removed` (0 is the floor), loaded in a new session with the gap mode before them, and each frame's view taken
/// from its grid eye with its camera, without a step. The scene's mapping must be `map`, the record's: an edit that
/// moves the scene's box would put the frames' grid eyes elsewhere, and it fails. The scene line is the city's; the
/// objects are the kept ones in their order. Such a scene is a diagnosis: it enters no training (T3.4g). Fails as
/// `export` does, and on a removed place past the objects.
pub fn export_edited(city: &City, gap: Gap, removed: &[u32], map: ([f64; 3], f64), frames: &[&FrameRecord], threads: usize, out: &mut dyn Write) -> io::Result<Timing> {
    let invalid = |m: String| io::Error::new(io::ErrorKind::InvalidInput, m);
    let mut objects = crate::session::city_objects(city, Up::Y);
    if let Some(&o) = removed.iter().find(|&&o| o as usize >= objects.len()) {
        return Err(invalid(format!("the city has {} objects, not {o}", objects.len())));
    }
    let mut place = 0;
    objects.retain(|_| {
        place += 1;
        !removed.contains(&(place - 1))
    });
    let source = SceneSource::City(*city);
    let mut timing = Timing::default();
    let t = Instant::now();
    let (mut session, _, refused) = load_objects_with(city.seed, objects, gap);
    timing.load = ms(t);
    timing.refused_objects = refused as u32;
    session.set_view_threads(threads);
    let world = session.world();
    let mapped = world.map().map(|m| (m.center, m.scale));
    if mapped != Some(map) {
        return Err(invalid(format!("the edit moves the scene's mapping ({mapped:?}, not {map:?})")));
    }
    let mut out = Counted { out, bytes: 0 };
    let t = Instant::now();
    let scene = Scene::of(world);
    let mut text = String::new();
    scene_text(world, &source, gap, false, &mut text).map_err(|()| invalid("the scene has no mapping".into()))?;
    let _ = writeln!(text, "path edited {}", frames.len());
    out.write_all(text.as_bytes())?;
    timing.scene = ms(t);
    for (n, frame) in frames.iter().enumerate() {
        let spec = ViewSpec { eye: tetra::visibility::Eye::Point(frame.eye), look: frame.look, up: frame.up, angle: frame.angle, aspect: frame.aspect };
        let t = Instant::now();
        let view = session.handle(Request::View(spec));
        timing.queries.push(ms(t));
        let view = view.and_then(|done| match done {
            Done::View(_) => Ok(()),
            other => Err(MeshError::new("kamera-gecersiz", format!("a view answered {other:?}"))),
        });
        timing.failed += view.is_err() as u32;
        text.clear();
        frame_text(n, &frame.segment, &frame.eye, &spec, view, &session, &scene, false, &mut text);
        out.write_all(text.as_bytes())?;
    }
    out.write_all(format!("done {} {}\n", frames.len(), timing.failed).as_bytes())?;
    out.flush()?;
    timing.bytes = out.bytes;
    Ok(timing)
}

/// What the frames need of the scene: each object's facet by (mesh facet, object), and each facet's outline.
pub struct Scene {
    local: BTreeMap<(u32, u32), u32>,
    outlines: Vec<Vec<Option<Vec<Vec<u32>>>>>,
}

impl Scene {
    pub fn of(world: &World) -> Scene {
        let mut local = BTreeMap::new();
        for (object, p) in world.placements().iter().enumerate() {
            for (k, &f) in p.facets.iter().enumerate() {
                local.insert((f, object as u32), k as u32);
            }
        }
        let outlines = (0..world.objects().len() as u32).map(|o| outlines(world.representation(o))).collect();
        Scene { local, outlines }
    }
}

/// A loop of vertices as one sequence: turned to start at its least vertex, then the lesser of it and its reverse (so
/// started). Two loops with the same vertices in the same cyclic order, either way round, have the same sequence.
fn canonical(mut l: Vec<u32>) -> Vec<u32> {
    let start = |v: &mut Vec<u32>| {
        let i = (0..v.len()).min_by_key(|&i| v[i]).unwrap_or(0);
        v.rotate_left(i);
    };
    start(&mut l);
    let mut r = l.clone();
    r.reverse();
    start(&mut r);
    l.min(r)
}

/// The outline of each facet of a surface: the edges of its triangles that no other of them has the other way, chained
/// into loops of vertex indices, each `canonical`, sorted. None for a facet where a vertex starts two such edges or an
/// edge does not close a loop: it is then never taken as seen whole.
fn outlines(s: &Surface) -> Vec<Option<Vec<Vec<u32>>>> {
    let mut edges: Vec<Vec<(u32, u32)>> = vec![Vec::new(); s.facets.len()];
    for (t, &[a, b, c]) in s.triangles.iter().enumerate() {
        edges[s.facet_of[t] as usize].extend([(a, b), (b, c), (c, a)]);
    }
    edges
        .into_iter()
        .map(|mut e| {
            e.sort_unstable();
            let has = |x: (u32, u32)| e.binary_search(&x).is_ok();
            let mut next: BTreeMap<u32, u32> = BTreeMap::new();
            for &(a, b) in e.iter().filter(|&&(a, b)| !has((b, a))) {
                if next.insert(a, b).is_some() {
                    return None;
                }
            }
            let mut loops = Vec::new();
            while let Some((&first, _)) = next.first_key_value() {
                let mut l = Vec::new();
                let mut at = first;
                loop {
                    l.push(at);
                    at = next.remove(&at)?;
                    if at == first {
                        break;
                    }
                }
                loops.push(canonical(l));
            }
            loops.sort();
            Some(loops)
        })
        .collect()
}

/// The rings of a part as loops of the vertices of `object` (`canonical`, sorted); None if a corner is not one of its
/// vertices.
fn ring_loops(rings: &[Vec<tetra::visibility::Corner>], object: u32) -> Option<Vec<Vec<u32>>> {
    let mut loops: Vec<Vec<u32>> = rings
        .iter()
        .map(|r| {
            r.iter()
                .map(|c| match c.key {
                    CornerKey::Vertex { object: o, index } if o == object => Some(index),
                    _ => None,
                })
                .collect::<Option<Vec<u32>>>()
                .map(canonical)
        })
        .collect::<Option<_>>()?;
    loops.sort();
    Some(loops)
}

/// The words of a plane through the eye: e<object>.<end>.<end>, f<side> or o<hex>.
fn plane_word(key: PlaneKey) -> String {
    match key {
        PlaneKey::Edge { object, ends: [a, b] } => format!("e{object}.{a}.{b}"),
        PlaneKey::Frustum(i) => format!("f{i}"),
        PlaneKey::Other(x) => format!("o{x:x}"),
    }
}

fn plane_of_word(w: &str) -> Option<PlaneKey> {
    let (kind, rest) = w.split_at_checked(1)?;
    match kind {
        "e" => {
            let mut n = rest.split('.').map(|x| x.parse::<u32>().ok());
            let (object, a, b) = (n.next()??, n.next()??, n.next()??);
            n.next().is_none().then_some(PlaneKey::Edge { object, ends: [a, b] })
        }
        "f" => rest.parse().ok().map(PlaneKey::Frustum),
        "o" => u64::from_str_radix(rest, 16).ok().map(PlaneKey::Other),
        _ => None,
    }
}

/// Three numbers as words, each the shortest text that reads back to it.
fn xyz<T: std::fmt::Display>(p: &[T; 3]) -> String {
    format!("{} {} {}", p[0], p[1], p[2])
}

/// The scene's lines (docs/mimari/etiket-kaydi.md "2."); Err without a mapping.
fn scene_text(world: &World, source: &SceneSource, gap: Gap, cells: bool, s: &mut String) -> Result<(), ()> {
    let map = world.map().ok_or(())?;
    let objects = world.objects();
    let (layout, count, seed) = source.words();
    let _ = writeln!(s, "tetra-labels {VERSION}");
    let concave = if source.concave() > 0 { format!(" c{}", source.concave()) } else { String::new() };
    let _ = writeln!(s, "scene {layout} {count} {seed} {}{concave}", gap_word(gap));
    let _ = writeln!(s, "cells {}", if cells { "yes" } else { "no" });
    let triangles: usize = objects.iter().map(|o| o.triangles.len()).sum();
    let _ = writeln!(s, "geometry {} {:016x} {} {triangles}", world.steps(), world.mesh().digest(), objects.len());
    let _ = writeln!(s, "map {} {}", xyz(&map.center), map.scale);
    for (o, input) in objects.iter().enumerate() {
        let r = world.representation(o as u32);
        let name = if input.name.is_empty() || input.name.contains(char::is_whitespace) { format!("object-{o}") } else { input.name.clone() };
        let open = if r.is_open() { "open" } else { "closed" };
        let _ = writeln!(s, "object {o} {name} {} {} {} {} {} {open}", input.positions.len(), input.triangles.len(), r.vertices.len(), r.triangles.len(), r.facets.len());
        let pose = world.poses()[o];
        let _ = writeln!(s, "pose {} {} {} {} {} {}", pose.q[0], pose.q[1], pose.q[2], pose.q[3], xyz(&pose.t), xyz(&world.centre(o as u32)));
        for p in &input.positions {
            let _ = writeln!(s, "p {}", xyz(p));
        }
        for t in &input.triangles {
            let _ = writeln!(s, "t {}", xyz(t));
        }
        for (v, p) in r.vertices.iter().enumerate() {
            let _ = writeln!(s, "w {} {}", xyz(p), r.source[v]);
        }
        for (t, tri) in r.triangles.iter().enumerate() {
            let _ = writeln!(s, "k {} {} {}", xyz(tri), r.input_triangle[t], r.facet_of[t]);
        }
        for f in &r.facets {
            let _ = writeln!(s, "f {} {}", xyz(&f.normal), f.offset);
        }
    }
    Ok(())
}

/// A frame's lines (docs/mimari/etiket-kaydi.md "3."): the eye, the camera as asked and its frustum, then the view's
/// visible parts (with their cells if `with_cells`) and its unresolved cells, or the failure.
#[allow(clippy::too_many_arguments)]
fn frame_text(n: usize, segment: &str, eye: &Point, spec: &ViewSpec, view: Result<(), MeshError>, session: &Session, scene: &Scene, with_cells: bool, s: &mut String) {
    let _ = writeln!(s, "frame {n} {segment}");
    let _ = writeln!(s, "eye {}", xyz(eye));
    let _ = writeln!(s, "look {} {} {} {}", xyz(&spec.look), xyz(&spec.up), spec.angle, spec.aspect);
    let viewed = session.viewed().filter(|_| view.is_ok());
    let Some(viewed) = viewed else {
        let rule = view.err().map_or("kamera-gecersiz", |e| e.rule);
        let _ = writeln!(s, "failed {rule}");
        return;
    };
    let c = viewed.camera.frustum.corners();
    let _ = writeln!(s, "frustum {} {} {} {}", xyz(&c[0]), xyz(&c[1]), xyz(&c[2]), xyz(&c[3]));
    let mesh = session.world().mesh();
    let at = viewed.camera.eye.pos(mesh);
    let view = session.parts();
    // The cells by mesh facet, in the view's order: the visible ones and those no witness ray resolved.
    let mut seen: BTreeMap<u32, Vec<&Cell>> = BTreeMap::new();
    let mut unknown: BTreeMap<u32, Vec<&Cell>> = BTreeMap::new();
    for c in view.cells() {
        if c.visible {
            seen.entry(c.facet).or_default().push(c);
        } else if c.source == Source::Unresolved {
            unknown.entry(c.facet).or_default().push(c);
        }
    }
    let cell_lines = |cells: &[&Cell], s: &mut String| {
        for c in cells {
            let _ = write!(s, "c {}", c.corners.len());
            for p in &c.corners {
                let _ = write!(s, " {}", xyz(p));
            }
            s.push('\n');
        }
    };
    let local = |facet: u32, object: u32| scene.local.get(&(facet, object)).copied().unwrap_or(u32::MAX);
    for part in view.parts() {
        let (object, inside) = part.seen();
        let facet = local(part.facet, object);
        let cells = seen.get(&part.facet).filter(|_| with_cells).map_or(&[][..], |c| &c[..]);
        let outline = scene.outlines.get(object as usize).and_then(|o| o.get(facet as usize)).and_then(|o| o.as_ref());
        let whole = !unknown.contains_key(&part.facet) && outline.is_some_and(|o| ring_loops(&part.rings, object).as_ref() == Some(o));
        let class = if whole { "whole" } else { "partial" };
        let _ = writeln!(s, "part {object} {facet} {} {class} {} {} {}", inside as u8, part.owners.len(), part.rings.len(), cells.len());
        for &(o, inside) in &part.owners {
            let _ = writeln!(s, "o {o} {} {}", local(part.facet, o), inside as u8);
        }
        for ring in &part.rings {
            let _ = writeln!(s, "r {}", ring.len());
            for corner in ring {
                match corner.key {
                    CornerKey::Vertex { object, index } => {
                        let _ = writeln!(s, "v {object} {index} {}", xyz(&corner.position));
                    }
                    CornerKey::Planes([a, b]) => {
                        let _ = writeln!(s, "x {} {} {}", plane_word(a), plane_word(b), xyz(&corner.position));
                    }
                }
            }
        }
        cell_lines(cells, s);
    }
    let mut unknown_cells = 0;
    for (&f, cells) in &unknown {
        let (object, _) = seen_owner(&owner_sides(mesh, f, at));
        let _ = writeln!(s, "unknown {object} {} {}", local(f, object), cells.len());
        cell_lines(cells, s);
        unknown_cells += cells.len();
    }
    let _ = writeln!(s, "end {} {unknown_cells}", view.parts().len());
}

/// An object of the record: its name, pose (q, t and the centre it turns about), source positions and triangles, and
/// its representation: welded vertices (grid points, each with the first source vertex welded into it), kept
/// triangles (welded corners, source triangle, facet) and facets (integer normal and offset); and whether the
/// representation is open (a shell with a gap or an open input), as the core says it (`Surface::is_open`; a record of
/// version 2 does not say).
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectRecord {
    pub name: String,
    pub open: Option<bool>,
    pub pose: [f64; 10],
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub welded: Vec<(Point, u32)>,
    pub kept: Vec<([u32; 3], u32, u32)>,
    pub facets: Vec<([i128; 3], i128)>,
}

/// A corner of a ring: its key and its grid position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CornerRecord {
    pub key: CornerKey,
    pub position: [f64; 3],
}

/// A visible part: the facet whose face is seen (object, facet within it) and the side it is seen from, whether the
/// whole facet is seen, every owner (object, facet, inside), the rings and the visible cells.
#[derive(Clone, Debug, PartialEq)]
pub struct PartRecord {
    pub object: u32,
    pub facet: u32,
    pub inside: bool,
    pub whole: bool,
    pub owners: Vec<(u32, u32, bool)>,
    pub rings: Vec<Vec<CornerRecord>>,
    pub cells: Vec<Vec<[f64; 3]>>,
}

/// The cells of a facet that no witness ray resolved: the view took them as hidden.
#[derive(Clone, Debug, PartialEq)]
pub struct UnknownRecord {
    pub object: u32,
    pub facet: u32,
    pub cells: Vec<Vec<[f64; 3]>>,
}

/// A frame: its segment, the eye's grid point, the camera as asked (look, up, vertical angle in radians, aspect), the
/// frustum's four integer corner directions, the rule of a failed view, the visible parts and the unresolved cells.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameRecord {
    pub segment: String,
    pub eye: Point,
    pub look: [f64; 3],
    pub up: [f64; 3],
    pub angle: f64,
    pub aspect: f64,
    pub frustum: Option<[[i64; 3]; 4]>,
    pub failed: Option<String>,
    pub parts: Vec<PartRecord>,
    pub unknown: Vec<UnknownRecord>,
}

/// A record read back (docs/mimari/etiket-kaydi.md).
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub version: u32,
    /// Layout, boxes, seed and gap mode.
    pub scene: [String; 4],
    /// The concave bodies among the small ones of a general overlap scene (the scene line's fifth word, `c<n>`).
    pub concave: u32,
    /// Whether the parts carry their visible cells.
    pub cells: bool,
    pub steps: u32,
    pub digest: u64,
    pub map: ([f64; 3], f64),
    pub objects: Vec<ObjectRecord>,
    pub path: String,
    pub frames: Vec<FrameRecord>,
}

/// The lines of a record with their numbers, word by word.
struct Lines<'a> {
    lines: std::iter::Peekable<std::iter::Enumerate<std::str::Lines<'a>>>,
}

impl<'a> Lines<'a> {
    /// The next line, which must start with `tag`: its other words.
    fn next(&mut self, tag: &str) -> Result<Vec<&'a str>, String> {
        let (n, line) = self.lines.next().ok_or_else(|| format!("the record ends before a line '{tag}'"))?;
        let mut words = line.split(' ');
        match words.next() {
            Some(t) if t == tag => Ok(words.collect()),
            _ => Err(format!("line {}: '{tag}' expected: {line}", n + 1)),
        }
    }

    /// The tag of the next line.
    fn peek(&mut self) -> Option<&'a str> {
        self.lines.peek().and_then(|(_, l)| l.split(' ').next())
    }
}

fn num<T: std::str::FromStr>(w: Option<&&str>) -> Result<T, String> {
    w.and_then(|w| w.parse().ok()).ok_or_else(|| format!("a number expected: {w:?}"))
}

fn nums<T: std::str::FromStr + Copy + Default, const N: usize>(words: &[&str], from: usize) -> Result<[T; N], String> {
    let mut out = [T::default(); N];
    for (k, x) in out.iter_mut().enumerate() {
        *x = num(words.get(from + k))?;
    }
    Ok(out)
}

/// The cells under a part or an unknown line.
fn read_cells(lines: &mut Lines, count: usize) -> Result<Vec<Vec<[f64; 3]>>, String> {
    (0..count)
        .map(|_| {
            let w = lines.next("c")?;
            let n: usize = num(w.first())?;
            if w.len() != 1 + 3 * n {
                return Err(format!("a cell of {n} corners has {} numbers", w.len() - 1));
            }
            (0..n).map(|k| nums(&w, 1 + 3 * k)).collect()
        })
        .collect()
}

/// A record read from its text (docs/mimari/etiket-kaydi.md); Err names the first line it cannot read.
pub fn read(text: &str) -> Result<Record, String> {
    let mut lines = Lines { lines: text.lines().enumerate().peekable() };
    let version: u32 = num(lines.next("tetra-labels")?.first())?;
    if !(2..=VERSION).contains(&version) {
        return Err(format!("version {version}: this reader reads 2 to {VERSION}"));
    }
    let w = lines.next("scene")?;
    let scene: [String; 4] = [0, 1, 2, 3].map(|k| w.get(k).unwrap_or(&"").to_string());
    let concave = match w.get(4) {
        None => 0,
        Some(word) => word.strip_prefix('c').and_then(|n| n.parse().ok()).ok_or_else(|| format!("the scene's fifth word is c<concave bodies>: {word}"))?,
    };
    let cells = match lines.next("cells")?.first() {
        Some(&"yes") => true,
        Some(&"no") => false,
        other => return Err(format!("the cells line is yes or no: {other:?}")),
    };
    let w = lines.next("geometry")?;
    let (steps, digest) = (num(w.first())?, u64::from_str_radix(w.get(1).unwrap_or(&""), 16).map_err(|e| e.to_string())?);
    let count: usize = num(w.get(2))?;
    let w = lines.next("map")?;
    let map = (nums(&w, 0)?, num(w.get(3))?);
    let mut objects = Vec::new();
    for _ in 0..count {
        let w = lines.next("object")?;
        let name = w.get(1).unwrap_or(&"").to_string();
        let [p, t, v, k, f]: [usize; 5] = nums(&w, 2)?;
        let open = match (version, w.get(7)) {
            (2, None) => None,
            (3.., Some(&"open")) => Some(true),
            (3.., Some(&"closed")) => Some(false),
            (_, other) => return Err(format!("object {name}: open or closed expected in a record of version 3, nothing in one of version 2: {other:?}")),
        };
        let pose = nums(&lines.next("pose")?, 0)?;
        let positions = (0..p).map(|_| nums(&lines.next("p")?, 0)).collect::<Result<_, _>>()?;
        let triangles = (0..t).map(|_| nums(&lines.next("t")?, 0)).collect::<Result<_, _>>()?;
        let welded = (0..v)
            .map(|_| {
                let w = lines.next("w")?;
                Ok((nums(&w, 0)?, num(w.get(3))?))
            })
            .collect::<Result<_, String>>()?;
        let kept = (0..k)
            .map(|_| {
                let w = lines.next("k")?;
                Ok((nums(&w, 0)?, num(w.get(3))?, num(w.get(4))?))
            })
            .collect::<Result<_, String>>()?;
        let facets = (0..f)
            .map(|_| {
                let w = lines.next("f")?;
                Ok((nums(&w, 0)?, num(w.get(3))?))
            })
            .collect::<Result<_, String>>()?;
        objects.push(ObjectRecord { name, open, pose, positions, triangles, welded, kept, facets });
    }
    let w = lines.next("path")?;
    let path = w.first().unwrap_or(&"").to_string();
    let frames_count: usize = num(w.get(1))?;
    let mut frames = Vec::new();
    for index in 0..frames_count {
        frames.push(read_frame(&mut lines, index)?);
    }
    let w = lines.next("done")?;
    let failed: usize = num(w.get(1))?;
    if num::<usize>(w.first())? != frames.len() || failed != frames.iter().filter(|f| f.failed.is_some()).count() {
        return Err("the done line does not count the frames".into());
    }
    Ok(Record { version, scene, concave, cells, steps, digest, map, objects, path, frames })
}

/// A frame's lines (`frame_text`) read back; `index` names it in an error.
fn read_frame(lines: &mut Lines, index: usize) -> Result<FrameRecord, String> {
    let w = lines.next("frame")?;
    let segment = w.get(1).unwrap_or(&"").to_string();
    let eye = nums(&lines.next("eye")?, 0)?;
    let w = lines.next("look")?;
    let (look, up, angle, aspect) = (nums(&w, 0)?, nums(&w, 3)?, num(w.get(6))?, num(w.get(7))?);
    let mut frame = FrameRecord { segment, eye, look, up, angle, aspect, frustum: None, failed: None, parts: Vec::new(), unknown: Vec::new() };
    if lines.peek() == Some("failed") {
        frame.failed = Some(lines.next("failed")?.first().unwrap_or(&"").to_string());
        return Ok(frame);
    }
    let w = lines.next("frustum")?;
    frame.frustum = Some([nums(&w, 0)?, nums(&w, 3)?, nums(&w, 6)?, nums(&w, 9)?]);
    while lines.peek() == Some("part") {
        let w = lines.next("part")?;
        let (object, facet, inside) = (num(w.first())?, num(w.get(1))?, num::<u8>(w.get(2))? == 1);
        let whole = match w.get(3) {
            Some(&"whole") => true,
            Some(&"partial") => false,
            other => return Err(format!("a part is whole or partial: {other:?}")),
        };
        let [owners, rings, cells]: [usize; 3] = nums(&w, 4)?;
        let owners = (0..owners)
            .map(|_| {
                let w = lines.next("o")?;
                Ok((num(w.first())?, num(w.get(1))?, num::<u8>(w.get(2))? == 1))
            })
            .collect::<Result<_, String>>()?;
        let rings = (0..rings)
            .map(|_| {
                let n: usize = num(lines.next("r")?.first())?;
                (0..n)
                    .map(|_| match lines.peek() {
                        Some("v") => {
                            let w = lines.next("v")?;
                            Ok(CornerRecord { key: CornerKey::Vertex { object: num(w.first())?, index: num(w.get(1))? }, position: nums(&w, 2)? })
                        }
                        _ => {
                            let w = lines.next("x")?;
                            let plane = |k: usize| w.get(k).and_then(|x| plane_of_word(x)).ok_or_else(|| format!("a plane expected: {:?}", w.get(k)));
                            Ok(CornerRecord { key: CornerKey::Planes([plane(0)?, plane(1)?]), position: nums(&w, 2)? })
                        }
                    })
                    .collect::<Result<Vec<_>, String>>()
            })
            .collect::<Result<_, String>>()?;
        let cells = read_cells(lines, cells)?;
        frame.parts.push(PartRecord { object, facet, inside, whole, owners, rings, cells });
    }
    while lines.peek() == Some("unknown") {
        let w = lines.next("unknown")?;
        let (object, facet, count) = (num(w.first())?, num(w.get(1))?, num(w.get(2))?);
        let cells = read_cells(lines, count)?;
        frame.unknown.push(UnknownRecord { object, facet, cells });
    }
    let w = lines.next("end")?;
    let (parts, unknown): (usize, usize) = (num(w.first())?, num(w.get(1))?);
    if parts != frame.parts.len() || unknown != frame.unknown.iter().map(|u| u.cells.len()).sum::<usize>() {
        return Err(format!("frame {index}: the end line counts {parts} parts and {unknown} unknown cells"));
    }
    Ok(frame)
}

/// The frame of the session's last view of its single world as the record has it (docs/mimari/etiket-kaydi.md "3."):
/// written as the export writes it and read back as `read` reads it, so what the training data takes of a frame
/// follows from it (T3.4e2; `dataset::frame_faces`). None without a view, with an eye off the grid (a vertex the mesh
/// placed between its points: the record's eye is a grid point) or if it does not read back.
pub fn view_frame(session: &Session, spec: &ViewSpec, scene: &Scene) -> Option<FrameRecord> {
    let viewed = session.viewed()?;
    let tetra::predicates::deep::Pos::Grid(eye) = viewed.camera.eye.pos(session.world().mesh()) else { return None };
    let mut text = String::new();
    frame_text(0, "view", eye, spec, Ok(()), session, scene, false, &mut text);
    read_frame(&mut Lines { lines: text.lines().enumerate().peekable() }, 0).ok()
}

impl ObjectRecord {
    /// Whether the object's representation is open: the record's word (the core's, `Surface::is_open`), or for a
    /// record of version 2, which has none, whether an edge of its kept triangles is in one triangle only (what the
    /// core's word says of the same triangles).
    pub fn is_open(&self) -> bool {
        self.open.unwrap_or_else(|| {
            let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
            for (t, _, _) in &self.kept {
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    *edges.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
            edges.values().any(|&n| n == 1)
        })
    }
}

impl Record {
    /// The kept triangles of a facet of an object: its corners as grid points and its source triangle.
    pub fn facet_triangles(&self, object: u32, facet: u32) -> impl Iterator<Item = ([Point; 3], u32)> + '_ {
        let o = &self.objects[object as usize];
        o.kept.iter().filter(move |k| k.2 == facet).map(move |&(t, input, _)| (t.map(|v| o.welded[v as usize].0), input))
    }
}

/// The inputs of the drawing paths of a frame (docs/mimari/etiket-kaydi.md "4."), by their sizes. A: the facets seen
/// and their triangles, drawn with the depth test. B: the visible parts, their cells as fans of triangles, drawn
/// without it. C: the facets seen whole (their triangles) and the partial ones (their cells' fans). The unresolved
/// cells are counted apart. B and C need a record with the cells (`Record::cells`); without them their triangles are 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    pub a_facets: usize,
    pub a_triangles: usize,
    pub b_parts: usize,
    pub b_triangles: usize,
    pub c_whole: usize,
    pub c_whole_triangles: usize,
    pub c_partial: usize,
    pub c_partial_triangles: usize,
    pub unknown_cells: usize,
}

/// The triangles of the fans of cells.
pub fn fan_triangles(cells: &[Vec<[f64; 3]>]) -> usize {
    cells.iter().map(|c| c.len().saturating_sub(2)).sum()
}

/// The inputs of A, B and C of a frame of a record.
pub fn inputs(record: &Record, frame: &FrameRecord) -> Inputs {
    let mut i = Inputs { b_parts: frame.parts.len(), unknown_cells: frame.unknown.iter().map(|u| u.cells.len()).sum(), ..Inputs::default() };
    for part in &frame.parts {
        let triangles = record.facet_triangles(part.object, part.facet).count();
        let fans = fan_triangles(&part.cells);
        i.a_facets += 1;
        i.a_triangles += triangles;
        i.b_triangles += fans;
        if part.whole {
            i.c_whole += 1;
            i.c_whole_triangles += triangles;
        } else {
            i.c_partial += 1;
            i.c_partial_triangles += fans;
        }
    }
    i
}

/// FNV-1a over bytes, 64 bits: the hash the export prints for comparing two records.
pub fn fnv64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// A quantile of values sorted ascending (the least value with at least q of them at or below it).
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    sorted.get(((q * sorted.len() as f64).ceil() as usize).saturating_sub(1)).copied().unwrap_or(f64::NAN)
}

pub fn sorted(xs: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let mut xs: Vec<f64> = xs.into_iter().collect();
    xs.sort_by(f64::total_cmp);
    xs
}

/// The export's report (docs/mimari/etiket-kaydi.md "5."): the record and its hash, the times, and by segment and for
/// the whole path the queries' times and the inputs of A, B and C read back from the record (medians by frame, and the
/// largest frame).
pub fn print_report(file: &str, threads: usize, timing: &Timing, record: &Record, hash: u64) {
    println!("record | scene | path | frames | failed views | refused steps | steps into objects | refused objects | bytes | fnv-1a 64   ({threads} view threads)");
    println!(
        "{file} | {} | {} | {} | {} | {} | {} | {} | {} | {hash:016x}",
        record.scene.join(" "),
        record.path,
        record.frames.len(),
        timing.failed,
        timing.refused_steps,
        timing.inside_steps,
        timing.refused_objects,
        timing.bytes
    );
    let steps = sorted(timing.steps.iter().copied());
    let writes = sorted(timing.writes.iter().copied());
    if !record.cells {
        println!("the record has no cells: the triangles of B and C are counted with --cells");
    }
    println!("load ms | scene written ms | step ms: median | longest | write ms: median | 95% | longest | sum with the flush");
    println!(
        "{:.1} | {:.2} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.1}",
        timing.load,
        timing.scene,
        quantile(&steps, 0.5),
        steps.last().copied().unwrap_or(f64::NAN),
        quantile(&writes, 0.5),
        quantile(&writes, 0.95),
        writes.last().copied().unwrap_or(f64::NAN),
        writes.iter().sum::<f64>() + timing.flush
    );
    println!(
        "segment | frames | query ms: median | 95% | longest | sum | A facets | A triangles | B parts | B triangles | C whole | C whole triangles | C partial | C partial triangles | unknown cells   (medians by frame; then the largest frame's; unknown cells summed)"
    );
    let mut segments: Vec<&str> = Vec::new();
    for f in &record.frames {
        if segments.last() != Some(&f.segment.as_str()) && !segments.contains(&f.segment.as_str()) {
            segments.push(&f.segment);
        }
    }
    let all = "the-whole-path";
    for segment in segments.iter().copied().chain([all]) {
        let frames: Vec<usize> = (0..record.frames.len()).filter(|&n| segment == all || record.frames[n].segment == segment).collect();
        let queries = sorted(frames.iter().filter_map(|&n| timing.queries.get(n).copied()));
        let ins: Vec<Inputs> = frames.iter().map(|&n| inputs(record, &record.frames[n])).collect();
        let fields = |i: &Inputs| [i.a_facets, i.a_triangles, i.b_parts, i.b_triangles, i.c_whole, i.c_whole_triangles, i.c_partial, i.c_partial_triangles];
        let medians: Vec<String> = (0..8).map(|k| format!("{:.0}", quantile(&sorted(ins.iter().map(|i| fields(i)[k] as f64)), 0.5))).collect();
        let largest = ins.iter().max_by_key(|i| (i.b_triangles, i.a_triangles)).copied().unwrap_or_default();
        println!(
            "{segment} | {} | {:.1} | {:.1} | {:.1} | {:.0} | {} | {}",
            frames.len(),
            quantile(&queries, 0.5),
            quantile(&queries, 0.95),
            queries.last().copied().unwrap_or(f64::NAN),
            queries.iter().sum::<f64>(),
            medians.join(" | "),
            ins.iter().map(|i| i.unknown_cells).sum::<usize>()
        );
        println!("{segment}, largest frame | | | | | | {} |", fields(&largest).map(|x| x.to_string()).join(" | "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_is_the_same_sequence_from_any_start_and_either_way_round() {
        // The loop 7 3 9 4: from 3 one way it is 3 9 4 7, the other way 3 7 4 9, the lesser.
        let l = canonical(vec![7, 3, 9, 4]);
        assert_eq!(l, vec![3, 7, 4, 9]);
        for other in [vec![9, 4, 7, 3], vec![4, 9, 3, 7], vec![3, 7, 4, 9]] {
            assert_eq!(canonical(other), l);
        }
        assert_ne!(canonical(vec![3, 9, 7, 4]), l, "another order of the same vertices");
    }

    #[test]
    fn a_plane_reads_back_from_its_word() {
        for key in [PlaneKey::Edge { object: 12, ends: [3, 40] }, PlaneKey::Frustum(3), PlaneKey::Other(0xdead_beef_0042)] {
            assert_eq!(plane_of_word(&plane_word(key)), Some(key));
        }
        for bad in ["", "e1.2", "e1.2.3.4", "fx", "q1", "o"] {
            assert_eq!(plane_of_word(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_path_is_read_from_its_lines() {
        let poses = path_of_text("# above\n0.1 0.3 -0.2 45 -30 roofs\n\n0 0 0 0 0  # the centre\n").expect("a path");
        assert_eq!(poses, vec![PathPose { segment: "roofs".into(), at: [0.1, 0.3, -0.2], yaw: 45.0, pitch: -30.0 }, PathPose { segment: "path".into(), at: [0.0; 3], yaw: 0.0, pitch: 0.0 }]);
        for bad in ["", "0 0 0 0", "0 0 0 0 x", "0 0 0 0 0 a b", "0 0 inf 0 0"] {
            assert!(path_of_text(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_failed_frame_is_marked_and_counted() {
        let text = "tetra-labels 2\nscene apart-floor 1 1 e0.01\ncells no\ngeometry 0 00000000000000ff 0 0\nmap 0 0 0 1\npath p 1\nframe 0 p\neye 1 2 3\nlook 0 0 -1 0 1 0 1.0471975511965976 1.7777777777777777\nfailed kamera-gecersiz\ndone 1 1\n";
        let record = read(text).expect("a record");
        assert_eq!(record.digest, 0xff);
        assert_eq!(record.frames[0].failed.as_deref(), Some("kamera-gecersiz"));
        assert!(record.frames[0].parts.is_empty() && record.frames[0].frustum.is_none());
        assert!(read(&text.replace("done 1 1", "done 1 0")).is_err(), "the done line counts the failed frames");
        assert!(read(&text.replace("tetra-labels 2", "tetra-labels 1")).is_err(), "another version");
        assert!(read(&text.replace("tetra-labels 2", "tetra-labels 4")).is_err(), "a later version");
        assert!(read(&text.replace("tetra-labels 2", "tetra-labels 3")).is_ok() && record.concave == 0, "a record without objects reads in both versions");
        assert_eq!(read(&text.replace("e0.01\n", "e0.01 c8\n")).map(|r| r.concave), Ok(8), "the concave bodies of the scene line");
        assert!(read(&text.replace("e0.01\n", "e0.01 8\n")).is_err());
        assert!(!record.cells);
        assert!(read(&text.replace("cells no", "cells maybe")).is_err(), "the cells line");
    }
}
