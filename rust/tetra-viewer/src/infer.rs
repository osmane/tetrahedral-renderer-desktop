//! The visibility model run on the GPU (T3.4c; K72, K75; docs/mimari/model.md "3."): the weights the training tool
//! exports (`tools/train/visibility.py --export`) in WGSL compute shaders written by hand on wgpu, no library. A query
//! is a view of a scene: the faces turned towards the eye that reach the frustum are the candidates (with the model's
//! filter, also those turned away: all of them, K80, or those of open objects, K96), each with the training tool's
//! features; the set transformer scores them; the list is the candidates at or above a threshold (path
//! A). A query is one compute pass of thirteen dispatches for a model of three layers: a thread a face for the
//! features, one workgroup that keeps the candidates in the order of their faces, then a workgroup a block of 16
//! candidates (a thread an output of each, the rows in shared memory, each weight read once for the 16 from a
//! transposed copy, so that neighbouring threads read neighbouring weights; for the attention, the keys in tiles). A
//! model without attention (T3.4g1) has two feed-forward blocks a layer in place of the attention's three dispatches,
//! each candidate alone. A model whose attention is local (K88, T3.4g5; the face model's K90, T3.4h) has more
//! dispatches after the embedding: the keys of the candidates' box centres on the screen (a Morton curve), their order
//! (a stable radix sort) and the boxes in that order with each tile's union; its attention runs over the order and
//! skips the tiles whose union box meets none of the block's. The candidates' count
//! steers the later dispatches on the GPU (indirect), so nothing comes back to the CPU unless it is read. The
//! arithmetic is f32 and every sum runs in a fixed order, the reductions in a fixed tree: the same scene, camera and
//! weights give the same scores.
//!
//! The stream's model (T3.4f; docs/mimari/akis-modeli.md "8.") has objects for candidates: a thread an object for the
//! features (its faces, then its triangles, both in a row), the same compaction and layers, and a head of two outputs,
//! the chance that the object is seen and its standardized log visible area.
//!
//! `parity_report` (`--infer`) queries the test views the training tool exported, compares the candidates, features,
//! scores and lists with PyTorch's and times the queries.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use bytemuck::{Pod, Zeroable};

use crate::gpu::{Backend, block_on};

/// The model's sizes (`tools/train/visibility.py`, `Model`): the features of a candidate, the width, the heads and the
/// hidden width of the feed-forward parts. The layers are those the weights have.
pub const FEATURES: usize = 18;
/// The features of an object candidate of the stream's model (`objects_of`).
pub const OBJECT_FEATURES: usize = 14;
/// Where a candidate's box on the screen (u0, u1, v0, v1) is among its features: a face's and an object's
/// (`tools/train/visibility.py`, `FACE_BOX`, `OBJECT_BOX`). A local attention reads it (K88, K90).
pub const FACE_BOX: usize = 9;
pub const OBJECT_BOX: usize = 6;
pub const WIDTH: usize = 64;
pub const HEADS: usize = 4;
pub const HIDDEN: usize = 128;

/// A numpy array read from a file (`.npy` 1.0 or 2.0, little-endian, C order): its type, shape and bytes.
pub struct Npy {
    pub descr: String,
    pub shape: Vec<usize>,
    pub bytes: Vec<u8>,
}

pub fn read_npy(path: &Path) -> Result<Npy, String> {
    let all = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_npy(&all).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse_npy(all: &[u8]) -> Result<Npy, String> {
    if all.len() < 10 || &all[..6] != b"\x93NUMPY" {
        return Err("not a numpy file".into());
    }
    let (len, start) = match all[6] {
        1 => (u16::from_le_bytes([all[8], all[9]]) as usize, 10),
        2 | 3 if all.len() >= 12 => (u32::from_le_bytes([all[8], all[9], all[10], all[11]]) as usize, 12),
        v => return Err(format!("numpy format {v}")),
    };
    let header = all.get(start..start + len).and_then(|h| std::str::from_utf8(h).ok()).ok_or("the header is short or not text")?;
    let field = |key: &str| header.find(&format!("'{key}':")).map(|at| header[at + key.len() + 3..].trim_start());
    let descr = field("descr").and_then(|s| s.strip_prefix('\'')).and_then(|s| s.split('\'').next()).ok_or("no type")?.to_string();
    if field("fortran_order").is_some_and(|s| s.starts_with("True")) {
        return Err("Fortran order".into());
    }
    let dims = field("shape").and_then(|s| s.strip_prefix('(')).and_then(|s| s.split(')').next()).ok_or("no shape")?;
    let shape = dims.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| s.parse::<usize>().map_err(|_| format!("the shape ({dims})"))).collect::<Result<Vec<_>, _>>()?;
    let size = match descr.as_str() {
        "<f4" | "<i4" | "<u4" => 4,
        "<f8" | "<i8" => 8,
        "|u1" | "|i1" => 1,
        other => return Err(format!("the type {other}")),
    };
    let bytes = all[start + len..].to_vec();
    if bytes.len() != size * shape.iter().product::<usize>() {
        return Err("the data's length is not the shape's".into());
    }
    Ok(Npy { descr, shape, bytes })
}

impl Npy {
    fn values<T, const N: usize>(&self, descr: &str, from: fn([u8; N]) -> T) -> Result<Vec<T>, String> {
        if self.descr != descr {
            return Err(format!("{} where {descr} is wanted", self.descr));
        }
        Ok(self.bytes.as_chunks::<N>().0.iter().map(|b| from(*b)).collect())
    }

    pub fn f32s(&self) -> Result<Vec<f32>, String> {
        self.values("<f4", f32::from_le_bytes)
    }

    pub fn i32s(&self) -> Result<Vec<i32>, String> {
        self.values("<i4", i32::from_le_bytes)
    }

    pub fn i64s(&self) -> Result<Vec<i64>, String> {
        self.values("<i8", i64::from_le_bytes)
    }

    pub fn u8s(&self) -> Result<Vec<u8>, String> {
        self.values("|u1", u8::from_le_bytes)
    }
}

fn npy_in(dir: &Path, name: &str) -> Result<Npy, String> {
    read_npy(&dir.join(format!("{name}.npy")))
}

/// The weights of an exported model: one flat array, each tensor's name, shape and offset in it, whether its
/// candidates are two-sided faces, the faces of the open-limited filter or objects (`candidates.txt`: front,
/// two-sided, open or objects; front if the file is missing), each tier's threshold (`thresholds.txt`: the tier
/// as `mean/worst`, the threshold), and how the GPU keeps the weights (`precision.txt`: `f32`, or `half-weights`
/// for FP16; f32 if the file is missing).
pub struct Weights {
    pub values: Vec<f32>,
    tensors: Vec<(String, Vec<usize>, usize)>,
    pub two_sided: bool,
    /// The open-limited filter (T3.4j, K96): a face turned away from the eye is a candidate only if its object is
    /// open (`SceneFaces`' flag, the core's word). To an eye outside the objects a closed surface shows no face from
    /// behind.
    pub open: bool,
    pub objects: bool,
    /// A model whose attention is local (K88, K90; the tensor `local_attention`): a candidate attends to those whose
    /// boxes on the screen meet its; by more than `margin` on both axes if the model has one (K93; the tensor
    /// `local_margin`), else with a positive area.
    pub local: bool,
    pub margin: Option<f32>,
    pub thresholds: Vec<(String, f32)>,
    /// The learned weights kept as FP16 on the GPU and widened to f32 as a shader reads them; the arithmetic stays
    /// f32, and so do the feature scales (`mean`, `std`) and the local attention's margin (T3.4k1, K94).
    pub half: bool,
}

/// Where the shaders find each tensor of the model in the flat array of the weights.
struct Offsets {
    mean: usize,
    std: usize,
    embed: [usize; 4],
    /// The encoder's layers with attention, or the feed-forward blocks of a model without (`Block`; T3.4g1): one of
    /// the two is empty, both in a model whose head reads the embedding.
    layers: Vec<[usize; 12]>,
    blocks: Vec<[usize; 6]>,
    head: [usize; 4],
    /// The object model's scale of its second output: the mean and deviation of the log visible areas.
    area: Option<[usize; 2]>,
}

impl Weights {
    /// `weights.npy` and `weights.txt` of an export.
    pub fn load(dir: &Path) -> Result<Weights, String> {
        let values = npy_in(dir, "weights")?.f32s()?;
        let file = dir.join("weights.txt");
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let tensors = text
            .lines()
            .map(|line| {
                let words: Vec<&str> = line.split_whitespace().collect();
                let [name, shape, at] = words[..] else { return Err(format!("{}: the line {line}", file.display())) };
                let shape = shape.split('x').map(|d| d.parse::<usize>().map_err(|_| format!("{name}: the shape {shape}"))).collect::<Result<Vec<_>, _>>()?;
                Ok((name.to_string(), shape, at.parse::<usize>().map_err(|_| format!("{name}: the offset {at}"))?))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let (two_sided, objects, open) = Self::candidates(dir)?;
        let file = dir.join("thresholds.txt");
        let thresholds = std::fs::read_to_string(&file)
            .map_err(|e| format!("{}: {e}", file.display()))?
            .lines()
            .map(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                let th = w.get(2).and_then(|t| t.parse::<f64>().ok()).ok_or(format!("{}: the line {l}", file.display()))?;
                Ok((format!("{}/{}", w[0], w[1]), th as f32))
            })
            .collect::<Result<_, String>>()?;
        let local = tensors.iter().any(|t| t.0 == "local_attention");
        let margin = tensors.iter().find(|t| t.0 == "local_margin").and_then(|t| values.get(t.2).copied());
        let file = dir.join("precision.txt");
        let half = match std::fs::read_to_string(&file).ok().as_deref().map(str::trim) {
            None | Some("f32") => false,
            Some("half-weights") => true,
            Some(other) => return Err(format!("{}: the precision {other}", file.display())),
        };
        let weights = Weights { values, tensors, two_sided, open, objects, local, margin, thresholds, half };
        let o = weights.offsets()?;
        if local && o.layers.is_empty() {
            return Err(format!("{}: a local attention needs attention layers (K88, K90)", dir.display()));
        }
        if half && objects {
            return Err(format!("{}: FP16 weights are a face model's (T3.4k1)", dir.display()));
        }
        Ok(weights)
    }

    /// The candidates of an export (`candidates.txt`): whether they are two-sided faces, whether they are objects,
    /// whether they are the faces of the open-limited filter.
    pub fn candidates(dir: &Path) -> Result<(bool, bool, bool), String> {
        let file = dir.join("candidates.txt");
        match std::fs::read_to_string(&file).ok().as_deref().map(str::trim) {
            None | Some("front") => Ok((false, false, false)),
            Some("two-sided") => Ok((true, false, false)),
            Some("objects") => Ok((false, true, false)),
            Some("open") => Ok((false, false, true)),
            Some(other) => Err(format!("{}: the filter {other}", file.display())),
        }
    }

    /// The filter of the candidates as the shaders take it (`Camera`): 0 the faces turned towards the eye, 1 every
    /// face (K80), 2 those turned towards the eye and those of open objects (K96).
    pub fn filter(&self) -> u32 {
        if self.open { 2 } else { self.two_sided as u32 }
    }

    /// The filter's name, as `candidates.txt` has it.
    pub fn filter_name(&self) -> &'static str {
        match (self.objects, self.filter()) {
            (true, _) => "objects",
            (false, 2) => "open",
            (false, 1) => "two-sided",
            (false, _) => "front",
        }
    }

    /// The offset of a tensor of the given shape; Err if it is missing, of another shape or past the array.
    fn at(&self, name: &str, shape: &[usize]) -> Result<usize, String> {
        let (_, s, at) = self.tensors.iter().find(|t| t.0 == name).ok_or(format!("the weights have no {name}"))?;
        if s != shape {
            return Err(format!("{name} is {s:?}, not {shape:?}"));
        }
        if at + shape.iter().product::<usize>() > self.values.len() {
            return Err(format!("{name} runs past the weights"));
        }
        Ok(*at)
    }

    /// The features of a candidate: an object's or a face's.
    pub fn features(&self) -> usize {
        if self.objects { OBJECT_FEATURES } else { FEATURES }
    }

    /// Where a candidate's box on the screen is among its features.
    pub fn box_at(&self) -> usize {
        if self.objects { OBJECT_BOX } else { FACE_BOX }
    }

    /// The object model's scale of its second output (the mean and deviation of the log visible areas); None for a
    /// face model.
    pub fn area_scale(&self) -> Option<(f64, f64)> {
        let [m, s] = self.offsets().ok()?.area?;
        Some((self.values[m] as f64, self.values[s] as f64))
    }

    /// The tensors of the model without the pair bias (`Model(pairs=False)`), PyTorch's names; the object model's head
    /// has two outputs. The encoder's layers (`encoder.layers.<l>`) or the blocks of a model without attention
    /// (`blocks.<b>`) are counted from the names; a model has one kind or neither.
    fn offsets(&self) -> Result<Offsets, String> {
        let (d, f, h) = (WIDTH, self.features(), HIDDEN);
        let outputs = if self.objects { 2 } else { 1 };
        let counted = |prefix: &str, leaf: &str| (0..).take_while(|l| self.tensors.iter().any(|t| t.0 == format!("{prefix}.{l}.{leaf}"))).count();
        let (layers, blocks) = (counted("encoder.layers", "norm1.weight"), counted("blocks", "norm.weight"));
        if layers > 0 && blocks > 0 {
            return Err("the weights have both attention layers and feed-forward blocks".into());
        }
        let block = |b: usize| -> Result<[usize; 6], String> {
            let at = |name: &str, shape: &[usize]| self.at(&format!("blocks.{b}.{name}"), shape);
            Ok([at("norm.weight", &[d])?, at("norm.bias", &[d])?, at("ff.0.weight", &[h, d])?, at("ff.0.bias", &[h])?, at("ff.2.weight", &[d, h])?, at("ff.2.bias", &[d])?])
        };
        let layer = |l: usize| -> Result<[usize; 12], String> {
            let at = |name: &str, shape: &[usize]| self.at(&format!("encoder.layers.{l}.{name}"), shape);
            Ok([
                at("self_attn.in_proj_weight", &[3 * d, d])?,
                at("self_attn.in_proj_bias", &[3 * d])?,
                at("self_attn.out_proj.weight", &[d, d])?,
                at("self_attn.out_proj.bias", &[d])?,
                at("linear1.weight", &[h, d])?,
                at("linear1.bias", &[h])?,
                at("linear2.weight", &[d, h])?,
                at("linear2.bias", &[d])?,
                at("norm1.weight", &[d])?,
                at("norm1.bias", &[d])?,
                at("norm2.weight", &[d])?,
                at("norm2.bias", &[d])?,
            ])
        };
        Ok(Offsets {
            mean: self.at("mean", &[f])?,
            std: self.at("std", &[f])?,
            embed: [self.at("embed.0.weight", &[d, f])?, self.at("embed.0.bias", &[d])?, self.at("embed.2.weight", &[d, d])?, self.at("embed.2.bias", &[d])?],
            layers: (0..layers).map(layer).collect::<Result<_, _>>()?,
            blocks: (0..blocks).map(block).collect::<Result<_, _>>()?,
            head: [self.at("head.0.weight", &[d])?, self.at("head.0.bias", &[d])?, self.at("head.1.weight", &[outputs, d])?, self.at("head.1.bias", &[outputs])?],
            area: if self.objects { Some([self.at("area_mean", &[1])?, self.at("area_std", &[1])?]) } else { None },
        })
    }
}

/// A scene's faces as the queries take them: the corners of each face's triangles (display coordinates, w = 0), the
/// first triangle of each face and then their count, and two rows a face: its unit normal and area, its area-weighted
/// centroid and whether its object is open (1 or 0; the open-limited filter reads it, K96). The area and centroid are
/// summed in f64 from the triangles, as the training tool's. Each face's object (numbered from 0 in the scene, the
/// faces of an object in a row; the reading model asks for an object's rest by it), if it is known (`with_objects`).
#[derive(Clone, Debug, PartialEq)]
pub struct SceneFaces {
    pub corners: Vec<[f32; 4]>,
    pub face_triangles: Vec<u32>,
    pub face_info: Vec<[f32; 4]>,
    pub face_object: Vec<u32>,
}

impl SceneFaces {
    /// From the triangles (9 floats each) of the scene's faces, the faces' first triangles (and the count after them,
    /// counted from the scene's first triangle), their normals (3 floats each) and whether each face's object is open
    /// (`face_open` of the arrays, the core's word; none: no object is taken as open).
    pub fn new(triangles: &[f32], face_triangles: &[u32], normals: &[f32], open: &[u8]) -> SceneFaces {
        let faces = face_triangles.len() - 1;
        let mut face_info = Vec::with_capacity(2 * faces);
        for f in 0..faces {
            let (mut area, mut centroid) = (0.0f64, [0.0f64; 3]);
            for t in face_triangles[f] as usize..face_triangles[f + 1] as usize {
                let p = |k: usize| [0, 1, 2].map(|c| triangles[9 * t + 3 * k + c] as f64);
                let (a, b, c) = (p(0), p(1), p(2));
                let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let cr = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                let w = 0.5 * (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
                area += w;
                for k in 0..3 {
                    centroid[k] += (a[k] + b[k] + c[k]) / 3.0 * w;
                }
            }
            let centroid = centroid.map(|x| (x / area.max(1e-30)) as f32);
            face_info.push([normals[3 * f], normals[3 * f + 1], normals[3 * f + 2], area as f32]);
            face_info.push([centroid[0], centroid[1], centroid[2], open.get(f).is_some_and(|&o| o != 0) as u8 as f32]);
        }
        let corners = triangles.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2], 0.0]).collect();
        SceneFaces { corners, face_triangles: face_triangles.to_vec(), face_info, face_object: Vec::new() }
    }

    /// The same faces with each one's object.
    pub fn with_objects(self, face_object: Vec<u32>) -> SceneFaces {
        SceneFaces { face_object, ..self }
    }

    pub fn faces(&self) -> usize {
        self.face_triangles.len() - 1
    }
}

/// A world's faces as the training data has them (`dataset::arrays` of its record): every object's representation, its
/// facets in order, each facet's kept triangles in order, in display coordinates, the normals made unit in f64; a
/// face's object is open as the core says of its representation (`Surface::is_open`).
pub fn scene_faces_of(world: &tetra::world::World) -> SceneFaces {
    scene_faces((0..world.objects().len() as u32).map(|o| world.representation(o)))
}

/// The faces of surfaces, an object's each, as `scene_faces_of` gives a world's: the scene before its tet mesh gives
/// its objects' prepared surfaces (T1.38; docs/mimari/agsiz-sahne.md "7.").
pub fn scene_faces<'a>(surfaces: impl IntoIterator<Item = &'a tetra::surface::Surface>) -> SceneFaces {
    let (mut triangles, mut face_triangles, mut normals) = (Vec::new(), vec![0u32], Vec::new());
    let (mut open, mut face_object) = (Vec::new(), Vec::new());
    for (o, s) in surfaces.into_iter().enumerate() {
        let mut by_facet: Vec<Vec<usize>> = vec![Vec::new(); s.facets.len()];
        for (t, &f) in s.facet_of.iter().enumerate() {
            if let Some(list) = by_facet.get_mut(f as usize) {
                list.push(t);
            }
        }
        for (f, facet) in s.facets.iter().enumerate() {
            open.push(s.is_open() as u8);
            face_object.push(o as u32);
            let n = facet.normal.map(|c| c as f64);
            let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            normals.extend(n.map(|c| (c / length) as f32));
            for &t in &by_facet[f] {
                for v in s.triangles[t] {
                    triangles.extend(crate::camera::display_of(&s.vertices[v as usize]).map(|c| c as f32));
                }
            }
            face_triangles.push((triangles.len() / 9) as u32);
        }
    }
    SceneFaces::new(&triangles, &face_triangles, &normals, &open).with_objects(face_object)
}

/// A scene's objects as the stream's model takes them (T3.4f): the first face of each object and then the face count
/// (an object's faces come in a row, `dataset::arrays`), and a row an object: its kept triangles' area-weighted
/// centroid and their area, summed in f64 as the training tool's (`objects_of`).
#[derive(Clone, Debug, PartialEq)]
pub struct SceneObjects {
    pub object_faces: Vec<u32>,
    pub object_info: Vec<[f32; 4]>,
}

impl SceneObjects {
    /// From a scene's faces and each face's object (numbered from 0, never falling: the faces of an object in a row).
    pub fn new(scene: &SceneFaces, face_object: &[i32]) -> Result<SceneObjects, String> {
        if face_object.len() != scene.faces() {
            return Err("an object for every face is wanted".into());
        }
        if face_object.first().is_some_and(|&o| o < 0) || face_object.windows(2).any(|w| w[1] < w[0]) {
            return Err("the faces of an object do not come in a row".into());
        }
        let objects = face_object.last().map_or(0, |&o| o as usize + 1);
        let object_faces: Vec<u32> = (0..=objects).map(|o| face_object.partition_point(|&g| (g as usize) < o) as u32).collect();
        let mut object_info = Vec::with_capacity(objects);
        for o in 0..objects {
            let (t0, t1) = (scene.face_triangles[object_faces[o] as usize], scene.face_triangles[object_faces[o + 1] as usize]);
            let (mut area, mut centroid) = (0.0f64, [0.0f64; 3]);
            for t in t0 as usize..t1 as usize {
                let p = |k: usize| [0, 1, 2].map(|c| scene.corners[3 * t + k][c] as f64);
                let (a, b, c) = (p(0), p(1), p(2));
                let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let cr = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                let w = 0.5 * (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
                area += w;
                for k in 0..3 {
                    centroid[k] += (a[k] + b[k] + c[k]) / 3.0 * w;
                }
            }
            let centroid = centroid.map(|x| (x / area.max(1e-30)) as f32);
            object_info.push([centroid[0], centroid[1], centroid[2], area as f32]);
        }
        Ok(SceneObjects { object_faces, object_info })
    }

    pub fn objects(&self) -> usize {
        self.object_info.len()
    }
}

/// The camera of a query as the shaders take it: the eye and the orthonormal frame (right, up, look) in display
/// coordinates, the tangent of half the vertical angle, the aspect, the count of the scene's faces (of its objects for
/// the stream's model; the loaded scene sets it, `Loaded::items`), and which faces turned away from the eye are
/// candidates (the model's filter, `Weights::filter`: 0 none, 1 all, K80; 2 those of open objects, K96).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Camera {
    eye: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    look: [f32; 4],
    tan: f32,
    aspect: f32,
    faces: u32,
    two_sided: u32,
}

impl Camera {
    /// A view's camera of the arrays (`view_camera`: eye, look, up, vertical angle in radians, aspect); the frame is
    /// made orthonormal in f64, as the training tool's.
    pub fn of(c: &[f32], faces: usize) -> Camera {
        let v = |i: usize| [c[i] as f64, c[i + 1] as f64, c[i + 2] as f64];
        let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let unit = |a: [f64; 3]| {
            let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-12);
            a.map(|x| x / l)
        };
        let look = unit(v(3));
        let right = unit(cross(look, v(6)));
        let up = cross(right, look);
        let four = |a: [f64; 3]| [a[0] as f32, a[1] as f32, a[2] as f32, 0.0];
        Camera { eye: [c[0], c[1], c[2], 0.0], right: four(right), up: four(up), look: four(look), tan: (c[9] as f64 / 2.0).tan() as f32, aspect: c[10], faces: faces as u32, two_sided: 0 }
    }

    /// The same camera with the filter of a model's candidates (`Weights::filter`).
    pub fn with_filter(self, filter: u32) -> Camera {
        Camera { two_sided: filter, ..self }
    }

    /// The same camera over a loaded scene's items: its faces, or its objects for the stream's model.
    fn over(self, items: usize) -> Camera {
        Camera { faces: items as u32, ..self }
    }

    /// A camera given in display coordinates: the eye, the look and up directions (any length; the frame is made
    /// orthonormal in f64), the vertical angle in radians and the aspect.
    pub fn looking(eye: [f32; 3], look: [f32; 3], up: [f32; 3], angle: f32, aspect: f32, faces: usize) -> Camera {
        Camera::of(&[eye[0], eye[1], eye[2], look[0], look[1], look[2], up[0], up[1], up[2], angle, aspect], faces)
    }
}

/// The count of a query's candidates and the workgroups of the dispatches that follow it: one a block of 16 (the
/// attention and the rows' layers), one a block of 64 (the list's mask, a local attention's keys and boxes), one a
/// block of 16 and a part of its keys (a local attention, `PARTS` parts), and the order's: a block of 64 for the
/// counting order (`rank`), or for the radix sort a block of 64 (`sort`) and one workgroup (`sort_one`), the other
/// path's empty (`SORT_FROM`). No dispatch has a workgroup a candidate: a dispatch takes 65,535 workgroups a
/// dimension. A query with more candidates than a query may have (`Inference::cap`) is refused: no candidate, and
/// `refused` their count.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Count {
    n: u32,
    blocks: [u32; 3],
    wide: [u32; 3],
    split: [u32; 3],
    rank: [u32; 3],
    sort: [u32; 3],
    sort_one: [u32; 3],
    refused: u32,
}

/// The candidates of a workgroup of the rows' layers and of the attention (`Count::blocks`): the dispatches with the
/// most workgroups a candidate, so they bound the candidates of a query (`Inference::cap`).
const BLOCK: usize = 16;
/// The parts the keys of a local attention's block are split into, each a workgroup of its own (K88): a block whose
/// boxes meet most of the screen's reads every tile, and the parts share its work.
const PARTS: usize = 8;
/// The bytes a candidate takes in the parts of a local attention: for each head and part, the running maximum and
/// sum and the weighted values (five vec4).
const PART_BYTES: usize = 80 * 4 * PARTS;

const COMMON: &str = r#"
struct Camera { eye: vec4<f32>, right: vec4<f32>, up: vec4<f32>, look: vec4<f32>, tan: f32, aspect: f32, faces: u32, two_sided: u32 }
struct Count { n: u32, blocks_x: u32, blocks_y: u32, blocks_z: u32, wide_x: u32, wide_y: u32, wide_z: u32, split_x: u32, split_y: u32, split_z: u32, rank_x: u32, rank_y: u32, rank_z: u32, sort_x: u32, sort_y: u32, sort_z: u32, sort_one_x: u32, sort_one_y: u32, sort_one_z: u32, refused: u32 }
const NEAR: f32 = 1e-7;
const EPS: f32 = 1e-6;
const BIG: f32 = 3.0e38;
"#;

/// The candidates and their features (`views_of` of the training tool): a thread a face. The box on the screen is
/// that of the face's triangles clipped at the near plane: the corners in front of it and the points where the edges
/// cross it. The training tool computes the same float32 operations in the same order, the fused multiply-adds
/// written out on both sides (K95): the boxes decide the neighbours of a local attention, and `--infer` counts the
/// boxes whose bits differ on the two sides.
const FEATURES_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> cam: Camera;
@group(0) @binding(1) var<storage, read> corners: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> face_tris: array<u32>;
@group(0) @binding(3) var<storage, read> face_info: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> feats: array<f32>;
@group(0) @binding(5) var<storage, read_write> flags: array<u32>;

// The inner product with its fused multiply-adds written out, as the training tool computes it (`dot3` of
// visibility.py; K95): a compiler fuses a product and a sum as it likes, and the last bit of a box on the screen
// follows.
fn dot3(a: vec3<f32>, b: vec3<f32>) -> f32 {
    return fma(a.z, b.z, fma(a.x, b.x, a.y * b.y));
}

// 1 / b for b > 0, within a unit or two of the last place, by operations that round the same everywhere (`recip` of
// visibility.py; K95): b is f 2^e with f in [0.5, 1); a line through f starts the reciprocal of f and three Newton
// steps follow, each two fused multiply-adds; the power of two comes back at the end. The GPU's own division gave
// another last bit than IEEE division in a quarter of the boxes' corners.
fn recip(b: f32) -> f32 {
    let bits = bitcast<u32>(b);
    let e = (bits >> 23u) & 0xffu;
    let f = bitcast<f32>((bits & 0x007fffffu) | 0x3f000000u);
    var r = fma(-1.875, f, 2.8125);
    r = fma(r, fma(-f, r, 1.0), r);
    r = fma(r, fma(-f, r, 1.0), r);
    r = fma(r, fma(-f, r, 1.0), r);
    return r * bitcast<f32>((253u - e) << 23u);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let f = id.x;
    if (f >= cam.faces) { return; }
    let eye = cam.eye.xyz;
    let right = cam.right.xyz;
    let up = cam.up.xyz;
    let look = cam.look.xyz;
    let tv = cam.tan;
    let tu = cam.tan * cam.aspect;
    var front = false;
    var behind = false;
    var u0 = BIG; var u1 = -BIG; var v0 = BIG; var v1 = -BIG; var z0 = BIG; var z1 = -BIG;
    for (var t = face_tris[f]; t < face_tris[f + 1u]; t++) {
        var x: array<f32, 3>;
        var y: array<f32, 3>;
        var z: array<f32, 3>;
        for (var k = 0u; k < 3u; k++) {
            let d = corners[3u * t + k].xyz - eye;
            x[k] = dot3(d, right);
            y[k] = dot3(d, up);
            z[k] = dot3(d, look);
        }
        for (var k = 0u; k < 3u; k++) {
            let b = (k + 1u) % 3u;
            z0 = min(z0, z[k]);
            z1 = max(z1, z[k]);
            if (z[k] > NEAR) {
                front = true;
                let u = x[k] * recip(z[k] * tu);
                let v = y[k] * recip(z[k] * tv);
                u0 = min(u0, u); u1 = max(u1, u); v0 = min(v0, v); v1 = max(v1, v);
            } else {
                behind = true;
            }
            if ((z[k] - NEAR) * (z[b] - NEAR) < 0.0) {
                let s = clamp(abs(NEAR - z[k]) * recip(abs(z[b] - z[k])), 0.0, 1.0);
                let u = fma(s, x[b] - x[k], x[k]) * recip(NEAR * tu);
                let v = fma(s, y[b] - y[k], y[k]) * recip(NEAR * tv);
                u0 = min(u0, u); u1 = max(u1, u); v0 = min(v0, v); v1 = max(v1, v);
            }
        }
    }
    let n = face_info[2u * f].xyz;
    let area = face_info[2u * f].w;
    let c = face_info[2u * f + 1u].xyz - eye;
    let facing = -dot3(n, c);
    let dist = max(sqrt(dot3(c, c)), EPS);
    let on_screen = u0 <= 1.0 && u1 >= -1.0 && v0 <= 1.0 && v1 >= -1.0;
    let turned = cam.two_sided == 1u || (cam.two_sided == 2u && face_info[2u * f + 1u].w > 0.5);
    flags[f] = select(0u, 1u, (facing > 0.0 || turned) && front && on_screen);
    let b0 = clamp(u0, -1.0, 1.0);
    let b1 = clamp(u1, -1.0, 1.0);
    let b2 = clamp(v0, -1.0, 1.0);
    let b3 = clamp(v1, -1.0, 1.0);
    let o = 18u * f;
    feats[o] = dot3(c, right) / dist;
    feats[o + 1u] = dot3(c, up) / dist;
    feats[o + 2u] = dot3(c, look) / dist;
    feats[o + 3u] = log(dist);
    feats[o + 4u] = dot3(n, right);
    feats[o + 5u] = dot3(n, up);
    feats[o + 6u] = dot3(n, look);
    feats[o + 7u] = facing / dist;
    feats[o + 8u] = log(max(area, 1e-30) / (dist * dist));
    feats[o + 9u] = b0;
    feats[o + 10u] = b1;
    feats[o + 11u] = b2;
    feats[o + 12u] = b3;
    feats[o + 13u] = log(max(z0, EPS));
    feats[o + 14u] = log(max(z1, EPS));
    feats[o + 15u] = select(0.0, 1.0, front && behind);
    feats[o + 16u] = log(max(abs(facing), 1e-9));
    feats[o + 17u] = (b1 - b0) * (b3 - b2) / 4.0;
}
"#;

/// The object candidates and their features (`objects_of` of the training tool): a thread an object. Its faces turned
/// towards the eye give the solid angle (area / d² · cos, each from its centroid); its triangles, as a face's above,
/// the box on the screen and the depths. No face's facing is tested: an object is a candidate if a corner is in front
/// of the near plane and the box meets the screen.
const OBJECT_FEATURES_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> cam: Camera;
@group(0) @binding(1) var<storage, read> corners: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> face_tris: array<u32>;
@group(0) @binding(3) var<storage, read> face_info: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> object_faces: array<u32>;
@group(0) @binding(5) var<storage, read> object_info: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> feats: array<f32>;
@group(0) @binding(7) var<storage, read_write> flags: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let ob = id.x;
    if (ob >= cam.faces) { return; }
    let eye = cam.eye.xyz;
    let right = cam.right.xyz;
    let up = cam.up.xyz;
    let look = cam.look.xyz;
    let tv = cam.tan;
    let tu = cam.tan * cam.aspect;
    let f0 = object_faces[ob];
    let f1 = object_faces[ob + 1u];
    var solid = 0.0;
    for (var f = f0; f < f1; f++) {
        let fc = face_info[2u * f + 1u].xyz - eye;
        let fd = max(length(fc), EPS);
        let facing = -dot(face_info[2u * f].xyz, fc);
        if (facing > 0.0) { solid += face_info[2u * f].w / (fd * fd) * (facing / fd); }
    }
    var front = false;
    var behind = false;
    var u0 = BIG; var u1 = -BIG; var v0 = BIG; var v1 = -BIG; var z0 = BIG; var z1 = -BIG;
    for (var t = face_tris[f0]; t < face_tris[f1]; t++) {
        var x: array<f32, 3>;
        var y: array<f32, 3>;
        var z: array<f32, 3>;
        for (var k = 0u; k < 3u; k++) {
            let d = corners[3u * t + k].xyz - eye;
            x[k] = dot(d, right);
            y[k] = dot(d, up);
            z[k] = dot(d, look);
        }
        for (var k = 0u; k < 3u; k++) {
            let b = (k + 1u) % 3u;
            z0 = min(z0, z[k]);
            z1 = max(z1, z[k]);
            if (z[k] > NEAR) {
                front = true;
                let u = x[k] / (z[k] * tu);
                let v = y[k] / (z[k] * tv);
                u0 = min(u0, u); u1 = max(u1, u); v0 = min(v0, v); v1 = max(v1, v);
            } else {
                behind = true;
            }
            if ((z[k] - NEAR) * (z[b] - NEAR) < 0.0) {
                let s = clamp((NEAR - z[k]) / (z[b] - z[k]), 0.0, 1.0);
                let u = (x[k] + s * (x[b] - x[k])) / (NEAR * tu);
                let v = (y[k] + s * (y[b] - y[k])) / (NEAR * tv);
                u0 = min(u0, u); u1 = max(u1, u); v0 = min(v0, v); v1 = max(v1, v);
            }
        }
    }
    let info = object_info[ob];
    let c = info.xyz - eye;
    let dist = max(length(c), EPS);
    let on_screen = u0 <= 1.0 && u1 >= -1.0 && v0 <= 1.0 && v1 >= -1.0;
    flags[ob] = select(0u, 1u, front && on_screen);
    let b0 = clamp(u0, -1.0, 1.0);
    let b1 = clamp(u1, -1.0, 1.0);
    let b2 = clamp(v0, -1.0, 1.0);
    let b3 = clamp(v1, -1.0, 1.0);
    let o = 14u * ob;
    feats[o] = dot(c, right) / dist;
    feats[o + 1u] = dot(c, up) / dist;
    feats[o + 2u] = dot(c, look) / dist;
    feats[o + 3u] = log(dist);
    feats[o + 4u] = log(max(info.w, 1e-30) / (dist * dist));
    feats[o + 5u] = log(max(solid, 1e-12));
    feats[o + 6u] = b0;
    feats[o + 7u] = b1;
    feats[o + 8u] = b2;
    feats[o + 9u] = b3;
    feats[o + 10u] = (b1 - b0) * (b3 - b2) / 4.0;
    feats[o + 11u] = log(max(z0, EPS));
    feats[o + 12u] = log(max(z1, EPS));
    feats[o + 13u] = select(0.0, 1.0, front && behind);
}
"#;

/// The candidates in the order of their faces: one workgroup; each thread counts a run of faces, the counts are
/// scanned in a fixed order and each thread writes its run's candidates where the scan puts them. The count and the
/// workgroups of the later dispatches go to `count`.
const COMPACT_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> cam: Camera;
@group(0) @binding(1) var<storage, read> flags: array<u32>;
@group(0) @binding(2) var<storage, read_write> cands: array<u32>;
@group(0) @binding(3) var<storage, read_write> count: Count;
var<workgroup> sums: array<u32, 256>;

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) lid: vec3<u32>) {
    let i = lid.x;
    let per = (cam.faces + 255u) / 256u;
    let a = min(i * per, cam.faces);
    let b = min(a + per, cam.faces);
    var n = 0u;
    for (var f = a; f < b; f++) { n += flags[f]; }
    sums[i] = n;
    workgroupBarrier();
    for (var s = 1u; s < 256u; s = s * 2u) {
        var add = 0u;
        if (i >= s) { add = sums[i - s]; }
        workgroupBarrier();
        sums[i] = sums[i] + add;
        workgroupBarrier();
    }
    var at = sums[i] - n;
    for (var f = a; f < b; f++) {
        if (flags[f] == 1u) { cands[at] = f; at = at + 1u; }
    }
    if (i == 255u) {
        // More candidates than a query may have: the query is refused, none goes on.
        var total = sums[255];
        count.refused = 0u;
        if (total > $CAP$) {
            count.refused = total;
            total = 0u;
        }
        count.n = total;
        count.blocks_x = (total + 15u) / 16u; count.blocks_y = 1u; count.blocks_z = 1u;
        count.wide_x = (total + 63u) / 64u; count.wide_y = 1u; count.wide_z = 1u;
        count.split_x = (total + 15u) / 16u; count.split_y = 8u; count.split_z = 1u;
        // A local attention's order: counting for few candidates, the radix sort for many.
        let sorted = total > $SORT$;
        count.rank_x = select((total + 63u) / 64u, 0u, sorted); count.rank_y = 1u; count.rank_z = 1u;
        count.sort_x = select(0u, (total + 63u) / 64u, sorted); count.sort_y = 1u; count.sort_z = 1u;
        count.sort_one_x = select(0u, 1u, sorted); count.sort_one_y = 1u; count.sort_one_z = 1u;
    }
}
"#;

/// The sums of 16 rows of 64 (a workgroup's candidates, four quads), thread `o` holding value `o` of each (quad q
/// holds rows 4q to 4q + 3), in a fixed tree; and the layer norm of the rows (PyTorch's: the biased variance,
/// ε = 1e-5), written to `y` (row r at 64 r). `red` is the size of a feed-forward part's hidden rows, which may use it
/// when no norm runs (`FEED_WGSL`, `BLOCK_WGSL`).
const NORM_WGSL: &str = r#"
var<workgroup> red: array<f32, 2048>;
var<workgroup> y: array<f32, 1024>;

fn totals(o: u32, rows: array<vec4<f32>, 4>) -> array<vec4<f32>, 4> {
    var v = rows;
    for (var q = 0u; q < 4u; q++) {
        for (var r = 0u; r < 4u; r++) { red[256u * q + 64u * r + o] = v[q][r]; }
    }
    workgroupBarrier();
    for (var s = 32u; s > 0u; s = s / 2u) {
        if (o < s) {
            for (var r = 0u; r < 16u; r++) { red[64u * r + o] = red[64u * r + o] + red[64u * r + o + s]; }
        }
        workgroupBarrier();
    }
    var t: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) { t[q] = vec4<f32>(red[256u * q], red[256u * q + 64u], red[256u * q + 128u], red[256u * q + 192u]); }
    workgroupBarrier();
    return t;
}

fn norm(o: u32, rows: array<vec4<f32>, 4>, wi: u32, bi: u32) {
    var v = rows;
    var sums = totals(o, v);
    var d: array<vec4<f32>, 4>;
    var dd: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) {
        let mean = sums[q] / 64.0;
        d[q] = v[q] - mean;
        dd[q] = d[q] * d[q];
    }
    var spreads = totals(o, dd);
    for (var q = 0u; q < 4u; q++) {
        let spread = spreads[q] / 64.0;
        let n = d[q] / sqrt(spread + 1e-5) * w[wi + o] + w[bi + o];
        for (var r = 0u; r < 4u; r++) { y[256u * q + 64u * r + o] = n[r]; }
    }
    workgroupBarrier();
}

fn ys(q: u32, c: u32) -> vec4<f32> {
    let b = 256u * q + c;
    return vec4<f32>(y[b], y[b + 64u], y[b + 128u], y[b + 192u]);
}
"#;

/// The rows of a workgroup's 16 candidates (the last block may have fewer: its missing rows repeat the last
/// candidate and are not written).
const ROWS_WGSL: &str = r#"
fn row_of(base: u32, r: u32, n: u32) -> u32 {
    return min(base + r, n - 1u);
}
"#;

/// The embedding of 16 candidates (a workgroup; a thread an output of each): the features (F a candidate) scaled by
/// the training set's mean and deviation, two linear layers with a ReLU between. Each weight is read once for the 16.
const EMBED_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> w: array<f32>;
@group(0) @binding(1) var<storage, read> feats: array<f32>;
@group(0) @binding(2) var<storage, read> cands: array<u32>;
@group(0) @binding(3) var<storage, read> count: Count;
@group(0) @binding(4) var<storage, read_write> h: array<f32>;
var<workgroup> x: array<f32, $F16$>;
var<workgroup> a: array<f32, 1024>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let base = 16u * wg.x;
    let o = lid.x;
    let n = count.n;
    for (var k = o; k < $F16$; k += 64u) {
        let f = cands[row_of(base, k / $F$, n)];
        let c = k % $F$;
        x[k] = (feats[$F$ * f + c] - w[$MEAN$ + c]) / w[$STD$ + c];
    }
    workgroupBarrier();
    var s: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) { s[q] = vec4<f32>(w[$B0$ + o]); }
    for (var c = 0u; c < $F$; c++) {
        let wv = w[$W0T$ + 64u * c + o];
        for (var q = 0u; q < 4u; q++) {
            let b = 4u * $F$ * q + c;
            s[q] += wv * vec4<f32>(x[b], x[b + $F$], x[b + 2u * $F$], x[b + 3u * $F$]);
        }
    }
    for (var q = 0u; q < 4u; q++) {
        let r0 = max(s[q], vec4<f32>(0.0));
        for (var r = 0u; r < 4u; r++) { a[256u * q + 64u * r + o] = r0[r]; }
    }
    workgroupBarrier();
    var t: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) { t[q] = vec4<f32>(w[$B2$ + o]); }
    for (var c = 0u; c < 64u; c++) {
        let wv = w[$W2T$ + 64u * c + o];
        for (var q = 0u; q < 4u; q++) {
            let b = 256u * q + c;
            t[q] += wv * vec4<f32>(a[b], a[b + 64u], a[b + 128u], a[b + 192u]);
        }
    }
    for (var q = 0u; q < 4u; q++) {
        for (var r = 0u; r < 4u; r++) {
            let i = base + 4u * q + r;
            if (i < n) { h[64u * i + o] = t[q][r]; }
        }
    }
}
"#;

/// The first norm and the queries, keys and values of 16 candidates (a workgroup; a thread an output of each).
const QKV_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> w: array<f32>;
@group(0) @binding(1) var<storage, read> h: array<f32>;
@group(0) @binding(2) var<storage, read> count: Count;
@group(0) @binding(3) var<storage, read_write> qkv: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let base = 16u * wg.x;
    let o = lid.x;
    let n = count.n;
    var v: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) {
        for (var r = 0u; r < 4u; r++) { v[q][r] = h[64u * row_of(base, 4u * q + r, n) + o]; }
    }
    norm(o, v, $N1W$, $N1B$);
    for (var k = 0u; k < 3u; k++) {
        let out = o + 64u * k;
        var s: array<vec4<f32>, 4>;
        for (var q = 0u; q < 4u; q++) { s[q] = vec4<f32>(w[$INB$ + out]); }
        for (var c = 0u; c < 64u; c++) {
            let wv = w[$INT$ + 192u * c + out];
            for (var q = 0u; q < 4u; q++) { s[q] += wv * ys(q, c); }
        }
        for (var q = 0u; q < 4u; q++) {
            for (var r = 0u; r < 4u; r++) {
                let i = base + 4u * q + r;
                if (i < n) { qkv[192u * i + out] = s[q][r]; }
            }
        }
    }
}
"#;


/// The attention of 16 candidates (a workgroup) over every candidate: thread t is query t / 4 of the block and head
/// t % 4, and keeps that head's whole output in registers. The keys and values come in tiles of 16 into shared memory,
/// in their order; each thread runs the softmax over them with a running maximum (the sum and the weighted values
/// rescaled as it grows). Every sum runs in a fixed order and no thread waits for another's sum.
const ATTEND_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> qkv: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> count: Count;
@group(0) @binding(2) var<storage, read_write> att: array<vec4<f32>>;
var<workgroup> kt: array<vec4<f32>, 256>;
var<workgroup> vt: array<vec4<f32>, 256>;
var<workgroup> shared_n: u32;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let t = lid.x;
    let i = 16u * wg.x + t / 4u;
    let hd = t % 4u;
    if (t == 0u) { shared_n = count.n; }
    let n = workgroupUniformLoad(&shared_n);
    let live = i < n;
    let row = 48u * select(0u, i, live) + 4u * hd;
    let q0 = qkv[row] * 0.25;
    let q1 = qkv[row + 1u] * 0.25;
    let q2 = qkv[row + 2u] * 0.25;
    let q3 = qkv[row + 3u] * 0.25;
    var m = -BIG;
    var sum = 0.0;
    var a0 = vec4<f32>(0.0);
    var a1 = vec4<f32>(0.0);
    var a2 = vec4<f32>(0.0);
    var a3 = vec4<f32>(0.0);
    for (var tile = 0u; tile < n; tile += 16u) {
        // The tile's keys and values: 16 keys of 16 vec4 each, 512 vec4 over 64 threads.
        for (var r = 0u; r < 8u; r++) {
            let slot = 64u * r + t;
            let key = slot / 32u;
            let part = slot % 32u;
            let j = tile + key;
            var x = vec4<f32>(0.0);
            if (j < n) { x = qkv[48u * j + 16u + part]; }
            if (part < 16u) { kt[16u * key + part] = x; } else { vt[16u * key + part - 16u] = x; }
        }
        workgroupBarrier();
        let here = min(16u, n - tile);
        for (var k = 0u; k < here; k++) {
            let at = 16u * k + 4u * hd;
            let d = dot(q0, kt[at]) + dot(q1, kt[at + 1u]) + dot(q2, kt[at + 2u]) + dot(q3, kt[at + 3u]);
            let top = max(m, d);
            let scale = exp(m - top);
            let e = exp(d - top);
            sum = sum * scale + e;
            a0 = a0 * scale + e * vt[at];
            a1 = a1 * scale + e * vt[at + 1u];
            a2 = a2 * scale + e * vt[at + 2u];
            a3 = a3 * scale + e * vt[at + 3u];
            m = top;
        }
        workgroupBarrier();
    }
    if (live) {
        let out = 16u * i + 4u * hd;
        att[out] = a0 / sum;
        att[out + 1u] = a1 / sum;
        att[out + 2u] = a2 / sum;
        att[out + 3u] = a3 / sum;
    }
}
"#;

/// A local attention's keys (K88): the Morton code of each candidate's box centre on the screen (10 bits an axis), a
/// thread a candidate.
const KEY_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> feats: array<f32>;
@group(0) @binding(1) var<storage, read> cands: array<u32>;
@group(0) @binding(2) var<storage, read> count: Count;
@group(0) @binding(3) var<storage, read_write> keys: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = id.x;
    if (c >= count.n) { return; }
    let f = $F$ * cands[c];
    let a = u32(clamp((feats[f + $B0$] + feats[f + $B1$]) * 0.25 + 0.5, 0.0, 1.0) * 1023.0);
    let b = u32(clamp((feats[f + $B2$] + feats[f + $B3$]) * 0.25 + 0.5, 0.0, 1.0) * 1023.0);
    var code = 0u;
    for (var k = 0u; k < 10u; k++) {
        code = code | (((a >> k) & 1u) << (2u * k)) | (((b >> k) & 1u) << (2u * k + 1u));
    }
    keys[c] = code;
}
"#;

/// A local attention's order (K88): the keys' stable radix sort, `RADIX_PASSES` passes of `RADIX_BITS` bits from the
/// lowest. The order starts as the candidates' own (`INIT_WGSL`); each pass counts the digit in blocks of 64 places
/// (`COUNT_WGSL`), scans the counts digit by digit and block by block (`SCAN_WGSL`) and moves each place to its digit's
/// next slot, the earlier places of the block first (`SCATTER_WGSL`). Equal keys keep the candidates' order: `perm`
/// takes the candidates by key, then by place. Exact and in a fixed order: the same keys give the same order.
const RADIX_PASSES: usize = 4;
const RADIX_BITS: usize = 5;
/// The candidates past which the order is the radix sort's; up to it, counting every key before each (`RANK_WGSL`,
/// one dispatch, time growing with the square of the candidates). The radix path's dispatches cost their waits even
/// emptied: counting saves ~0.04 ms a query in small scenes and loses past ~1,000 candidates (T3.4h3; 3,000–4,000
/// candidates: 0.11 ms).
const SORT_FROM: usize = 1024;

/// A local attention's order for few candidates: a thread a candidate, its place the count of the keys before it
/// (smaller, or equal and earlier), the keys in tiles of 64; `perm` takes the candidate at its place. The radix
/// sort's order.
const RANK_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> keys: array<u32>;
@group(0) @binding(1) var<storage, read> count: Count;
@group(0) @binding(2) var<storage, read_write> perm: array<u32>;
var<workgroup> tile_keys: array<u32, 64>;
var<workgroup> shared_n: u32;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let t = lid.x;
    if (t == 0u) { shared_n = count.n; }
    let n = workgroupUniformLoad(&shared_n);
    let c = 64u * wg.x + t;
    let live = c < n;
    var mine = 0u;
    if (live) { mine = keys[c]; }
    var place = 0u;
    for (var tile = 0u; tile < n; tile += 64u) {
        if (tile + t < n) { tile_keys[t] = keys[tile + t]; }
        workgroupBarrier();
        let here = min(64u, n - tile);
        for (var k = 0u; k < here; k++) {
            let other = tile_keys[k];
            if (other < mine || (other == mine && tile + k < c)) { place += 1u; }
        }
        workgroupBarrier();
    }
    if (live) { perm[place] = c; }
}
"#;

const INIT_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> count: Count;
@group(0) @binding(1) var<storage, read_write> perm: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x < count.n) { perm[id.x] = id.x; }
}
"#;

/// A pass's counts: for each digit (bits S to S + 4 of the key) and block of 64 places, the places of the block with
/// that digit, at `32 block-count digit + block`.
const COUNT_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> keys: array<u32>;
@group(0) @binding(1) var<storage, read> count: Count;
@group(0) @binding(2) var<storage, read> src: array<u32>;
@group(0) @binding(3) var<storage, read_write> counts: array<u32>;
var<workgroup> digits: array<u32, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let t = lid.x;
    let n = count.n;
    let blocks = (n + 63u) / 64u;
    let p = 64u * wg.x + t;
    var d = 32u;
    if (p < n) { d = (keys[src[p]] >> $S$) & 31u; }
    digits[t] = d;
    workgroupBarrier();
    if (t < 32u) {
        var c = 0u;
        for (var k = 0u; k < 64u; k++) { c += u32(digits[k] == t); }
        counts[t * blocks + wg.x] = c;
    }
}
"#;

/// A pass's counts scanned in place, digit by digit and block by block (exclusive): where each block's places of each
/// digit go. One workgroup; each thread scans a run, the runs' sums are scanned in a fixed order.
const SCAN_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> count: Count;
@group(0) @binding(1) var<storage, read_write> counts: array<u32>;
var<workgroup> sums: array<u32, 256>;
var<workgroup> shared_n: u32;

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) lid: vec3<u32>) {
    let i = lid.x;
    if (i == 0u) { shared_n = count.n; }
    let n = workgroupUniformLoad(&shared_n);
    let total = 32u * ((n + 63u) / 64u);
    let per = (total + 255u) / 256u;
    let a = min(i * per, total);
    let b = min(a + per, total);
    var run = 0u;
    for (var k = a; k < b; k++) { run += counts[k]; }
    sums[i] = run;
    workgroupBarrier();
    for (var d = 1u; d < 256u; d = d * 2u) {
        var add = 0u;
        if (i >= d) { add = sums[i - d]; }
        workgroupBarrier();
        sums[i] = sums[i] + add;
        workgroupBarrier();
    }
    var at = sums[i] - run;
    for (var k = a; k < b; k++) {
        let c = counts[k];
        counts[k] = at;
        at += c;
    }
}
"#;

/// A pass's moves: each place of a block to its digit's slot, after the block's earlier places of the same digit.
const SCATTER_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> keys: array<u32>;
@group(0) @binding(1) var<storage, read> count: Count;
@group(0) @binding(2) var<storage, read> src: array<u32>;
@group(0) @binding(3) var<storage, read> counts: array<u32>;
@group(0) @binding(4) var<storage, read_write> dst: array<u32>;
var<workgroup> digits: array<u32, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let t = lid.x;
    let n = count.n;
    let blocks = (n + 63u) / 64u;
    let p = 64u * wg.x + t;
    var e = 0u;
    var d = 32u;
    if (p < n) {
        e = src[p];
        d = (keys[e] >> $S$) & 31u;
    }
    digits[t] = d;
    workgroupBarrier();
    if (p < n) {
        var rank = 0u;
        for (var j = 0u; j < t; j++) { rank += u32(digits[j] == d); }
        dst[counts[d * blocks + wg.x] + rank] = e;
    }
}
"#;

/// Whether two boxes on the screen (u0, u1, v0, v1) meet in a local attention: with a positive area (K88), or by
/// more than the model's margin on both axes (K93; `MARGIN_MEETS`, the margin's bits in `$MB$`), as the training
/// tool's `local_mask` decides. An empty box (`BIG`, `-BIG`, …) meets none.
const EDGE_MEETS: &str = r#"
fn meets(a: vec4<f32>, b: vec4<f32>) -> bool {
    return a.x < b.y && b.x < a.y && a.z < b.w && b.z < a.w;
}
"#;
const MARGIN_MEETS: &str = r#"
fn meets(a: vec4<f32>, b: vec4<f32>) -> bool {
    let margin = bitcast<f32>($MB$);
    return min(a.y, b.y) - max(a.x, b.x) > margin && min(a.w, b.w) - max(a.z, b.z) > margin;
}
"#;

/// A local attention's boxes in the order (K88): a thread a place, the box of the candidate there (u0, u1, v0, v1) in
/// `sbox`; and the union of each tile of 16 places in `tbox` (a workgroup's four). A place past the candidates has an
/// empty box, which meets none.
const GATHER_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> feats: array<f32>;
@group(0) @binding(1) var<storage, read> cands: array<u32>;
@group(0) @binding(2) var<storage, read> count: Count;
@group(0) @binding(3) var<storage, read> perm: array<u32>;
@group(0) @binding(4) var<storage, read_write> sbox: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> tbox: array<vec4<f32>>;
var<workgroup> boxes: array<vec4<f32>, 64>;
var<workgroup> shared_n: u32;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let t = lid.x;
    if (t == 0u) { shared_n = count.n; }
    let n = workgroupUniformLoad(&shared_n);
    let p = 64u * wg.x + t;
    var b = vec4<f32>(BIG, -BIG, BIG, -BIG);
    if (p < n) {
        let f = $F$ * cands[perm[p]];
        b = vec4<f32>(feats[f + $B0$], feats[f + $B1$], feats[f + $B2$], feats[f + $B3$]);
        sbox[p] = b;
    }
    boxes[t] = b;
    workgroupBarrier();
    if (t < 4u) {
        var u = vec4<f32>(BIG, -BIG, BIG, -BIG);
        for (var k = 0u; k < 16u; k++) {
            let x = boxes[16u * t + k];
            u = vec4<f32>(min(u.x, x.x), max(u.y, x.y), min(u.z, x.z), max(u.w, x.w));
        }
        tbox[4u * wg.x + t] = u;
    }
}
"#;

/// A local attention (K88) of 16 candidates, consecutive in the order (`Order`), over the candidates whose boxes
/// on the screen meet theirs and themselves, in one of `PARTS` parts of the keys (workgroup y): thread t is query t / 4
/// of the block and head t % 4, as in `ATTEND_WGSL`. The keys come in tiles of 16 in the order, the part's tiles in a
/// row. The union boxes of 64 tiles (`GATHER_WGSL`) are tested at once against the block's, a thread a tile, and only
/// the tiles whose union box meets the block's are read, in the order: their boxes, keys and values; each thread runs
/// the softmax over the keys whose boxes meet its query's. Boxes meet with a positive area; the block's own tile is
/// always read (a query attends to itself). Each query and head leaves its part's running maximum, sum and weighted
/// values (`LOCAL_MERGE_WGSL` joins them).
const LOCAL_ATTEND_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> qkv: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> count: Count;
@group(0) @binding(2) var<storage, read_write> part: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> perm: array<u32>;
@group(0) @binding(4) var<storage, read> sbox: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read> tbox: array<vec4<f32>>;
var<workgroup> kt: array<vec4<f32>, 256>;
var<workgroup> vt: array<vec4<f32>, 256>;
var<workgroup> kbox: array<vec4<f32>, 16>;
var<workgroup> kslot: array<u32, 16>;
var<workgroup> shared_n: u32;
var<workgroup> shared_box: vec4<f32>;
var<workgroup> flags: array<u32, 64>;
var<workgroup> listed: array<u32, 64>;
var<workgroup> active_n: u32;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let t = lid.x;
    if (t == 0u) {
        shared_n = count.n;
        shared_box = tbox[wg.x];
    }
    let n = workgroupUniformLoad(&shared_n);
    let block = workgroupUniformLoad(&shared_box);
    let at_place = 16u * wg.x + t / 4u;
    let hd = t % 4u;
    let live = at_place < n;
    var i = 0u;
    var qb = vec4<f32>(BIG, -BIG, BIG, -BIG);
    if (live) {
        i = perm[at_place];
        qb = sbox[at_place];
    }
    let row = 48u * i + 4u * hd;
    let q0 = qkv[row] * 0.25;
    let q1 = qkv[row + 1u] * 0.25;
    let q2 = qkv[row + 2u] * 0.25;
    let q3 = qkv[row + 3u] * 0.25;
    var m = -BIG;
    var sum = 0.0;
    var a0 = vec4<f32>(0.0);
    var a1 = vec4<f32>(0.0);
    var a2 = vec4<f32>(0.0);
    var a3 = vec4<f32>(0.0);
    let tiles = (n + 15u) / 16u;
    let per = (tiles + 7u) / 8u;
    let first = min(wg.y * per, tiles);
    let last = min(first + per, tiles);
    for (var chunk = first; chunk < last; chunk += 64u) {
        // The tiles of the chunk whose union box meets the block's, listed in their order by one thread.
        let j = chunk + t;
        var flag = 0u;
        if (j < last) {
            if (meets(block, tbox[j]) || j == wg.x) { flag = 1u; }
        }
        flags[t] = flag;
        workgroupBarrier();
        if (t == 0u) {
            var c = 0u;
            for (var k = 0u; k < 64u; k++) {
                if (flags[k] != 0u) {
                    listed[c] = chunk + k;
                    c += 1u;
                }
            }
            active_n = c;
        }
        let reads = workgroupUniformLoad(&active_n);
        for (var a = 0u; a < reads; a++) {
            let tile = 16u * listed[a];
            let here = min(16u, n - tile);
            if (t < here) {
                kslot[t] = perm[tile + t];
                kbox[t] = sbox[tile + t];
            }
            workgroupBarrier();
            var mask = 0u;
            if (live) {
                for (var k = 0u; k < here; k++) {
                    if (meets(qb, kbox[k]) || kslot[k] == i) { mask = mask | (1u << k); }
                }
            }
            // The tile's keys and values: 16 keys of 16 vec4 each, 512 vec4 over 64 threads.
            for (var r = 0u; r < 8u; r++) {
                let slot = 64u * r + t;
                let key = slot / 32u;
                let part = slot % 32u;
                var x = vec4<f32>(0.0);
                if (key < here) { x = qkv[48u * kslot[key] + 16u + part]; }
                if (part < 16u) { kt[16u * key + part] = x; } else { vt[16u * key + part - 16u] = x; }
            }
            workgroupBarrier();
            for (var k = 0u; k < here; k++) {
                if ((mask & (1u << k)) != 0u) {
                    let at = 16u * k + 4u * hd;
                    let d = dot(q0, kt[at]) + dot(q1, kt[at + 1u]) + dot(q2, kt[at + 2u]) + dot(q3, kt[at + 3u]);
                    let top = max(m, d);
                    let scale = exp(m - top);
                    let e = exp(d - top);
                    sum = sum * scale + e;
                    a0 = a0 * scale + e * vt[at];
                    a1 = a1 * scale + e * vt[at + 1u];
                    a2 = a2 * scale + e * vt[at + 2u];
                    a3 = a3 * scale + e * vt[at + 3u];
                    m = top;
                }
            }
            workgroupBarrier();
        }
    }
    if (live) {
        let out = 5u * (4u * n * wg.y + 4u * at_place + hd);
        part[out] = vec4<f32>(m, sum, 0.0, 0.0);
        part[out + 1u] = a0;
        part[out + 2u] = a1;
        part[out + 3u] = a2;
        part[out + 4u] = a3;
    }
}
"#;

/// The parts of a local attention joined (K88): a thread a query of the order and a head, its `PARTS` parts in their
/// order, each rescaled to the largest maximum; the output to the query's row.
const LOCAL_MERGE_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> part: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> count: Count;
@group(0) @binding(2) var<storage, read> perm: array<u32>;
@group(0) @binding(3) var<storage, read_write> att: array<vec4<f32>>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let n = count.n;
    let t = lid.x;
    let at_place = 16u * wg.x + t / 4u;
    let hd = t % 4u;
    if (at_place >= n) { return; }
    var top = -BIG;
    for (var c = 0u; c < 8u; c++) { top = max(top, part[5u * (4u * n * c + 4u * at_place + hd)].x); }
    var sum = 0.0;
    var a0 = vec4<f32>(0.0);
    var a1 = vec4<f32>(0.0);
    var a2 = vec4<f32>(0.0);
    var a3 = vec4<f32>(0.0);
    for (var c = 0u; c < 8u; c++) {
        let at = 5u * (4u * n * c + 4u * at_place + hd);
        let w = exp(part[at].x - top);
        sum += part[at].y * w;
        a0 += part[at + 1u] * w;
        a1 += part[at + 2u] * w;
        a2 += part[at + 3u] * w;
        a3 += part[at + 4u] * w;
    }
    let out = 16u * perm[at_place] + 4u * hd;
    att[out] = a0 / sum;
    att[out + 1u] = a1 / sum;
    att[out + 2u] = a2 / sum;
    att[out + 3u] = a3 / sum;
}
"#;

/// The rest of a layer for 16 candidates (a thread an output of each): the attention's output projection added to
/// the row, the second norm, the feed-forward part (ReLU) added again. The attention's rows and the hidden rows are
/// held in the norm's `red`, which is free outside the norm.
const FEED_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> w: array<f32>;
@group(0) @binding(1) var<storage, read> att: array<f32>;
@group(0) @binding(2) var<storage, read> count: Count;
@group(0) @binding(3) var<storage, read_write> h: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let base = 16u * wg.x;
    let o = lid.x;
    let n = count.n;
    var x: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) {
        for (var r = 0u; r < 4u; r++) {
            let i = row_of(base, 4u * q + r, n);
            red[256u * q + 64u * r + o] = att[64u * i + o];
            x[q][r] = h[64u * i + o];
        }
    }
    workgroupBarrier();
    var s: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) { s[q] = vec4<f32>(w[$OUTB$ + o]); }
    for (var c = 0u; c < 64u; c++) {
        let wv = w[$OUTT$ + 64u * c + o];
        for (var q = 0u; q < 4u; q++) {
            let b = 256u * q + c;
            s[q] += wv * vec4<f32>(red[b], red[b + 64u], red[b + 128u], red[b + 192u]);
        }
    }
    for (var q = 0u; q < 4u; q++) { x[q] += s[q]; }
    // The attention's rows are read before the norm takes `red`.
    workgroupBarrier();
    norm(o, x, $N2W$, $N2B$);
    for (var k = 0u; k < 2u; k++) {
        let out = o + 64u * k;
        var t: array<vec4<f32>, 4>;
        for (var q = 0u; q < 4u; q++) { t[q] = vec4<f32>(w[$L1B$ + out]); }
        for (var c = 0u; c < 64u; c++) {
            let wv = w[$L1T$ + 128u * c + out];
            for (var q = 0u; q < 4u; q++) { t[q] += wv * ys(q, c); }
        }
        for (var q = 0u; q < 4u; q++) {
            let relu = max(t[q], vec4<f32>(0.0));
            for (var r = 0u; r < 4u; r++) { red[512u * q + 128u * r + out] = relu[r]; }
        }
    }
    workgroupBarrier();
    var u: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) { u[q] = vec4<f32>(w[$L2B$ + o]); }
    for (var c = 0u; c < 128u; c++) {
        let wv = w[$L2T$ + 64u * c + o];
        for (var q = 0u; q < 4u; q++) {
            let b = 512u * q + c;
            u[q] += wv * vec4<f32>(red[b], red[b + 128u], red[b + 256u], red[b + 384u]);
        }
    }
    for (var q = 0u; q < 4u; q++) {
        let out = x[q] + u[q];
        for (var r = 0u; r < 4u; r++) {
            let i = base + 4u * q + r;
            if (i < n) { h[64u * i + o] = out[r]; }
        }
    }
}
"#;

/// A feed-forward block of a model without attention for 16 candidates (T3.4g1; `Block`): the norm, the hidden layer
/// (ReLU) and the output added to the row, each candidate alone.
const BLOCK_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> w: array<f32>;
@group(0) @binding(1) var<storage, read> count: Count;
@group(0) @binding(2) var<storage, read_write> h: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let base = 16u * wg.x;
    let o = lid.x;
    let n = count.n;
    var x: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) {
        for (var r = 0u; r < 4u; r++) { x[q][r] = h[64u * row_of(base, 4u * q + r, n) + o]; }
    }
    norm(o, x, $NW$, $NB$);
    for (var k = 0u; k < 2u; k++) {
        let out = o + 64u * k;
        var t: array<vec4<f32>, 4>;
        for (var q = 0u; q < 4u; q++) { t[q] = vec4<f32>(w[$L1B$ + out]); }
        for (var c = 0u; c < 64u; c++) {
            let wv = w[$L1T$ + 128u * c + out];
            for (var q = 0u; q < 4u; q++) { t[q] += wv * ys(q, c); }
        }
        for (var q = 0u; q < 4u; q++) {
            let relu = max(t[q], vec4<f32>(0.0));
            for (var r = 0u; r < 4u; r++) { red[512u * q + 128u * r + out] = relu[r]; }
        }
    }
    workgroupBarrier();
    var u: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) { u[q] = vec4<f32>(w[$L2B$ + o]); }
    for (var c = 0u; c < 128u; c++) {
        let wv = w[$L2T$ + 64u * c + o];
        for (var q = 0u; q < 4u; q++) {
            let b = 512u * q + c;
            u[q] += wv * vec4<f32>(red[b], red[b + 128u], red[b + 256u], red[b + 384u]);
        }
    }
    for (var q = 0u; q < 4u; q++) {
        let out = x[q] + u[q];
        for (var r = 0u; r < 4u; r++) {
            let i = base + 4u * q + r;
            if (i < n) { h[64u * i + o] = out[r]; }
        }
    }
}
"#;

/// The scores of 16 candidates: the head's norm, a linear layer (a sum over the threads), the sigmoid.
const HEAD_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> w: array<f32>;
@group(0) @binding(1) var<storage, read> h: array<f32>;
@group(0) @binding(2) var<storage, read> count: Count;
@group(0) @binding(3) var<storage, read_write> scores: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let base = 16u * wg.x;
    let o = lid.x;
    let n = count.n;
    var v: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) {
        for (var r = 0u; r < 4u; r++) { v[q][r] = h[64u * row_of(base, 4u * q + r, n) + o]; }
    }
    norm(o, v, $HNW$, $HNB$);
    var p: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) { p[q] = w[$HW$ + o] * ys(q, o); }
    var s = totals(o, p);
    if (o < 16u && base + o < n) { scores[base + o] = 1.0 / (1.0 + exp(-(s[o / 4u][o % 4u] + w[$HB$]))); }
}
"#;

/// The object model's head for 16 candidates: the head's norm and its two outputs (sums over the threads), the
/// sigmoid of the first (the chance that the object is seen) and the second as it is (its standardized log visible
/// area).
const HEAD2_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> w: array<f32>;
@group(0) @binding(1) var<storage, read> h: array<f32>;
@group(0) @binding(2) var<storage, read> count: Count;
@group(0) @binding(3) var<storage, read_write> scores: array<f32>;
@group(0) @binding(4) var<storage, read_write> areas: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let base = 16u * wg.x;
    let o = lid.x;
    let n = count.n;
    var v: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) {
        for (var r = 0u; r < 4u; r++) { v[q][r] = h[64u * row_of(base, 4u * q + r, n) + o]; }
    }
    norm(o, v, $HNW$, $HNB$);
    var p: array<vec4<f32>, 4>;
    var pa: array<vec4<f32>, 4>;
    for (var q = 0u; q < 4u; q++) {
        let rows = ys(q, o);
        p[q] = w[$HW$ + o] * rows;
        pa[q] = w[$HW$ + 64u + o] * rows;
    }
    var s = totals(o, p);
    var a = totals(o, pa);
    if (o < 16u && base + o < n) {
        scores[base + o] = 1.0 / (1.0 + exp(-(s[o / 4u][o % 4u] + w[$HB$])));
        areas[base + o] = a[o / 4u][o % 4u] + w[$HB$ + 1u];
    }
}
"#;

/// The list as a mask over the faces (a thread a candidate, a workgroup a block of 64: `Count::wide`): a face whose
/// score reaches the threshold is listed. A workgroup a candidate would be more workgroups than a dispatch takes
/// from 65,536 candidates on, and wgpu skips such an indirect dispatch without a word: the list stayed empty.
const MARK_WGSL: &str = r#"
struct Mark { threshold: f32, pad0: u32, pad1: u32, pad2: u32 }
@group(0) @binding(0) var<uniform> mark: Mark;
@group(0) @binding(1) var<storage, read> cands: array<u32>;
@group(0) @binding(2) var<storage, read> scores: array<f32>;
@group(0) @binding(3) var<storage, read> count: Count;
@group(0) @binding(4) var<storage, read_write> listed: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i < count.n && scores[i] >= mark.threshold) { listed[cands[i]] = 1u; }
}
"#;

/// A shader's source: the common declarations, the norm if it uses one, and the body with each `$NAME$` replaced by
/// its offset.
/// An f32 rounded to the nearest FP16 (IEEE binary16), ties to even, as PyTorch's `.half()` rounds: past the
/// largest FP16 it is infinite, below half the smallest subnormal it is zero, a NaN stays a quiet NaN (T3.4k1).
pub fn f16_bits(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32;
    let man = b & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if man != 0 { 0x200 } else { 0 };
    }
    // The exponent as FP16's (bias 15); a carry of the rounding runs into it, and past 30 to the infinity.
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    let round = |q: u32, rem: u32, half: u32| q + (rem > half || (rem == half && q & 1 == 1)) as u32;
    if e > 0 {
        return sign | round(((e as u32) << 10) | (man >> 13), man & 0x1fff, 0x1000) as u16;
    }
    // A subnormal FP16 or zero: the significand with its leading one, in units of 2^-24.
    if exp == 0 {
        return sign;
    }
    let shift = (126 - exp) as u32;
    if shift > 24 {
        return sign;
    }
    let m = man | 0x80_0000;
    sign | round(m >> shift, m & ((1 << shift) - 1), 1 << (shift - 1)) as u16
}

/// An FP16's value: exact in f32.
pub fn f16_value(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (exp, man) = (((h >> 10) & 0x1f) as i32, (h & 0x3ff) as f32);
    sign * match exp {
        0 => man * 2f32.powi(-24),
        0x1f if man == 0.0 => f32::INFINITY,
        0x1f => f32::NAN,
        _ => (1024.0 + man) * 2f32.powi(exp - 25),
    }
}

/// The weights as the GPU keeps them in FP16 (T3.4k1): 32-bit words, first the feature scales as f32 (`mean` at
/// word 0, `std` at word `f`), then every value of `values` as an FP16 half from half `4 f` on, two to a word, the
/// lower half first. The values are those of the f32 buffer, transposed copies included; their offsets stay.
fn half_words(values: &[f32], mean: &[f32], std: &[f32]) -> Vec<u32> {
    let first = 2 * (mean.len() + std.len());
    let mut words: Vec<u32> = mean.iter().chain(std).map(|x| x.to_bits()).collect();
    words.resize((first + values.len()).div_ceil(2), 0);
    for (i, &x) in values.iter().enumerate() {
        let k = first + i;
        words[k / 2] |= (f16_bits(x) as u32) << (16 * (k % 2));
    }
    words
}

/// A shader made to read its weights as `half_words` keeps them (T3.4k1): the binding `w` holds words, every `w[i]`
/// reads a learned weight from half `first + i` (`wh`), and the embedding's feature scales, marked `ws` before, read
/// f32 words. A shader without the weights is as it was. The arithmetic is unchanged: FP16 widens to f32 exactly.
fn half_source(src: &str, first: usize) -> String {
    const F32_BINDING: &str = "var<storage, read> w: array<f32>;";
    if !src.contains(F32_BINDING) {
        return src.to_string();
    }
    let src = src.replace(F32_BINDING, "var<storage, read> w: array<u32>;");
    let bytes = src.as_bytes();
    let (mut out, mut start, mut i) = (String::with_capacity(src.len() + 256), 0, 0);
    while i + 1 < bytes.len() {
        let word = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if word && bytes[i] == b'w' && bytes[i + 1] == b'[' {
            let (mut depth, mut j) = (0, i + 1);
            loop {
                match bytes[j] {
                    b'[' => depth += 1,
                    b']' if depth == 1 => break,
                    b']' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            out.push_str(&src[start..i]);
            out.push_str("wh(");
            out.push_str(&src[i + 2..j]);
            out.push(')');
            i = j + 1;
            start = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&src[start..]);
    out.push_str(&format!(
        r#"
fn wh(i: u32) -> f32 {{
    let k = {first}u + i;
    let p = unpack2x16float(w[k >> 1u]);
    return select(p.x, p.y, (k & 1u) == 1u);
}}

fn ws(i: u32) -> f32 {{
    return bitcast<f32>(w[i]);
}}
"#
    ));
    out
}

fn source(body: &str, offsets: &[(&str, usize)]) -> String {
    let mut out = String::from(COMMON);
    if body.contains("norm(") {
        out.push_str(NORM_WGSL);
    }
    if body.contains("row_of(") {
        out.push_str(ROWS_WGSL);
    }
    let mut body = body.to_string();
    for (name, at) in offsets {
        body = body.replace(&format!("${name}$"), &format!("{at}u"));
    }
    assert!(!body.contains('$'), "every offset of the shader is given");
    out.push_str(&body);
    out
}

/// The headless GPU of the queries: the device, the weights' buffer and the pipelines; timestamps if the adapter has
/// them.
pub struct Inference {
    pub adapter: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    weights: wgpu::Buffer,
    pub two_sided: bool,
    /// The filter of the model's candidates (`Weights::filter`).
    pub filter: u32,
    /// The stream's model: its candidates are objects (T3.4f).
    pub objects: bool,
    /// The candidates a query may have (a query with more is refused): the blocks of 16 a dispatch takes, and for a
    /// local attention those its parts hold within the device's limit of a binding.
    pub cap: usize,
    features: wgpu::ComputePipeline,
    compact: wgpu::ComputePipeline,
    embed: wgpu::ComputePipeline,
    /// The keys, the order and the gathered boxes of the candidates of a local attention (K88), after the embedding.
    order: Option<Order>,
    /// The dispatches of the layers in order: each attention layer's three, or each feed-forward block.
    layers: Vec<(Stage, wgpu::ComputePipeline)>,
    head: wgpu::ComputePipeline,
    mark: wgpu::ComputePipeline,
    timer: Option<(wgpu::QuerySet, wgpu::Buffer, wgpu::Buffer, f64)>,
}

/// A local attention's dispatches before its layers (K88): the keys of the candidates' boxes, their radix sort (the
/// order to start, then each pass's counts, scan and moves) and the boxes gathered in the order.
struct Order {
    key: wgpu::ComputePipeline,
    rank: wgpu::ComputePipeline,
    init: wgpu::ComputePipeline,
    counts: Vec<wgpu::ComputePipeline>,
    scan: wgpu::ComputePipeline,
    scatter: Vec<wgpu::ComputePipeline>,
    gather: wgpu::ComputePipeline,
}

impl Order {
    /// Its dispatches in order, each with how it is sized and its name.
    fn passes(&self) -> Vec<(&wgpu::ComputePipeline, Size, String)> {
        let mut out = vec![(&self.key, Size::Wide, "key".to_string()), (&self.rank, Size::Rank, "order by count".to_string()), (&self.init, Size::Sort, "order start".to_string())];
        for p in 0..RADIX_PASSES {
            out.push((&self.counts[p], Size::Sort, format!("order count {p}")));
            out.push((&self.scan, Size::SortOne, format!("order scan {p}")));
            out.push((&self.scatter[p], Size::Sort, format!("order move {p}")));
        }
        out.push((&self.gather, Size::Wide, "gather".to_string()));
        out
    }
}

/// A dispatch of a layer: an attention layer's queries, keys and values, its attention and the rest of it, or a
/// feed-forward block of a model without attention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Qkv,
    Attend,
    LocalAttend,
    LocalMerge,
    Feed,
    Block,
}

/// How a dispatch of a query is sized: a thread an item, one workgroup, a workgroup a block of 16 candidates (the
/// attention and the rows' layers; indirect), of 64 (the list's mask, a local attention's keys and boxes; indirect),
/// a block of 16 and a part of its keys (a local attention; indirect), and the order's paths (`Count`; indirect).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Size {
    Items,
    One,
    Sixteen,
    Wide,
    Split,
    Rank,
    Sort,
    SortOne,
}

/// A scene on the GPU: its faces, the items the candidates are of (its faces, or its objects for the stream's model),
/// the buffers of a query and their bind groups, the buffer the answers are read through, and what a drawing of the
/// list takes: the corners of the faces' triangles, each triangle's face and the list as a mask over the items (1
/// listed). The peek buffer and its state read the last query's answer without waiting (`Inference::copy_peek`).
pub struct Loaded {
    faces: usize,
    items: usize,
    triangles: u32,
    camera: wgpu::Buffer,
    threshold: wgpu::Buffer,
    feats: wgpu::Buffer,
    cands: wgpu::Buffer,
    count: wgpu::Buffer,
    scores: wgpu::Buffer,
    areas: wgpu::Buffer,
    read: wgpu::Buffer,
    pub corners: wgpu::Buffer,
    pub triangle_faces: wgpu::Buffer,
    pub listed: wgpu::Buffer,
    groups: Vec<wgpu::BindGroup>,
    mark: wgpu::BindGroup,
    peek: wgpu::Buffer,
    peek_state: Arc<AtomicU8>,
}

/// The states of a scene's peek buffer: free, copied to in an encoder not yet submitted, being mapped, mapped.
const PEEK_FREE: u8 = 0;
const PEEK_COPIED: u8 = 1;
const PEEK_MAPPING: u8 = 2;
const PEEK_READY: u8 = 3;

/// What the last query of a loaded scene gave, read without waiting (the viewer's AI view; T3.4e): its candidates, the
/// faces of its list (ascending), and its pass's time on the GPU (ms, by timestamps) if the device takes them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peek {
    pub candidates: u32,
    /// The candidates of a refused query (more than `Inference::cap`), else 0.
    pub refused: u32,
    pub listed: Vec<u32>,
    pub gpu_ms: Option<f64>,
}

impl Loaded {
    /// The triangles of the scene's faces.
    pub fn triangles(&self) -> u32 {
        self.triangles
    }

    pub fn faces(&self) -> usize {
        self.faces
    }
}

/// What a query gives back: the candidates (faces of the scene, or its objects, ascending), their scores, the object
/// model's second output (the standardized log visible area) and, if asked, their features; the round trip (ms, from
/// the camera's upload to the answer read) and the pass's time on the GPU (ms, by timestamps) if the adapter has them.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    /// The candidates of a refused query (more than `Inference::cap`), else 0.
    pub refused: u32,
    pub cands: Vec<u32>,
    pub scores: Vec<f32>,
    pub areas: Vec<f32>,
    pub feats: Vec<f32>,
    pub trip_ms: f64,
    pub gpu_ms: Option<f64>,
}

impl Inference {
    pub fn new(backend: Option<Backend>, weights: &Weights) -> Result<Inference, String> {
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
        let info = adapter.get_info();
        let timestamps = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
        // The buffers as large as the card takes, as the window's (K8; gpu.rs): a local attention's parts hold that
        // many candidates (`Inference::cap`).
        let card = adapter.limits();
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("inference"),
            required_features: timestamps,
            required_limits: wgpu::Limits { max_buffer_size: card.max_buffer_size, max_storage_buffer_binding_size: card.max_storage_buffer_binding_size, ..wgpu::Limits::default() },
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| e.to_string())?;
        Inference::on(&device, &queue, weights, format!("{} ({:?})", info.name, info.backend), !timestamps.is_empty())
    }

    /// The pipelines and the weights on a device that is there (the window's); `timestamps` if the device takes them.
    pub fn on(device: &wgpu::Device, queue: &wgpu::Queue, weights: &Weights, adapter: String, timestamps: bool) -> Result<Inference, String> {
        let (device, queue) = (device.clone(), queue.clone());
        let o = weights.offsets()?;
        let f = weights.features();
        // FP16 weights (T3.4k1): the scales are f32 words at the buffer's start, the halves follow (`half_words`).
        let first_half = 4 * f;
        let pipeline = |label: &str, body: &str, offsets: &[(&str, usize)]| {
            let text = if weights.half {
                half_source(&source(&body.replace("w[$MEAN$ + c]", "ws($MEAN$ + c)").replace("w[$STD$ + c]", "ws($STD$ + c)"), offsets), first_half)
            } else {
                source(body, offsets)
            };
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(text.into()) });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(label), layout: None, module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None })
        };
        let features = if weights.objects { pipeline("object features", OBJECT_FEATURES_WGSL, &[]) } else { pipeline("features", FEATURES_WGSL, &[]) };
        // The candidates a query may have (a query with more is refused). Its blocks of 16 are a workgroup each, and
        // a dispatch takes so many a dimension: wgpu skips a larger indirect dispatch without a word. A local
        // attention's parts are bound whole besides: they hold the candidates the device's limit of a binding takes.
        let limits = device.limits();
        let dispatched = BLOCK * limits.max_compute_workgroups_per_dimension as usize;
        let held = if weights.local { limits.max_storage_buffer_binding_size.min(limits.max_buffer_size) as usize / PART_BYTES } else { usize::MAX };
        let cap = held.min(dispatched).min(u32::MAX as usize);
        let compact = pipeline("compact", COMPACT_WGSL, &[("CAP", cap), ("SORT", SORT_FROM)]);
        let (d, h) = (WIDTH, HIDDEN);
        // The matrices of the rows' layers are also written transposed (input-major) after the weights: a thread an
        // output reads, for each input, the weight next to its neighbours' (T3.4h3). The sums are as before.
        let mut values = weights.values.clone();
        let mut transposed = |at: usize, rows: usize, cols: usize| {
            let t = values.len();
            values.extend((0..cols).flat_map(|c| (0..rows).map(move |r| weights.values[at + r * cols + c])));
            t
        };
        let (mean, std) = if weights.half { (0, f) } else { (o.mean, o.std) };
        let embed = pipeline("embed", EMBED_WGSL, &[("F", f), ("F16", 16 * f), ("MEAN", mean), ("STD", std), ("W0T", transposed(o.embed[0], d, f)), ("B0", o.embed[1]), ("W2T", transposed(o.embed[2], d, d)), ("B2", o.embed[3])]);
        let mut layers = Vec::new();
        let b = weights.box_at();
        let boxed = [("F", f), ("B0", b), ("B1", b + 1), ("B2", b + 2), ("B3", b + 3)];
        let order = weights.local.then(|| Order {
            key: pipeline("key", KEY_WGSL, &boxed),
            rank: pipeline("order by count", RANK_WGSL, &[]),
            init: pipeline("order start", INIT_WGSL, &[]),
            counts: (0..RADIX_PASSES).map(|p| pipeline("order count", COUNT_WGSL, &[("S", RADIX_BITS * p)])).collect(),
            scan: pipeline("order scan", SCAN_WGSL, &[]),
            scatter: (0..RADIX_PASSES).map(|p| pipeline("order move", SCATTER_WGSL, &[("S", RADIX_BITS * p)])).collect(),
            gather: pipeline("gather", GATHER_WGSL, &boxed),
        });
        for l in &o.layers {
            layers.push((Stage::Qkv, pipeline("qkv", QKV_WGSL, &[("INT", transposed(l[0], 3 * d, d)), ("INB", l[1]), ("N1W", l[8]), ("N1B", l[9])])));
            if weights.local {
                let attend = format!("{}{LOCAL_ATTEND_WGSL}", if weights.margin.is_some() { MARGIN_MEETS } else { EDGE_MEETS });
                let margin = [("MB", weights.margin.map_or(0, |m| m.to_bits() as usize))];
                layers.push((Stage::LocalAttend, pipeline("local attend", &attend, &margin[..weights.margin.is_some() as usize])));
                layers.push((Stage::LocalMerge, pipeline("local merge", LOCAL_MERGE_WGSL, &[])));
            } else {
                layers.push((Stage::Attend, pipeline("attend", ATTEND_WGSL, &[])));
            }
            let (out, l1, l2) = (transposed(l[2], d, d), transposed(l[4], h, d), transposed(l[6], d, h));
            layers.push((Stage::Feed, pipeline("feed", FEED_WGSL, &[("OUTT", out), ("OUTB", l[3]), ("L1T", l1), ("L1B", l[5]), ("L2T", l2), ("L2B", l[7]), ("N2W", l[10]), ("N2B", l[11])])));
        }
        for b in &o.blocks {
            let (l1, l2) = (transposed(b[2], h, d), transposed(b[4], d, h));
            layers.push((Stage::Block, pipeline("block", BLOCK_WGSL, &[("NW", b[0]), ("NB", b[1]), ("L1T", l1), ("L1B", b[3]), ("L2T", l2), ("L2B", b[5])])));
        }
        let head = pipeline("head", if weights.objects { HEAD2_WGSL } else { HEAD_WGSL }, &[("HNW", o.head[0]), ("HNB", o.head[1]), ("HW", o.head[2]), ("HB", o.head[3])]);
        let mark = pipeline("mark", MARK_WGSL, &[]);
        let words = if weights.half { half_words(&values, &weights.values[o.mean..o.mean + f], &weights.values[o.std..o.std + f]) } else { values.iter().map(|x| x.to_bits()).collect() };
        let buffer = wgpu::BufferDescriptor { label: Some("weights"), size: (4 * words.len()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false };
        let weights_buffer = device.create_buffer(&buffer);
        queue.write_buffer(&weights_buffer, 0, bytemuck::cast_slice(&words));
        let timer = timestamps.then(|| {
            let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("query"), ty: wgpu::QueryType::Timestamp, count: 2 });
            let size = 2 * wgpu::QUERY_SIZE as u64;
            let resolved = device.create_buffer(&wgpu::BufferDescriptor { label: Some("resolved"), size, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
            let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("ticks"), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            (set, resolved, read, queue.get_timestamp_period() as f64)
        });
        Ok(Inference { adapter, device, queue, weights: weights_buffer, two_sided: weights.two_sided, filter: weights.filter(), objects: weights.objects, cap, features, compact, embed, order, layers, head, mark, timer })
    }

    /// The features of a candidate of the model: an object's or a face's.
    pub fn features(&self) -> usize {
        if self.objects { OBJECT_FEATURES } else { FEATURES }
    }

    /// The dispatches of a query in order, each with how it is sized: features, compaction, embedding, the layers'
    /// and the head.
    fn passes(&self) -> Vec<(&wgpu::ComputePipeline, Size)> {
        let layers = self.layers.iter().map(|(stage, p)| {
            let size = match stage {
                Stage::Attend | Stage::LocalMerge => Size::Sixteen,
                Stage::LocalAttend => Size::Split,
                Stage::Qkv | Stage::Feed | Stage::Block => Size::Sixteen,
            };
            (p, size)
        });
        let order = self.order.iter().flat_map(|o| o.passes()).map(|(p, size, _)| (p, size));
        [(&self.features, Size::Items), (&self.compact, Size::One), (&self.embed, Size::Sixteen)].into_iter().chain(order).chain(layers).chain([(&self.head, Size::Sixteen)]).collect()
    }

    /// The names of the dispatches of `passes` (`stages`' order): an attention layer's three under its number, the
    /// blocks of a model without attention under theirs.
    pub fn stage_names(&self) -> Vec<String> {
        let mut names: Vec<String> = ["features", "compaction", "embedding"].map(String::from).into();
        if let Some(o) = &self.order {
            names.extend(o.passes().into_iter().map(|(_, _, name)| name));
        }
        let (mut layer, mut block) = (0, 0);
        for (stage, _) in &self.layers {
            names.push(match stage {
                Stage::Qkv => format!("qkv {layer}"),
                Stage::Attend | Stage::LocalAttend => format!("attention {layer}"),
                Stage::LocalMerge => format!("merge {layer}"),
                Stage::Feed => {
                    layer += 1;
                    format!("feed {}", layer - 1)
                }
                Stage::Block => {
                    block += 1;
                    format!("block {}", block - 1)
                }
            });
        }
        names.push("head".into());
        names
    }

    /// A dispatch put in a pass, sized as `passes` says: the indirect ones read their workgroups where the count has
    /// them.
    fn dispatch(pass: &mut wgpu::ComputePass, size: Size, scene: &Loaded) {
        use std::mem::offset_of;
        let at = match size {
            Size::Items => return pass.dispatch_workgroups((scene.items as u32).div_ceil(64).max(1), 1, 1),
            Size::One => return pass.dispatch_workgroups(1, 1, 1),
            Size::Sixteen => offset_of!(Count, blocks),
            Size::Wide => offset_of!(Count, wide),
            Size::Split => offset_of!(Count, split),
            Size::Rank => offset_of!(Count, rank),
            Size::Sort => offset_of!(Count, sort),
            Size::SortOne => offset_of!(Count, sort_one),
        };
        pass.dispatch_workgroups_indirect(&scene.count, at as u64);
    }

    /// A scene's buffers for a face model, sized for every face a candidate.
    pub fn load(&self, scene: &SceneFaces) -> Loaded {
        assert!(!self.objects, "the stream's model loads a scene with its objects (load_objects)");
        self.load_with(scene, None)
    }

    /// A scene's buffers for the stream's model, sized for every object a candidate.
    pub fn load_objects(&self, scene: &SceneFaces, objects: &SceneObjects) -> Loaded {
        assert!(self.objects, "a face model loads a scene by its faces (load)");
        self.load_with(scene, Some(objects))
    }

    fn load_with(&self, scene: &SceneFaces, objects: Option<&SceneObjects>) -> Loaded {
        let items_count = objects.map_or(scene.faces(), SceneObjects::objects);
        let faces = items_count.max(1);
        let features = self.features();
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let buffer = |label: &str, bytes: usize, usage: wgpu::BufferUsages| self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: bytes.max(16) as u64, usage, mapped_at_creation: false });
        let filled = |label: &str, data: &[u8]| {
            let b = buffer(label, data.len(), storage);
            self.queue.write_buffer(&b, 0, data);
            b
        };
        let camera = buffer("camera", size_of::<Camera>(), wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let threshold = buffer("threshold", 16, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let corners = filled("corners", bytemuck::cast_slice(&scene.corners));
        let face_of: Vec<u32> = (0..scene.faces()).flat_map(|f| std::iter::repeat_n(f as u32, (scene.face_triangles[f + 1] - scene.face_triangles[f]) as usize)).collect();
        let triangle_faces = filled("triangle faces", bytemuck::cast_slice(&face_of));
        let listed = buffer("listed", 4 * faces, storage);
        let face_tris = filled("face triangles", bytemuck::cast_slice(&scene.face_triangles));
        let face_info = filled("face info", bytemuck::cast_slice(&scene.face_info));
        let feats = buffer("features", 4 * features * faces, storage);
        let flags = buffer("flags", 4 * faces, storage);
        let cands = buffer("candidates", 4 * faces, storage);
        let count = buffer("count", size_of::<Count>(), storage | wgpu::BufferUsages::INDIRECT);
        let h = buffer("rows", 4 * WIDTH * faces, storage);
        let qkv = buffer("qkv", 4 * 3 * WIDTH * faces, storage);
        let att = buffer("attention", 4 * WIDTH * faces, storage);
        let keys = buffer("keys", 4 * faces, storage);
        let perm = buffer("order", 4 * faces, storage);
        let moved = buffer("order between passes", if self.order.is_some() { 4 * faces } else { 16 }, storage);
        let counts = buffer("order counts", if self.order.is_some() { 4 * 32 * faces.div_ceil(64) } else { 16 }, storage);
        let sbox = buffer("ordered boxes", 16 * faces, storage);
        let tbox = buffer("tile boxes", 16 * 4 * faces.div_ceil(64), storage);
        let parts = buffer("attention parts", if self.order.is_some() { PART_BYTES * faces.min(self.cap) } else { 16 }, storage);
        let scores = buffer("scores", 4 * faces, storage);
        let areas = buffer("areas", 4 * faces, storage);
        let read = buffer("read", size_of::<Count>() + 4 * (3 + features) * faces, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let group = |pipeline: &wgpu::ComputePipeline, buffers: &[&wgpu::Buffer]| {
            let entries: Vec<wgpu::BindGroupEntry> = buffers.iter().enumerate().map(|(k, b)| wgpu::BindGroupEntry { binding: k as u32, resource: b.as_entire_binding() }).collect();
            self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipeline.get_bind_group_layout(0), entries: &entries })
        };
        let first = match objects {
            Some(objects) => {
                let object_faces = filled("object faces", bytemuck::cast_slice(&objects.object_faces));
                let object_info = filled("object info", bytemuck::cast_slice(&objects.object_info));
                group(&self.features, &[&camera, &corners, &face_tris, &face_info, &object_faces, &object_info, &feats, &flags])
            }
            None => group(&self.features, &[&camera, &corners, &face_tris, &face_info, &feats, &flags]),
        };
        let mut groups = vec![
            first,
            group(&self.compact, &[&camera, &flags, &cands, &count]),
            group(&self.embed, &[&self.weights, &feats, &cands, &count, &h]),
        ];
        if let Some(o) = &self.order {
            groups.push(group(&o.key, &[&feats, &cands, &count, &keys]));
            groups.push(group(&o.rank, &[&keys, &count, &perm]));
            groups.push(group(&o.init, &[&count, &perm]));
            // The passes move the order between two buffers; an even count of them ends in `perm`.
            for p in 0..RADIX_PASSES {
                let (src, dst) = if p % 2 == 0 { (&perm, &moved) } else { (&moved, &perm) };
                groups.push(group(&o.counts[p], &[&keys, &count, src, &counts]));
                groups.push(group(&o.scan, &[&count, &counts]));
                groups.push(group(&o.scatter[p], &[&keys, &count, src, &counts, dst]));
            }
            groups.push(group(&o.gather, &[&feats, &cands, &count, &perm, &sbox, &tbox]));
        }
        for (stage, p) in &self.layers {
            groups.push(match stage {
                Stage::Qkv => group(p, &[&self.weights, &h, &count, &qkv]),
                Stage::Attend => group(p, &[&qkv, &count, &att]),
                Stage::LocalAttend => group(p, &[&qkv, &count, &parts, &perm, &sbox, &tbox]),
                Stage::LocalMerge => group(p, &[&parts, &count, &perm, &att]),
                Stage::Feed => group(p, &[&self.weights, &att, &count, &h]),
                Stage::Block => group(p, &[&self.weights, &count, &h]),
            });
        }
        groups.push(if self.objects { group(&self.head, &[&self.weights, &h, &count, &scores, &areas]) } else { group(&self.head, &[&self.weights, &h, &count, &scores]) });
        let mark = group(&self.mark, &[&threshold, &cands, &scores, &count, &listed]);
        let peek = buffer("peek", size_of::<Count>() + 2 * wgpu::QUERY_SIZE as usize + 4 * faces, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        Loaded { faces: scene.faces(), items: items_count, triangles: face_of.len() as u32, camera, threshold, feats, cands, count, scores, areas, read, corners, triangle_faces, listed, groups, mark, peek, peek_state: Arc::new(AtomicU8::new(PEEK_FREE)) }
    }

    /// The answer of the last query of a scene copied, in an encoder, to the buffer it is read from without waiting:
    /// the count, the timestamps the last timed pass resolved (`resolve_timer`) and the list's mask. False while the
    /// buffer is still being read: the caller copies in a later frame. After the encoder is submitted, `map_peek`.
    pub fn copy_peek(&self, encoder: &mut wgpu::CommandEncoder, scene: &Loaded) -> bool {
        if scene.peek_state.compare_exchange(PEEK_FREE, PEEK_COPIED, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return false;
        }
        let (count, ticks) = (size_of::<Count>() as u64, 2 * wgpu::QUERY_SIZE as u64);
        encoder.copy_buffer_to_buffer(&scene.count, 0, &scene.peek, 0, count);
        if let Some((_, resolved, ..)) = &self.timer {
            encoder.copy_buffer_to_buffer(resolved, 0, &scene.peek, count, ticks);
        }
        encoder.copy_buffer_to_buffer(&scene.listed, 0, &scene.peek, count + ticks, 4 * scene.items.max(1) as u64);
        true
    }

    /// Starts reading what `copy_peek` copied, once its encoder is submitted.
    pub fn map_peek(&self, scene: &Loaded) {
        if scene.peek_state.compare_exchange(PEEK_COPIED, PEEK_MAPPING, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            let state = Arc::clone(&scene.peek_state);
            scene.peek.slice(..).map_async(wgpu::MapMode::Read, move |done| state.store(if done.is_ok() { PEEK_READY } else { PEEK_FREE }, Ordering::Release));
        }
    }

    /// The answer `map_peek` reads, once it is there: the device is polled without waiting.
    pub fn take_peek(&self, scene: &Loaded) -> Option<Peek> {
        let _ = self.device.poll(wgpu::PollType::Poll);
        if scene.peek_state.load(Ordering::Acquire) != PEEK_READY {
            return None;
        }
        let peek = scene.peek.slice(..).get_mapped_range().ok().map(|bytes| {
            let count: Count = bytemuck::pod_read_unaligned(&bytes[..size_of::<Count>()]);
            let words = |from: usize, k: usize| bytes[from..from + 8 * k].as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b)).collect::<Vec<_>>();
            let ticks = words(size_of::<Count>(), 2);
            let mask = &bytes[size_of::<Count>() + 2 * wgpu::QUERY_SIZE as usize..][..4 * scene.items];
            Peek {
                candidates: count.n,
                refused: count.refused,
                listed: mask.as_chunks::<4>().0.iter().enumerate().filter(|(_, w)| u32::from_le_bytes(**w) == 1).map(|(f, _)| f as u32).collect(),
                gpu_ms: self.timer.as_ref().map(|t| ticks[1].saturating_sub(ticks[0]) as f64 * t.3 / 1e6),
            }
        });
        scene.peek.unmap();
        scene.peek_state.store(PEEK_FREE, Ordering::Release);
        peek
    }

    /// The dispatches of a query each in a pass of its own, timed on the GPU: ms by dispatch (`stage_names`). None
    /// without timestamps.
    pub fn stages(&self, scene: &Loaded, camera: &Camera) -> Result<Option<Vec<f64>>, String> {
        if self.timer.is_none() {
            return Ok(None);
        }
        let k = self.passes().len();
        let set = self.device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("stages"), ty: wgpu::QueryType::Timestamp, count: 2 * k as u32 });
        let size = 2 * k as u64 * wgpu::QUERY_SIZE as u64;
        let resolved = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("stages"), size, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("stage ticks"), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&scene.camera, 0, bytemuck::bytes_of(&camera.with_filter(self.filter).over(scene.items)));
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("stages") });
        for (j, ((pipeline, size), group)) in self.passes().into_iter().zip(&scene.groups).enumerate() {
            let timestamp_writes = Some(wgpu::ComputePassTimestampWrites { query_set: &set, beginning_of_pass_write_index: Some(2 * j as u32), end_of_pass_write_index: Some(2 * j as u32 + 1) });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            Self::dispatch(&mut pass, size, scene);
        }
        encoder.resolve_query_set(&set, 0..2 * k as u32, &resolved, 0);
        encoder.copy_buffer_to_buffer(&resolved, 0, &read, 0, size);
        self.queue.submit([encoder.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the GPU did not answer: {e}"))?;
        let period = self.timer.as_ref().map_or(1.0, |t| t.3);
        let ms = {
            let bytes = read.slice(..).get_mapped_range().map_err(|e| format!("the timestamps do not map: {e}"))?;
            let ticks: Vec<u64> = bytes.as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b)).collect();
            (0..k).map(|j| ticks[2 * j + 1].saturating_sub(ticks[2 * j]) as f64 * period / 1e6).collect()
        };
        read.unmap();
        Ok(Some(ms))
    }

    /// A query of a loaded scene put in an encoder: the camera (with the model's filter) and the threshold written, and
    /// one compute pass, timed if `timed` and the device takes timestamps. With a threshold the list is written as a
    /// mask over the faces (`Loaded::listed`); nothing is read back.
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, scene: &Loaded, camera: &Camera, threshold: Option<f32>, timed: bool) {
        self.queue.write_buffer(&scene.camera, 0, bytemuck::bytes_of(&camera.with_filter(self.filter).over(scene.items)));
        if let Some(th) = threshold {
            self.queue.write_buffer(&scene.threshold, 0, bytemuck::bytes_of(&[th, 0.0, 0.0, 0.0]));
            encoder.clear_buffer(&scene.listed, 0, None);
        }
        let timestamp_writes = self.timer.as_ref().filter(|_| timed).map(|(set, ..)| wgpu::ComputePassTimestampWrites { query_set: set, beginning_of_pass_write_index: Some(0), end_of_pass_write_index: Some(1) });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("query"), timestamp_writes });
        for ((pipeline, size), group) in self.passes().into_iter().zip(&scene.groups) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            Self::dispatch(&mut pass, size, scene);
        }
        if threshold.is_some() {
            pass.set_pipeline(&self.mark);
            pass.set_bind_group(0, &scene.mark, &[]);
            Self::dispatch(&mut pass, Size::Wide, scene);
        }
    }

    /// The timestamps of the last timed pass put in an encoder: resolved and copied to the buffer they are read from.
    pub fn resolve_timer(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some((set, resolved, read, _)) = &self.timer {
            encoder.resolve_query_set(set, 0..2, resolved, 0);
            encoder.copy_buffer_to_buffer(resolved, 0, read, 0, 2 * wgpu::QUERY_SIZE as u64);
        }
    }

    /// The GPU time (ms) of the timed pass last resolved, once the GPU has done it; None without timestamps.
    pub fn read_timer(&self) -> Result<Option<f64>, String> {
        let Some((_, _, read, period)) = &self.timer else { return Ok(None) };
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the GPU did not answer: {e}"))?;
        let ms = {
            let bytes = read.slice(..).get_mapped_range().map_err(|e| format!("the timestamps do not map: {e}"))?;
            let ticks: Vec<u64> = bytes.as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b)).collect();
            ticks[1].saturating_sub(ticks[0]) as f64 * period / 1e6
        };
        read.unmap();
        Ok(Some(ms))
    }

    /// A view of a loaded scene: the pass, then the answers read back (the features too if `features`).
    pub fn query(&self, scene: &Loaded, camera: &Camera, features: bool) -> Result<Answer, String> {
        let t = std::time::Instant::now();
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("query") });
        self.encode(&mut encoder, scene, camera, None, true);
        let faces = scene.items.max(1) as u64;
        let width = self.features();
        let count_bytes = size_of::<Count>() as u64;
        encoder.copy_buffer_to_buffer(&scene.count, 0, &scene.read, 0, count_bytes);
        encoder.copy_buffer_to_buffer(&scene.cands, 0, &scene.read, count_bytes, 4 * faces);
        encoder.copy_buffer_to_buffer(&scene.scores, 0, &scene.read, count_bytes + 4 * faces, 4 * faces);
        if self.objects {
            encoder.copy_buffer_to_buffer(&scene.areas, 0, &scene.read, count_bytes + 8 * faces, 4 * faces);
        }
        if features {
            encoder.copy_buffer_to_buffer(&scene.feats, 0, &scene.read, count_bytes + 12 * faces, 4 * width as u64 * faces);
        }
        self.resolve_timer(&mut encoder);
        self.queue.submit([encoder.finish()]);
        let mut answer = Answer::default();
        let slice = scene.read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the GPU did not answer: {e}"))?;
        {
            let bytes = slice.get_mapped_range().map_err(|e| format!("the answer does not map: {e}"))?;
            let count: Count = bytemuck::pod_read_unaligned(&bytes[..count_bytes as usize]);
            answer.refused = count.refused;
            let n = count.n as usize;
            let words = |from: u64, k: usize| -> Vec<[u8; 4]> { bytes[from as usize..from as usize + 4 * k].as_chunks::<4>().0.to_vec() };
            answer.cands = words(count_bytes, n).into_iter().map(u32::from_le_bytes).collect();
            answer.scores = words(count_bytes + 4 * faces, n).into_iter().map(f32::from_le_bytes).collect();
            if self.objects {
                answer.areas = words(count_bytes + 8 * faces, n).into_iter().map(f32::from_le_bytes).collect();
            }
            if features {
                let all: Vec<f32> = words(count_bytes + 12 * faces, width * scene.items).into_iter().map(f32::from_le_bytes).collect();
                answer.feats = answer.cands.iter().flat_map(|&f| all[width * f as usize..width * (f as usize + 1)].iter().copied()).collect();
            }
        }
        scene.read.unmap();
        answer.trip_ms = t.elapsed().as_secs_f64() * 1e3;
        answer.gpu_ms = self.read_timer()?;
        Ok(answer)
    }
}

/// The arrays of a split of the training data (`dataset`) the queries and the parity read.
pub struct Split {
    pub names: Vec<String>,
    scene_faces: Vec<i64>,
    face_object: Vec<i32>,
    face_triangles: Vec<i64>,
    triangles: Vec<f32>,
    normals: Vec<f32>,
    pub view_scene: Vec<i32>,
    pub view_camera: Vec<f32>,
    view_visible: Vec<i64>,
    visible_face: Vec<i32>,
    visible_area: Vec<f32>,
    /// Whether each face's object is open (`face_open`); empty in arrays written before T3.4j.
    face_open: Vec<u8>,
}

impl Split {
    pub fn load(dir: &Path) -> Result<Split, String> {
        let file = dir.join("scenes.txt");
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        Split::of(&text, |name| npy_in(dir, name))
    }

    /// The arrays of records made in memory (`dataset::arrays`).
    pub fn of_data(data: &crate::dataset::Dataset) -> Result<Split, String> {
        Split::of(&data.scenes, |name| {
            let file = format!("{name}.npy");
            let (_, a) = data.files.iter().find(|(n, _)| *n == file).ok_or(format!("no array {name}"))?;
            parse_npy(&crate::dataset::npy(a))
        })
    }

    fn of(scenes: &str, get: impl Fn(&str) -> Result<Npy, String>) -> Result<Split, String> {
        Ok(Split {
            names: scenes.lines().map(|l| l.split_whitespace().nth(1).unwrap_or("").to_string()).collect(),
            scene_faces: get("scene_faces")?.i64s()?,
            face_object: get("face_object")?.i32s()?,
            face_triangles: get("face_triangles")?.i64s()?,
            triangles: get("triangles")?.f32s()?,
            normals: get("face_normal")?.f32s()?,
            view_scene: get("view_scene")?.i32s()?,
            view_camera: get("view_camera")?.f32s()?,
            view_visible: get("view_visible")?.i64s()?,
            visible_face: get("visible_face")?.i32s()?,
            visible_area: get("visible_area")?.f32s()?,
            face_open: get("face_open").ok().map(|a| a.u8s()).transpose()?.unwrap_or_default(),
        })
    }

    /// The first face of a scene and its faces for the queries.
    pub fn scene(&self, s: usize) -> (usize, SceneFaces) {
        let (f0, f1) = (self.scene_faces[s] as usize, self.scene_faces[s + 1] as usize);
        let (t0, t1) = (self.face_triangles[f0] as usize, self.face_triangles[f1] as usize);
        let face_triangles: Vec<u32> = self.face_triangles[f0..=f1].iter().map(|&t| (t as usize - t0) as u32).collect();
        let objects = self.face_object[f0..f1].iter().map(|&o| o as u32).collect();
        (f0, SceneFaces::new(&self.triangles[9 * t0..9 * t1], &face_triangles, &self.normals[3 * f0..3 * f1], self.face_open.get(f0..f1).unwrap_or(&[])).with_objects(objects))
    }

    /// A scene's objects for the stream's model, from its faces (`scene`).
    pub fn objects(&self, s: usize, faces: &SceneFaces) -> Result<SceneObjects, String> {
        let (f0, f1) = (self.scene_faces[s] as usize, self.scene_faces[s + 1] as usize);
        SceneObjects::new(faces, &self.face_object[f0..f1]).map_err(|e| format!("{}: {e}", self.names.get(s).map_or("", String::as_str)))
    }

    pub fn camera(&self, view: usize, faces: usize) -> Camera {
        Camera::of(&self.view_camera[11 * view..11 * view + 11], faces)
    }

    /// A view's visible items with their areas on the screen: its faces (faces of the split), or for the stream's
    /// model its objects (of the scene, `face_object`), each with the sum of its faces' areas, ascending.
    pub fn visible_items(&self, view: usize, objects: bool) -> Vec<(usize, f32)> {
        if !objects {
            return self.visible(view).collect();
        }
        let mut by: std::collections::BTreeMap<usize, f64> = std::collections::BTreeMap::new();
        for (f, area) in self.visible(view) {
            *by.entry(self.face_object[f] as usize).or_insert(0.0) += area as f64;
        }
        by.into_iter().map(|(o, a)| (o, a as f32)).collect()
    }

    /// A view's visible faces (faces of the split) and their areas on the screen.
    pub fn visible(&self, view: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
        (self.view_visible[view] as usize..self.view_visible[view + 1] as usize).map(|k| (self.visible_face[k] as usize, self.visible_area[k]))
    }
}

/// What `model_sets` gives: each frame's (object, faces listed) pairs, the queries' GPU times (ms) and the adapter.
pub type ModelSets = (Vec<Vec<(u32, u32)>>, Vec<f64>, String);

/// How an object's priority comes from the faces a face model lists of it (T3.4d2), each with its score s and its
/// box's share of the screen b (feature 17): their count; the expected area Σ s·b; the chance that one of them is
/// seen, 1 − Π(1 − s), times the largest b; the largest s times the largest b. The stream's model (T3.4f) scores the
/// object itself: its expected visible area, s · exp(m + d · r) (r its second output, m and d its scale; the default),
/// or s times its box's share of the screen (feature 10; docs/mimari/akis-modeli.md "5.").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Faces,
    Area,
    Chance,
    Peak,
    Expected,
    Box,
}

impl Weight {
    pub fn of(word: &str) -> Option<Weight> {
        [("faces", Weight::Faces), ("area", Weight::Area), ("chance", Weight::Chance), ("peak", Weight::Peak), ("expected", Weight::Expected), ("box", Weight::Box)].into_iter().find(|(w, _)| *w == word).map(|(_, k)| k)
    }

    /// Whether the weight is one of the stream's model's (of an object's own scores).
    fn of_objects(self) -> bool {
        matches!(self, Weight::Expected | Weight::Box)
    }
}

/// The model's lists of a record's frames (T3.4d): for each frame, the objects of the faces the model lists at the
/// threshold (the first tier's if none is given) for the frame's camera, or for the camera given of each frame (a
/// predicted one, `stream::predicted_cameras`; T3.4d4), with each object's weight (`Weight`: the faces listed, or in
/// millionths), by object; and the queries' GPU times (ms). The record is one scene.
pub fn model_sets(record: &crate::labels::Record, export: &Path, threshold: Option<f32>, weight: Weight, cameras: Option<&[crate::stream::View]>, backend: Option<Backend>) -> Result<ModelSets, String> {
    let data = crate::dataset::arrays(&[("record".to_string(), record.clone())])?;
    let split = Split::of_data(&data)?;
    let weights = Weights::load(export)?;
    let threshold = threshold.or(weights.thresholds.first().map(|t| t.1)).ok_or("the model has no threshold")?;
    // The stream's model weighs its objects by their expected area unless told otherwise.
    let weight = if weights.objects && weight == Weight::Faces { Weight::Expected } else { weight };
    if weights.objects != weight.of_objects() {
        return Err(format!("the weight {weight:?} is not one of a {} model", if weights.objects { "stream (object)" } else { "face" }));
    }
    let gpu = Inference::new(backend, &weights)?;
    let (f0, faces) = split.scene(0);
    let loaded = if weights.objects { gpu.load_objects(&faces, &split.objects(0, &faces)?) } else { gpu.load(&faces) };
    let (area_mean, area_std) = weights.area_scale().unwrap_or((0.0, 1.0));
    let (mut sets, mut times) = (Vec::with_capacity(split.view_scene.len()), Vec::new());
    if cameras.is_some_and(|c| c.len() != split.view_scene.len()) {
        return Err("the cameras given are not one a frame".into());
    }
    for view in 0..split.view_scene.len() {
        let camera = match cameras {
            Some(c) => Camera::of(&c[view].map(|x| x as f32), faces.faces()),
            None => split.camera(view, faces.faces()),
        };
        let answer = gpu.query(&loaded, &camera, !matches!(weight, Weight::Faces | Weight::Expected))?;
        times.extend(answer.gpu_ms);
        if weights.objects {
            // The object's own scores: its expected visible area, or its score times its box's share of the screen.
            let listed = answer.cands.iter().enumerate().filter(|&(k, _)| answer.scores[k] >= threshold).map(|(k, &o)| {
                let s = answer.scores[k] as f64;
                let w = if weight == Weight::Box { s * answer.feats[OBJECT_FEATURES * k + 10] as f64 } else { s * (area_mean + area_std * answer.areas[k] as f64).exp() };
                (o, (w * 1e6).round().clamp(1.0, u32::MAX as f64) as u32)
            });
            sets.push(listed.collect());
            continue;
        }
        // By object: the faces listed, Σ s·b, Π(1 − s), the largest s and the largest b.
        let mut objects: std::collections::BTreeMap<u32, (f64, f64, f64, f64, f64)> = std::collections::BTreeMap::new();
        for (k, (f, &s)) in answer.cands.iter().zip(&answer.scores).enumerate() {
            if s >= threshold {
                // The share of the screen the face's box covers (feature 17): the model's own measure of the area at
                // stake, not the frame's pixels.
                let (s, b) = (s as f64, if weight == Weight::Faces { 0.0 } else { answer.feats[FEATURES * k + 17] as f64 });
                let e = objects.entry(split.face_object[f0 + *f as usize] as u32).or_insert((0.0, 0.0, 1.0, 0.0, 0.0));
                *e = (e.0 + 1.0, e.1 + s * b, e.2 * (1.0 - s), e.3.max(s), e.4.max(b));
            }
        }
        let weigh = |(n, area, miss, peak, box_): (f64, f64, f64, f64, f64)| match weight {
            Weight::Faces => n,
            Weight::Area => area * 1e6,
            Weight::Chance => (1.0 - miss) * box_ * 1e6,
            Weight::Peak => peak * box_ * 1e6,
            Weight::Expected | Weight::Box => unreachable!("the stream's model's weights are its objects' own"),
        };
        sets.push(objects.into_iter().map(|(o, e)| (o, weigh(e).round().max(1.0) as u32)).collect());
    }
    Ok((sets, times, gpu.adapter.clone()))
}

/// What a view's list is worth (K73; docs/mimari/yapay-zeka-gorusu.md "6."): the candidates, the faces listed, the
/// faces visible and those of them listed, and K73's accuracy for A: the visible area of the listed faces over the
/// view's visible area (1 if none). The parity's and the viewer's AI view's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measure {
    pub candidates: usize,
    pub listed: usize,
    pub visible: usize,
    pub hits: usize,
    pub correct: f64,
}

impl Measure {
    /// The measure of a list of `listed` faces, `is_listed` telling which, among `candidates`, for a view's visible
    /// faces with the shares of the screen they cover.
    pub fn of(candidates: usize, listed: usize, visible: impl IntoIterator<Item = (usize, f32)>, is_listed: impl Fn(usize) -> bool) -> Measure {
        let (mut seen, mut total, mut count, mut hits) = (0.0, 0.0, 0, 0);
        for (face, area) in visible {
            total += area as f64;
            count += 1;
            if is_listed(face) {
                seen += area as f64;
                hits += 1;
            }
        }
        Measure { candidates, listed, visible: count, hits, correct: if total > 0.0 { seen / total } else { 1.0 } }
    }

    /// The listed faces that are visible over the listed (NaN for an empty list).
    pub fn precision(&self) -> f64 {
        if self.listed > 0 { self.hits as f64 / self.listed as f64 } else { f64::NAN }
    }

    /// The visible faces that are listed over the visible (1 if none is visible).
    pub fn recall(&self) -> f64 {
        if self.visible > 0 { self.hits as f64 / self.visible as f64 } else { 1.0 }
    }
}

/// K73's accuracy for A of a view of a split (`Measure::correct`): the listed items are faces of the split, or for the
/// stream's model objects of the view's scene (an object listed is all its faces listed).
fn correct_area(split: &Split, view: usize, objects: bool, listed: &std::collections::BTreeSet<usize>) -> f64 {
    Measure::of(0, listed.len(), split.visible_items(view, objects), |i| listed.contains(&i)).correct
}

/// The mean of a list's values and the mean of its lowest 5% (at least one).
pub fn mean_and_worst(values: &mut [f64]) -> (f64, f64) {
    values.sort_by(f64::total_cmp);
    let worst = values.len().div_ceil(20).max(1).min(values.len());
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    (mean(values), mean(&values[..worst]))
}

fn quantiles(values: &mut [f64]) -> String {
    if values.is_empty() {
        return "-".into();
    }
    values.sort_by(f64::total_cmp);
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    format!("{:.3} | {:.3} | {:.3}", at(0.5), at(0.95), values[values.len() - 1])
}

/// The parity of the GPU's inference with PyTorch's on the views an export holds (`tools/train/visibility.py
/// --export`), and the queries' times. `data` is the split's arrays, `export` the export's directory. With `all`, or an
/// export without the parity's arrays, every view of the split is queried and only the GPU's side is reported: its
/// lists' accuracy (K73), sizes and times (a split of other scenes, such as a record's; `--record-arrays`). With
/// `only`, the measure of that view of the split is printed at every tier (the AI view's line; T3.4e2).
///
/// With `dump` (a directory, and whether the features go too) the GPU's side of every view queried is written as the
/// training tool's export has its own: `view_index.npy`, `view_candidates.npy` (the first candidate of each view, then
/// their count), `candidate_face.npy` (faces of the split, or objects of the scene), `scores.npy` and, if asked,
/// `features.npy`. A refused view has no candidate. It is what scores a session's views for the hard examples (K96),
/// what compares two models at lists of the same length (K98), and what the boxes on the screen are compared by
/// (K95). The dispatches are not timed one by one then.
pub fn parity_report(data: &Path, export: &Path, backend: Option<Backend>, runs: usize, all: bool, only: Option<usize>, dump: Option<(&Path, bool)>) -> Result<(), String> {
    use std::collections::BTreeSet;
    let split = Split::load(data)?;
    let weights = Weights::load(export)?;
    let tiers = weights.thresholds.clone();
    let parity = !all && export.join("view_index.npy").exists();
    let objects = weights.objects;
    // A face model's candidates are faces of the split; the stream's model's are objects of the view's scene, with its
    // second output beside the scores.
    let (offsets, view_index, their_face, their_feats, their_scores, their_areas) = if parity {
        let areas = if objects { npy_in(export, "area_scores")?.f32s()? } else { Vec::new() };
        (npy_in(export, "view_candidates")?.i64s()?, npy_in(export, "view_index")?.i32s()?, npy_in(export, if objects { "candidate_object" } else { "candidate_face" })?.i32s()?, npy_in(export, "features")?.f32s()?, npy_in(export, "scores")?.f32s()?, areas)
    } else {
        let views = split.view_scene.len();
        (vec![0; views + 1], (0..views as i32).collect(), Vec::new(), Vec::new(), Vec::new(), Vec::new())
    };
    let gpu = Inference::new(backend, &weights)?;
    let width = gpu.features();
    let filter = weights.filter_name();
    if weights.open && split.face_open.is_empty() {
        return Err(format!("{}: the arrays do not say which objects are open (face_open), and the model's filter is open", data.display()));
    }
    let cap = if weights.local { format!(" | local attention, a query takes {} candidates at most", gpu.cap) } else { String::new() };
    let kept = if weights.half { " kept as FP16 (T3.4k1)" } else { "" };
    println!("adapter {} | {} views, {runs} timed queries each | weights {}{kept}, candidates {filter}{cap} | tiers {}", gpu.adapter, view_index.len(), weights.values.len(), tiers.iter().map(|(t, th)| format!("{t} at {th:.4}")).collect::<Vec<_>>().join(", "));

    let kinds: Vec<String> = { split.names.iter().map(|n| n.split('-').next().unwrap_or("").to_string()).collect::<BTreeSet<_>>().into_iter().collect() };
    // By kind: views, views whose candidates differ, candidates only one side has, the largest difference of a
    // feature (and which) and of a score, the sum of the score differences and the candidates compared.
    #[derive(Default)]
    struct Tally {
        views: usize,
        other_sets: usize,
        one_sided: usize,
        feature: (f32, usize),
        score: f32,
        score_sum: f64,
        // The stream's model: the largest difference of the second output.
        area: f32,
        compared: usize,
        // By tier: the faces listed on one side only, of them those whose PyTorch score is within 1e-3 of the
        // threshold, and each view's accuracy on both sides.
        listed_apart: Vec<(usize, usize)>,
        accuracy: Vec<(Vec<f64>, Vec<f64>)>,
        // By tier: the GPU's listed faces.
        listed: Vec<usize>,
        trips: Vec<f64>,
        gpus: Vec<f64>,
        // Each query's candidates and GPU time.
        sized: Vec<(usize, f64)>,
        // The candidates of each refused query (more than a query may have, `Inference::cap`).
        refused: Vec<u32>,
        // The stages of the views of 400 candidates or more: ms by dispatch, summed, and their count.
        stages: (Vec<f64>, usize),
        cands: usize,
    }
    let mut tally: Vec<Tally> = kinds.iter().map(|_| Tally { listed_apart: vec![(0, 0); tiers.len()], accuracy: vec![(Vec::new(), Vec::new()); tiers.len()], listed: vec![0; tiers.len()], ..Tally::default() }).collect();
    // The GPU's side of each view, for `dump`: the views, the first candidate of each and their count, the candidates,
    // their scores and features.
    #[derive(Default)]
    struct Dumped {
        views: Vec<i32>,
        first: Vec<i64>,
        cands: Vec<i32>,
        scores: Vec<f32>,
        feats: Vec<f32>,
    }
    let mut dumped = Dumped { first: vec![0], ..Dumped::default() };
    let mut boxes_apart = (0usize, 0usize);
    let mut by_scene: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for (k, &v) in view_index.iter().enumerate() {
        by_scene.entry(split.view_scene[v as usize] as usize).or_default().push(k);
    }
    let start = std::time::Instant::now();
    for (&s, ks) in &by_scene {
        let (f0, faces) = split.scene(s);
        let loaded = if objects { gpu.load_objects(&faces, &split.objects(s, &faces)?) } else { gpu.load(&faces) };
        // The candidates as the export names them: faces of the split, or objects of the scene.
        let base = if objects { 0 } else { f0 };
        let camera_of = |view: usize| split.camera(view, faces.faces());
        let kind = kinds.iter().position(|k| split.names[s].starts_with(k.as_str())).unwrap_or(0);
        let t = &mut tally[kind];
        // Warm the pipelines on the scene's first view.
        gpu.query(&loaded, &camera_of(view_index[ks[0]] as usize), false)?;
        for &k in ks {
            let view = view_index[k] as usize;
            let camera = camera_of(view);
            // The view queried `runs` times back to back, as a running application would: each time's median.
            let mut trips = Vec::with_capacity(runs);
            let mut gpus = Vec::with_capacity(runs);
            let (mut n, mut refused) = (0, 0);
            for _ in 0..runs.max(1) {
                let timed = gpu.query(&loaded, &camera, false)?;
                refused = timed.refused;
                if refused > 0 {
                    break;
                }
                trips.push(timed.trip_ms);
                gpus.extend(timed.gpu_ms);
                n = timed.cands.len();
            }
            if refused > 0 {
                t.refused.push(refused);
                if dump.is_some() {
                    dumped.views.push(view as i32);
                    dumped.first.push(dumped.cands.len() as i64);
                }
                continue;
            }
            let median = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                v.get(v.len() / 2).copied()
            };
            t.trips.extend(median(&mut trips));
            if let Some(ms) = median(&mut gpus) {
                t.gpus.push(ms);
                t.sized.push((n, ms));
            }
            if n >= 400
                && dump.is_none()
                && let Some(ms) = gpu.stages(&loaded, &camera)?
            {
                t.stages.0.resize(ms.len(), 0.0);
                for (sum, x) in t.stages.0.iter_mut().zip(&ms) {
                    *sum += x;
                }
                t.stages.1 += 1;
            }
            let ours = gpu.query(&loaded, &camera, parity || dump.is_some_and(|d| d.1))?;
            if let Some((_, with_features)) = dump {
                dumped.views.push(view as i32);
                dumped.cands.extend(ours.cands.iter().map(|&f| (f as usize + base) as i32));
                dumped.scores.extend(&ours.scores);
                if with_features {
                    dumped.feats.extend(&ours.feats);
                }
                dumped.first.push(dumped.cands.len() as i64);
            }
            let (a, b) = (offsets[k] as usize, offsets[k + 1] as usize);
            let theirs: Vec<usize> = their_face[a..b].iter().map(|&f| f as usize).collect();
            let mine: Vec<usize> = ours.cands.iter().map(|&f| f as usize + base).collect();
            t.views += 1;
            t.cands += mine.len();
            let (their_set, my_set): (BTreeSet<usize>, BTreeSet<usize>) = (theirs.iter().copied().collect(), mine.iter().copied().collect());
            if parity && their_set != my_set {
                t.other_sets += 1;
                t.one_sided += their_set.symmetric_difference(&my_set).count();
            }
            let mut mine_at = std::collections::BTreeMap::new();
            for (j, &f) in mine.iter().enumerate() {
                mine_at.insert(f, j);
            }
            for (j, &f) in theirs.iter().enumerate() {
                let Some(&m) = mine_at.get(&f) else { continue };
                for c in 0..width {
                    let d = (their_feats[width * (a + j) + c] - ours.feats[width * m + c]).abs();
                    if d > t.feature.0 {
                        t.feature = (d, c);
                    }
                }
                // The boxes on the screen that are not the same bits on both sides (K95): a local attention's
                // neighbours are read from them.
                let at = weights.box_at();
                boxes_apart.1 += 1;
                boxes_apart.0 += (0..4).any(|c| their_feats[width * (a + j) + at + c].to_bits() != ours.feats[width * m + at + c].to_bits()) as usize;
                let d = (their_scores[a + j] - ours.scores[m]).abs();
                t.score = t.score.max(d);
                if objects {
                    t.area = t.area.max((their_areas[a + j] - ours.areas[m]).abs());
                }
                t.score_sum += d as f64;
                t.compared += 1;
            }
            for (tier, &(ref name, th)) in tiers.iter().enumerate() {
                let my_list: BTreeSet<usize> = mine.iter().enumerate().filter(|(j, _)| ours.scores[*j] >= th).map(|(_, &f)| f).collect();
                // The view asked for: its measure as the AI view's line gives it, the frame of its scene's record.
                if only == Some(view) {
                    let frame = view - split.view_scene.iter().position(|&v| v as usize == s).unwrap_or(view);
                    let m = Measure::of(mine.len(), my_list.len(), split.visible_items(view, objects), |f| my_list.contains(&f));
                    println!(
                        "view {view} ({}, frame {frame}) | tier {name} at {th:.4} | {} candidates | {} listed | {} visible | precision {:.4} | recall {:.4} | correct area {:.6}",
                        split.names[s], m.candidates, m.listed, m.visible, m.precision(), m.recall(), m.correct
                    );
                }
                t.listed[tier] += my_list.len();
                t.accuracy[tier].1.push(correct_area(&split, view, objects, &my_list));
                if !parity {
                    continue;
                }
                let their_list: BTreeSet<usize> = theirs.iter().enumerate().filter(|(j, _)| their_scores[a + j] >= th).map(|(_, &f)| f).collect();
                for &f in their_list.symmetric_difference(&my_list) {
                    t.listed_apart[tier].0 += 1;
                    if let Some(j) = theirs.iter().position(|&g| g == f)
                        && (their_scores[a + j] - th).abs() < 1e-3
                    {
                        t.listed_apart[tier].1 += 1;
                    }
                }
                t.accuracy[tier].0.push(correct_area(&split, view, objects, &their_list));
            }
        }
    }
    println!("all queried in {:.1} s", start.elapsed().as_secs_f64());
    if parity {
        println!("boxes on the screen whose bits differ on the two sides: {} of {} candidates", boxes_apart.0, boxes_apart.1);
    }
    if let Some((dir, with_features)) = dump {
        use crate::dataset::{Array, npy};
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let write = |name: &str, a: Array| std::fs::write(dir.join(name), npy(&a)).map_err(|e| format!("{}: {e}", dir.display()));
        let (views, cands) = (dumped.views.len(), dumped.cands.len());
        write("view_index.npy", Array { descr: "<i4", shape: vec![views], bytes: dumped.views.iter().flat_map(|x| x.to_le_bytes()).collect() })?;
        write("view_candidates.npy", Array { descr: "<i8", shape: vec![views + 1], bytes: dumped.first.iter().flat_map(|x| x.to_le_bytes()).collect() })?;
        write(if objects { "candidate_object.npy" } else { "candidate_face.npy" }, Array { descr: "<i4", shape: vec![cands], bytes: dumped.cands.iter().flat_map(|x| x.to_le_bytes()).collect() })?;
        write("scores.npy", Array { descr: "<f4", shape: vec![cands], bytes: dumped.scores.iter().flat_map(|x| x.to_le_bytes()).collect() })?;
        if with_features {
            write("features.npy", Array { descr: "<f4", shape: vec![cands, width], bytes: dumped.feats.iter().flat_map(|x| x.to_le_bytes()).collect() })?;
        }
        println!("dumped {views} views and {cands} candidates{} to {}", if with_features { " with their features" } else { "" }, dir.display());
    }
    for (kind, t) in kinds.iter().zip(&tally) {
        if let (Some(lo), Some(hi)) = (t.refused.iter().min(), t.refused.iter().max()) {
            println!("{kind}: {} views refused, {lo} to {hi} candidates, more than the {} a query may have; left out of what follows", t.refused.len(), gpu.cap);
        }
    }
    println!("kind | views | views whose candidates differ | candidates on one side | largest feature difference (feature) | largest score difference | mean score difference | largest area output difference | candidates a view");
    for (kind, t) in kinds.iter().zip(&tally) {
        println!(
            "{kind} | {} | {} | {} | {:.3e} ({}) | {:.3e} | {:.3e} | {} | {:.1}",
            t.views,
            t.other_sets,
            t.one_sided,
            t.feature.0,
            t.feature.1,
            t.score,
            t.score_sum / t.compared.max(1) as f64,
            if objects { format!("{:.3e}", t.area) } else { "-".into() },
            t.cands as f64 / t.views.max(1) as f64
        );
    }
    println!("tier | kind | faces listed on one side | of them within 1e-3 of the threshold | correct area, PyTorch: mean | worst 5% | GPU: mean | worst 5% | GPU: listed / candidates");
    for (tier, (name, _)) in tiers.iter().enumerate() {
        for (kind, t) in kinds.iter().zip(&mut tally) {
            let (pm, pw) = mean_and_worst(&mut t.accuracy[tier].0);
            let (gm, gw) = mean_and_worst(&mut t.accuracy[tier].1);
            let share = t.listed[tier] as f64 / t.cands.max(1) as f64;
            if parity {
                println!("{name} | {kind} | {} | {} | {pm:.4} | {pw:.4} | {gm:.4} | {gw:.4} | {share:.3}", t.listed_apart[tier].0, t.listed_apart[tier].1);
            } else {
                println!("{name} | {kind} | - | - | - | - | {gm:.4} | {gw:.4} | {share:.3}");
            }
        }
    }
    println!("kind | query round trip ms: median | 95% | longest | GPU pass ms (timestamps): median | 95% | longest");
    for (kind, t) in kinds.iter().zip(&mut tally) {
        println!("{kind} | {} | {}", quantiles(&mut t.trips), quantiles(&mut t.gpus));
    }
    for (kind, t) in kinds.iter().zip(&tally) {
        if t.stages.1 > 0 {
            let names = gpu.stage_names().into_iter();
            println!("{kind}: the dispatches of {} views of 400 candidates or more, each in its own pass, mean ms: {}", t.stages.1, names.zip(&t.stages.0).map(|(n, ms)| format!("{n} {:.3}", ms / t.stages.1 as f64)).collect::<Vec<_>>().join(", "));
        }
    }
    println!("kind | candidates | queries | GPU pass ms: median | 95% | longest");
    for (kind, t) in kinds.iter().zip(&tally) {
        for (lo, hi) in [(0, 100), (100, 200), (200, 400), (400, 1000), (1000, 3000), (3000, usize::MAX)] {
            let mut ms: Vec<f64> = t.sized.iter().filter(|(n, _)| (lo..hi).contains(n)).map(|&(_, ms)| ms).collect();
            if !ms.is_empty() {
                let range = if hi == usize::MAX { format!("{lo}+") } else { format!("{lo}-{}", hi - 1) };
                println!("{kind} | {range} | {} | {}", ms.len(), quantiles(&mut ms));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_array_written_reads_back() {
        let a = crate::dataset::Array { descr: "<f4", shape: vec![2, 3], bytes: [1.0f32, 2.0, 3.0, 4.0, 5.0, -6.5].iter().flat_map(|x| x.to_le_bytes()).collect() };
        let read = parse_npy(&crate::dataset::npy(&a)).expect("the file reads");
        assert_eq!((read.descr.as_str(), read.shape.as_slice()), ("<f4", &[2usize, 3][..]));
        assert_eq!(read.f32s().unwrap(), [1.0, 2.0, 3.0, 4.0, 5.0, -6.5]);
        assert!(read.i32s().is_err(), "the type is checked");
    }

    #[test]
    fn the_offsets_fill_every_place_of_a_shader() {
        let s = source(EMBED_WGSL, &[("F", 18), ("F16", 288), ("MEAN", 0), ("STD", 18), ("W0T", 36), ("B0", 1188), ("W2T", 1252), ("B2", 5348)]);
        assert!(s.contains("w[1252u + 64u * c + o]") && !s.contains('$') && !s.contains("fn norm(") && s.contains("fn row_of("), "the rows read the transposed weights");
        assert!(s.contains("array<f32, 288u>") && s.contains("feats[18u * f + c]"), "the embedding takes the model's feature count");
        assert!(source(QKV_WGSL, &[("INT", 1), ("INB", 2), ("N1W", 3), ("N1B", 4)]).contains("fn norm("));
        assert!(source(HEAD2_WGSL, &[("HNW", 1), ("HNB", 2), ("HW", 3), ("HB", 4)]).contains("w[3u + 64u + o]"), "the second output's row follows the first");
        let block = source(BLOCK_WGSL, &[("NW", 1), ("NB", 2), ("L1T", 3), ("L1B", 4), ("L2T", 5), ("L2B", 6)]);
        assert!(block.contains("fn norm(") && block.contains("fn row_of(") && block.contains("w[5u + 64u * c + o]"));
        for local in [KEY_WGSL, GATHER_WGSL] {
            let s = source(local, &[("F", 14), ("B0", OBJECT_BOX), ("B1", 7), ("B2", 8), ("B3", 9)]);
            assert!(s.contains("14u * cands[") && s.contains("feats[f + 6u]") && s.contains("feats[f + 9u]") && !s.contains('$'), "a local attention reads the boxes among the object features");
            let s = source(local, &[("F", 18), ("B0", FACE_BOX), ("B1", 10), ("B2", 11), ("B3", 12)]);
            assert!(s.contains("18u * cands[") && s.contains("feats[f + 9u]") && s.contains("feats[f + 12u]"), "and among a face's (K90)");
        }
        let compact = source(COMPACT_WGSL, &[("CAP", 52_428), ("SORT", SORT_FROM)]);
        assert!(compact.contains("total > 1024u") && !source(RANK_WGSL, &[]).contains('$'), "the order's path is chosen on the GPU");
        // The count on the two sides: the shaders' struct has the words of the dispatches in the order of `Count`.
        use std::mem::offset_of;
        let words = ["n", "blocks_x", "blocks_y", "blocks_z", "wide_x", "wide_y", "wide_z", "split_x", "split_y", "split_z", "rank_x", "rank_y", "rank_z", "sort_x", "sort_y", "sort_z", "sort_one_x", "sort_one_y", "sort_one_z", "refused"];
        assert!(COMMON.contains(&format!("struct Count {{ {} }}", words.map(|w| format!("{w}: u32")).join(", "))));
        let at = |word: &str| 4 * words.iter().position(|w| *w == word).unwrap();
        assert_eq!([offset_of!(Count, blocks), offset_of!(Count, wide), offset_of!(Count, split), offset_of!(Count, rank)], ["blocks_x", "wide_x", "split_x", "rank_x"].map(at));
        assert_eq!([offset_of!(Count, sort), offset_of!(Count, sort_one), offset_of!(Count, refused), size_of::<Count>()], [at("sort_x"), at("sort_one_x"), at("refused"), 4 * words.len()]);
        assert!(compact.contains("total > 52428u") && !compact.contains('$'), "a query past the cap is refused");
        assert!(!source(INIT_WGSL, &[]).contains('$') && !source(SCAN_WGSL, &[]).contains('$') && !source(&format!("{EDGE_MEETS}{LOCAL_ATTEND_WGSL}"), &[]).contains('$'));
        let margined = source(&format!("{MARGIN_MEETS}{LOCAL_ATTEND_WGSL}"), &[("MB", 1e-4f32.to_bits() as usize)]);
        assert!(margined.contains(&format!("bitcast<f32>({}u)", 1e-4f32.to_bits())) && !margined.contains('$'), "the margin goes in by its bits (K93)");
        const { assert!(RADIX_PASSES * RADIX_BITS == 20 && RADIX_PASSES.is_multiple_of(2), "the passes sort the keys' 20 bits and end in the order's buffer") };
        for (body, p) in [(COUNT_WGSL, 3), (SCATTER_WGSL, 1)] {
            assert!(source(body, &[("S", RADIX_BITS * p)]).contains(&format!(">> {}u) & 31u", RADIX_BITS * p)), "a pass reads its five bits");
        }
    }

    #[test]
    fn an_f32_rounds_to_the_nearest_fp16_ties_to_even() {
        assert_eq!([1.0f32, -2.0, 0.5, 65504.0, 0.0, -0.0].map(f16_bits), [0x3c00, 0xc000, 0x3800, 0x7bff, 0x0000, 0x8000]);
        assert_eq!([65520.0f32, 1e9, f32::INFINITY, -f32::INFINITY].map(f16_bits), [0x7c00, 0x7c00, 0x7c00, 0xfc00], "past the largest it is infinite");
        assert_eq!(f16_bits(f32::NAN) & 0x7fff, 0x7e00, "a NaN stays a quiet NaN");
        assert_eq!([2f32.powi(-24), 2f32.powi(-25), 1.5 * 2f32.powi(-25), 2f32.powi(-14), 1e-30].map(f16_bits), [0x0001, 0x0000, 0x0001, 0x0400, 0x0000], "the subnormals");
        // Every finite FP16, its midpoints with the next, and the f32 values beside the midpoints.
        for h in 0u16..0x7bff {
            let (v, next) = (f16_value(h), f16_value(h + 1));
            let mid = (v + next) / 2.0;
            assert_eq!((f16_bits(v), f16_bits(-v)), (h, h | 0x8000), "an FP16 value rounds to itself: {h:#x}");
            assert_eq!(f16_bits(mid), if h % 2 == 0 { h } else { h + 1 }, "a tie goes to the even: {h:#x}");
            assert_eq!((f16_bits(f32::from_bits(mid.to_bits() - 1)), f16_bits(f32::from_bits(mid.to_bits() + 1))), (h, h + 1), "the nearest: {h:#x}");
        }
        assert_eq!(f16_value(0x7c00), f32::INFINITY);
    }

    #[test]
    fn the_fp16_weights_keep_their_offsets_and_the_scales_their_bits() {
        let values = [1.0f32, -0.5, 3.0e-5, 1.0 / 3.0, 7.0];
        let (mean, std) = ([0.1f32, 0.2], [1.5f32, 2.5]);
        let words = half_words(&values, &mean, &std);
        assert_eq!(words.len(), (8 + values.len()).div_ceil(2));
        assert_eq!(words[..4], [0.1f32.to_bits(), 0.2f32.to_bits(), 1.5f32.to_bits(), 2.5f32.to_bits()], "the scales stay f32");
        for (i, &x) in values.iter().enumerate() {
            let k = 8 + i;
            assert_eq!((words[k / 2] >> (16 * (k % 2))) as u16, f16_bits(x), "the value {i} is the half {k}");
        }
        let s = half_source(&source(&EMBED_WGSL.replace("w[$MEAN$ + c]", "ws($MEAN$ + c)").replace("w[$STD$ + c]", "ws($STD$ + c)"), &[("F", 18), ("F16", 288), ("MEAN", 0), ("STD", 18), ("W0T", 36), ("B0", 1188), ("W2T", 1252), ("B2", 5348)]), 72);
        assert!(s.contains("ws(0u + c)") && s.contains("ws(18u + c)") && s.contains("wh(1252u + 64u * c + o)") && s.contains("let k = 72u + i;"));
        let reads = |s: &str| s.match_indices("w[").filter(|(i, _)| !s[..*i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')).count();
        assert!(s.contains("var<storage, read> w: array<u32>;") && !s.contains("w: array<f32>") && reads(&s) == 2, "only the helpers read the words");
        let norm = half_source(&source(QKV_WGSL, &[("INT", 1), ("INB", 2), ("N1W", 3), ("N1B", 4)]), 72);
        assert!(norm.contains("wh(wi + o) + wh(bi + o)"), "the norm's weights are halves too");
        let features = source(FEATURES_WGSL, &[]);
        assert_eq!(half_source(&features, 72), features, "a shader without the weights is as it was");
    }

    #[test]
    fn no_dispatch_has_more_workgroups_than_a_dispatch_takes() {
        // A dispatch takes 65,535 workgroups a dimension (wgpu's default, and what the cards give), and wgpu skips a
        // larger indirect one without a word. The list's mask had a workgroup a candidate: from 65,536 candidates on
        // (a city of 30,000 boxes seen from afar) it was not written and the AI view drew nothing. No count is a
        // workgroup a candidate, the mask is marked by blocks of 64, and the cap keeps the blocks of 16 within a
        // dispatch.
        let compact = source(COMPACT_WGSL, &[("CAP", BLOCK * 65_535), ("SORT", SORT_FROM)]);
        let sizes: Vec<&str> = compact.lines().flat_map(|l| l.split(';')).map(str::trim).filter(|l| l.starts_with("count.") && l.contains("_x = ")).collect();
        assert_eq!(sizes.len(), 6, "the six dispatches of the count: {sizes:?}");
        for size in sizes {
            assert!(size.contains("(total + 15u) / 16u") || size.contains("(total + 63u) / 64u") || size.contains("select(0u, 1u, sorted)"), "{size}");
        }
        assert!(compact.contains("total > 1048560u"), "a query of more blocks of 16 than a dispatch takes is refused");
        let mark = source(MARK_WGSL, &[]);
        assert!(mark.contains("@workgroup_size(64)") && mark.contains("i < count.n") && !mark.contains("workgroup_id"), "the mask is marked by blocks of 64");
    }

    /// The weights of an object model with the tensors named, each of zeros: the embedding, `blocks` feed-forward
    /// blocks, `layers` attention layers and the head.
    fn named_weights(blocks: usize, layers: usize) -> Weights {
        let (d, h, f) = (WIDTH, HIDDEN, OBJECT_FEATURES);
        let mut shapes: Vec<(String, Vec<usize>)> = [("mean", vec![f]), ("std", vec![f]), ("embed.0.weight", vec![d, f]), ("embed.0.bias", vec![d]), ("embed.2.weight", vec![d, d]), ("embed.2.bias", vec![d])].map(|(n, s)| (n.to_string(), s)).into();
        for b in 0..blocks {
            for (n, s) in [("norm.weight", vec![d]), ("norm.bias", vec![d]), ("ff.0.weight", vec![h, d]), ("ff.0.bias", vec![h]), ("ff.2.weight", vec![d, h]), ("ff.2.bias", vec![d])] {
                shapes.push((format!("blocks.{b}.{n}"), s));
            }
        }
        for l in 0..layers {
            let parts = [("self_attn.in_proj_weight", vec![3 * d, d]), ("self_attn.in_proj_bias", vec![3 * d]), ("self_attn.out_proj.weight", vec![d, d]), ("self_attn.out_proj.bias", vec![d]), ("linear1.weight", vec![h, d]), ("linear1.bias", vec![h]), ("linear2.weight", vec![d, h]), ("linear2.bias", vec![d]), ("norm1.weight", vec![d]), ("norm1.bias", vec![d]), ("norm2.weight", vec![d]), ("norm2.bias", vec![d])];
            for (n, s) in parts {
                shapes.push((format!("encoder.layers.{l}.{n}"), s));
            }
        }
        shapes.extend([("head.0.weight", vec![d]), ("head.0.bias", vec![d]), ("head.1.weight", vec![2, d]), ("head.1.bias", vec![2]), ("area_mean", vec![1]), ("area_std", vec![1])].map(|(n, s)| (n.to_string(), s)));
        let mut at = 0;
        let tensors = shapes
            .into_iter()
            .map(|(n, s)| {
                let size: usize = s.iter().product();
                at += size;
                (n, s, at - size)
            })
            .collect();
        Weights { values: vec![0.0; at], tensors, two_sided: false, open: false, objects: true, local: false, margin: None, thresholds: Vec::new(), half: false }
    }

    #[test]
    fn a_model_without_attention_takes_its_blocks_from_the_names() {
        let o = named_weights(6, 0).offsets().expect("the blocks are found");
        assert_eq!((o.layers.len(), o.blocks.len()), (0, 6));
        let o = named_weights(0, 3).offsets().expect("the layers are found");
        assert_eq!((o.layers.len(), o.blocks.len()), (3, 0));
        let o = named_weights(0, 0).offsets().expect("a head on the embedding");
        assert_eq!((o.layers.len(), o.blocks.len()), (0, 0));
        assert!(named_weights(2, 1).offsets().is_err(), "a model has one kind of layer");
    }

    /// Two unit squares of two triangles each as faces: the first at z = 0, the second at z = 2, of objects `of`.
    fn two_squares(of: &[i32]) -> (SceneFaces, Result<SceneObjects, String>) {
        let square = |z: f32| [[0.0, 0.0, z], [1.0, 0.0, z], [1.0, 1.0, z], [0.0, 0.0, z], [1.0, 1.0, z], [0.0, 1.0, z]];
        let triangles: Vec<f32> = [square(0.0), square(2.0)].iter().flatten().flatten().copied().collect();
        let faces = SceneFaces::new(&triangles, &[0, 2, 4], &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0], &[0, 1]);
        assert_eq!((faces.face_info[1][3], faces.face_info[3][3]), (0.0, 1.0), "the second face's object is open");
        let objects = SceneObjects::new(&faces, of);
        (faces, objects)
    }

    #[test]
    fn an_object_takes_the_faces_in_a_row_and_their_area_weighted_centroid() {
        let (_, objects) = two_squares(&[0, 0]);
        let objects = objects.expect("one object");
        assert_eq!(objects.object_faces, [0, 2]);
        assert_eq!(objects.object_info, [[0.5, 0.5, 1.0, 2.0]]);
        let (_, objects) = two_squares(&[0, 1]);
        let objects = objects.expect("two objects");
        assert_eq!((objects.object_faces.as_slice(), objects.objects()), (&[0u32, 1, 2][..], 2));
        assert_eq!(objects.object_info[1], [0.5, 0.5, 2.0, 1.0]);
        assert!(two_squares(&[1, 0]).1.is_err(), "the faces of an object come in a row");
        assert!(two_squares(&[0]).1.is_err(), "an object a face");
    }

    #[test]
    fn a_camera_frame_is_orthonormal() {
        let c = Camera::of(&[0.5, 0.5, 2.0, 0.0, 0.0, -3.0, 0.0, 1.0, 0.2, 1.0, 1.5], 7);
        let dot = |a: [f32; 4], b: [f32; 4]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        for (a, b) in [(c.right, c.up), (c.up, c.look), (c.look, c.right)] {
            assert!(dot(a, b).abs() < 1e-6);
        }
        assert!((dot(c.look, c.look) - 1.0).abs() < 1e-6 && c.look[2] < -0.99 && c.faces == 7);
    }
}
