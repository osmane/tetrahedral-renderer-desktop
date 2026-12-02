//! The streaming simulation of T3.6 (docs/mimari/akis-ve-pop-in.md "3."): how much perfect visibility (the tet mesh
//! camera) gives asset streaming over the policies a z-buffer allows (K69, K70).
//!
//! Every object but the floor has an asset whose size is proportional to its surface area (`BYTES_PER_AREA`); the
//! floor is always resident. A policy names, in each frame, the objects it wants in priority order; the loader keeps
//! the prefix of that list that fits the memory budget, evicts the residents wanted longest ago to make room, and loads
//! the missing ones in order through a channel of a bandwidth (bytes a frame); a load is usable `latency` frames after
//! its bytes have passed. Nothing is read from a disk or sent to the GPU: the simulation is a function of its input
//! (the label record, the pixel counts of the teacher's images and the parameters) and gives the same numbers on any
//! number of threads.
//!
//! The policies (`Policy`): Z0 the nearest objects (distance alone), Z1 the nearest objects the frustum meets, Z2 those
//! less the ones the last frame's depth hid (in the frustum then, without a pixel: the occlusion culling of a z-buffer
//! one frame late, at its best), Z3 the objects with pixels in the last frame (feedback); V<k> the objects visible
//! from this frame to k frames ahead (perfect visibility; V0 now), first those with the most pixels in that window;
//! V<k>+Z0 the same, the memory left filled as Z0 fills it; T<d> the tet mesh camera itself, whose view takes d frames:
//! the views run one after another, so a frame knows the visible set of the pose a view started on d to 2d frames
//! before; T<d>+8 the same camera on the path known ahead, each view taken of the pose `AHEAD` frames after it ends,
//! so a frame knows a view every d frames of the poses up to `AHEAD` frames on (the modelless option). The frustum is the core's (`Frustum::meets`, exact); the distance is the eye's to an object's bounding box in
//! grid units, the z-buffer policies' order.
//!
//! Each segment of the record's path is a path of its own: it starts warm (every policy's resident set is its want of
//! the first frame, as if the camera had rested there), and the frames before the first and after the last are the
//! first and the last. The measures (`Outcome`): the pop-in area (the pixels of visible objects not resident, summed
//! over the frames), its events (an object visible and not resident over consecutive frames) and their lengths, the
//! resident bytes, the bytes loaded and those loaded for objects never visible on the segment.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use tetra::grid::Point;
use tetra::visibility::Frustum;

use crate::labels::Record;

/// The version of the pixel file's format (its first line).
pub const PIXELS_VERSION: u32 = 1;

/// The bytes of an asset a unit of surface area (the generator's units; a box has a few hundred).
pub const BYTES_PER_AREA: f64 = 1024.0;

/// The memory budgets as multiples of the segment's largest visible set (its bytes), the bandwidths as the frames
/// that set takes to load, and the latencies in frames (K70).
pub const BUDGETS: [f64; 11] = [1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0];
pub const BANDWIDTHS: [u32; 3] = [4, 16, 64];
pub const LATENCIES: [usize; 3] = [0, 2, 6];

/// The frames ahead of its end the tet mesh camera takes a view of on a path known ahead (T<d>+8).
pub const AHEAD: usize = 8;

/// A streaming policy: what it wants loaded in a frame (the module's comment).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Z0: the nearest objects.
    Near,
    /// Z1: the nearest objects in the frustum.
    Frustum,
    /// Z2: Z1 less the objects the last frame's depth hid.
    Occlusion,
    /// Z3: the objects with pixels in the last frame.
    Feedback,
    /// V<k>: the objects visible from this frame to k frames ahead.
    Visible(usize),
    /// V<k>+Z0: V<k>, then the nearest objects.
    Filled(usize),
    /// T<d>: the visible set the tet mesh camera has finished, its views taking d frames each.
    Tet(usize),
    /// T<d>+8: the tet mesh camera's views of the poses `AHEAD` frames after each ends, the ones finished.
    TetAhead(usize),
    /// M<d>+8 (T3.4d): as T<d>+8, the visibility model's lists instead of the tet mesh camera's views; its objects by
    /// the faces it listed of them (the model's own measure, not the frames' pixels).
    ModelAhead(usize),
    /// M<d>+8+Z0 (T3.4d1): M<d>+8, then the nearest objects in the memory left.
    ModelThenNear(usize),
    /// M<d>+8+Z2 (T3.4d1): M<d>+8, then Z2's objects (the frustum's, less those the last frame's depth hid).
    ModelThenOcclusion(usize),
    /// M<d>+8+Z2+Z0 (T3.4d1): M<d>+8, then Z2's objects, then the nearest of the rest.
    ModelThenBoth(usize),
    /// M<d>+8+Z1+Z0 (T3.4d3): M<d>+8, then Z1's objects (the frustum's), then the nearest of the rest; Z1 is the best
    /// z-buffer policy past the buildings.
    ModelThenFrustum(usize),
}

impl Policy {
    /// The model's policies: with a file of the model's lists (`--model-sets`). Filled with a z-buffer policy's order
    /// at the query cadences of the stream gate (every 2 to 4 frames; K70, T3.4d1, T3.4d3), and the fills of Z2 and Z1
    /// every 8 frames, the cadence the query's time allows in the city of 25,600 blocks (T3.4d3; outside the gate).
    pub const MODEL: [Policy; 14] = [
        Policy::ModelAhead(1),
        Policy::ModelAhead(2),
        Policy::ModelAhead(4),
        Policy::ModelAhead(8),
        Policy::ModelThenNear(2),
        Policy::ModelThenNear(4),
        Policy::ModelThenOcclusion(2),
        Policy::ModelThenOcclusion(4),
        Policy::ModelThenBoth(2),
        Policy::ModelThenBoth(4),
        Policy::ModelThenBoth(8),
        Policy::ModelThenFrustum(2),
        Policy::ModelThenFrustum(4),
        Policy::ModelThenFrustum(8),
    ];

    pub const ALL: [Policy; 21] = [
        Policy::Near,
        Policy::Frustum,
        Policy::Occlusion,
        Policy::Feedback,
        Policy::Visible(0),
        Policy::Visible(1),
        Policy::Visible(2),
        Policy::Visible(4),
        Policy::Visible(8),
        Policy::Visible(16),
        Policy::Visible(32),
        Policy::Filled(0),
        Policy::Filled(8),
        Policy::Tet(1),
        Policy::Tet(2),
        Policy::Tet(4),
        Policy::Tet(8),
        Policy::TetAhead(1),
        Policy::TetAhead(2),
        Policy::TetAhead(4),
        Policy::TetAhead(8),
    ];

    pub fn name(self) -> String {
        match self {
            Policy::Near => "Z0".into(),
            Policy::Frustum => "Z1".into(),
            Policy::Occlusion => "Z2".into(),
            Policy::Feedback => "Z3".into(),
            Policy::Visible(k) => format!("V{k}"),
            Policy::Filled(k) => format!("V{k}+Z0"),
            Policy::Tet(d) => format!("T{d}"),
            Policy::TetAhead(d) => format!("T{d}+{AHEAD}"),
            Policy::ModelAhead(d) => format!("M{d}+{AHEAD}"),
            Policy::ModelThenNear(d) => format!("M{d}+{AHEAD}+Z0"),
            Policy::ModelThenOcclusion(d) => format!("M{d}+{AHEAD}+Z2"),
            Policy::ModelThenBoth(d) => format!("M{d}+{AHEAD}+Z2+Z0"),
            Policy::ModelThenFrustum(d) => format!("M{d}+{AHEAD}+Z1+Z0"),
        }
    }

    /// The query cadence d of a model policy (M<d>+8 and its fills).
    pub fn model_cadence(self) -> Option<usize> {
        match self {
            Policy::ModelAhead(d) | Policy::ModelThenNear(d) | Policy::ModelThenOcclusion(d) | Policy::ModelThenBoth(d) | Policy::ModelThenFrustum(d) => Some(d),
            _ => None,
        }
    }

    /// The policies a z-buffer allows.
    pub fn z_buffer(self) -> bool {
        matches!(self, Policy::Near | Policy::Frustum | Policy::Occlusion | Policy::Feedback)
    }
}

/// The pixel counts of a record's frames as text: a header bound to the record by its hash (`labels::fnv64` of the
/// file), then a line a frame, `frame <n> <count>` and (object, pixels) pairs by object.
pub fn pixels_text(record_hash: u64, frames: &[Vec<(u32, u32)>]) -> String {
    let mut s = format!("tetra-pixels {PIXELS_VERSION}\nrecord {record_hash:016x}\nsize {} {}\nframes {}\n", crate::paths::WIDTH, crate::paths::HEIGHT, frames.len());
    for (n, f) in frames.iter().enumerate() {
        let _ = write!(s, "frame {n} {}", f.len());
        for (o, p) in f {
            let _ = write!(s, " {o} {p}");
        }
        s.push('\n');
    }
    s
}

/// The visibility model's lists of a record's frames as text (T3.4d; `infer::model_sets`): a header bound to the record
/// by its hash, the export the lists are of, the poses the model was queried at (`known`, or `predicted <d>`: for
/// M<d>+8, `predicted_cameras`), then a line a frame, `frame <n> <count>` and (object, weight) pairs by object.
pub fn model_sets_text(record_hash: u64, export: &str, predicted: Option<usize>, frames: &[Vec<(u32, u32)>]) -> String {
    let poses = predicted.map_or("known".to_string(), |d| format!("predicted {d}"));
    let mut s = format!("tetra-model-sets 2\nrecord {record_hash:016x}\nexport {}\nposes {poses}\nframes {}\n", export.replace(char::is_whitespace, "_"), frames.len());
    for (n, pairs) in frames.iter().enumerate() {
        s.push_str(&format!("frame {n} {}", pairs.len()));
        for (o, f) in pairs {
            s.push_str(&format!(" {o} {f}"));
        }
        s.push('\n');
    }
    s
}

/// What `read_model_sets` gives: the d the poses were predicted for (none if known) and the pairs of each frame.
pub type ModelFile = (Option<usize>, Vec<Vec<(u32, u32)>>);

/// A file of `model_sets_text`, checked against the record.
pub fn read_model_sets(text: &str, record_hash: u64, frames: usize) -> Result<ModelFile, String> {
    let mut lines = text.lines();
    let mut line = |word: &str| -> Result<Vec<&str>, String> {
        let words: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
        if words[0] != word {
            return Err(format!("the model's file has no {word} line where it should"));
        }
        Ok(words[1..].to_vec())
    };
    if line("tetra-model-sets")? != ["2"] {
        return Err("the model's file is not of version 2".into());
    }
    if line("record")? != [format!("{record_hash:016x}")] {
        return Err("the model's file was made from another record".into());
    }
    line("export")?;
    let predicted = match line("poses")?.as_slice() {
        ["known"] => None,
        ["predicted", d] => Some(d.parse::<usize>().map_err(|_| format!("the poses' line: {d} is not a count"))?),
        _ => return Err("the poses' line is neither known nor predicted <d>".into()),
    };
    if line("frames")? != [frames.to_string()] {
        return Err("the model's file has another number of frames".into());
    }
    let mut out = Vec::with_capacity(frames);
    for n in 0..frames {
        let words = line("frame")?;
        let numbers: Vec<u32> = words.iter().map(|w| w.parse().map_err(|_| format!("frame {n}: {w} is not a count"))).collect::<Result<_, _>>()?;
        if numbers.len() < 2 || numbers[0] as usize != n || numbers.len() != 2 + 2 * numbers[1] as usize {
            return Err(format!("frame {n}: the line is not frame <n> <count> and its pairs"));
        }
        out.push(numbers[2..].as_chunks::<2>().0.iter().map(|&[o, f]| (o, f)).collect());
    }
    Ok((predicted, out))
}

/// The pixel counts of a pixel file, checked against the record it was counted from: its hash and its frames.
pub fn read_pixels(text: &str, record_hash: u64, frames: usize) -> Result<Vec<Vec<(u32, u32)>>, String> {
    let mut lines = text.lines();
    let mut line = |word: &str| -> Result<Vec<&str>, String> {
        let words: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
        if words[0] != word {
            return Err(format!("the pixel file has no {word} line where it should"));
        }
        Ok(words[1..].to_vec())
    };
    if line("tetra-pixels")? != [PIXELS_VERSION.to_string()] {
        return Err(format!("the pixel file is not of version {PIXELS_VERSION}"));
    }
    if line("record")? != [format!("{record_hash:016x}")] {
        return Err("the pixel file was counted from another record".into());
    }
    if line("size")? != [crate::paths::WIDTH.to_string(), crate::paths::HEIGHT.to_string()] {
        return Err("the pixel file's images are of another size".into());
    }
    if line("frames")? != [frames.to_string()] {
        return Err("the pixel file has another number of frames".into());
    }
    let mut out = Vec::with_capacity(frames);
    for n in 0..frames {
        let words = line("frame")?;
        let numbers: Vec<u32> = words.iter().map(|w| w.parse().map_err(|_| format!("frame {n}: {w} is not a count"))).collect::<Result<_, _>>()?;
        if numbers.len() < 2 || numbers[0] as usize != n || numbers.len() != 2 + 2 * numbers[1] as usize {
            return Err(format!("frame {n}: the line is not frame <n> <count> and its pairs"));
        }
        out.push(numbers[2..].as_chunks::<2>().0.iter().map(|&[o, p]| (o, p)).collect());
    }
    Ok(out)
}

/// What the simulation takes of a record's scene: each object's asset size (0 for the floor, which is always
/// resident) and its bounding box in grid units.
pub struct Scene {
    pub sizes: Vec<u64>,
    pub base: Vec<bool>,
    bounds: Vec<(Point, Point)>,
}

impl Scene {
    pub fn of(record: &Record) -> Scene {
        let base: Vec<bool> = record.objects.iter().map(|o| o.name == "floor" || o.name.starts_with("tile-")).collect();
        let sizes = record
            .objects
            .iter()
            .zip(&base)
            .map(|(o, &b)| {
                if b {
                    return 0;
                }
                // The asset's cost model, not the scene's geometry: the source triangles' area in the generator's units.
                let area: f64 = o
                    .triangles
                    .iter()
                    .map(|t| {
                        let [a, b, c] = t.map(|v| o.positions[v as usize]);
                        let (u, v) = ([0, 1, 2].map(|k| b[k] - a[k]), [0, 1, 2].map(|k| c[k] - a[k]));
                        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                        0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
                    })
                    .sum();
                ((area * BYTES_PER_AREA).ceil() as u64).max(1)
            })
            .collect();
        let bounds = record
            .objects
            .iter()
            .map(|o| {
                let mut lo = [i64::MAX; 3];
                let mut hi = [i64::MIN; 3];
                for (p, _) in &o.welded {
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                (lo, hi)
            })
            .collect();
        Scene { sizes, base, bounds }
    }

    /// The squared distance from a grid point to an object's bounding box, in grid units.
    fn distance2(&self, object: usize, eye: &Point) -> i128 {
        let (lo, hi) = &self.bounds[object];
        (0..3).map(|k| (lo[k] - eye[k]).max(eye[k] - hi[k]).max(0) as i128).map(|d| d * d).sum()
    }
}

/// What a frame gives the policies: the objects of its visible parts and those with pixels in the teacher's image
/// (by object, the floor left out), whether the frustum meets each object, and the objects by their distance.
pub struct Frame {
    pub visible: Vec<u32>,
    pub pixels: Vec<(u32, u32)>,
    pub inside: Vec<bool>,
    pub order: Vec<u32>,
    /// The objects the visibility model lists in this frame, with the faces it listed of each (T3.4d); empty without
    /// the model's file.
    pub predicted: Vec<(u32, u32)>,
}

impl Frame {
    fn of(record: &Record, scene: &Scene, n: usize, pixels: &[(u32, u32)], predicted: &[(u32, u32)]) -> Frame {
        let frame = &record.frames[n];
        let count = scene.sizes.len();
        let mut visible: Vec<u32> = frame.parts.iter().map(|p| p.object).filter(|&o| !scene.base[o as usize]).collect();
        visible.sort_unstable();
        visible.dedup();
        let pixels = pixels.iter().copied().filter(|&(o, p)| p > 0 && (o as usize) < count && !scene.base[o as usize]).collect();
        let frustum = frame.frustum.and_then(|c| Frustum::new(c).ok());
        let eye = frame.eye;
        let inside = (0..count)
            .map(|o| {
                let Some(f) = &frustum else { return false };
                if scene.base[o] {
                    return false;
                }
                let object = &record.objects[o];
                let d = |p: &Point| [0, 1, 2].map(|k| p[k] - eye[k]);
                object.welded.iter().any(|(p, _)| f.contains(&d(p))) || object.kept.iter().any(|(t, _, _)| f.meets(&eye, &t.map(|v| object.welded[v as usize].0)))
            })
            .collect();
        let mut keyed: Vec<(i128, u32)> = (0..count as u32).filter(|&o| !scene.base[o as usize]).map(|o| (scene.distance2(o as usize, &eye), o)).collect();
        keyed.sort_unstable();
        let predicted = predicted.iter().copied().filter(|&(o, _)| (o as usize) < count && !scene.base[o as usize]).collect();
        Frame { visible, pixels, inside, order: keyed.into_iter().map(|(_, o)| o).collect(), predicted }
    }

    /// The pixels of an object in this frame.
    fn pixels_of(&self, object: u32) -> u32 {
        self.pixels.binary_search_by_key(&object, |&(o, _)| o).map_or(0, |k| self.pixels[k].1)
    }
}

/// A policy's list of a frame: the objects in priority order and the running sum of their sizes.
struct Want {
    objects: Vec<u32>,
    sums: Vec<u64>,
}

impl Want {
    /// The list up to the first object whose sum passes `cap`.
    fn of(objects: impl Iterator<Item = u32>, sizes: &[u64], cap: u64) -> Want {
        let (mut list, mut sums, mut sum) = (Vec::new(), Vec::new(), 0u64);
        for o in objects {
            sum += sizes[o as usize];
            if sum > cap {
                break;
            }
            list.push(o);
            sums.push(sum);
        }
        Want { objects: list, sums }
    }

    /// The prefix that fits a budget.
    fn within(&self, budget: u64) -> &[u32] {
        &self.objects[..self.sums.partition_point(|&s| s <= budget)]
    }
}

/// The lists of a policy on a segment's frames, each cut at `cap` bytes.
fn wants(policy: Policy, frames: &[Frame], sizes: &[u64], cap: u64) -> Vec<Want> {
    let n = frames.len();
    let last = |t: usize| t.saturating_sub(1);
    let by_pixels = |f: &Frame| {
        let mut objects: Vec<(std::cmp::Reverse<u32>, u32)> = f.visible.iter().map(|&o| (std::cmp::Reverse(f.pixels_of(o)), o)).collect();
        objects.sort_unstable();
        objects.into_iter().map(|(_, o)| o)
    };
    // The objects visible in some frames (in order): the most pixels in them first (the pop-in at stake), then the
    // earliest seen, then by number.
    let union = |known: &mut dyn Iterator<Item = usize>| -> Vec<u32> {
        let mut seen: std::collections::BTreeMap<u32, (u64, usize)> = std::collections::BTreeMap::new();
        for (rank, u) in known.enumerate() {
            let g = &frames[u];
            for &o in &g.visible {
                seen.entry(o).or_insert((0, rank)).0 += g.pixels_of(o) as u64;
            }
        }
        let mut keyed: Vec<(std::cmp::Reverse<u64>, usize, u32)> = seen.into_iter().map(|(o, (px, u))| (std::cmp::Reverse(px), u, o)).collect();
        keyed.sort_unstable();
        keyed.into_iter().map(|(_, _, o)| o).collect()
    };
    // From frame t to k frames ahead.
    let ahead = |t: usize, k: usize| union(&mut (t..=(t + k).min(n - 1)));
    // The objects the model listed in some frames (in order): the most faces listed first, then the earliest, then by
    // number.
    let listed = |known: &[usize]| -> Vec<u32> {
        let mut seen: std::collections::BTreeMap<u32, (u64, usize)> = std::collections::BTreeMap::new();
        for (rank, &u) in known.iter().enumerate() {
            for &(o, faces) in &frames[u].predicted {
                seen.entry(o).or_insert((0, rank)).0 += faces as u64;
            }
        }
        let mut keyed: Vec<(std::cmp::Reverse<u64>, usize, u32)> = seen.into_iter().map(|(o, (f, u))| (std::cmp::Reverse(f), u, o)).collect();
        keyed.sort_unstable();
        keyed.into_iter().map(|(_, _, o)| o).collect()
    };
    (0..n)
        .map(|t| {
            let f = &frames[t];
            match policy {
                Policy::Near => Want::of(f.order.iter().copied(), sizes, cap),
                Policy::Frustum => Want::of(f.order.iter().copied().filter(|&o| f.inside[o as usize]), sizes, cap),
                Policy::Occlusion => {
                    let p = &frames[last(t)];
                    Want::of(f.order.iter().copied().filter(|&o| f.inside[o as usize] && !(p.inside[o as usize] && p.pixels_of(o) == 0)), sizes, cap)
                }
                Policy::Feedback => {
                    let mut objects: Vec<(std::cmp::Reverse<u32>, u32)> = frames[last(t)].pixels.iter().map(|&(o, p)| (std::cmp::Reverse(p), o)).collect();
                    objects.sort_unstable();
                    Want::of(objects.into_iter().map(|(_, o)| o), sizes, cap)
                }
                Policy::Visible(k) => Want::of(ahead(t, k).into_iter(), sizes, cap),
                Policy::Filled(k) => {
                    let first = ahead(t, k);
                    let mut listed = vec![false; sizes.len()];
                    first.iter().for_each(|&o| listed[o as usize] = true);
                    Want::of(first.into_iter().chain(f.order.iter().copied().filter(|&o| !listed[o as usize])), sizes, cap)
                }
                Policy::Tet(d) => Want::of(by_pixels(&frames[(d * (t / d)).saturating_sub(d)]), sizes, cap),
                Policy::TetAhead(d) => Want::of(union(&mut ahead_views(t, d, n).into_iter()).into_iter(), sizes, cap),
                Policy::ModelAhead(d) => Want::of(listed(&ahead_views(t, d, n)).into_iter(), sizes, cap),
                // The model's objects first; the memory left in Z0's order, in Z2's (the z-buffer's, at hand), or in
                // Z2's and then Z0's.
                Policy::ModelThenNear(d) | Policy::ModelThenOcclusion(d) | Policy::ModelThenBoth(d) | Policy::ModelThenFrustum(d) => {
                    let first = listed(&ahead_views(t, d, n));
                    let mut taken = vec![false; sizes.len()];
                    first.iter().for_each(|&o| taken[o as usize] = true);
                    let p = &frames[last(t)];
                    let z2 = |o: u32| f.inside[o as usize] && !(p.inside[o as usize] && p.pixels_of(o) == 0);
                    let rest: Vec<u32> = match policy {
                        Policy::ModelThenNear(_) => f.order.iter().copied().filter(|&o| !taken[o as usize]).collect(),
                        Policy::ModelThenOcclusion(_) => f.order.iter().copied().filter(|&o| !taken[o as usize] && z2(o)).collect(),
                        _ => {
                            let first = |o: u32| if matches!(policy, Policy::ModelThenBoth(_)) { z2(o) } else { f.inside[o as usize] };
                            let (near, far): (Vec<u32>, Vec<u32>) = f.order.iter().copied().filter(|&o| !taken[o as usize]).partition(|&o| first(o));
                            near.into_iter().chain(far).collect()
                        }
                    };
                    Want::of(first.into_iter().chain(rest), sizes, cap)
                }
            }
        })
        .collect()
}

/// The poses the tet mesh camera's finished views on a path known ahead are of at frame t (T<d>+8): the views start
/// every d frames (before the segment too, the camera resting on its first pose) and each is of the pose `AHEAD`
/// frames after it ends; the latest first, back to the first one of a pose before t. Poses past the ends are the ends.
fn ahead_views(t: usize, d: usize, n: usize) -> Vec<usize> {
    let (d, t) = (d as i64, t as i64);
    let latest = (t - d).div_euclid(d) * d;
    let mut poses = Vec::new();
    for j in 0..(AHEAD as i64 / d + 2) {
        let pose = (latest - j * d + d + AHEAD as i64).clamp(0, n as i64 - 1);
        if poses.last() != Some(&(pose as usize)) {
            poses.push(pose as usize);
        }
        if pose < t {
            break;
        }
    }
    poses
}

/// A frame's camera as the training arrays give it (`dataset::arrays`): the eye in display coordinates, the look and
/// up directions, the vertical angle in radians and the aspect.
pub type View = [f64; 11];

/// A predicted camera and its error against the path's pose: the eye's distance in the generator's units and the angle
/// between the looks in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Predicted {
    pub view: View,
    pub distance: f64,
    pub angle: f64,
}

/// The cameras the visibility model is queried at for M<d>+8 when the path is not known ahead (T3.4d4; the model's
/// camera is interactive, K71). The view of pose p starts d + `AHEAD` frames before it (`ahead_views`), at frame s, so p
/// is predicted from the poses s − 1 and s at a constant velocity of the eye and of the look's two angles. Frames
/// before the segment's first are the first (the camera rested there), so a pose its view started before the segment
/// on is the first. The loader still runs on the path's poses.
pub fn predicted_cameras(record: &Record, d: usize) -> Vec<Predicted> {
    use crate::camera::{display_of, look_of};
    let frames = &record.frames;
    let mut first = vec![0; frames.len()];
    for t in 1..frames.len() {
        first[t] = if frames[t].segment == frames[t - 1].segment { first[t - 1] } else { t };
    }
    // Display coordinates are the grid's over S, the grid the generator's times the map's scale.
    let units = tetra::grid::S as f64 / record.map.1;
    let angles = |l: &[f64; 3]| (l[0].atan2(-l[2]).to_degrees(), l[1].atan2(l[0].hypot(l[2])).to_degrees());
    (0..frames.len())
        .map(|p| {
            let s = p.saturating_sub(d + AHEAD).max(first[p]);
            let (a, b) = (&frames[s.saturating_sub(1).max(first[p])], &frames[s]);
            let span = (p - s) as f64;
            let (from, at) = (display_of(&a.eye), display_of(&b.eye));
            let eye = [0, 1, 2].map(|k| at[k] + span * (at[k] - from[k]));
            let ((yaw_a, pitch_a), (yaw_b, pitch_b)) = (angles(&a.look), angles(&b.look));
            let turn = (yaw_b - yaw_a + 540.0).rem_euclid(360.0) - 180.0;
            let (look, up) = look_of(yaw_b + span * turn, (pitch_b + span * (pitch_b - pitch_a)).clamp(-89.0, 89.0));
            let (truth, seen) = (display_of(&frames[p].eye), frames[p].look);
            let distance = (0..3).map(|k| (eye[k] - truth[k]).powi(2)).sum::<f64>().sqrt() * units;
            let length = (seen[0] * seen[0] + seen[1] * seen[1] + seen[2] * seen[2]).sqrt().max(1e-12);
            let angle = ((0..3).map(|k| look[k] * seen[k]).sum::<f64>() / length).clamp(-1.0, 1.0).acos().to_degrees();
            let view = [eye[0], eye[1], eye[2], look[0], look[1], look[2], up[0], up[1], up[2], b.angle, b.aspect];
            Predicted { view, distance, angle }
        })
        .collect()
}

/// A run's parameters: the memory budget in bytes, the channel's bytes a frame and the frames a load waits after its
/// bytes have passed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub budget: u64,
    pub bandwidth: f64,
    pub latency: usize,
}

/// The measures of a run (the module's comment); bytes, pixels and frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    pub popin: u64,
    pub pixels: u64,
    pub popin_frames: u32,
    pub events: u32,
    pub event_frames: u64,
    pub longest: u32,
    pub resident: f64,
    pub peak: u64,
    pub loaded: u64,
    pub wasted: u64,
    pub loads: u32,
}

impl Outcome {
    /// The pop-in area's share of the visible pixels.
    pub fn share(&self) -> f64 {
        if self.pixels == 0 { 0.0 } else { self.popin as f64 / self.pixels as f64 }
    }
}

/// The loader of a run: the residents, the loads in flight (in the order they land), the frame each object was last
/// wanted in with the residents by that frame (entries go stale as it changes), and the bytes held: resident and in
/// flight, and resident alone.
struct Loader<'a> {
    sizes: &'a [u64],
    resident: Vec<bool>,
    flight: Vec<bool>,
    last: Vec<usize>,
    buckets: Vec<Vec<u32>>,
    oldest: usize,
    used: u64,
    held: u64,
    queue: VecDeque<(usize, u32)>,
}

impl Loader<'_> {
    /// The loads usable in frame t become resident.
    fn land(&mut self, t: usize) {
        while self.queue.front().is_some_and(|&(at, _)| at <= t) {
            let Some((_, o)) = self.queue.pop_front() else { break };
            let i = o as usize;
            self.flight[i] = false;
            self.resident[i] = true;
            self.held += self.sizes[i];
            self.buckets[self.last[i]].push(o);
            self.oldest = self.oldest.min(self.last[i]);
        }
    }

    /// Evicts the resident wanted longest ago before frame t (the least wanted of its frame); false if every resident
    /// is wanted in t.
    fn evict(&mut self, t: usize) -> bool {
        while self.oldest < t {
            while let Some(e) = self.buckets[self.oldest].pop() {
                let i = e as usize;
                if self.resident[i] && self.last[i] == self.oldest {
                    self.resident[i] = false;
                    self.used -= self.sizes[i];
                    self.held -= self.sizes[i];
                    return true;
                }
            }
            self.oldest += 1;
        }
        false
    }
}

/// A run of a policy's lists over a segment's frames.
fn run(wants: &[Want], frames: &[Frame], sizes: &[u64], seen: &[bool], p: Params) -> Outcome {
    let (n, count) = (frames.len(), sizes.len());
    let mut out = Outcome::default();
    let mut l = Loader {
        sizes,
        resident: vec![false; count],
        flight: vec![false; count],
        last: vec![0; count],
        buckets: vec![Vec::new(); n],
        oldest: 0,
        used: 0,
        held: 0,
        queue: VecDeque::new(),
    };
    for &o in wants[0].within(p.budget) {
        l.resident[o as usize] = true;
        l.used += sizes[o as usize];
        l.held += sizes[o as usize];
        l.buckets[0].push(o);
    }
    let mut clock = 0.0f64;
    let mut popping: Vec<(u32, usize)> = Vec::new();
    let close = |out: &mut Outcome, frames: usize| {
        out.event_frames += frames as u64;
        out.longest = out.longest.max(frames as u32);
    };
    for t in 0..n {
        l.land(t);
        let want = wants[t].within(p.budget);
        for &o in want {
            l.last[o as usize] = t;
            if l.resident[o as usize] {
                l.buckets[t].push(o);
            }
        }
        clock = clock.max(t as f64);
        'issue: for &o in want {
            let i = o as usize;
            if l.resident[i] || l.flight[i] {
                continue;
            }
            if clock >= (t + 1) as f64 {
                break;
            }
            let s = sizes[i];
            while p.budget - l.used < s {
                if !l.evict(t) {
                    break 'issue;
                }
            }
            l.used += s;
            l.flight[i] = true;
            clock += s as f64 / p.bandwidth;
            l.queue.push_back(((clock.ceil() as usize).saturating_sub(1).max(t) + p.latency, o));
            out.loaded += s;
            out.loads += 1;
            if !seen[i] {
                out.wasted += s;
            }
        }
        l.land(t);
        out.peak = out.peak.max(l.used);
        out.resident += l.held as f64;
        // The pop-in of the frame, and its events: the popping objects (by object) against the last frame's.
        let mut now: Vec<(u32, usize)> = Vec::new();
        let mut area = 0u64;
        for &(o, px) in &frames[t].pixels {
            out.pixels += px as u64;
            if !l.resident[o as usize] {
                area += px as u64;
                let since = match popping.binary_search_by_key(&o, |&(q, _)| q) {
                    Ok(k) => popping[k].1,
                    Err(_) => {
                        out.events += 1;
                        t
                    }
                };
                now.push((o, since));
            }
        }
        for &(o, since) in &popping {
            if now.binary_search_by_key(&o, |&(q, _)| q).is_err() {
                close(&mut out, t - since);
            }
        }
        popping = now;
        out.popin += area;
        out.popin_frames += (area > 0) as u32;
    }
    for &(_, since) in &popping {
        close(&mut out, n - since);
    }
    out.resident /= n.max(1) as f64;
    out
}

/// The work of `items` spread over `threads` threads, the results in the items' order whatever the threads.
fn spread<T: Sync, R: Send>(items: Vec<T>, threads: usize, work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<R>>> = Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..threads.max(1).min(items.len().max(1)) {
            s.spawn(|| {
                loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(k) else { break };
                    let r = work(item);
                    results.lock().unwrap_or_else(|e| e.into_inner())[k] = Some(r);
                }
            });
        }
    });
    results.into_inner().unwrap_or_else(|e| e.into_inner()).into_iter().map(|r| r.expect("every item is done")).collect()
}

/// A segment of the record: its name, its frames' range and the bytes of its largest visible set.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub name: String,
    pub frames: std::ops::Range<usize>,
    pub largest: u64,
    /// The pixels of objects with no visible part in their frame (the teacher's image and the record disagree), and
    /// the visible pixels, summed over the frames.
    pub unparted: u64,
    pub pixels: u64,
}

/// A run's row: its segment, policy and parameters (the budget as a multiple of the largest visible set, the bandwidth
/// as the frames it takes to load that set), and its outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub segment: usize,
    pub policy: Policy,
    pub budget: f64,
    pub bandwidth: u32,
    pub latency: usize,
    pub outcome: Outcome,
}

/// The segments of a record (consecutive frames of a name) and every run on each: the policies, budgets, bandwidths
/// and latencies given, on `threads` threads.
pub fn simulate(record: &Record, pixels: &[Vec<(u32, u32)>], policies: &[Policy], budgets: &[f64], bandwidths: &[u32], latencies: &[usize], threads: usize) -> (Vec<Segment>, Vec<Row>) {
    simulate_with(record, pixels, &[], policies, budgets, bandwidths, latencies, threads)
}

/// `simulate` with the visibility model's lists by frame (`read_model_sets`; empty without them).
#[allow(clippy::too_many_arguments)]
pub fn simulate_with(record: &Record, pixels: &[Vec<(u32, u32)>], predicted: &[Vec<(u32, u32)>], policies: &[Policy], budgets: &[f64], bandwidths: &[u32], latencies: &[usize], threads: usize) -> (Vec<Segment>, Vec<Row>) {
    let scene = Scene::of(record);
    let mut segments: Vec<Segment> = Vec::new();
    for (n, f) in record.frames.iter().enumerate() {
        match segments.last_mut() {
            Some(s) if s.name == f.segment => s.frames.end = n + 1,
            _ => segments.push(Segment { name: f.segment.clone(), frames: n..n + 1, largest: 0, unparted: 0, pixels: 0 }),
        }
    }
    let mut rows = Vec::new();
    for (k, segment) in segments.iter_mut().enumerate() {
        let frames: Vec<Frame> = spread(segment.frames.clone().collect(), threads, |&n| Frame::of(record, &scene, n, &pixels[n], predicted.get(n).map_or(&[], Vec::as_slice)));
        segment.largest = frames.iter().map(|f| f.visible.iter().map(|&o| scene.sizes[o as usize]).sum::<u64>()).max().unwrap_or(0);
        for f in &frames {
            for &(o, p) in &f.pixels {
                segment.pixels += p as u64;
                if f.visible.binary_search(&o).is_err() {
                    segment.unparted += p as u64;
                }
            }
        }
        if segment.largest == 0 {
            continue;
        }
        let mut seen = vec![false; scene.sizes.len()];
        for f in &frames {
            f.visible.iter().chain(f.pixels.iter().map(|(o, _)| o)).for_each(|&o| seen[o as usize] = true);
        }
        let cap = (budgets.iter().copied().fold(0.0, f64::max) * segment.largest as f64).round() as u64;
        let lists: Vec<Vec<Want>> = spread(policies.to_vec(), threads, |&p| wants(p, &frames, &scene.sizes, cap));
        let mut jobs = Vec::new();
        for (q, &policy) in policies.iter().enumerate() {
            for &budget in budgets {
                for &bandwidth in bandwidths {
                    for &latency in latencies {
                        jobs.push((q, policy, budget, bandwidth, latency));
                    }
                }
            }
        }
        let largest = segment.largest;
        rows.extend(spread(jobs, threads, |&(q, policy, budget, bandwidth, latency)| {
            let p = Params { budget: (budget * largest as f64).round() as u64, bandwidth: largest as f64 / bandwidth as f64, latency };
            Row { segment: k, policy, budget, bandwidth, latency, outcome: run(&lists[q], &frames, &scene.sizes, &seen, p) }
        }));
    }
    (segments, rows)
}

/// The rows as tab separated values, a header first.
pub fn rows_text(record: &Record, segments: &[Segment], rows: &[Row]) -> String {
    let mut s = String::from(
        "scene\tpath\tsegment\tframes\tlargest_bytes\tpolicy\tbudget_x\tbandwidth_frames\tlatency\tpopin_px\tvisible_px\tpopin_share\tpopin_frames\tevents\tevent_frames\tlongest\tresident_mean\tpeak\tloaded\twasted\tloads\n",
    );
    for r in rows {
        let g = &segments[r.segment];
        let o = &r.outcome;
        let _ = writeln!(
            s,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.6}\t{}\t{}\t{}\t{}\t{:.0}\t{}\t{}\t{}\t{}",
            record.scene.join("-"),
            record.path,
            g.name,
            g.frames.len(),
            g.largest,
            r.policy.name(),
            r.budget,
            r.bandwidth,
            r.latency,
            o.popin,
            o.pixels,
            o.share(),
            o.popin_frames,
            o.events,
            o.event_frames,
            o.longest,
            o.resident,
            o.peak,
            o.loaded,
            o.wasted,
            o.loads
        );
    }
    s
}

/// The share of the visible pixels a policy may pop in and still count as without pop-in in the memory table.
pub const CLEAN: f64 = 0.001;

/// The reduction of a pop-in against the best z-buffer policy's, as a word: none when that is zero.
fn cut(z: u64, v: u64) -> String {
    if z == 0 {
        return "-".into();
    }
    let r = 100.0 * (1.0 - v as f64 / z as f64);
    if r < -999.0 { "<-999".into() } else { format!("{r:.0}") }
}

/// The report (docs/mimari/akis-ve-pop-in.md "3."): the segments; at one bandwidth and latency, each policy's pop-in
/// share by budget, the reduction of the others' pop-in against the best z-buffer policy's at the same budget, and the
/// smallest budget at which each policy's share is at most `CLEAN`; at every bandwidth and latency, the reductions of
/// V0, V8, V0+Z0 and V8+Z0.
pub fn print_report(file: &str, record: &Record, segments: &[Segment], rows: &[Row], bandwidth: u32, latency: usize) {
    let scene = Scene::of(record);
    let total: u64 = scene.sizes.iter().sum();
    println!("record | scene | path | frames | objects | asset bytes   (an asset {BYTES_PER_AREA} bytes a unit of area; the floor always resident)");
    println!("{file} | {} | {} | {} | {} | {total}", record.scene.join(" "), record.path, record.frames.len(), record.objects.len());
    println!("segment | frames | largest visible set: bytes | share of the assets | visible pixels | pixels without a part");
    for s in segments {
        println!("{} | {} | {} | {:.3}% | {} | {}", s.name, s.frames.len(), s.largest, 100.0 * s.largest as f64 / total.max(1) as f64, s.pixels, s.unparted);
    }
    let mut index = std::collections::BTreeMap::new();
    for r in rows {
        index.insert((r.segment, r.policy.name(), r.budget.to_bits(), r.bandwidth, r.latency), r.outcome);
    }
    let find = |k: usize, p: Policy, b: f64, w: u32, l: usize| index.get(&(k, p.name(), b.to_bits(), w, l)).copied();
    let sorted = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.dedup();
        v
    };
    let budgets = sorted(rows.iter().map(|r| r.budget).collect());
    let policies: Vec<Policy> = Policy::ALL.iter().chain(&Policy::MODEL).copied().filter(|p| rows.iter().any(|r| r.policy == *p)).collect();
    // The best z-buffer policy of a segment at a budget, bandwidth and latency: its pop-in and name.
    let best = |k: usize, b: f64, w: u32, l: usize| policies.iter().filter(|p| p.z_buffer()).filter_map(|&p| find(k, p, b, w, l).map(|o| (o.popin, p.name()))).min();
    let heads = budgets.iter().map(|b| format!("{b}x")).collect::<Vec<_>>().join(" | ");
    println!("pop-in share of the visible pixels (%) by budget (x the largest visible set); the bandwidth loads that set in {bandwidth} frames, latency {latency} frames");
    for (k, s) in segments.iter().enumerate() {
        println!("{} | policy | {heads}", s.name);
        for &p in &policies {
            let cells: Vec<String> = budgets.iter().map(|&b| find(k, p, b, bandwidth, latency).map_or("-".into(), |o| format!("{:.3}", 100.0 * o.share()))).collect();
            println!("{} | {} | {}", s.name, p.name(), cells.join(" | "));
        }
    }
    println!("reduction of the pop-in against the best z-buffer policy at the same budget (%); bandwidth {bandwidth}, latency {latency}");
    for (k, s) in segments.iter().enumerate() {
        println!("{} | policy | {heads}", s.name);
        let cells: Vec<String> = budgets.iter().map(|&b| best(k, b, bandwidth, latency).map_or("-".into(), |(_, name)| name)).collect();
        println!("{} | best z-buffer | {}", s.name, cells.join(" | "));
        for &p in policies.iter().filter(|p| !p.z_buffer()) {
            let cells: Vec<String> = budgets.iter().map(|&b| match (best(k, b, bandwidth, latency), find(k, p, b, bandwidth, latency)) {
                (Some((z, _)), Some(o)) => cut(z, o.popin),
                _ => "-".into(),
            }).collect();
            println!("{} | {} | {}", s.name, p.name(), cells.join(" | "));
        }
    }
    println!("the smallest budget (x the largest visible set) with a pop-in share of at most {}%, - if none; bandwidth {bandwidth}, latency {latency}", 100.0 * CLEAN);
    println!("segment | {}", policies.iter().map(|p| p.name()).collect::<Vec<_>>().join(" | "));
    for (k, s) in segments.iter().enumerate() {
        let cells: Vec<String> = policies
            .iter()
            .map(|&p| budgets.iter().find(|&&b| find(k, p, b, bandwidth, latency).is_some_and(|o| o.share() <= CLEAN)).map_or("-".into(), |b| format!("{b}x")))
            .collect();
        println!("{} | {}", s.name, cells.join(" | "));
    }
    let widths = sorted(rows.iter().map(|r| r.bandwidth as f64).collect());
    let lats = sorted(rows.iter().map(|r| r.latency as f64).collect());
    let shown = [Policy::Visible(0), Policy::Visible(8), Policy::Filled(0), Policy::Filled(8)];
    println!("reduction against the best z-buffer policy at every bandwidth and latency (%): {} by budget", shown.map(|p| p.name()).join(" / "));
    println!("segment | bandwidth | latency | {heads}");
    for (k, s) in segments.iter().enumerate() {
        for &w in &widths {
            for &l in &lats {
                let (w, l) = (w as u32, l as usize);
                let cells: Vec<String> = budgets
                    .iter()
                    .map(|&b| {
                        let Some((z, _)) = best(k, b, w, l) else { return "-".into() };
                        shown.map(|p| find(k, p, b, w, l).map_or("-".into(), |o| cut(z, o.popin))).join("/")
                    })
                    .collect();
                println!("{} | {w} | {l} | {}", s.name, cells.join(" | "));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(visible: &[u32], pixels: &[(u32, u32)], count: usize) -> Frame {
        Frame { visible: visible.to_vec(), pixels: pixels.to_vec(), inside: vec![true; count], order: (0..count as u32).collect(), predicted: Vec::new() }
    }

    #[test]
    fn a_policy_that_knows_ahead_loads_before_the_object_shows() {
        // Three objects of a byte each; object 2 shows from frame 3 on. The channel passes one byte a frame and a load
        // waits two frames after it.
        let sizes = [1, 1, 1];
        let frames: Vec<Frame> = (0..8).map(|t| if t < 3 { frame(&[0], &[(0, 10)], 3) } else { frame(&[0, 2], &[(0, 10), (2, 5)], 3) }).collect();
        let seen = [true, false, true];
        let p = Params { budget: 2, bandwidth: 1.0, latency: 2 };
        let go = |policy| run(&wants(policy, &frames, &sizes, 2), &frames, &sizes, &seen, p);
        // V0 asks in frame 3; the byte passes in it, the load is usable in frame 5: frames 3 and 4 pop in.
        let v0 = go(Policy::Visible(0));
        assert_eq!((v0.popin, v0.events, v0.event_frames, v0.loaded, v0.wasted), (10, 1, 2, 1, 0));
        // V4 asks in frame 0 (object 2 is visible in frame 3, within four frames): no pop-in.
        let v4 = go(Policy::Visible(4));
        assert_eq!((v4.popin, v4.events), (0, 0));
        // Z1 holds the two nearest objects, 0 and 1: object 2 never comes, and 1 holds its memory for nothing.
        let z1 = go(Policy::Frustum);
        assert_eq!((z1.popin, z1.events, z1.longest, z1.popin_frames), (25, 1, 5, 5));
        assert_eq!(z1.pixels, 3 * 10 + 5 * 15);
        // The same input, the same outcome.
        assert_eq!(go(Policy::Frustum), z1);
    }

    #[test]
    fn the_residents_wanted_longest_ago_are_evicted_first() {
        // A budget of two objects; the camera sees 0 and 1, then 2 and 1, then 0 and 1 again. V0 evicts 0 for 2.
        let sizes = [1, 1, 1];
        let seen = [true; 3];
        let frames = vec![frame(&[0, 1], &[(0, 1), (1, 1)], 3), frame(&[1, 2], &[(1, 1), (2, 1)], 3), frame(&[0, 1], &[(0, 1), (1, 1)], 3)];
        let p = Params { budget: 2, bandwidth: 10.0, latency: 0 };
        let v0 = run(&wants(Policy::Visible(0), &frames, &sizes, 2), &frames, &sizes, &seen, p);
        assert_eq!((v0.popin, v0.loads, v0.peak), (0, 2, 2));
        // With a latency of one frame each load shows a frame late.
        let late = run(&wants(Policy::Visible(0), &frames, &sizes, 2), &frames, &sizes, &seen, Params { latency: 1, ..p });
        assert_eq!((late.popin, late.events, late.loads), (2, 2, 2));
    }

    #[test]
    fn the_tet_camera_knows_the_pose_its_last_finished_view_started_on() {
        let frames: Vec<Frame> = (0..7u32).map(|t| frame(&[t], &[(t, 1)], 7)).collect();
        let sizes = [1; 7];
        let lists = wants(Policy::Tet(2), &frames, &sizes, 10);
        let knows: Vec<u32> = lists.iter().map(|w| w.objects[0]).collect();
        // Views start on poses 0, 2, 4 ... and end two frames later; before the first ends the camera rested on pose 0.
        assert_eq!(knows, [0, 0, 0, 0, 2, 2, 4]);
    }

    #[test]
    fn the_tet_camera_on_a_path_known_ahead_knows_a_pose_every_view() {
        // Views of two frames: at frame 10 the last finished started on 8 and is of pose 8 + 2 + 8; the ones before are
        // two frames earlier each, down to pose 8, the first before frame 10.
        assert_eq!(ahead_views(10, 2, 40), [18, 16, 14, 12, 10, 8]);
        // Near the ends the poses are the ends; before any view of the segment ends, the camera rested on pose 0.
        assert_eq!(ahead_views(35, 4, 40), [39, 36, 32]);
        assert_eq!(ahead_views(0, 8, 40), [8, 0]);
    }

    #[test]
    fn the_model_file_reads_back_and_is_bound_to_its_record() {
        let sets = vec![vec![(3, 2), (7, 11)], vec![], vec![(1, 1)]];
        let text = model_sets_text(0xabc, "an export", None, &sets);
        assert_eq!(read_model_sets(&text, 0xabc, 3), Ok((None, sets.clone())));
        assert!(read_model_sets(&text, 0xabd, 3).is_err(), "another record");
        assert!(read_model_sets(&text, 0xabc, 4).is_err(), "other frames");
        let text = model_sets_text(0xabc, "an export", Some(2), &sets);
        assert_eq!(read_model_sets(&text, 0xabc, 3), Ok((Some(2), sets)));
    }

    #[test]
    fn a_pose_is_predicted_from_the_two_known_when_its_view_starts() {
        use crate::camera::{display_of, look_of};
        // A segment of 30 frames: the eye moves s grid steps on x a frame (with the map's scale s, a unit of the
        // generator's) and turns 3 degrees a frame from frame 12 on; a second segment starts at frame 30.
        let s = tetra::grid::S / 1000;
        let pose = |segment: &str, x: i64, yaw: f64| {
            let (look, up) = look_of(yaw, 0.0);
            crate::labels::FrameRecord { segment: segment.into(), eye: [x * s, 0, 0], look, up, angle: 1.0, aspect: 1.5, frustum: None, failed: None, parts: vec![], unknown: vec![] }
        };
        let mut frames: Vec<_> = (0..30).map(|t| pose("a", t, 3.0 * (t.max(12) - 12) as f64)).collect();
        frames.extend((0..5).map(|t| pose("b", 100 + t, 0.0)));
        let record = Record { version: 2, scene: Default::default(), concave: 0, cells: false, steps: 0, digest: 0, map: ([0.0; 3], s as f64), objects: vec![], path: "p".into(), frames };
        let cameras = predicted_cameras(&record, 2);
        // Pose 25's view started at frame 15 (2 + 8 frames before): the eye on the line, the turn kept.
        let c = cameras[25];
        assert!((c.view[0] - display_of(&[25 * s, 0, 0])[0]).abs() < 1e-12 && c.distance < 1e-9, "{c:?}");
        assert!(c.angle < 1e-5 && (c.view[9], c.view[10]) == (1.0, 1.5), "{c:?}");
        // Pose 20's view started at frame 10, before the turn: the look is predicted still, 24 degrees off.
        assert!((cameras[20].angle - 24.0).abs() < 1e-9 && cameras[20].distance < 1e-9, "{:?}", cameras[20]);
        // Pose 5's view started before the segment: the camera rested on its first pose, 5 units behind.
        assert!((cameras[5].view[0] - display_of(&[0, 0, 0])[0]).abs() < 1e-12 && (cameras[5].distance - 5.0).abs() < 1e-9);
        // The second segment does not see the first.
        assert!((cameras[33].distance - 3.0).abs() < 1e-9, "{:?}", cameras[33]);
    }

    #[test]
    fn the_model_policy_loads_what_the_model_lists_ahead() {
        // Three frames, the model listing object 1 at frame 2 only: M1+8 knows it from the first frame on (each view of
        // the pose eight frames ahead, clamped to the last frame), with the faces listed as its weight.
        let frames: Vec<Frame> = (0..3).map(|t| Frame { predicted: if t == 2 { vec![(1, 4)] } else { vec![] }, ..frame(&[], &[], 2) }).collect();
        let lists = wants(Policy::ModelAhead(1), &frames, &[5, 5], 10);
        assert!(lists.iter().all(|w| w.objects == [1]), "{:?}", lists.iter().map(|w| w.objects.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn the_model_policies_fill_the_memory_left_with_a_z_buffer_policy() {
        // Five objects by distance 0..4, all in the frustum; the model lists object 3. The last frame showed objects 0, 2
        // and 4 and hid object 1 (in the frustum without pixels): Z2 leaves object 1 out. M+Z0 fills by distance, M+Z2
        // with Z2's, M+Z2+Z0 with Z2's and then the rest by distance (T3.4d1).
        let frames: Vec<Frame> = (0..2).map(|_| Frame { predicted: vec![(3, 1)], ..frame(&[0, 2, 4], &[(0, 9), (2, 5), (4, 1)], 5) }).collect();
        let order = |policy| wants(policy, &frames, &[1; 5], 5)[1].objects.clone();
        assert_eq!(order(Policy::ModelThenNear(1)), [3, 0, 1, 2, 4]);
        assert_eq!(order(Policy::ModelThenOcclusion(1)), [3, 0, 2, 4]);
        assert_eq!(order(Policy::ModelThenBoth(1)), [3, 0, 2, 4, 1]);
        // M+Z1+Z0 keeps the frustum's objects first, the hidden one too; object 4 outside the frustum comes last.
        let mut outside = frames;
        outside.iter_mut().for_each(|f| f.inside[4] = false);
        assert_eq!(wants(Policy::ModelThenFrustum(1), &outside, &[1; 5], 5)[1].objects, [3, 0, 1, 2, 4]);
        assert_eq!(wants(Policy::ModelThenBoth(1), &outside, &[1; 5], 5)[1].objects, [3, 0, 2, 1, 4]);
    }

    #[test]
    fn the_pixel_file_reads_back_and_is_bound_to_its_record() {
        let frames = vec![vec![(1, 20), (4, 3)], vec![]];
        let text = pixels_text(0xabc, &frames);
        assert_eq!(read_pixels(&text, 0xabc, 2), Ok(frames));
        assert!(read_pixels(&text, 0xabd, 2).is_err());
        assert!(read_pixels(&text, 0xabc, 3).is_err());
    }
}
