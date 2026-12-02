//! The reading model of many levels on the GPU (T3.4t3; docs/mimari/okuyan-model-cikarim.md "9."): the weights
//! `tools/train/reader.py --export` writes for a model of `tools/train/levels.py`, in WGSL compute shaders written by
//! hand on wgpu.
//!
//! When a scene is loaded it is put in its reading order (the core's `tetra::reading`, on threads), its standard groups
//! taken with their boxes, and the note written from the bottom up on the GPU, a part of a level at a time; the note
//! stays in the host's memory, as the scene's arrays do. A query runs in rounds. The GPU passes the layers over the
//! query's rows (the camera's, the group rows open to it, the faces read) and runs the decisions' heads over them; their
//! logits come back, and the decisions are taken from them here, each the likeliest (K121), as `Levels.episode` takes
//! them: which groups open, which triangles the leaf groups ask for, what the read faces ask for, whether the view is
//! done; what is asked for is read up to the cap, past it in the model's own order. The rows a round adds (the members
//! of the groups opened, with their note's vector and their box seen from the eye; the triangles read, summed by face)
//! are put on the GPU with the next round. The GPU's memory grows with the rows, not with the scene.
//!
//! Every number the model is given is made here as the training tool makes it, in f32: a group's box corners and the
//! eye in the query's frame, a triangle's corners, a leaf triangle's corners relative to its group's box. The sums of
//! the GPU run in a fixed order: the same scene and camera give the same list.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bytemuck::{Pod, Zeroable};
use tetra::reading::{Bounds, Shape, read_order, side};

use crate::gpu::{Backend, block_on};
use crate::infer::{SceneFaces, read_npy};
use crate::order::Threads;

/// The build the shaders are written for (`levels.py`, `Levels`): a model of another is refused.
const D: usize = 128;
const FF: usize = 256;
const LEAF: usize = 16;
const MEMBERS: usize = 16;
const PIECE: usize = 32;
const SUMMARIES: usize = 64;
/// The read face's requests: nothing, the rest of the face, two runs after and two before, the rest of the object.
const FOLLOW: usize = 7;
/// The LogNumbers' features of an item: itself, its signed logarithm, its sines and its cosines.
const fn features(items: usize, waves: usize) -> usize {
    items * (2 + 2 * waves)
}
/// The rows of a query's pass at most (the camera's row besides): past it, the openings of a round are taken from the
/// likeliest down, room kept for the faces the cap still allows. A row takes ~5.4 KB of the scratch: the scratch stays
/// within a binding's 2 GiB.
pub const ROWS_MOST: usize = 1 << 18;
/// The leaf groups a part of the note's writing takes, and the groups of a level above.
const LEAF_PART: usize = 4096;
const UPPER_PART: usize = 2048;
/// The heads' outputs a row: open, ask (16), follow (7), score.
const HEADS_OUT: usize = 1 + LEAF + FOLLOW + 1;

/// The model an export of the reading model of many levels holds (`levels.txt`, `weights.npy`, `weights.txt`,
/// `thresholds.txt`).
pub struct LevelsModel {
    pub dir: PathBuf,
    values: Vec<f32>,
    tensors: HashMap<String, (usize, Vec<usize>)>,
    pub layers: usize,
    pub camera_key: bool,
    pub extra: usize,
    pub near: [u32; 2],
    pub cap: u32,
    pub threshold: f32,
    pub rounds: usize,
    /// Whether the view decides to stop (`stops` of the build; an export before T3.4t2's `--no-stop` does).
    pub stops: bool,
    scales: HashMap<String, f32>,
    pub thresholds: Vec<(String, f32)>,
}

impl LevelsModel {
    /// The file that tells an export of the reading model of many levels.
    pub const FILE: &str = "levels.txt";

    pub fn is_export(dir: &Path) -> bool {
        dir.join(Self::FILE).is_file() && dir.join("weights.npy").is_file()
    }

    pub fn load(dir: &Path) -> Result<LevelsModel, String> {
        let file = dir.join(Self::FILE);
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let (mut build, mut scales) = (HashMap::new(), HashMap::new());
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words[..] {
                ["scale", name, value] => {
                    scales.insert(name.to_string(), value.parse::<f32>().map_err(|_| format!("{}: the line {line}", file.display()))?);
                }
                [key, value] => {
                    build.insert(key.to_string(), value.to_string());
                }
                _ => return Err(format!("{}: the line {line}", file.display())),
            }
        }
        let get = |key: &str| build.get(key).cloned().ok_or_else(|| format!("{}: no {key}", file.display()));
        let number = |key: &str| get(key).and_then(|v| v.parse::<f64>().map_err(|_| format!("{}: {key} {v}", file.display())));
        if get("kind")? != "levels" || get("attention")? != "summary" {
            return Err(format!("{}: not a model of many levels with the summary attention", file.display()));
        }
        for (key, want) in [("width", D), ("heads", 4), ("ff", FF), ("leaf", LEAF), ("members", MEMBERS), ("piece", PIECE), ("summaries", SUMMARIES)] {
            let have = number(key)? as usize;
            if have != want {
                return Err(format!("{}: {key} {have}; the window's shaders are written for {want}", file.display()));
            }
        }
        let near: Vec<u32> = get("near")?.split(',').map(|k| k.parse::<u32>().map_err(|_| format!("{}: near", file.display()))).collect::<Result<_, _>>()?;
        let near: [u32; 2] = near.try_into().map_err(|_| format!("{}: the shaders take two runs next to a face", file.display()))?;
        let values = read_npy(&dir.join("weights.npy"))?.f32s()?;
        let wfile = dir.join("weights.txt");
        let wtext = std::fs::read_to_string(&wfile).map_err(|e| format!("{}: {e}", wfile.display()))?;
        let mut tensors = HashMap::new();
        for line in wtext.lines().filter(|l| !l.trim().is_empty()) {
            let words: Vec<&str> = line.split_whitespace().collect();
            let [name, shape, at] = words[..] else { return Err(format!("{}: the line {line}", wfile.display())) };
            let shape = shape.split('x').map(|d| d.parse::<usize>().map_err(|_| format!("{name}: the shape {shape}"))).collect::<Result<Vec<_>, _>>()?;
            let at = at.parse::<usize>().map_err(|_| format!("{name}: the offset {at}"))?;
            if at + shape.iter().product::<usize>() > values.len() {
                return Err(format!("{name}: past the end of the weights"));
            }
            tensors.insert(name.to_string(), (at, shape));
        }
        let thresholds = match std::fs::read_to_string(dir.join("thresholds.txt")) {
            Ok(text) => text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| {
                    let w: Vec<&str> = l.split_whitespace().collect();
                    let th = w.get(2).and_then(|t| t.parse::<f64>().ok()).ok_or(format!("thresholds.txt: the line {l}"))?;
                    Ok((format!("{}/{}", w[0], w[1]), th as f32))
                })
                .collect::<Result<_, String>>()?,
            Err(_) => Vec::new(),
        };
        let layers = (0..).take_while(|l| tensors.contains_key(&format!("trunk.layers.{l}.norm1.weight"))).count();
        let model = LevelsModel {
            dir: dir.to_path_buf(),
            values,
            tensors,
            layers,
            camera_key: number("camera")? != 0.0,
            extra: number("extra")? as usize,
            near,
            cap: number("cap")? as u32,
            threshold: number("threshold")? as f32,
            rounds: number("rounds")? as usize,
            stops: number("stops").unwrap_or(1.0) != 0.0,
            scales,
            thresholds,
        };
        if model.layers != number("layers")? as usize {
            return Err(format!("{}: the weights have {} layers", dir.display(), model.layers));
        }
        for (name, items) in [("camera_numbers", 11), ("box_numbers", 24), ("eye_numbers", 3), ("corner_numbers", 9), ("leaf_corners", 9), ("member_box", 6)] {
            let (n, _, _) = model.numbers(name)?;
            if n != items {
                return Err(format!("{name}: {n} items where {items} are"));
            }
        }
        Ok(model)
    }

    fn slice(&self, name: &str) -> Result<&[f32], String> {
        let (at, shape) = self.tensors.get(name).ok_or_else(|| format!("{}: no tensor {name}", self.dir.display()))?;
        Ok(&self.values[*at..*at + shape.iter().product::<usize>()])
    }

    fn shape(&self, name: &str) -> Result<Vec<usize>, String> {
        self.tensors.get(name).map(|(_, s)| s.clone()).ok_or_else(|| format!("{}: no tensor {name}", self.dir.display()))
    }

    /// A LogNumbers block: its items, its waves and its scale.
    fn numbers(&self, name: &str) -> Result<(usize, usize, f32), String> {
        let shape = self.shape(&format!("{name}.frequency"))?;
        let scale = *self.scales.get(name).ok_or_else(|| format!("{}: no scale of {name}", self.dir.display()))?;
        match shape[..] {
            [items, waves] => Ok((items, waves, scale)),
            _ => Err(format!("{name}: the frequencies {shape:?}")),
        }
    }
}

/// The signed logarithm of the training tool (`sign(x) log1p(|x|)`), in f32: the log of 1 + |x| over its rounding.
fn slog(x: f32) -> f32 {
    let a = x.abs();
    let u = 1.0 + a;
    let l = if u == 1.0 { a } else { u.ln() * a / (u - 1.0) };
    if x < 0.0 { -l } else { l }
}

/// LogNumbers of items on the CPU (the camera's row): each scaled, its signed logarithm, its sines, its cosines.
fn lognumbers(x: &[f32], frequency: &[f32], waves: usize, scale: f32) -> Vec<f32> {
    let mut out: Vec<f32> = x.iter().map(|v| v * scale).collect();
    out.extend(x.iter().map(|&v| slog(v)));
    out.extend(x.iter().enumerate().flat_map(|(i, &v)| (0..waves).map(move |w| (v * frequency[i * waves + w]).sin())));
    out.extend(x.iter().enumerate().flat_map(|(i, &v)| (0..waves).map(move |w| (v * frequency[i * waves + w]).cos())));
    out
}

/// A linear layer on the CPU: the weight row-major [out][in], the bias, the ReLU if asked.
fn linear(x: &[f32], w: &[f32], b: &[f32], relu: bool) -> Vec<f32> {
    let n = x.len();
    b.iter()
        .enumerate()
        .map(|(o, &bo)| {
            let s = (0..n).fold(0.0f32, |s, i| s + w[o * n + i] * x[i]) + bo;
            if relu { s.max(0.0) } else { s }
        })
        .collect()
}

/// A view's turn into its frame, in f32 as the training tool's (`frame_of`): the rows are the right, up and forward axes.
pub fn frame_of(camera: &[f32; 11]) -> [[f32; 3]; 3] {
    let normal = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
        v.map(|x| x / l)
    };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let f = normal([camera[3], camera[4], camera[5]]);
    let r = normal(cross(f, [camera[6], camera[7], camera[8]]));
    let u = cross(r, f);
    [r, u, f]
}

/// A point in a query's frame: less the eye, turned, over the scene's unit.
fn seen(frame: &[[f32; 3]; 3], eye: &[f32; 3], unit: f32, p: [f32; 3]) -> [f32; 3] {
    let d = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
    frame.map(|row| (row[0] * d[0] + row[1] * d[1] + row[2] * d[2]) / unit)
}

/// The 8 corners of a box: corner k takes the greatest of the axes of its bits (x the lowest).
fn corners_of(b: &Bounds) -> [[f32; 3]; 8] {
    std::array::from_fn(|k| [0, 1, 2].map(|a| if k >> a & 1 == 1 { b[a + 3] } else { b[a] }))
}

/// A scene's faces as the model reads them: three corners a triangle (each corner's first three numbers its
/// coordinates), where each face's triangles start and their end, each face's object (an object's faces in a row). The
/// window's `SceneFaces` gives them (`Faces::of`); a large city without its mesh gives them without the rest
/// (`order::city_faces`).
pub struct Faces<'a, const W: usize> {
    pub corners: &'a [[f32; W]],
    pub face_triangles: &'a [u32],
    pub face_object: &'a [u32],
}

impl<'a> Faces<'a, 4> {
    pub fn of(faces: &'a SceneFaces) -> Faces<'a, 4> {
        Faces { corners: &faces.corners, face_triangles: &faces.face_triangles, face_object: &faces.face_object }
    }
}

impl<const W: usize> Faces<'_, W> {
    pub fn faces(&self) -> usize {
        self.face_triangles.len() - 1
    }
}

/// A scene as the model of many levels reads it (the module's head): its faces as given, its reading order, its
/// standard groups and their boxes, centres and units, and its note.
pub struct LevelsScene {
    /// The scene's triangle at each reading place, and each place's face; each face's first place.
    triangles: Vec<u32>,
    place_face: Vec<u32>,
    face_first: Vec<u32>,
    /// Each object's faces (from, to): an object's faces come in a row.
    object_faces: Vec<(u32, u32)>,
    /// The groups, leaf level first: their level, where their run of the reading array starts, their members (first,
    /// count); each level's first group.
    level: Vec<u8>,
    lo: Vec<u32>,
    first: Vec<u32>,
    count: Vec<u32>,
    pub level_first: Vec<u32>,
    boxes: Vec<Bounds>,
    centre: Vec<[f32; 3]>,
    unit: Vec<f32>,
    /// The note: 128 numbers a group.
    note: Vec<f32>,
    pub scene_unit: f32,
    /// The time the reading order took and the note's writing (ms).
    pub order_ms: f64,
    pub note_ms: f64,
}

impl LevelsScene {
    pub fn triangles(&self) -> usize {
        self.triangles.len()
    }

    pub fn groups(&self) -> usize {
        self.level.len()
    }

    pub fn levels(&self) -> usize {
        self.level_first.len() - 1
    }

    pub fn faces(&self) -> usize {
        self.face_first.len()
    }
}

/// A query's answer: the faces listed, every face read with its logit, the scene's triangles read with the round after
/// which each was read, the groups opened, the passes, the most rows of a pass, and the time.
pub struct LevelsAnswer {
    pub listed: Vec<u32>,
    pub faces: Vec<(u32, f32)>,
    pub born: Vec<(u32, u32)>,
    pub opened: Vec<u32>,
    pub last: u32,
    pub rows_most: usize,
    pub ms: f64,
    pub gpu_waits: u32,
    /// The time the CPU waited for the GPU's answers (ms): the rest of `ms` is the CPU's.
    pub wait_ms: f64,
}

/// The parameters of a dispatch (`Q` of the shaders), each kernel's own meaning of its words.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Q {
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    e: u32,
    f: u32,
    g: u32,
    h: u32,
    i: u32,
    j: u32,
    k: u32,
    l: u32,
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}

const NONE: u32 = u32::MAX;

const SHADERS: &str = r#"
struct Q { a: u32, b: u32, c: u32, d: u32, e: u32, f: u32, g: u32, h: u32, i: u32, j: u32, k: u32, l: u32, x: f32, y: f32, z: f32, w: f32 }
@group(0) @binding(0) var<uniform> q: Q;
@group(0) @binding(1) var<storage, read> W: array<f32>;
@group(0) @binding(2) var<storage, read_write> S: array<f32>;
@group(0) @binding(3) var<storage, read> U: array<u32>;

const NONE: u32 = 0xFFFFFFFFu;

fn wide(wg: vec3<u32>, lid: u32) -> u32 {
    return (wg.y * 32768u + wg.x) * 64u + lid;
}

// The low and high words of the product of two words.
fn mul_wide(a: u32, b: u32) -> vec2<u32> {
    let a0 = a & 0xFFFFu;
    let a1 = a >> 16u;
    let b0 = b & 0xFFFFu;
    let b1 = b >> 16u;
    let p00 = a0 * b0;
    let p01 = a0 * b1;
    let p10 = a1 * b0;
    let p11 = a1 * b1;
    let mid = (p00 >> 16u) + (p01 & 0xFFFFu) + (p10 & 0xFFFFu);
    return vec2<u32>((p00 & 0xFFFFu) | (mid << 16u), p11 + (p01 >> 16u) + (p10 >> 16u) + (mid >> 16u));
}

fn bits_at(w: ptr<function, array<u32, 5>>, at: u32) -> u32 {
    let i = at / 32u;
    let b = at % 32u;
    if (b == 0u) {
        return (*w)[i];
    }
    return ((*w)[i] >> b) | ((*w)[i + 1u] << (32u - b));
}

// The sine and cosine of a (reader.rs's `sincos`): within a quarter turn by Cephes' polynomials; past it, the
// quarter turns and what is left from the product of a's mantissa and 96 bits of 2/π, in integers.
fn sincos(a: f32) -> vec2<f32> {
    let x = abs(a);
    var r = x;
    var qq = 0u;
    if (x > 0.7853981633974483) {
        let bits = bitcast<u32>(x);
        let m = (bits & 0x7FFFFFu) | 0x800000u;
        let s = i32(bits >> 23u) - 150;
        let g2 = mul_wide(m, 0xFC2757D1u);
        let g1 = mul_wide(m, 0x4E441529u);
        let g0 = mul_wide(m, 0xA2F9836Eu);
        var w: array<u32, 5>;
        w[0] = g2.x;
        let w1 = g2.y + g1.x;
        let c1 = select(0u, 1u, w1 < g2.y);
        w[1] = w1;
        let w2a = g1.y + g0.x;
        let c2a = select(0u, 1u, w2a < g1.y);
        let w2 = w2a + c1;
        let c2b = select(0u, 1u, w2 < w2a);
        w[2] = w2;
        w[3] = g0.y + c2a + c2b;
        w[4] = 0u;
        let point = u32(96 - s);
        let frac = bits_at(&w, point - 32u);
        let whole = bits_at(&w, point);
        qq = whole + (frac >> 31u);
        r = f32(bitcast<i32>(frac)) * 3.6572952e-10;
    }
    let z = r * r;
    let sn = ((-1.9515295891e-4 * z + 8.3321608736e-3) * z - 1.6666654611e-1) * z * r + r;
    let cs = ((2.443315711809948e-5 * z - 1.388731625493765e-3) * z + 4.166664568298827e-2) * z * z - 0.5 * z + 1.0;
    var out: vec2<f32>;
    switch (qq & 3u) {
        case 0u: { out = vec2<f32>(sn, cs); }
        case 1u: { out = vec2<f32>(cs, -sn); }
        case 2u: { out = vec2<f32>(-sn, -cs); }
        default: { out = vec2<f32>(-cs, sn); }
    }
    if (a < 0.0) {
        out.x = -out.x;
    }
    return out;
}

fn slog(x: f32) -> f32 {
    let a = abs(x);
    let u = 1.0 + a;
    var l = a;
    if (u != 1.0) {
        l = log(u) * a / (u - 1.0);
    }
    return select(l, -l, x < 0.0);
}

// A linear layer over rows: a = rows, b = inputs, c = outputs, d = the input's start, e = its row stride, f = the
// output's start, g = its row stride, h = the weight's start (input-major), i = the bias's start (NONE: none),
// j = 1 for a ReLU, k = 1 to add to the output. 8 rows and 64 outputs a workgroup; the sums in the inputs' order (a tile
// of 32 rows was twice as slow: its sums spill out of the registers).
var<workgroup> xs: array<f32, 512>;

@compute @workgroup_size(64)
fn dense(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let r0 = (wg.z * 65535u + wg.x) * 8u;
    let o = wg.y * 64u + lid;
    var acc: array<f32, 8>;
    for (var i0 = 0u; i0 < q.b; i0 += 64u) {
        for (var k = 0u; k < 8u; k++) {
            let r = r0 + k;
            let i = i0 + lid;
            var v = 0.0;
            if (r < q.a && i < q.b) {
                v = S[q.d + r * q.e + i];
            }
            xs[k * 64u + lid] = v;
        }
        workgroupBarrier();
        if (o < q.c) {
            let n = min(64u, q.b - i0);
            for (var j = 0u; j < n; j++) {
                let w = W[q.h + (i0 + j) * q.c + o];
                for (var k = 0u; k < 8u; k++) {
                    acc[k] = acc[k] + xs[k * 64u + j] * w;
                }
            }
        }
        workgroupBarrier();
    }
    if (o < q.c) {
        for (var k = 0u; k < 8u; k++) {
            let r = r0 + k;
            if (r < q.a) {
                var v = acc[k];
                if (q.i != NONE) {
                    v = v + W[q.i + o];
                }
                if (q.j == 1u) {
                    v = max(v, 0.0);
                }
                let at = q.f + r * q.g + o;
                if (q.k == 1u) {
                    S[at] = S[at] + v;
                } else {
                    S[at] = v;
                }
            }
        }
    }
}

// A LayerNorm of rows of 128 (eps 1e-5): a = rows, d = input start, e = its stride, f = output start, g = its stride,
// h = the weight's start, i = the bias's start. A thread a row, the sums in order.
@compute @workgroup_size(64)
fn norm(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let r = wide(wg, lid);
    if (r >= q.a) {
        return;
    }
    let base = q.d + r * q.e;
    var s = 0.0;
    for (var i = 0u; i < 128u; i++) {
        s = s + S[base + i];
    }
    let mean = s / 128.0;
    var v = 0.0;
    for (var i = 0u; i < 128u; i++) {
        let d = S[base + i] - mean;
        v = v + d * d;
    }
    let inv = inverseSqrt(v / 128.0 + 1e-5);
    let out = q.f + r * q.g;
    for (var i = 0u; i < 128u; i++) {
        S[out + i] = (S[base + i] - mean) * inv * W[q.h + i] + W[q.i + i];
    }
}

// LogNumbers: a = rows, b = items, c = waves, d = the items' start, e = their stride, f = the output's start, g = its
// stride, h = the frequencies' start, x = the scale. A thread an output number: the items scaled, their signed
// logarithms, their sines and their cosines (item-major).
@compute @workgroup_size(64)
fn lognum(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let n = q.b * (2u + 2u * q.c);
    let t = wide(wg, lid);
    if (t >= q.a * n) {
        return;
    }
    let r = t / n;
    let j = t % n;
    var out = 0.0;
    if (j < q.b) {
        out = S[q.d + r * q.e + j] * q.x;
    } else if (j < 2u * q.b) {
        out = slog(S[q.d + r * q.e + j - q.b]);
    } else {
        var k = j - 2u * q.b;
        let cosine = k >= q.b * q.c;
        if (cosine) {
            k = k - q.b * q.c;
        }
        let item = k / q.c;
        let sc = sincos(S[q.d + r * q.e + item] * W[q.h + k]);
        out = select(sc.x, sc.y, cosine);
    }
    S[q.f + r * q.g + j] = out;
}

// Attention to a few keys: a = queries, b = keys, d = the queries' start, e = their stride, f = the keys' start,
// g = their stride, h = the values' start, i = their stride, j = the output's start, k = its stride, x = the scale.
// A thread a query and a head (4 heads of 32), the softmax online over the keys in order.
@compute @workgroup_size(64)
fn attend(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let t = wide(wg, lid);
    if (t >= q.a * 4u) {
        return;
    }
    let r = t / 4u;
    let hd = (t % 4u) * 32u;
    var qv: array<f32, 32>;
    for (var e = 0u; e < 32u; e++) {
        qv[e] = S[q.d + r * q.e + hd + e];
    }
    var m = -3.0e38;
    var l = 0.0;
    var o: array<f32, 32>;
    for (var k = 0u; k < q.b; k++) {
        var s = 0.0;
        for (var e = 0u; e < 32u; e++) {
            s = s + qv[e] * S[q.f + k * q.g + hd + e];
        }
        s = s * q.x;
        let mn = max(m, s);
        let c = exp(m - mn);
        let p = exp(s - mn);
        l = l * c + p;
        for (var e = 0u; e < 32u; e++) {
            o[e] = o[e] * c + p * S[q.h + k * q.i + hd + e];
        }
        m = mn;
    }
    for (var e = 0u; e < 32u; e++) {
        S[q.j + r * q.k + hd + e] = o[e] / l;
    }
}

// The summaries look at the rows, a chunk of 256 rows and a head a workgroup, a thread a summary: a = rows, d = the
// summaries' queries (in the weights), f = the keys' start, g = their stride, h = the values' start, i = their stride,
// j = the parts' start, x = the scale. Each part: the largest score, the sum, the output unnormalized (34 numbers).
var<workgroup> kt: array<f32, 1024>;
var<workgroup> vt: array<f32, 1024>;

@compute @workgroup_size(64)
fn gather(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let c = wg.x;
    let hd = wg.y * 32u;
    let s = lid;
    var qv: array<f32, 32>;
    for (var e = 0u; e < 32u; e++) {
        qv[e] = W[q.d + s * 128u + hd + e];
    }
    let end = min(q.a, (c + 1u) * 256u);
    var m = -3.0e38;
    var l = 0.0;
    var o: array<f32, 32>;
    for (var j0 = c * 256u; j0 < end; j0 += 32u) {
        workgroupBarrier();
        for (var e = lid; e < 1024u; e += 64u) {
            let row = min(j0 + e / 32u, end - 1u);
            kt[e] = S[q.f + row * q.g + hd + e % 32u];
            vt[e] = S[q.h + row * q.i + hd + e % 32u];
        }
        workgroupBarrier();
        let n = min(32u, end - j0);
        for (var k = 0u; k < n; k++) {
            var sc = 0.0;
            for (var e = 0u; e < 32u; e++) {
                sc = sc + qv[e] * kt[k * 32u + e];
            }
            sc = sc * q.x;
            let mn = max(m, sc);
            let cc = exp(m - mn);
            let p = exp(sc - mn);
            l = l * cc + p;
            for (var e = 0u; e < 32u; e++) {
                o[e] = o[e] * cc + p * vt[k * 32u + e];
            }
            m = mn;
        }
    }
    let at = q.j + ((c * 4u + wg.y) * 64u + s) * 34u;
    S[at] = m;
    S[at + 1u] = l;
    for (var e = 0u; e < 32u; e++) {
        S[at + 2u + e] = o[e];
    }
}

// The chunks' parts joined in their order: a = chunks, j = the parts' start, f = the output's start (64 rows of 128).
@compute @workgroup_size(64)
fn join(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let t = wide(wg, lid);
    if (t >= 256u) {
        return;
    }
    let s = t / 4u;
    let h = t % 4u;
    var top = -3.0e38;
    for (var c = 0u; c < q.a; c++) {
        top = max(top, S[q.j + ((c * 4u + h) * 64u + s) * 34u]);
    }
    var l = 0.0;
    var o: array<f32, 32>;
    for (var c = 0u; c < q.a; c++) {
        let at = q.j + ((c * 4u + h) * 64u + s) * 34u;
        let w = exp(S[at] - top);
        l = l + S[at + 1u] * w;
        for (var e = 0u; e < 32u; e++) {
            o[e] = o[e] + S[at + 2u + e] * w;
        }
    }
    for (var e = 0u; e < 32u; e++) {
        S[q.f + s * 128u + h * 32u + e] = o[e] / l;
    }
}

// Rows copied or added: a = rows, b = width, d = the source's start, e = its stride, f = the target's start, g = its
// stride, j = 1 to add.
@compute @workgroup_size(64)
fn copy(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let t = wide(wg, lid);
    if (t >= q.a * q.b) {
        return;
    }
    let r = t / q.b;
    let i = t % q.b;
    let v = S[q.d + r * q.e + i];
    let at = q.f + r * q.g + i;
    if (q.j == 1u) {
        S[at] = S[at] + v;
    } else {
        S[at] = v;
    }
}

// Weights added to rows: a = rows, b = width, d = the weights' start (a row each, or one row for all with e = 0),
// e = their stride, f = the target's start, g = its stride.
@compute @workgroup_size(64)
fn add_w(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let t = wide(wg, lid);
    if (t >= q.a * q.b) {
        return;
    }
    let r = t / q.b;
    let i = t % q.b;
    let at = q.f + r * q.g + i;
    S[at] = S[at] + W[q.d + r * q.e + i];
}

// Records summed into rows: a = targets, d = the records' start (rows of 128), f = the rows' start (of 128), h = the
// targets' start in U (row, first record, end, 1 to add): a thread a target's number, the records in order.
@compute @workgroup_size(64)
fn sum_rows(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let t = wide(wg, lid);
    if (t >= q.a * 128u) {
        return;
    }
    let g = t / 128u;
    let i = t % 128u;
    let row = U[q.h + g * 4u];
    var s = 0.0;
    for (var k = U[q.h + g * 4u + 1u]; k < U[q.h + g * 4u + 2u]; k++) {
        s = s + S[q.d + k * 128u + i];
    }
    let at = q.f + row * 128u + i;
    if (U[q.h + g * 4u + 3u] == 1u) {
        S[at] = S[at] + s;
    } else {
        S[at] = s;
    }
}

// Slots packed by group: a = groups, b = slots a group, c = a slot's width, d = the slots' start (rows of c),
// e = their marks' start (1 for a slot that holds something), f = the output's start (rows of b (c + 1)): a slot's
// numbers times its mark, then its mark.
@compute @workgroup_size(64)
fn pack(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let w = q.c + 1u;
    let t = wide(wg, lid);
    if (t >= q.a * q.b * w) {
        return;
    }
    let slot = t / w;
    let k = t % w;
    let mark = S[q.e + slot];
    var v = mark;
    if (k < q.c) {
        v = S[q.d + slot * q.c + k] * mark;
    }
    S[q.f + t] = v;
}
"#;

/// The kernels of `SHADERS`, a pipeline each.
const KERNELS: [&str; 10] = ["dense", "norm", "lognum", "attend", "gather", "join", "copy", "add_w", "sum_rows", "pack"];

/// A dispatch: its kernel, its parameters and its workgroups.
struct Call {
    kernel: usize,
    q: Q,
    groups: [u32; 3],
}

/// The workgroups of a dispatch of n threads of 64, in two dimensions.
fn wide_groups(n: usize) -> [u32; 3] {
    let g = n.div_ceil(64).max(1) as u32;
    [g.min(32768), g.div_ceil(32768), 1]
}

/// The reading model of many levels on a device (the module's head).
pub struct Levels {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub adapter: String,
    w: wgpu::Buffer,
    /// Each tensor's start in the weights (f32s); the linear layers' weights input-major.
    at: HashMap<String, u32>,
    layout: wgpu::BindGroupLayout,
    pipelines: Vec<wgpu::ComputePipeline>,
    stride: u64,
    pub layers: usize,
    camera_key: bool,
    extra: usize,
    near: [u32; 2],
    pub cap: u32,
    pub threshold: f32,
    rounds: usize,
    stops: bool,
    waves: HashMap<String, (usize, usize, f32)>,
    /// Each linear layer's inputs and outputs, by its name without `.weight`.
    dims: HashMap<String, (u32, u32)>,
    /// The camera's layers and the frequencies of its numbers, on the CPU (one row).
    camera_numbers: Vec<f32>,
    camera_w: [(Vec<f32>, Vec<f32>); 2],
    /// The time waited for the GPU since the last query began (ms).
    waited: std::cell::Cell<f64>,
}

/// The places of a query's arrays in the scratch buffer, for so many rows (f32s).
#[derive(Clone, Copy, Debug)]
struct Places {
    rows: usize,
    seq: u32,
    h: u32,
    kv: u32,
    qr: u32,
    att: u32,
    hid: u32,
    parts: u32,
    summ: u32,
    sn: u32,
    mix: u32,
    mixa: u32,
    sh: u32,
    lend: u32,
    kvr: u32,
    heads: u32,
    hn: u32,
    hh: u32,
    /// The staging area of the rows a round adds: their raw numbers, features, hidden and outputs (`ADD` rows).
    raw: u32,
    feat: u32,
    hid2: u32,
    out2: u32,
    notes: u32,
    size: usize,
}

/// The rows a round may add at once on the GPU (a round adding more takes several parts).
const ADD: usize = 16384;

impl Places {
    fn of(rows: usize) -> Places {
        let mut at = 0usize;
        let mut take = |n: usize| {
            let p = at as u32;
            at += n.div_ceil(64) * 64;
            p
        };
        let chunks = rows.div_ceil(256);
        let p = Places {
            rows,
            seq: take(rows * D),
            h: take(rows * D),
            kv: take(rows * 2 * D),
            qr: take(rows * D),
            att: take(rows * D),
            hid: take(rows * FF),
            parts: take(chunks * 4 * SUMMARIES * 34),
            summ: take(SUMMARIES * D),
            sn: take(SUMMARIES * D),
            mix: take(SUMMARIES * 3 * D),
            mixa: take(SUMMARIES * D),
            sh: take(SUMMARIES * FF),
            lend: take((SUMMARIES + 1) * D),
            kvr: take((SUMMARIES + 1) * 2 * D),
            heads: take(rows * HEADS_OUT + 1),
            hn: take(rows * D),
            hh: take(rows * D),
            raw: take(ADD * 32),
            feat: take(ADD * 384),
            hid2: take(ADD * D),
            out2: take(ADD * D),
            notes: take(ADD * D),
            size: 0,
        };
        Places { size: at, ..p }
    }
}

/// A run of dispatches over a scratch buffer: recorded, then sent at once.
struct Run<'a> {
    levels: &'a Levels,
    calls: Vec<Call>,
}

impl<'a> Run<'a> {
    fn new(levels: &'a Levels) -> Run<'a> {
        Run { levels, calls: Vec::new() }
    }

    fn call(&mut self, kernel: &str, q: Q, groups: [u32; 3]) {
        let kernel = KERNELS.iter().position(|k| *k == kernel).expect("a kernel");
        if groups.iter().all(|&g| g > 0) {
            self.calls.push(Call { kernel, q, groups });
        }
    }

    /// A linear layer named `name` (its `.weight` input-major and its `.bias`) over `rows` rows.
    #[allow(clippy::too_many_arguments)]
    fn dense(&mut self, rows: usize, name: &str, input: (u32, usize), output: (u32, usize), relu: bool, add: bool) {
        let (ni, no) = self.levels.dims(name);
        let w = self.levels.at[&format!("{name}.weight_T")];
        let b = self.levels.at.get(&format!("{name}.bias")).copied().unwrap_or(NONE);
        let blocks = rows.div_ceil(8) as u32;
        let q = Q { a: rows as u32, b: ni, c: no, d: input.0, e: input.1 as u32, f: output.0, g: output.1 as u32, h: w, i: b, j: relu as u32, k: add as u32, ..Q::default() };
        self.call("dense", q, [blocks.min(65535), no.div_ceil(64), blocks.div_ceil(65535)]);
    }

    fn norm(&mut self, rows: usize, name: &str, input: (u32, usize), output: (u32, usize)) {
        let (g, b) = (self.levels.at[&format!("{name}.weight")], self.levels.at[&format!("{name}.bias")]);
        self.call("norm", Q { a: rows as u32, d: input.0, e: input.1 as u32, f: output.0, g: output.1 as u32, h: g, i: b, ..Q::default() }, wide_groups(rows));
    }

    fn lognum(&mut self, rows: usize, name: &str, input: (u32, usize), output: (u32, usize)) {
        let (items, waves, scale) = self.levels.waves[name];
        let freq = self.levels.at[&format!("{name}.frequency")];
        let q = Q { a: rows as u32, b: items as u32, c: waves as u32, d: input.0, e: input.1 as u32, f: output.0, g: output.1 as u32, h: freq, x: scale, ..Q::default() };
        self.call("lognum", q, wide_groups(rows * features(items, waves)));
    }

    #[allow(clippy::too_many_arguments)]
    fn attend(&mut self, queries: usize, keys: usize, qs: (u32, usize), ks: (u32, usize), vs: (u32, usize), out: (u32, usize)) {
        let q = Q { a: queries as u32, b: keys as u32, d: qs.0, e: qs.1 as u32, f: ks.0, g: ks.1 as u32, h: vs.0, i: vs.1 as u32, j: out.0, k: out.1 as u32, x: 1.0 / 32f32.sqrt(), ..Q::default() };
        self.call("attend", q, wide_groups(queries * 4));
    }

    fn copy(&mut self, rows: usize, width: usize, from: (u32, usize), to: (u32, usize), add: bool) {
        self.call("copy", Q { a: rows as u32, b: width as u32, d: from.0, e: from.1 as u32, f: to.0, g: to.1 as u32, j: add as u32, ..Q::default() }, wide_groups(rows * width));
    }

    fn add_w(&mut self, rows: usize, width: usize, from: (u32, usize), to: (u32, usize)) {
        self.call("add_w", Q { a: rows as u32, b: width as u32, d: from.0, e: from.1 as u32, f: to.0, g: to.1 as u32, ..Q::default() }, wide_groups(rows * width));
    }

    fn pack(&mut self, groups: usize, slots: usize, width: usize, from: u32, marks: u32, to: u32) {
        let q = Q { a: groups as u32, b: slots as u32, c: width as u32, d: from, e: marks, f: to, ..Q::default() };
        self.call("pack", q, wide_groups(groups * slots * (width + 1)));
    }

    fn head(&mut self, rows: usize, name: &str, p: &Places, input: (u32, usize), output: (u32, usize)) {
        self.norm(rows, &format!("{name}.0"), input, (p.hn, D));
        self.dense(rows, &format!("{name}.1"), (p.hn, D), (p.hh, D), true, false);
        self.dense(rows, &format!("{name}.3"), (p.hh, D), output, false, false);
    }

    /// The dispatches sent over the scratch `s` and the integers `u`.
    fn send(self, s: &wgpu::Buffer, u: &wgpu::Buffer, encoder: &mut wgpu::CommandEncoder, params: &wgpu::Buffer) {
        let lv = self.levels;
        let stride = lv.stride as usize;
        let mut bytes = vec![0u8; self.calls.len() * stride];
        for (k, c) in self.calls.iter().enumerate() {
            bytes[k * stride..k * stride + 64].copy_from_slice(bytemuck::bytes_of(&c.q));
        }
        lv.queue.write_buffer(params, 0, &bytes);
        let group = lv.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("levels"),
            layout: &lv.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: params, offset: 0, size: wgpu::BufferSize::new(64) }) },
                wgpu::BindGroupEntry { binding: 1, resource: lv.w.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: s.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: u.as_entire_binding() },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("levels"), timestamp_writes: None });
        for (k, c) in self.calls.iter().enumerate() {
            pass.set_pipeline(&lv.pipelines[c.kernel]);
            pass.set_bind_group(0, &group, &[(k * stride) as u32]);
            pass.dispatch_workgroups(c.groups[0], c.groups[1], c.groups[2]);
        }
    }
}

/// Buffers of a run: the scratch, the integers, the parameters, a buffer to read back.
struct Buffers {
    s: wgpu::Buffer,
    u: wgpu::Buffer,
    params: wgpu::Buffer,
    read: wgpu::Buffer,
    u_size: usize,
    calls: usize,
    read_size: usize,
}

impl Levels {
    /// The model on a device of its own (the parity's and the measurements').
    pub fn new(backend: Option<Backend>, model: &LevelsModel) -> Result<Levels, String> {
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
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("levels"),
            required_features: wgpu::Features::empty(),
            required_limits: crate::reader::limits(&adapter.limits()),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| e.to_string())?;
        Levels::on(&device, &queue, model, format!("{} ({:?})", info.name, info.backend))
    }

    /// The pipelines and the weights on a device that is there (the window's).
    pub fn on(device: &wgpu::Device, queue: &wgpu::Queue, model: &LevelsModel, adapter: String) -> Result<Levels, String> {
        let (device, queue) = (device.clone(), queue.clone());
        // The weights: as they are, then each matrix input-major; the summaries' queries of the rows by layer (they
        // depend on the weights alone: the learned summaries through the gather's norm and query projection, in f64);
        // the kinds of the note folded into the writers' last biases.
        let mut values = model.values.clone();
        let mut at: HashMap<String, u32> = HashMap::new();
        let mut dims: HashMap<String, (u32, u32)> = HashMap::new();
        for (name, (_, shape)) in &model.tensors {
            if let (Some(base), [out, inp]) = (name.strip_suffix(".weight"), &shape[..]) {
                dims.insert(base.to_string(), (*inp as u32, *out as u32));
            }
        }
        let mut names: Vec<&String> = model.tensors.keys().collect();
        names.sort();
        for name in names {
            let (start, shape) = &model.tensors[name];
            at.insert(name.clone(), *start as u32);
            if let [rows, cols] = shape[..] {
                let t = values.len() as u32;
                values.extend((0..cols).flat_map(|c| (0..rows).map(move |r| model.values[start + r * cols + c])));
                at.insert(format!("{name}_T"), t);
            }
        }
        // The in-projections of the attentions taken apart: queries, keys and values as layers of their own.
        for l in 0..model.layers {
            for attn in ["gather", "mix", "self_attn"] {
                let w = model.slice(&format!("trunk.layers.{l}.{attn}.in_proj_weight"))?;
                let b = model.slice(&format!("trunk.layers.{l}.{attn}.in_proj_bias"))?;
                for (part, rows) in [("q", 0..D), ("kv", D..3 * D), ("qkv", 0..3 * D)] {
                    let t = values.len() as u32;
                    let n = rows.len();
                    values.extend((0..D).flat_map(|i| rows.clone().map(move |o| w[o * D + i])));
                    at.insert(format!("trunk.layers.{l}.{attn}.{part}.weight_T"), t);
                    let t = values.len() as u32;
                    values.extend(b[rows.clone()].iter().copied());
                    at.insert(format!("trunk.layers.{l}.{attn}.{part}.bias"), t);
                    dims.insert(format!("trunk.layers.{l}.{attn}.{part}"), (D as u32, n as u32));
                }
            }
            let t = |name: &str| model.slice(&format!("trunk.layers.{l}.{name}"));
            let (summary, g, b) = (t("summary")?, t("gather_norm.weight")?, t("gather_norm.bias")?);
            let (w, wb) = (t("gather.in_proj_weight")?, t("gather.in_proj_bias")?);
            let start = values.len() as u32;
            for row in summary.chunks(D) {
                let mean = row.iter().map(|&x| x as f64).sum::<f64>() / D as f64;
                let var = row.iter().map(|&x| (x as f64 - mean).powi(2)).sum::<f64>() / D as f64;
                let normed: Vec<f64> = (0..D).map(|i| (row[i] as f64 - mean) / (var + 1e-5).sqrt() * g[i] as f64 + b[i] as f64).collect();
                values.extend((0..D).map(|o| (wb[o] as f64 + (0..D).map(|i| w[o * D + i] as f64 * normed[i]).sum::<f64>()) as f32));
            }
            at.insert(format!("trunk.layers.{l}.gather_query"), start);
        }
        for (writer, kind) in [("leaf_writer.2", "leaf_kind"), ("upper_writer.2", "upper_kind")] {
            let (bias, k) = (model.slice(&format!("{writer}.bias"))?, model.slice(kind)?);
            let t = values.len() as u32;
            values.extend(bias.iter().zip(k).map(|(a, b)| a + b));
            at.insert(format!("{writer}.bias"), t);
        }
        let w = device.create_buffer(&wgpu::BufferDescriptor { label: Some("levels weights"), size: (4 * values.len()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        queue.write_buffer(&w, 0, bytemuck::cast_slice(&values));
        let entry = |binding: u32, ty: wgpu::BufferBindingType, dynamic: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: dynamic, min_binding_size: None },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("levels"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform, true),
                entry(1, wgpu::BufferBindingType::Storage { read_only: true }, false),
                entry(2, wgpu::BufferBindingType::Storage { read_only: false }, false),
                entry(3, wgpu::BufferBindingType::Storage { read_only: true }, false),
            ],
        });
        let plain = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("levels"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("levels"), source: wgpu::ShaderSource::Wgsl(SHADERS.into()) });
        let pipelines = KERNELS
            .iter()
            .map(|k| device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(k), layout: Some(&plain), module: &module, entry_point: Some(k), compilation_options: Default::default(), cache: None }))
            .collect();
        if let Some(e) = block_on(scope.pop()) {
            return Err(format!("the shaders of the model of many levels: {e}"));
        }
        let stride = (device.limits().min_uniform_buffer_offset_alignment as u64).max(64);
        let mut waves = HashMap::new();
        for name in ["camera_numbers", "box_numbers", "eye_numbers", "corner_numbers", "leaf_corners", "member_box"] {
            waves.insert(name.to_string(), model.numbers(name)?);
        }
        let camera_w = [0, 2].map(|k| (model.slice(&format!("camera.{k}.weight")).map(<[f32]>::to_vec).unwrap_or_default(), model.slice(&format!("camera.{k}.bias")).map(<[f32]>::to_vec).unwrap_or_default()));
        Ok(Levels {
            device,
            queue,
            adapter,
            w,
            at,
            layout,
            pipelines,
            stride,
            layers: model.layers,
            camera_key: model.camera_key,
            extra: model.extra,
            near: model.near,
            cap: model.cap,
            threshold: model.threshold,
            rounds: model.rounds,
            stops: model.stops,
            waves,
            dims,
            camera_numbers: model.slice("camera_numbers.frequency")?.to_vec(),
            camera_w,
            waited: std::cell::Cell::new(0.0),
        })
    }

    /// The device and queue the model runs on.
    pub fn device(&self) -> (&wgpu::Device, &wgpu::Queue) {
        (&self.device, &self.queue)
    }

    /// A linear layer's inputs and outputs.
    fn dims(&self, name: &str) -> (u32, u32) {
        *self.dims.get(name).unwrap_or_else(|| panic!("no linear layer {name}"))
    }

    fn buffers(&self, s_floats: usize, u_words: usize, calls: usize, read_floats: usize) -> Buffers {
        let make = |label: &str, size: usize, usage: wgpu::BufferUsages| self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size.max(256) as u64, usage, mapped_at_creation: false });
        Buffers {
            s: make("levels scratch", 4 * s_floats, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC),
            u: make("levels integers", 4 * u_words, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST),
            params: make("levels parameters", calls * self.stride as usize, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST),
            read: make("levels read", 4 * read_floats, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            u_size: u_words,
            calls,
            read_size: read_floats,
        }
    }

    /// The run's dispatches sent, then `count` f32s from `from` read back.
    fn send_and_read(&self, run: Run, b: &mut Buffers, from: u32, count: usize) -> Result<Vec<f32>, String> {
        if run.calls.len() > b.calls {
            b.params = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("levels parameters"), size: (run.calls.len() * 2) as u64 * self.stride, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            b.calls = run.calls.len() * 2;
        }
        if count > b.read_size {
            b.read = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("levels read"), size: (8 * count) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            b.read_size = 2 * count;
        }
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("levels") });
        run.send(&b.s, &b.u, &mut encoder, &b.params);
        if count > 0 {
            encoder.copy_buffer_to_buffer(&b.s, 4 * from as u64, &b.read, 0, (4 * count) as u64);
        }
        self.queue.submit([encoder.finish()]);
        if count == 0 {
            return Ok(Vec::new());
        }
        let slice = b.read.slice(..(4 * count) as u64);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let t = std::time::Instant::now();
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the GPU did not answer: {e}"))?;
        self.waited.set(self.waited.get() + t.elapsed().as_secs_f64() * 1e3);
        let out = {
            let bytes = slice.get_mapped_range().map_err(|e| format!("the answer does not map: {e}"))?;
            bytemuck::cast_slice::<u8, f32>(&bytes).to_vec()
        };
        b.read.unmap();
        Ok(out)
    }

    /// A scene's faces read as the model reads them (the module's head): the reading order on `threads` threads, the
    /// standard groups, the note written on the GPU.
    pub fn load<const W: usize>(&self, faces: &Faces<W>, threads: usize) -> Result<LevelsScene, String> {
        let t0 = std::time::Instant::now();
        let reading = read_order(faces.corners, faces.face_triangles, Shape::STANDARD, &mut Threads(threads)).map_err(|e| e.to_string())?;
        let order_ms = t0.elapsed().as_secs_f64() * 1e3;
        let t = reading.triangles.len();
        let nf = faces.faces();
        let mut place_face = vec![0u32; t];
        let mut face_first = vec![0u32; nf];
        let mut at = 0usize;
        for &f in &reading.faces {
            let n = (faces.face_triangles[f as usize + 1] - faces.face_triangles[f as usize]) as usize;
            face_first[f as usize] = at as u32;
            place_face[at..at + n].fill(f);
            at += n;
        }
        let objects = faces.face_object.last().map_or(0, |&o| o as usize + 1);
        let mut object_faces = vec![(0u32, 0u32); objects];
        for (f, &o) in faces.face_object.iter().enumerate() {
            let e = &mut object_faces[o as usize];
            if e.1 == 0 {
                e.0 = f as u32;
            }
            e.1 = f as u32 + 1;
        }
        // The standard groups, leaf level first.
        let (mut level, mut lo, mut hi, mut first, mut count) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut level_first = vec![0u32];
        let mut boxes: Vec<Bounds> = Vec::new();
        for (k, lv) in reading.levels.iter().enumerate() {
            let base = *level_first.last().unwrap();
            for g in 0..lv.len() {
                level.push(k as u8);
                if k == 0 {
                    let (a, b) = (g * LEAF, ((g + 1) * LEAF).min(t));
                    lo.push(a as u32);
                    hi.push(b as u32);
                    first.push(a as u32);
                    count.push((b - a) as u32);
                } else {
                    let below = level_first[k - 1] as usize;
                    let n_below = (base - level_first[k - 1]) as usize;
                    let (a, b) = (g * MEMBERS, ((g + 1) * MEMBERS).min(n_below));
                    lo.push(lo[below + a]);
                    hi.push(hi[below + b - 1]);
                    first.push((below + a) as u32);
                    count.push((b - a) as u32);
                }
            }
            boxes.extend_from_slice(lv);
            level_first.push(base + lv.len() as u32);
        }
        let centre: Vec<[f32; 3]> = boxes.iter().map(|b| [0, 1, 2].map(|a| (b[a] + b[a + 3]) * 0.5)).collect();
        let unit: Vec<f32> = boxes.iter().map(|b| Some(side(b)).filter(|&s| s > 0.0).unwrap_or(reading.unit)).collect();
        let mut scene = LevelsScene {
            triangles: reading.triangles,
            place_face,
            face_first,
            object_faces,
            level,
            lo,
            first,
            count,
            level_first,
            boxes,
            centre,
            unit,
            note: Vec::new(),
            scene_unit: reading.unit,
            order_ms,
            note_ms: 0.0,
        };
        let t1 = std::time::Instant::now();
        scene.note = self.write_note(faces, &scene)?;
        scene.note_ms = t1.elapsed().as_secs_f64() * 1e3;
        Ok(scene)
    }

    /// The marks of a reading place: whether its triangle is of the face and of the object of the place before.
    fn marks<const W: usize>(faces: &Faces<W>, scene: &LevelsScene, p: usize) -> [f32; 2] {
        if p == 0 {
            return [0.0, 0.0];
        }
        let (f, g) = (scene.place_face[p], scene.place_face[p - 1]);
        [(f == g) as u8 as f32, (faces.face_object[f as usize] == faces.face_object[g as usize]) as u8 as f32]
    }

    /// The scene's note, from the bottom up, a part of a level at a time (`levels.py`, `write`).
    fn write_note<const W: usize>(&self, faces: &Faces<W>, scene: &LevelsScene) -> Result<Vec<f32>, String> {
        let groups = scene.level.len();
        let mut note = vec![0.0f32; groups * D];
        let (lw, mw) = (self.waves["leaf_corners"].1, self.waves["member_box"].1);
        let leaf_f = features(9, lw) + 2;
        let member_f = PIECE + features(6, mw);
        let slots_most = LEAF_PART * LEAF;
        let s_floats = slots_most * (11 + leaf_f + D + PIECE + 1) + LEAF_PART * (LEAF * (PIECE + 1) + 2 * D + D) + UPPER_PART * MEMBERS * (D + 6 + member_f + 1) + UPPER_PART * (MEMBERS * (member_f + 1) + 2 * D + D) + 1024;
        let mut b = self.buffers(s_floats, 64, 64, LEAF_PART * D);
        // The leaf groups: their triangles relative to their boxes, and their marks.
        let leaves = scene.level_first[1] as usize;
        for start in (0..leaves).step_by(LEAF_PART) {
            let n = (leaves - start).min(LEAF_PART);
            let slots = n * LEAF;
            let (raw, feat, hid, piece, mark) = (0u32, (slots * 11) as u32, (slots * (11 + leaf_f)) as u32, (slots * (11 + leaf_f + D)) as u32, (slots * (11 + leaf_f + D + PIECE)) as u32);
            let packed = mark + slots as u32;
            let (h2, out) = (packed + (n * LEAF * (PIECE + 1)) as u32, packed + (n * LEAF * (PIECE + 1) + n * 2 * D) as u32);
            let mut host = vec![0.0f32; slots * 12];
            for g in 0..n {
                let gi = start + g;
                let (c, u) = (scene.centre[gi], scene.unit[gi]);
                for j in 0..scene.count[gi] as usize {
                    let p = scene.lo[gi] as usize + j;
                    let tri = scene.triangles[p] as usize;
                    let row = &mut host[(g * LEAF + j) * 11..(g * LEAF + j) * 11 + 11];
                    for k in 0..3 {
                        let corner = faces.corners[3 * tri + k];
                        for a in 0..3 {
                            row[3 * k + a] = (corner[a] - c[a]) / u;
                        }
                    }
                    row[9..11].copy_from_slice(&Self::marks(faces, scene, p));
                    host[slots * 11 + g * LEAF + j] = 1.0;
                }
            }
            self.queue.write_buffer(&b.s, 0, bytemuck::cast_slice(&host[..slots * 11]));
            self.queue.write_buffer(&b.s, 4 * mark as u64, bytemuck::cast_slice(&host[slots * 11..]));
            let mut run = Run::new(self);
            run.lognum(slots, "leaf_corners", (raw, 11), (feat, leaf_f));
            run.copy(slots, 2, (raw + 9, 11), (feat + (leaf_f - 2) as u32, leaf_f), false);
            run.dense(slots, "leaf_record.0", (feat, leaf_f), (hid, D), true, false);
            run.dense(slots, "leaf_record.2", (hid, D), (piece, PIECE), false, false);
            run.pack(n, LEAF, PIECE, piece, mark, packed);
            run.dense(n, "leaf_writer.0", (packed, LEAF * (PIECE + 1)), (h2, 2 * D), true, false);
            run.dense(n, "leaf_writer.2", (h2, 2 * D), (out, D), false, false);
            let got = self.send_and_read(run, &mut b, out, n * D)?;
            note[start * D..(start + n) * D].copy_from_slice(&got);
        }
        // The levels above: their members' short vectors and boxes relative to their own.
        for k in 1..scene.level_first.len() - 1 {
            let (from, to) = (scene.level_first[k] as usize, scene.level_first[k + 1] as usize);
            for start in (from..to).step_by(UPPER_PART) {
                let n = (to - start).min(UPPER_PART);
                let slots = n * MEMBERS;
                let (mn, raw, feat, mark) = (0u32, (slots * D) as u32, (slots * (D + 6)) as u32, (slots * (D + 6 + member_f)) as u32);
                let packed = mark + slots as u32;
                let (h2, out) = (packed + (n * MEMBERS * (member_f + 1)) as u32, packed + (n * MEMBERS * (member_f + 1) + n * 2 * D) as u32);
                let mut members = vec![0.0f32; slots * D];
                let mut rel = vec![0.0f32; slots * 6];
                let mut marks = vec![0.0f32; slots];
                for g in 0..n {
                    let gi = start + g;
                    let (c, u) = (scene.centre[gi], scene.unit[gi]);
                    for j in 0..scene.count[gi] as usize {
                        let m = scene.first[gi] as usize + j;
                        let s = g * MEMBERS + j;
                        members[s * D..(s + 1) * D].copy_from_slice(&note[m * D..(m + 1) * D]);
                        for a in 0..6 {
                            rel[s * 6 + a] = (scene.boxes[m][a] - c[a % 3]) / u;
                        }
                        marks[s] = 1.0;
                    }
                }
                self.queue.write_buffer(&b.s, 0, bytemuck::cast_slice(&members));
                self.queue.write_buffer(&b.s, 4 * raw as u64, bytemuck::cast_slice(&rel));
                self.queue.write_buffer(&b.s, 4 * mark as u64, bytemuck::cast_slice(&marks));
                let mut run = Run::new(self);
                run.dense(slots, "member_piece", (mn, D), (feat, member_f), false, false);
                run.lognum(slots, "member_box", (raw, 6), (feat + PIECE as u32, member_f));
                run.pack(n, MEMBERS, member_f, feat, mark, packed);
                run.dense(n, "upper_writer.0", (packed, MEMBERS * (member_f + 1)), (h2, 2 * D), true, false);
                run.dense(n, "upper_writer.2", (h2, 2 * D), (out, D), false, false);
                let got = self.send_and_read(run, &mut b, out, n * D)?;
                note[start * D..(start + n) * D].copy_from_slice(&got);
            }
        }
        Ok(note)
    }

    /// The camera's row on the CPU: its angle, aspect and axes through the camera's two layers.
    fn camera_row(&self, camera: &[f32; 11], frame: &[[f32; 3]; 3]) -> Vec<f32> {
        let mut x = vec![camera[9], camera[10]];
        x.extend(frame.iter().flatten());
        let (_, waves, scale) = self.waves["camera_numbers"];
        let f = lognumbers(&x, &self.camera_numbers, waves, scale);
        let h = linear(&f, &self.camera_w[0].0, &self.camera_w[0].1, true);
        linear(&h, &self.camera_w[1].0, &self.camera_w[1].1, false)
    }

    /// A pass of the trunk over the rows, then the heads (`Places::heads`: by row open, ask, follow, score; the stop
    /// head on the camera's row after them).
    fn pass(&self, run: &mut Run, p: &Places, n: usize, r: usize) {
        run.add_w(1, D, (self.at["round"] + (r * D) as u32, 0), (p.seq, D));
        let m = SUMMARIES;
        for l in 0..self.layers {
            let name = |s: &str| format!("trunk.layers.{l}.{s}");
            run.norm(n, &name("norm1"), (p.seq, D), (p.h, D));
            run.dense(n, &name("gather.kv"), (p.h, D), (p.kv, 2 * D), false, false);
            let chunks = n.div_ceil(256);
            run.call("gather", Q { a: n as u32, d: self.at[&name("gather_query")], f: p.kv, g: (2 * D) as u32, h: p.kv + D as u32, i: (2 * D) as u32, j: p.parts, x: 1.0 / 32f32.sqrt(), ..Q::default() }, [chunks as u32, 4, 1]);
            run.call("join", Q { a: chunks as u32, j: p.parts, f: p.mixa, ..Q::default() }, wide_groups(256));
            run.dense(m, &name("gather.out_proj"), (p.mixa, D), (p.summ, D), false, false);
            run.add_w(m, D, (self.at[&name("summary")], D), (p.summ, D));
            run.norm(m, &name("mix_norm"), (p.summ, D), (p.sn, D));
            run.dense(m, &name("mix.qkv"), (p.sn, D), (p.mix, 3 * D), false, false);
            run.attend(m, m, (p.mix, 3 * D), (p.mix + D as u32, 3 * D), (p.mix + 2 * D as u32, 3 * D), (p.mixa, D));
            run.dense(m, &name("mix.out_proj"), (p.mixa, D), (p.summ, D), false, true);
            run.norm(m, &name("summary_norm"), (p.summ, D), (p.sn, D));
            run.dense(m, &name("summary_ff.0"), (p.sn, D), (p.sh, FF), true, false);
            run.dense(m, &name("summary_ff.2"), (p.sh, FF), (p.summ, D), false, true);
            run.norm(m, &name("lend_norm"), (p.summ, D), (p.lend, D));
            let keys = if self.camera_key {
                run.copy(1, D, (p.h, D), (p.lend + (m * D) as u32, D), false);
                m + 1
            } else {
                m
            };
            run.dense(keys, &name("self_attn.kv"), (p.lend, D), (p.kvr, 2 * D), false, false);
            run.dense(n, &name("self_attn.q"), (p.h, D), (p.qr, D), false, false);
            run.attend(n, keys, (p.qr, D), (p.kvr, 2 * D), (p.kvr + D as u32, 2 * D), (p.att, D));
            run.dense(n, &name("self_attn.out_proj"), (p.att, D), (p.seq, D), false, true);
            run.norm(n, &name("norm2"), (p.seq, D), (p.h, D));
            run.dense(n, &name("linear1"), (p.h, D), (p.hid, FF), true, false);
            run.dense(n, &name("linear2"), (p.hid, FF), (p.seq, D), false, true);
        }
        run.head(n, "open", p, (p.seq, D), (p.heads, HEADS_OUT));
        run.head(n, "ask", p, (p.seq, D), (p.heads + 1, HEADS_OUT));
        run.head(n, "follow", p, (p.seq, D), (p.heads + 1 + LEAF as u32, HEADS_OUT));
        run.head(n, "score", p, (p.seq, D), (p.heads + (1 + LEAF + FOLLOW) as u32, HEADS_OUT));
        run.head(1, "stop", p, (p.seq, D), (p.heads + (n * HEADS_OUT) as u32, 1));
    }

    /// The rows of groups joining a query (their box corners and the eye seen, their notes, the geometry's layers),
    /// put at rows `first` on; with `ask`, the ask head of each written after the rows' heads (`Places::heads`) and
    /// read back.
    #[allow(clippy::too_many_arguments)]
    fn add_groups(&self, b: &mut Buffers, p: &Places, scene: &LevelsScene, groups: &[u32], first: usize, frame: &[[f32; 3]; 3], eye: &[f32; 3], ask: bool) -> Result<Vec<f32>, String> {
        let mut asks = Vec::new();
        let mut row = first;
        for part in groups.chunks(ADD) {
            let k = part.len();
            let mut raw = vec![0.0f32; k * 27];
            let mut notes = vec![0.0f32; k * D];
            for (j, &g) in part.iter().enumerate() {
                let g = g as usize;
                for (c, corner) in corners_of(&scene.boxes[g]).iter().enumerate() {
                    raw[j * 27 + 3 * c..j * 27 + 3 * c + 3].copy_from_slice(&seen(frame, eye, scene.scene_unit, *corner));
                }
                for a in 0..3 {
                    raw[j * 27 + 24 + a] = (eye[a] - scene.centre[g][a]) / scene.unit[g];
                }
                notes[j * D..(j + 1) * D].copy_from_slice(&scene.note[g * D..(g + 1) * D]);
            }
            self.queue.write_buffer(&b.s, 4 * p.raw as u64, bytemuck::cast_slice(&raw));
            self.queue.write_buffer(&b.s, 4 * p.notes as u64, bytemuck::cast_slice(&notes));
            let (bw, ew) = (self.waves["box_numbers"].1, self.waves["eye_numbers"].1);
            let width = features(24, bw) + features(3, ew);
            let mut run = Run::new(self);
            run.lognum(k, "box_numbers", (p.raw, 27), (p.feat, width));
            run.lognum(k, "eye_numbers", (p.raw + 24, 27), (p.feat + features(24, bw) as u32, width));
            run.dense(k, "group_geo.0", (p.feat, width), (p.hid2, D), true, false);
            run.dense(k, "group_geo.2", (p.hid2, D), (p.out2, D), false, false);
            let at = p.seq + (row * D) as u32;
            run.copy(k, D, (p.notes, D), (at, D), false);
            run.copy(k, D, (p.out2, D), (at, D), true);
            if ask {
                run.head(k, "ask", p, (at, D), (p.out2, LEAF));
                asks.extend(self.send_and_read(run, b, p.out2, k * LEAF)?);
            } else {
                self.send_and_read(run, b, 0, 0)?;
            }
            row += k;
        }
        Ok(asks)
    }

    /// The triangles read a round put into their faces' rows: their corners seen and marks, the records' layers, summed
    /// in their order into the rows (`face_row`); a face new to the rows is set by its first records.
    #[allow(clippy::too_many_arguments)]
    fn add_reads<const W: usize>(&self, b: &mut Buffers, p: &Places, faces: &Faces<W>, scene: &LevelsScene, reads: &[u32], face_row: &HashMap<u32, u32>, fresh: &[u32], frame: &[[f32; 3]; 3], eye: &[f32; 3]) -> Result<(), String> {
        let mut started: std::collections::HashSet<u32> = std::collections::HashSet::new();
        for part in reads.chunks(ADD) {
            let k = part.len();
            let mut raw = vec![0.0f32; k * 11];
            for (j, &pl) in part.iter().enumerate() {
                let tri = scene.triangles[pl as usize] as usize;
                for c in 0..3 {
                    let corner = faces.corners[3 * tri + c];
                    raw[j * 11 + 3 * c..j * 11 + 3 * c + 3].copy_from_slice(&seen(frame, eye, scene.scene_unit, [corner[0], corner[1], corner[2]]));
                }
                raw[j * 11 + 9..j * 11 + 11].copy_from_slice(&Self::marks(faces, scene, pl as usize));
            }
            let mut ints: Vec<u32> = Vec::new();
            let mut j = 0;
            while j < k {
                let f = scene.place_face[part[j] as usize];
                let mut e = j;
                while e < k && scene.place_face[part[e] as usize] == f {
                    e += 1;
                }
                let set = fresh.binary_search(&f).is_ok() && started.insert(f);
                ints.extend([face_row[&f], j as u32, e as u32, (!set) as u32]);
                j = e;
            }
            self.queue.write_buffer(&b.u, 0, bytemuck::cast_slice(&ints));
            self.queue.write_buffer(&b.s, 4 * p.raw as u64, bytemuck::cast_slice(&raw));
            let width = features(9, self.waves["corner_numbers"].1) + 2;
            let mut run = Run::new(self);
            run.lognum(k, "corner_numbers", (p.raw, 11), (p.feat, width));
            run.copy(k, 2, (p.raw + 9, 11), (p.feat + (width - 2) as u32, width), false);
            run.dense(k, "record.0", (p.feat, width), (p.hid2, D), true, false);
            run.dense(k, "record.2", (p.hid2, D), (p.out2, D), false, false);
            let targets = ints.len() / 4;
            run.call("sum_rows", Q { a: targets as u32, d: p.out2, f: p.seq, h: 0, ..Q::default() }, wide_groups(targets * D));
            self.send_and_read(run, b, 0, 0)?;
        }
        Ok(())
    }

    /// A query (the module's head): the camera's 11 numbers (eye, look, up, angle, aspect), the list at `threshold`.
    pub fn query<const W: usize>(&self, faces: &Faces<W>, scene: &LevelsScene, camera: &[f32; 11], threshold: f32) -> Result<LevelsAnswer, String> {
        let t0 = std::time::Instant::now();
        self.waited.set(0.0);
        let frame = frame_of(camera);
        let eye = [camera[0], camera[1], camera[2]];
        let t = scene.triangles.len();
        let budget = (self.cap as usize).min(t);
        let levels = scene.level_first.len() - 1;
        let steps = (levels + self.extra).min(self.rounds - 1);
        // The rows: 0 the camera's, then groups and faces in the order they came (`row_of`: a group's or a face's).
        let mut rows: Vec<Row> = vec![Row::Camera];
        let mut face_row: HashMap<u32, u32> = HashMap::new();
        let mut opened = vec![false; scene.level.len()];
        let mut opened_list: Vec<u32> = Vec::new();
        let mut born: HashMap<u32, u32> = HashMap::new();
        let mut places = Places::of(1024);
        let mut b = self.buffers(places.size, ADD * 4, 512, 1024 * HEADS_OUT + 1);
        self.queue.write_buffer(&b.s, 4 * places.seq as u64, bytemuck::cast_slice(&self.camera_row(camera, &frame)));
        let tops: Vec<u32> = (scene.level_first[levels - 1]..scene.level_first[levels]).collect();
        let mut waits = 0u32;
        self.grow(&mut b, &mut places, 1 + tops.len(), 1)?;
        self.add_groups(&mut b, &places, scene, &tops, 1, &frame, &eye, false)?;
        rows.extend(tops.iter().map(|&g| Row::Group(g)));
        let mut reads: Vec<u32> = Vec::new();
        let (mut last, mut rows_most, mut heads) = (0u32, 1usize, Vec::new());
        for r in 0..=steps {
            // The reads of the round before, into their faces' rows (new rows for new faces).
            reads.sort_unstable_by_key(|&pl| (scene.place_face[pl as usize], pl));
            let mut fresh: Vec<u32> = Vec::new();
            for &pl in &reads {
                let f = scene.place_face[pl as usize];
                if !face_row.contains_key(&f) && fresh.last() != Some(&f) {
                    fresh.push(f);
                }
            }
            self.grow(&mut b, &mut places, rows.len() + fresh.len(), rows.len())?;
            for &f in &fresh {
                face_row.insert(f, rows.len() as u32);
                rows.push(Row::Face(f));
            }
            fresh.sort_unstable();
            if !reads.is_empty() {
                self.add_reads(&mut b, &places, faces, scene, &reads, &face_row, &fresh, &frame, &eye)?;
            }
            let n = rows.len();
            rows_most = rows_most.max(n);
            let mut run = Run::new(self);
            self.pass(&mut run, &places, n, r);
            heads = self.send_and_read(run, &mut b, places.heads, n * HEADS_OUT + 1)?;
            waits += 1;
            last = r as u32;
            if r == steps {
                break;
            }
            if self.stops && r >= 1 && !born.is_empty() && heads[n * HEADS_OUT] > 0.0 {
                break;
            }
            // The groups that open; past the rows a pass may take, the likeliest first.
            let mut opens: Vec<(f32, u32)> = Vec::new();
            for (k, row) in rows.iter().enumerate() {
                if let Row::Group(g) = *row
                    && scene.level[g as usize] >= 1
                    && !opened[g as usize]
                    && heads[k * HEADS_OUT] > 0.0
                {
                    opens.push((heads[k * HEADS_OUT], g));
                }
            }
            opens.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            // The rows left for the members, the faces the reads still allowed may add kept aside.
            let mut room = ROWS_MOST.saturating_sub(n + budget.saturating_sub(born.len()));
            let mut took: Vec<u32> = Vec::new();
            for &(_, g) in &opens {
                let c = scene.count[g as usize] as usize;
                if c <= room {
                    room -= c;
                    took.push(g);
                }
            }
            took.sort_unstable();
            let mut joining: Vec<u32> = Vec::new();
            for &g in &took {
                opened[g as usize] = true;
                opened_list.push(g);
                joining.extend(scene.first[g as usize]..scene.first[g as usize] + scene.count[g as usize]);
            }
            // The members join the rows; the leaf groups among them ask at once, from their note and box (as the
            // training tool's rows that join in a round).
            let mut asks: Vec<(u32, f32)> = Vec::new();
            for (k, row) in rows.iter().enumerate() {
                if let Row::Group(g) = *row
                    && scene.level[g as usize] == 0
                {
                    asks.extend((0..scene.count[g as usize] as usize).map(|j| (scene.lo[g as usize] + j as u32, heads[k * HEADS_OUT + 1 + j])));
                }
            }
            if !joining.is_empty() {
                self.grow(&mut b, &mut places, rows.len() + joining.len(), rows.len())?;
                let leafy = joining.iter().any(|&g| scene.level[g as usize] == 0);
                let got = self.add_groups(&mut b, &places, scene, &joining, rows.len(), &frame, &eye, leafy)?;
                if leafy {
                    waits += 1;
                    for (j, &g) in joining.iter().enumerate().filter(|(_, g)| scene.level[**g as usize] == 0) {
                        asks.extend((0..scene.count[g as usize] as usize).map(|i| (scene.lo[g as usize] + i as u32, got[j * LEAF + i])));
                    }
                }
                rows.extend(joining.iter().map(|&g| Row::Group(g)));
            }
            // The read faces' requests.
            let mut wanted: HashMap<u32, f32> = HashMap::new();
            for (k, row) in rows.iter().enumerate().take(n) {
                let Row::Face(f) = *row else { continue };
                let logits = &heads[k * HEADS_OUT + 1 + LEAF..k * HEADS_OUT + 1 + LEAF + FOLLOW];
                let c = (0..FOLLOW).fold(0, |best, j| if logits[j] > logits[best] { j } else { best });
                let start = scene.face_first[f as usize] as i64;
                let end = start + (faces.face_triangles[f as usize + 1] - faces.face_triangles[f as usize]) as i64;
                let mut take = |a: i64, z: i64| {
                    let z = z.clamp(0, t as i64);
                    for pl in a.clamp(0, z)..z {
                        if !born.contains_key(&(pl as u32)) {
                            wanted.insert(pl as u32, 2.0);
                        }
                    }
                };
                match c {
                    1 => take(start, end),
                    2 => take(end, end + self.near[0] as i64),
                    3 => take(end, end + self.near[1] as i64),
                    4 => take(start - self.near[0] as i64, start),
                    5 => take(start - self.near[1] as i64, start),
                    6 => {
                        let (f0, f1) = scene_object(scene, faces.face_object[f as usize] as usize);
                        for g in f0..f1 {
                            let s0 = scene.face_first[g as usize] as i64;
                            take(s0, s0 + (faces.face_triangles[g as usize + 1] - faces.face_triangles[g as usize]) as i64);
                        }
                    }
                    _ => {}
                }
            }
            for (pl, logit) in asks {
                if logit > 0.0 && !born.contains_key(&pl) {
                    wanted.entry(pl).or_insert(1.0 / (1.0 + (-logit).exp()));
                }
            }
            let mut new: Vec<(u32, f32)> = wanted.into_iter().collect();
            let room = budget.saturating_sub(born.len());
            if new.len() > room {
                new.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                new.truncate(room);
            }
            if new.is_empty() && took.is_empty() {
                break;
            }
            for &(pl, _) in &new {
                born.insert(pl, r as u32 + 1);
            }
            reads = new.into_iter().map(|(pl, _)| pl).collect();
        }
        // The faces read and their scores, after the last pass.
        let mut faces_read: Vec<(u32, f32)> = Vec::new();
        for (k, row) in rows.iter().enumerate() {
            if let Row::Face(f) = *row
                && k < heads.len() / HEADS_OUT
            {
                faces_read.push((f, heads[k * HEADS_OUT + 1 + LEAF + FOLLOW]));
            }
        }
        faces_read.sort_unstable_by_key(|x| x.0);
        let listed = faces_read.iter().filter(|(_, l)| 1.0 / (1.0 + (-l).exp()) >= threshold).map(|(f, _)| *f).collect();
        let mut born: Vec<(u32, u32)> = born.into_iter().map(|(pl, r)| (scene.triangles[pl as usize], r)).collect();
        born.sort_unstable();
        opened_list.sort_unstable();
        Ok(LevelsAnswer { listed, faces: faces_read, born, opened: opened_list, last, rows_most, ms: t0.elapsed().as_secs_f64() * 1e3, gpu_waits: waits, wait_ms: self.waited.get() })
    }

    /// The scratch made large enough for `rows` rows, the first `kept` rows' state carried over.
    fn grow(&self, b: &mut Buffers, places: &mut Places, rows: usize, kept: usize) -> Result<(), String> {
        if rows <= places.rows {
            return Ok(());
        }
        if rows > ROWS_MOST + 1 {
            return Err(format!("{rows} rows: past the {ROWS_MOST} a pass takes"));
        }
        let grown = Places::of(rows.next_power_of_two().max(places.rows * 2).min(ROWS_MOST + 1));
        let mut nb = self.buffers(grown.size, b.u_size, b.calls, grown.rows * HEADS_OUT + 1);
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("levels grow") });
        encoder.copy_buffer_to_buffer(&b.s, 4 * places.seq as u64, &nb.s, 4 * grown.seq as u64, (4 * kept * D) as u64);
        self.queue.submit([encoder.finish()]);
        std::mem::swap(b, &mut nb);
        *places = grown;
        Ok(())
    }
}

/// A row of a query: the camera's, a group's or a face's.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Camera,
    Group(u32),
    Face(u32),
}

/// An object's faces (from, to).
fn scene_object(scene: &LevelsScene, o: usize) -> (u32, u32) {
    scene.object_faces.get(o).copied().unwrap_or((0, 0))
}

/// The parity (`--levels-parity`; docs/mimari/okuyan-model-cikarim.md "9."): the views `reader.py --export` answered
/// with PyTorch asked again on the GPU at the model's threshold. By view whether the triangles read and their rounds,
/// the groups opened and the lists are the same, and the largest difference of the logits of the faces both read; by
/// cell the counts and the times.
pub fn parity_report(export: &Path, backend: Option<Backend>, verbose: bool) -> Result<(), String> {
    let model = LevelsModel::load(export)?;
    let levels = Levels::new(backend, &model)?;
    let text = std::fs::read_to_string(export.join("parity.tsv")).map_err(|e| format!("{}: {e}", export.join("parity.tsv").display()))?;
    let npy = |name: &str| read_npy(&export.join(name));
    let born = npy("parity_born.npy")?.i32s()?;
    let opens = npy("parity_open.npy")?.i32s()?;
    let faces = npy("parity_face.npy")?.i32s()?;
    let logits = npy("parity_logit.npy")?.f32s()?;
    let reads = npy("parity_reads.npy")?.i64s()?;
    let opened = npy("parity_opens.npy")?.i64s()?;
    let counts = npy("parity_faces.npy")?.i64s()?;
    println!("adapter {}; model {} ({} layers, cap {}, threshold {})", levels.adapter, export.display(), model.layers, model.cap, model.threshold);
    let mut splits: HashMap<String, crate::infer::Split> = HashMap::new();
    let mut loaded: Option<(String, SceneFaces, LevelsScene)> = None;
    struct Cell {
        name: String,
        views: usize,
        reads: usize,
        opens: usize,
        lists: usize,
        most: f32,
        times: Vec<f64>,
    }
    let mut by_cell: Vec<Cell> = Vec::new();
    for (k, line) in text.lines().skip(1).enumerate() {
        let w: Vec<&str> = line.split('\t').collect();
        let [dir, view, cell, scene_name, last] = w[..] else { return Err(format!("parity.tsv: the line {line}")) };
        let view: usize = view.parse().map_err(|_| format!("parity.tsv: {line}"))?;
        let last: u32 = last.parse().map_err(|_| format!("parity.tsv: {line}"))?;
        if !splits.contains_key(dir) {
            let path = if Path::new(dir).is_absolute() { PathBuf::from(dir) } else { export.parent().and_then(Path::parent).map_or_else(|| PathBuf::from(dir), |root| root.join(dir)) };
            splits.insert(dir.to_string(), crate::infer::Split::load(&path).or_else(|_| crate::infer::Split::load(Path::new(dir)))?);
        }
        let split = &splits[dir];
        let s = split.view_scene[view] as usize;
        if split.names[s] != scene_name {
            return Err(format!("parity.tsv: view {view} of {dir} is of {} where the export says {scene_name}", split.names[s]));
        }
        let key = format!("{dir}:{s}");
        if loaded.as_ref().is_none_or(|(k, _, _)| *k != key) {
            let (_, sf) = split.scene(s);
            let scene = levels.load(&Faces::of(&sf), crate::pool::default_threads())?;
            loaded = Some((key, sf, scene));
        }
        let (_, sf, scene) = loaded.as_ref().unwrap();
        let mut camera = [0.0f32; 11];
        camera.copy_from_slice(&split.view_camera[11 * view..11 * view + 11]);
        let answer = levels.query(&Faces::of(sf), scene, &camera, model.threshold)?;
        let want_born: Vec<(u32, u32)> = {
            let mut v: Vec<(u32, u32)> = (reads[k] as usize..reads[k + 1] as usize).map(|p| (born[2 * p] as u32, born[2 * p + 1] as u32)).collect();
            v.sort_unstable();
            v
        };
        let want_open: Vec<u32> = (opened[k] as usize..opened[k + 1] as usize).map(|p| opens[p] as u32).collect();
        let want: Vec<(u32, f32)> = (counts[k] as usize..counts[k + 1] as usize).map(|p| (faces[p] as u32, logits[p])).collect();
        let same_reads = answer.born == want_born && answer.last == last;
        let same_opens = answer.opened == want_open;
        let mut most = 0.0f32;
        if same_reads {
            for ((fa, la), (fb, lb)) in answer.faces.iter().zip(&want) {
                if fa == fb {
                    most = most.max((la - lb).abs());
                }
            }
        }
        let want_list: Vec<u32> = want.iter().filter(|(_, l)| 1.0 / (1.0 + (-l).exp()) >= model.threshold).map(|(f, _)| *f).collect();
        let same_list = answer.listed == want_list;
        if verbose || !same_reads || !same_opens {
            println!(
                "{cell} {scene_name} view {view}: passes {} (PyTorch {}), triangles read {} (PyTorch {}), opened {} (PyTorch {}), faces {} (PyTorch {}), list {} (PyTorch {}){}, logit difference {most:.2e}, rows {}, {:.2} ms",
                answer.last + 1,
                last + 1,
                answer.born.len(),
                want_born.len(),
                answer.opened.len(),
                want_open.len(),
                answer.faces.len(),
                want.len(),
                answer.listed.len(),
                want_list.len(),
                if same_list { "" } else { " DIFFERS" },
                answer.rows_most,
                answer.ms
            );
        }
        if by_cell.last().is_none_or(|c| c.name != cell) {
            by_cell.push(Cell { name: cell.to_string(), views: 0, reads: 0, opens: 0, lists: 0, most: 0.0, times: Vec::new() });
        }
        let c = by_cell.last_mut().unwrap();
        c.views += 1;
        c.reads += same_reads as usize;
        c.opens += same_opens as usize;
        c.lists += same_list as usize;
        c.most = c.most.max(most);
        c.times.push(answer.ms);
    }
    println!("{:<12} {:>6} {:>12} {:>12} {:>12} {:>14} {:>10} {:>10}", "cell", "views", "same reads", "same opens", "same list", "logit diff", "ms", "most ms");
    for c in &by_cell {
        let mut sorted = c.times.clone();
        sorted.sort_by(f64::total_cmp);
        println!("{:<12} {:>6} {:>12} {:>12} {:>12} {:>14.2e} {:>10.2} {:>10.2}", c.name, c.views, c.reads, c.opens, c.lists, c.most, sorted[sorted.len() / 2], sorted.last().copied().unwrap_or(0.0));
    }
    Ok(())
}

/// The poses of the large cities' measurement (T3.4t4; okuyan-model-olcek.md "8."): a name, the eye in display
/// coordinates, the yaw and the pitch in degrees: B-22's low look from a corner, the low look from the middle, the look
/// from afar.
pub const POSES: [(&str, [f64; 3], f64, f64); 3] = [("corner low", [0.22, 0.012, 0.22], -45.0, -15.0), ("middle low", [0.0, 0.012, 0.0], -45.0, -15.0), ("far", [0.45, 0.3, 0.45], -45.0, -25.0)];

/// A pose's camera as the window's z-buffer camera takes it: 60 degrees, aspect 1.78.
pub fn pose_camera(eye: [f64; 3], yaw: f64, pitch: f64) -> [f32; 11] {
    let (look, up) = crate::camera::look_of(yaw, pitch);
    let c = crate::reader::ReaderCamera::looking(eye.map(|x| x as f32), look.map(|x| x as f32), up.map(|x| x as f32), 60f32.to_radians(), 1.78);
    c.0
}

/// The model of many levels on the apart city on a floor (seed 1) of each size without its mesh (T3.4t4): the load
/// (the faces, the reading order, the note), the host's bytes of the scene and its note, and by pose the query: its time
/// (the median of three after one), its most rows, the triangles and faces read, the groups opened, the faces listed at
/// the model's threshold and the passes.
pub fn measure_report(export: &Path, scenes: &[String], threads: usize, backend: Option<Backend>) -> Result<(), String> {
    let model = LevelsModel::load(export)?;
    let levels = Levels::new(backend, &model)?;
    println!("adapter {}; model {} (cap {}, threshold {}); the apart city on a floor, seed 1, without its mesh; {threads} threads", levels.adapter, export.display(), model.cap, model.threshold);
    println!("blocks | triangles | faces s | order ms | note ms | levels | host MB (corners, note) | pose | query ms (waiting for the GPU) | rows | triangles read | faces read | opened | listed | passes | GPU waits | z-buffer: faces seen | listed share of the pixels");
    for word in scenes {
        let t0 = std::time::Instant::now();
        let (blocks, (corners, starts, objects)) = match word.parse::<u32>() {
            Ok(blocks) => (word.clone(), crate::order::city_faces_of(blocks, threads)?),
            // A glb file without its mesh, as the window opens it.
            Err(_) => {
                let bytes = std::fs::read(word).map_err(|e| format!("{word}: {e}"))?;
                let parts = crate::glb::read(&bytes)?.parts();
                let (_, prepared) = crate::bare::prepare_load(None, &parts.inputs);
                let kept: Vec<_> = prepared.into_iter().filter_map(Result::ok).collect();
                let faces = crate::infer::scene_faces(kept.iter().filter_map(|p| p.surface.as_deref()));
                let corners: Vec<[f32; 3]> = faces.corners.iter().map(|c| [c[0], c[1], c[2]]).collect();
                let name = Path::new(word).file_name().map_or(word.clone(), |n| n.to_string_lossy().into_owned());
                (name, (corners, faces.face_triangles.clone(), faces.face_object.clone()))
            }
        };
        let built = t0.elapsed().as_secs_f64();
        let faces = Faces { corners: &corners, face_triangles: &starts, face_object: &objects };
        let scene = levels.load(&faces, threads)?;
        let mb = |bytes: usize| bytes as f64 / 1e6;
        let host = format!("{:.0} ({:.0}, {:.0})", mb(12 * corners.len() + 4 * (starts.len() + objects.len()) + 4 * scene.note.len() + 12 * scene.triangles.len() + 44 * scene.level.len()), mb(12 * corners.len()), mb(4 * scene.note.len()));
        let (device, queue) = levels.device();
        let identity = crate::identity::Identity::new(device, queue, &corners, &starts)?;
        for (name, eye, yaw, pitch) in POSES {
            let camera = pose_camera(eye, yaw, pitch);
            let mut answer = levels.query(&faces, &scene, &camera, model.threshold)?;
            let mut times = Vec::new();
            for _ in 0..3 {
                answer = levels.query(&faces, &scene, &camera, model.threshold)?;
                times.push(answer.ms);
            }
            times.sort_by(f64::total_cmp);
            let pixels = crate::identity::pixels_by_face(&identity.draw(&camera)?);
            let share = crate::identity::listed_share(&pixels, &answer.listed);
            println!(
                "{blocks} | {} | {built:.1} | {:.0} | {:.0} | {} | {host} | {name} | {:.1} ({:.1}) | {} | {} | {} | {} | {} | {} | {} | {} | {:.4}",
                corners.len() / 3,
                scene.order_ms,
                scene.note_ms,
                scene.levels(),
                times[1],
                answer.wait_ms,
                answer.rows_most,
                answer.born.len(),
                answer.faces.len(),
                answer.opened.len(),
                answer.listed.len(),
                answer.last + 1,
                answer.gpu_waits,
                pixels.len(),
                share
            );
        }
    }
    Ok(())
}

/// The z-buffer's measure beside the tet mesh camera's (K135; okuyan-model-olcek.md "8."): on recorded scenes of the
/// cells, every `every`-th view answered by the model at its threshold; by cell the mean and the worst 5% of K73's correct
/// area (the record's visible areas) and of the listed share of the identity image's pixels, and their differences.
pub fn zbuffer_check(export: &Path, dirs: &[PathBuf], cells: &[String], every: usize, backend: Option<Backend>) -> Result<(), String> {
    let model = LevelsModel::load(export)?;
    let levels = Levels::new(backend, &model)?;
    println!("adapter {}; model {} (threshold {}); every {every}th view; the identity image {}x{}", levels.adapter, export.display(), model.threshold, crate::identity::WIDTH, crate::identity::HEIGHT);
    println!("cell | views | correct area: mean | worst 5% | z-buffer share: mean | worst 5% | |difference|: mean | largest | faces listed | faces seen by the z-buffer | visible faces of the record");
    let worst = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let k = v.len().div_ceil(20).max(1);
        v[..k].iter().sum::<f64>() / k as f64
    };
    for cell in cells {
        let (mut exact, mut zbuf, mut diff) = (Vec::new(), Vec::new(), Vec::new());
        let (mut listed, mut zseen, mut visible) = (0usize, 0usize, 0usize);
        for dir in dirs {
            let split = crate::infer::Split::load(dir)?;
            for (s, name) in split.names.iter().enumerate() {
                if name.rsplit_once('-').map(|(c, _)| c) != Some(cell.as_str()) {
                    continue;
                }
                let (f0, sf) = split.scene(s);
                let faces = Faces::of(&sf);
                let scene = levels.load(&faces, crate::pool::default_threads())?;
                let (device, queue) = levels.device();
                let identity = crate::identity::Identity::new(device, queue, &sf.corners, &sf.face_triangles)?;
                let views: Vec<usize> = (0..split.view_scene.len()).filter(|&v| split.view_scene[v] as usize == s).step_by(every).collect();
                for v in views {
                    let mut camera = [0.0f32; 11];
                    camera.copy_from_slice(&split.view_camera[11 * v..11 * v + 11]);
                    let answer = levels.query(&faces, &scene, &camera, model.threshold)?;
                    let seen: Vec<(usize, f32)> = split.visible_items(v, false);
                    let total: f64 = seen.iter().map(|&(_, a)| a as f64).sum();
                    let list: std::collections::HashSet<u32> = answer.listed.iter().copied().collect();
                    let kept: f64 = seen.iter().filter(|&&(f, _)| list.contains(&((f - f0) as u32))).map(|&(_, a)| a as f64).sum();
                    let correct = if total > 0.0 { kept / total } else { 1.0 };
                    let pixels = crate::identity::pixels_by_face(&identity.draw(&camera)?);
                    let share = crate::identity::listed_share(&pixels, &answer.listed);
                    exact.push(correct);
                    zbuf.push(share);
                    diff.push((correct - share).abs());
                    listed += answer.listed.len();
                    zseen += pixels.len();
                    visible += seen.len();
                }
            }
        }
        if exact.is_empty() {
            println!("{cell} | no views");
            continue;
        }
        let n = exact.len();
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let (me, mz, md) = (mean(&exact), mean(&zbuf), mean(&diff));
        let most = diff.iter().copied().fold(0.0, f64::max);
        println!(
            "{cell} | {n} | {me:.4} | {:.4} | {mz:.4} | {:.4} | {md:.4} | {most:.4} | {:.1} | {:.1} | {:.1}",
            worst(&mut exact),
            worst(&mut zbuf),
            listed as f64 / n as f64,
            zseen as f64 / n as f64,
            visible as f64 / n as f64
        );
    }
    Ok(())
}
