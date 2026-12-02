//! The reading model on the GPU (T3.4r2, K123; docs/mimari/okuyan-model-cikarim.md): the weights `tools/train/reader.py
//! --export` writes, in WGSL compute shaders written by hand on wgpu. The model (docs/mimari/okuyan-model.md) writes
//! its note of a scene once, when the scene is loaded; a query takes the camera, the note and the scene's fixed numbers,
//! reads the triangles it asks for and lists the faces it scores at or above the threshold.
//!
//! Everything the model decides is decided on the GPU, as `Reader.episode` decides it with each decision the likeliest
//! (K121): the passes of the trunk over the camera's vector, the note's vectors and the faces read; the decision to
//! stop; the note's requests and the read faces' requests; the cap of the reads, past which the model's own order
//! decides; the reading. A query is one compute pass of a fixed list of dispatches (`Reader::plan`): those of a round
//! no longer alive, of a selection that is not needed or of a pass that has no rows are sized to nothing by a word
//! the GPU writes (`dispatch_workgroups_indirect`). Nothing comes back to the CPU unless it is read.
//!
//! A window's frame need not wait for a long query (K124; docs/mimari/okuyan-model-cikarim.md "7."): the query is then
//! spread over frames (`Flight`, `Reader::advance`). Each frame takes the dispatches that fit its budget, in the same
//! order, and of an attention the workgroups that fit; between the rounds the control block is read for the next
//! round's rows, which size the attention's parts. The answer is the whole query's.
//!
//! The arithmetic is f32, every sum runs in a fixed order and a read face's place among the rows is fixed by its round
//! and its index (a scan): the same scene, camera and weights give the same list. The model's sines are taken of
//! arguments as large as a triangle's index times its frequency: their range is reduced with integers by a long
//! 2/π (`sincos`), as the GPU's own sine is not accurate there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use bytemuck::{Pod, Zeroable};

use crate::gpu::{Backend, block_on};
use crate::infer::{SceneFaces, read_npy};

/// The build the shaders are written for (`reader.py`, `Reader`): the width, the heads, the hidden width of the
/// feed-forward parts, the triangles a note's vector is written from and the width of a triangle's vector in the
/// writer. A model of another build is refused.
const D: usize = 128;
const HEADS: usize = 4;
const FF: usize = 256;
const RUN: usize = 16;
const PIECE: usize = 32;
/// The read face's requests: nothing, the rest of the face, two runs after and two before, the rest of the object.
const FOLLOW: usize = 7;
/// The rows of a query's pass at most: the camera's vector, the note's vectors and the faces read. A query that
/// would pass more is refused (docs/mimari/okuyan-model-cikarim.md "4."). The full form's attention grows with their
/// square; the summary form's (T3.4s) with their count, and its limit is the buffers' (~3.5 KB a row).
pub const TOKENS_MOST: usize = 65_536;
pub const TOKENS_MOST_SUMMARY: usize = 262_144;
/// The triangles of a scene at most: a dispatch of a workgroup a block of eight takes 32,768 x 65,535 of them; a
/// scene's buffers past this would be the card's whole memory.
pub const TRIANGLES_MOST: usize = 1 << 22;

/// The words of the control block the shaders keep (`ctrl`): the query's state.
mod word {
    pub const REFUSED: u32 = 1;
    pub const SLOTS: u32 = 2;
    pub const READ: u32 = 3;
    pub const LAST: u32 = 5;
    pub const TOKENS: u32 = 15;
    /// The first workgroup of the attention's dispatch: 0 unless a frame takes a part of it (`Reader::advance`).
    pub const PART: u32 = 17;
    pub const WORDS: usize = 32;
}

/// Where the sizes' buffer keeps each dispatch's size (as `COMMON`'s ARG_ words). The sizes are a buffer of their own:
/// a dispatch may not read its size from a buffer it binds to write, so only the shaders that size the dispatches
/// bind it (group 1), and they are dispatched directly.
const ARG_ROWS16: u32 = 0;
const ARG_ROWS8: u32 = 4;
const ARG_ATTEND: u32 = 8;
const ARG_NOTES: u32 = 12;
const ARG_SLOTS: u32 = 16;
const ARG_TRIS: u32 = 20;
const ARG_TRIS8: u32 = 24;
const ARG_FACES: u32 = 28;
const ARG_SELECT: u32 = 32;
const ARG_RADIX: u32 = 36;
const ARG_RADIX_ONE: u32 = 40;
const ARG_NEW: u32 = 44;
const ARG_SCORE: u32 = 48;
const ARG_OBJECTS: u32 = 52;
const ARG_SELECT_ONE: u32 = 56;
const ARG_GATHER: u32 = 60;
const ARG_JOIN: u32 = 64;
const ARG_SUMM16: u32 = 68;
const ARG_SUMM8: u32 = 72;
const ARG_SUMM_ATT: u32 = 76;
const ARG_ONE: u32 = 80;
const ARG_SUMM16_3: u32 = 84;
const ARG_SUMM16_2: u32 = 88;
const ARG_ROWS16_3: u32 = 92;
const ARG_ROWS16_2: u32 = 96;
const ARG_WORDS: usize = 100;

/// The form of the trunk's attention (T3.4s, K125; docs/mimari/okuyan-model-olcek.md "2."): every row looks at every
/// row (the work of a pass grows with its rows squared), or the rows look at m learned summaries that have looked at
/// the rows and at each other, and with `camera` at the camera's row beside them (the work grows with the rows).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Attention {
    Full,
    Summary { m: usize, camera: bool },
}

/// The model an export holds (`reader.py --export`): the weights as one flat array with each tensor's offset and
/// shape (`weights.npy`, `weights.txt`), its build, the cap of its reads, the unit of its coordinates, the scales of
/// its numbers and the threshold the window starts at (`reader.txt`), its tiers' thresholds (`thresholds.txt`, none
/// if no tier held).
pub struct ReaderModel {
    pub dir: PathBuf,
    values: Vec<f32>,
    tensors: HashMap<String, (usize, Vec<usize>)>,
    pub layers: usize,
    /// The trunk's attention (T3.4s): every row to every row, or through learned summaries, or linear.
    pub attention: Attention,
    pub steps: usize,
    pub near: [u32; 2],
    pub cap: f64,
    pub unit: f32,
    pub threshold: f32,
    scales: HashMap<String, f32>,
    pub thresholds: Vec<(String, f32)>,
}

impl Attention {
    /// The rows of a pass at most (`TOKENS_MOST`).
    pub fn tokens_most(self) -> usize {
        match self {
            Attention::Full => TOKENS_MOST,
            Attention::Summary { .. } => TOKENS_MOST_SUMMARY,
        }
    }
}

impl ReaderModel {
    /// The file that tells an export of the reading model.
    pub const FILE: &str = "reader.txt";

    /// Whether a folder holds an export of the reading model.
    pub fn is_export(dir: &Path) -> bool {
        dir.join(Self::FILE).is_file() && dir.join("weights.npy").is_file()
    }

    pub fn load(dir: &Path) -> Result<ReaderModel, String> {
        let file = dir.join(Self::FILE);
        let text = std::fs::read_to_string(&file).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => tf!(
                "{} missing: not an export of the reading model (older models are not used in the window, K123)",
                "{} yok: okuyan modelin dışa yazımı değil (eski modeller pencerede kullanılmaz, K123)",
                file.display()
            ),
            _ => format!("{}: {e}", file.display()),
        })?;
        let mut build = HashMap::new();
        let mut scales = HashMap::new();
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
        let get = |key: &str| build.get(key).ok_or_else(|| format!("{}: no {key}", file.display()));
        let number = |key: &str| get(key).and_then(|v| v.parse::<f64>().map_err(|_| format!("{}: {key} {v}", file.display())));
        for (key, want) in [("width", D), ("heads", HEADS), ("ff", FF), ("run", RUN), ("piece", PIECE)] {
            let have = number(key)? as usize;
            if have != want {
                return Err(format!("{}: {key} {have}; the window's shaders are written for {want}", file.display()));
            }
        }
        let near: Vec<u32> = get("near")?.split(',').map(|k| k.parse::<u32>().map_err(|_| format!("{}: near", file.display()))).collect::<Result<_, _>>()?;
        let near: [u32; 2] = near.try_into().map_err(|_| format!("{}: the shaders take two runs next to a face", file.display()))?;
        let values = read_npy(&dir.join("weights.npy"))?.f32s()?;
        let file = dir.join("weights.txt");
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut tensors = HashMap::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let words: Vec<&str> = line.split_whitespace().collect();
            let [name, shape, at] = words[..] else { return Err(format!("{}: the line {line}", file.display())) };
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
        // An export before T3.4s names no attention: its trunk's is the full form.
        let attention = match (build.get("attention").map(String::as_str), number("summaries").unwrap_or(0.0) as usize) {
            (None | Some("full"), _) => Attention::Full,
            (Some("summary"), m) if m > 0 && m % 64 == 0 => Attention::Summary { m, camera: number("camera").unwrap_or(0.0) != 0.0 },
            (Some(other), m) => return Err(format!("{}: the attention {other} ({m} summaries); the window's shaders take the full form and summaries by 64s", file.display())),
        };
        let model = ReaderModel {
            dir: dir.to_path_buf(),
            values,
            tensors,
            layers,
            attention,
            steps: number("steps")? as usize,
            near,
            cap: number("cap")?,
            unit: number("unit")? as f32,
            threshold: number("threshold")? as f32,
            scales,
            thresholds,
        };
        if model.layers != number("layers")? as usize {
            return Err(format!("{}: the weights have {} layers", dir.display(), model.layers));
        }
        if model.tensors.contains_key("note_fine.0.weight") || model.tensors.contains_key("see.layers.0.norm1.weight") {
            return Err(format!("{}: the window reads a note of one level, without the layers that see", dir.display()));
        }
        let round = model.shape("round")?;
        if round != [model.steps + 1, D] {
            return Err(format!("{}: the rounds' vectors {round:?} for {} steps", dir.display(), model.steps));
        }
        model.about_size()?;
        model.raw_size("")?;
        model.raw_size("note_")?;
        Ok(model)
    }

    /// A tensor's values, in its own (row-major) order.
    fn slice(&self, name: &str) -> Result<&[f32], String> {
        let (at, shape) = self.tensors.get(name).ok_or_else(|| format!("{}: no tensor {name}", self.dir.display()))?;
        Ok(&self.values[*at..*at + shape.iter().product::<usize>()])
    }

    fn shape(&self, name: &str) -> Result<Vec<usize>, String> {
        self.tensors.get(name).map(|(_, s)| s.clone()).ok_or_else(|| format!("{}: no tensor {name}", self.dir.display()))
    }

    /// A Numbers block of the model: its items, its waves and its scale; its size is the items, their sines and
    /// their cosines.
    fn numbers(&self, name: &str) -> Result<(usize, usize, f32), String> {
        let shape = self.shape(&format!("{name}.frequency"))?;
        let scale = *self.scales.get(name).ok_or_else(|| format!("{}: no scale of {name}", self.dir.display()))?;
        match shape[..] {
            [items, waves] => Ok((items, waves, scale)),
            _ => Err(format!("{name}: the frequencies {shape:?}")),
        }
    }

    /// The numbers the camera's layers take: the camera's, the box's and the counts'.
    fn about_size(&self) -> Result<usize, String> {
        let mut size = 0;
        for (name, items) in [("camera_numbers", 11), ("box_numbers", 24), ("count_numbers", 3)] {
            let (n, waves, _) = self.numbers(name)?;
            if n != items {
                return Err(format!("{name}: {n} items where {items} are"));
            }
            size += n * (1 + 2 * waves);
        }
        if self.shape("camera.0.weight")? != [D, size] {
            return Err(format!("camera.0.weight takes {size} numbers"));
        }
        Ok(size)
    }

    /// The raw numbers of a triangle as the record's layers (`prefix` "") or the writer's ("note_") take them.
    fn raw_size(&self, prefix: &str) -> Result<usize, String> {
        let names = if prefix.is_empty() { ["corner_numbers", "place_numbers", "order_numbers"] } else { ["note_corners", "note_place", "note_order"] };
        let mut size = 0;
        for (name, items) in names.into_iter().zip([9, 1, 3]) {
            let (n, waves, _) = self.numbers(name)?;
            if n != items {
                return Err(format!("{name}: {n} items where {items} are"));
            }
            size += n * (1 + 2 * waves);
        }
        let layer = if prefix.is_empty() { "record.0.weight" } else { "note_record.0.weight" };
        if self.shape(layer)? != [D, size] {
            return Err(format!("{layer} takes {size} numbers"));
        }
        Ok(size)
    }
}

/// A camera of a query: the eye in display coordinates, the look and up directions (made an orthonormal frame in f64,
/// as the training data's are), the vertical angle in radians and the aspect: the 11 numbers of `view_camera`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReaderCamera(pub [f32; 11]);

impl ReaderCamera {
    pub fn looking(eye: [f32; 3], look: [f32; 3], up: [f32; 3], angle: f32, aspect: f32) -> ReaderCamera {
        let v = |a: [f32; 3]| a.map(|x| x as f64);
        let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let unit = |a: [f64; 3]| {
            let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-12);
            a.map(|x| x / l)
        };
        let look = unit(v(look));
        let right = unit(cross(look, v(up)));
        let up = cross(right, look);
        ReaderCamera([eye[0], eye[1], eye[2], look[0] as f32, look[1] as f32, look[2] as f32, up[0] as f32, up[1] as f32, up[2] as f32, angle, aspect])
    }

    /// A view's camera of the arrays (`view_camera`), as it is.
    pub fn of(c: &[f32]) -> ReaderCamera {
        let mut a = [0.0; 11];
        a.copy_from_slice(&c[..11]);
        ReaderCamera(a)
    }
}

/// The uniform of a query (`Params` of the shaders): the scene's counts, the cap of its reads in triangles, the slots
/// of read faces its buffers hold, the rows of a pass at most, the steps, the threshold of the list, and the raw numbers
/// of the camera's layers: the camera's 11 (the eye divided by the unit), the box's 24 corners divided by the unit and
/// the base-2 logarithms of the counts of triangles, faces and objects.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Params {
    t: u32,
    f: u32,
    o: u32,
    c: u32,
    budget: u32,
    slots: u32,
    tokens_most: u32,
    steps: u32,
    threshold: f32,
    pad: [u32; 3],
    about: [f32; 40],
}

/// The buffers of the shaders, a binding each, in the order of the layout (`COMMON`).
const BINDINGS: usize = 28;

const COMMON: &str = r#"
struct Params {
    t: u32, f: u32, o: u32, c: u32,
    budget: u32, slots: u32, tokens_most: u32, steps: u32,
    threshold: f32, pad0: u32, pad1: u32, pad2: u32,
    about: array<vec4<f32>, 10>,
}
@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read_write> W: array<f32>;
@group(0) @binding(2) var<storage, read_write> tri_face: array<u32>;
@group(0) @binding(3) var<storage, read_write> tri_object: array<u32>;
@group(0) @binding(4) var<storage, read_write> tri_scaled: array<f32>;
@group(0) @binding(5) var<storage, read_write> tri_place: array<f32>;
@group(0) @binding(6) var<storage, read_write> face_tris: array<u32>;
@group(0) @binding(7) var<storage, read_write> face_object: array<u32>;
@group(0) @binding(8) var<storage, read_write> note0: array<f32>;
@group(0) @binding(9) var<storage, read_write> pieces: array<f32>;
@group(0) @binding(10) var<storage, read_write> seq: array<f32>;
@group(0) @binding(11) var<storage, read_write> qkv: array<f32>;
@group(0) @binding(12) var<storage, read_write> att: array<f32>;
@group(0) @binding(13) var<storage, read_write> hid: array<f32>;
@group(0) @binding(14) var<storage, read_write> enc: array<f32>;
@group(0) @binding(15) var<storage, read_write> prio: array<f32>;
@group(0) @binding(16) var<storage, read_write> born: array<u32>;
@group(0) @binding(17) var<storage, read_write> flags: array<atomic<u32>>;
@group(0) @binding(18) var<storage, read_write> obj_req: array<atomic<u32>>;
@group(0) @binding(19) var<storage, read_write> face_slot: array<u32>;
@group(0) @binding(20) var<storage, read_write> slot_face: array<u32>;
@group(0) @binding(21) var<storage, read_write> face_new: array<atomic<u32>>;
@group(0) @binding(22) var<storage, read_write> new_list: array<u32>;
@group(0) @binding(23) var<storage, read_write> partial: array<vec2<u32>>;
@group(0) @binding(24) var<storage, read_write> hist: array<atomic<u32>>;
@group(0) @binding(25) var<storage, read_write> ctrl: array<atomic<u32>>;
@group(0) @binding(26) var<storage, read_write> listed: array<u32>;
@group(0) @binding(27) var<storage, read_write> face_logit: array<f32>;
@group(1) @binding(0) var<storage, read_write> args: array<u32>;

const ALIVE: u32 = 0u;
const REFUSED: u32 = 1u;
const SLOTS_N: u32 = 2u;
const READ_N: u32 = 3u;
const ROUND: u32 = 4u;
const LAST: u32 = 5u;
const COUNT_A: u32 = 6u;
const COUNT_B: u32 = 7u;
const MODE: u32 = 8u;
const TAKE: u32 = 9u;
const PREFIX: u32 = 10u;
const MASK: u32 = 11u;
const KEPT: u32 = 12u;
const NEW_FACES: u32 = 13u;
const NEW_SLOTS: u32 = 14u;
const TOKENS: u32 = 15u;
const READS: u32 = 16u;
const PART: u32 = 17u;
const ARG_ROWS16: u32 = 0u;
const ARG_ROWS8: u32 = 4u;
const ARG_ATTEND: u32 = 8u;
const ARG_NOTES: u32 = 12u;
const ARG_SLOTS: u32 = 16u;
const ARG_TRIS: u32 = 20u;
const ARG_TRIS8: u32 = 24u;
const ARG_FACES: u32 = 28u;
const ARG_SELECT: u32 = 32u;
const ARG_RADIX: u32 = 36u;
const ARG_RADIX_ONE: u32 = 40u;
const ARG_NEW: u32 = 44u;
const ARG_SCORE: u32 = 48u;
const ARG_OBJECTS: u32 = 52u;
const ARG_SELECT_ONE: u32 = 56u;
const ARG_GATHER: u32 = 60u;
const ARG_JOIN: u32 = 64u;
const ARG_SUMM16: u32 = 68u;
const ARG_SUMM8: u32 = 72u;
const ARG_SUMM_ATT: u32 = 76u;
const ARG_ONE: u32 = 80u;
const ARG_SUMM16_3: u32 = 84u;
const ARG_SUMM16_2: u32 = 88u;
const ARG_ROWS16_3: u32 = 92u;
const ARG_ROWS16_2: u32 = 96u;

fn blocks(n: u32, size: u32) -> u32 {
    return (n + size - 1u) / size;
}

fn set_args(at: u32, x: u32, y: u32) {
    args[at] = x;
    args[at + 1u] = y;
    args[at + 2u] = 1u;
}

// A dispatch of n workgroups in two dimensions: a dimension takes 65,535 at most.
fn set_wide(at: u32, n: u32) {
    if (n == 0u) {
        set_args(at, 0u, 1u);
    } else {
        set_args(at, min(n, 32768u), blocks(n, 32768u));
    }
}

fn sigmoid(x: f32) -> f32 {
    return 1.0 / (1.0 + exp(-x));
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

// The bits of a 128-bit number (four words, the lowest first, and a word of 0) from bit `at` up, 32 of them.
fn bits_at(w: ptr<function, array<u32, 5>>, at: u32) -> u32 {
    let i = at / 32u;
    let b = at % 32u;
    if (b == 0u) {
        return (*w)[i];
    }
    return ((*w)[i] >> b) | ((*w)[i + 1u] << (32u - b));
}

// The sine and cosine of a: within a quarter turn by the polynomials of Cephes' sinf and cosf; past it, a's quarter
// turns and what is left are taken from the product of a's mantissa and 96 bits of 2/π, in integers (`sincos` of
// reader.rs, its twin on the CPU).
fn sincos(a: f32) -> vec2<f32> {
    let x = abs(a);
    var r = x;
    var q = 0u;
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
        // a·2/π = w · 2^(s - 96): the binary point is at bit 96 - s.
        let point = u32(96 - s);
        let frac = bits_at(&w, point - 32u);
        let whole = bits_at(&w, point);
        q = whole + (frac >> 31u);
        r = f32(bitcast<i32>(frac)) * 3.6572952e-10;
    }
    let z = r * r;
    let sn = ((-1.9515295891e-4 * z + 8.3321608736e-3) * z - 1.6666654611e-1) * z * r + r;
    let cs = ((2.443315711809948e-5 * z - 1.388731625493765e-3) * z + 4.166664568298827e-2) * z * z - 0.5 * z + 1.0;
    var out: vec2<f32>;
    switch (q & 3u) {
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

// The item a number of a Numbers block of `count` items and `waves` waves is of: the scaled items, then the sines,
// then the cosines, a row of waves an item.
fn item_of(j: u32, count: u32, waves: u32) -> u32 {
    if (j < count) {
        return j;
    }
    var k = j - count;
    if (k >= count * waves) {
        k = k - count * waves;
    }
    return k / waves;
}

// The number j of a Numbers block whose item is x, with the frequencies at `freq`.
fn number_of(j: u32, x: f32, count: u32, waves: u32, freq: u32, scale: f32) -> f32 {
    if (j < count) {
        return x * scale;
    }
    var k = j - count;
    let cosine = k >= count * waves;
    if (cosine) {
        k = k - count * waves;
    }
    let sc = sincos(x * W[freq + k]);
    return select(sc.x, sc.y, cosine);
}
"#;

/// A triangle's raw numbers through a Numbers prefix ("" the record's, "note_" the writer's): its nine corners divided
/// by the unit, its place in the array (its index over the triangles) and its order numbers (index, face, object).
const RAW_WGSL: &str = r#"
fn raw_number(j: u32, t: u32) -> f32 {
    if (j < $CORNER_SIZE$) {
        let i = item_of(j, 9u, $CORNER_WAVES$);
        return number_of(j, tri_scaled[t * 9u + i], 9u, $CORNER_WAVES$, $CORNER_FREQ$, $CORNER_SCALE$);
    }
    let k = j - $CORNER_SIZE$;
    if (k < $PLACE_SIZE$) {
        return number_of(k, tri_place[t], 1u, $PLACE_WAVES$, $PLACE_FREQ$, $PLACE_SCALE$);
    }
    let m = k - $PLACE_SIZE$;
    let i = item_of(m, 3u, $ORDER_WAVES$);
    let x = select(select(f32(t), f32(tri_face[t]), i == 1u), f32(tri_object[t]), i == 2u);
    return number_of(m, x, 3u, $ORDER_WAVES$, $ORDER_FREQ$, $ORDER_SCALE$);
}
"#;

/// A LayerNorm of the R rows of `xs` (128 wide) in place (eps 1e-5), by the weight and bias at g and b: the sums in a
/// fixed order.
const NORM_WGSL: &str = r#"
fn norm_rows(g: u32, b: u32, lid: u32) {
    let tpr = 128u / $R$;
    let ept = 128u / tpr;
    let row = lid / tpr;
    let part = lid % tpr;
    var s = 0.0;
    for (var k = 0u; k < ept; k++) {
        s += xs[row * 128u + part * ept + k];
    }
    red[lid] = s;
    workgroupBarrier();
    var total = 0.0;
    for (var p = 0u; p < tpr; p++) {
        total += red[row * tpr + p];
    }
    let mean = total / 128.0;
    workgroupBarrier();
    var v = 0.0;
    for (var k = 0u; k < ept; k++) {
        let d = xs[row * 128u + part * ept + k] - mean;
        v += d * d;
    }
    red[lid] = v;
    workgroupBarrier();
    var vt = 0.0;
    for (var p = 0u; p < tpr; p++) {
        vt += red[row * tpr + p];
    }
    let inv = inverseSqrt(vt / 128.0 + 1e-5);
    for (var k = 0u; k < ept; k++) {
        let c = part * ept + k;
        let at = row * 128u + c;
        xs[at] = (xs[at] - mean) * inv * W[g + c] + W[b + c];
    }
    workgroupBarrier();
}
"#;

/// A LayerNorm of the R rows of a tile (`xt`: 128 inputs, input i of rows 4q..4q+3 at i * Q + q, Q = R / 4) in place
/// (eps 1e-5), by the weight and bias at g and b: a row's sums by a fixed number of threads in a fixed order, then
/// thread i normalizes input i of every row.
const TILE_NORM_WGSL: &str = r#"
var<workgroup> red: array<f32, 128>;
var<workgroup> stat: array<f32, 32>;

fn norm_tile(g: u32, b: u32, lid: u32) {
    let tpr = 128u / $R$;
    let ept = 128u / tpr;
    let row = lid / tpr;
    let part = lid % tpr;
    let k = row / 4u;
    let c = row % 4u;
    var s = 0.0;
    for (var e = 0u; e < ept; e++) {
        s += xt[(part * ept + e) * $Q$ + k][c];
    }
    red[lid] = s;
    workgroupBarrier();
    if (lid < $R$) {
        var t = 0.0;
        for (var p = 0u; p < tpr; p++) {
            t += red[lid * tpr + p];
        }
        stat[lid] = t / 128.0;
    }
    workgroupBarrier();
    let mean = stat[row];
    var v = 0.0;
    for (var e = 0u; e < ept; e++) {
        let d = xt[(part * ept + e) * $Q$ + k][c] - mean;
        v += d * d;
    }
    red[lid] = v;
    workgroupBarrier();
    if (lid < $R$) {
        var t = 0.0;
        for (var p = 0u; p < tpr; p++) {
            t += red[lid * tpr + p];
        }
        stat[16u + lid] = inverseSqrt(t / 128.0 + 1e-5);
    }
    workgroupBarrier();
    let gw = W[g + lid];
    let gb = W[b + lid];
    for (var q = 0u; q < $Q$; q++) {
        let m = vec4<f32>(stat[4u * q], stat[4u * q + 1u], stat[4u * q + 2u], stat[4u * q + 3u]);
        let iv = vec4<f32>(stat[16u + 4u * q], stat[17u + 4u * q], stat[18u + 4u * q], stat[19u + 4u * q]);
        xt[lid * $Q$ + q] = (xt[lid * $Q$ + q] - m) * iv * gw + gb;
    }
    workgroupBarrier();
}
"#;

/// The camera's vector (and the query's control words): the camera's, the box's and the counts' numbers through the
/// camera's two layers, the first row of the pass.
const START_WGSL: &str = r#"
var<workgroup> ab: array<f32, $ABOUT_PAD$>;
var<workgroup> hs: array<f32, 128>;

fn about_at(i: u32) -> f32 {
    return P.about[i / 4u][i % 4u];
}

fn about_number(j: u32) -> f32 {
    if (j < $CAM_SIZE$) {
        return number_of(j, about_at(item_of(j, 11u, $CAM_WAVES$)), 11u, $CAM_WAVES$, $camera_numbers_frequency$, $CAM_SCALE$);
    }
    let k = j - $CAM_SIZE$;
    if (k < $BOX_SIZE$) {
        return number_of(k, about_at(11u + item_of(k, 24u, $BOX_WAVES$)), 24u, $BOX_WAVES$, $box_numbers_frequency$, $BOX_SCALE$);
    }
    let m = k - $BOX_SIZE$;
    return number_of(m, about_at(35u + item_of(m, 3u, $COUNT_WAVES$)), 3u, $COUNT_WAVES$, $count_numbers_frequency$, $COUNT_SCALE$);
}

@compute @workgroup_size(128)
fn main(@builtin(local_invocation_index) lid: u32) {
    if (lid == 0u) {
        for (var k = 0u; k < 32u; k++) {
            atomicStore(&ctrl[k], 0u);
        }
        atomicStore(&ctrl[ALIVE], 1u);
    }
    for (var j = lid; j < $ABOUT$; j += 128u) {
        ab[j] = about_number(j);
    }
    workgroupBarrier();
    $P_FIRST$
    hs[lid] = max(a, 0.0);
    workgroupBarrier();
    $P_SECOND$
    seq[lid] = b;
}
"#;

/// The note's vectors as the query starts: the rows after the camera's.
const COPY_NOTES_WGSL: &str = r#"
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = gid.y * 8388608u + gid.x;
    if (k < P.c * 128u) {
        seq[128u + k] = note0[k];
    }
}
"#;

/// A round begins: if the query is alive and its rows fit, the sizes of the round's dispatches and the round's vector
/// added to the camera's; else every dispatch of the round sized to nothing.
const BEGIN_WGSL: &str = r#"
var<workgroup> go: u32;
var<workgroup> r_wg: u32;

@compute @workgroup_size(128)
fn main(@builtin(local_invocation_index) lid: u32) {
    if (lid == 0u) {
        var a = atomicLoad(&ctrl[ALIVE]);
        let r = atomicLoad(&ctrl[ROUND]);
        let slots = atomicLoad(&ctrl[SLOTS_N]);
        let n = 1u + P.c + slots;
        if (a == 1u && n > P.tokens_most) {
            atomicStore(&ctrl[REFUSED], n);
            atomicStore(&ctrl[ALIVE], 0u);
            a = 0u;
        }
        atomicStore(&ctrl[TOKENS], a * n);
        if (a == 1u) {
            atomicStore(&ctrl[LAST], r);
        }
        set_args(ARG_ROWS16, a * blocks(n, 16u), 1u);
        set_args(ARG_ROWS8, a * blocks(n, 8u), 1u);
        set_args(ARG_ATTEND, a * blocks(n, 64u), 4u);
        set_args(ARG_NOTES, a * blocks(P.c, 8u), 1u);
        set_args(ARG_SLOTS, a * blocks(slots, 8u), 1u);
        set_args(ARG_TRIS, a * blocks(P.t, 256u), 1u);
        set_wide(ARG_TRIS8, a * blocks(P.t, 8u));
        set_args(ARG_FACES, a * blocks(P.f, 256u), 1u);
        set_args(ARG_OBJECTS, a * blocks(P.o + 1u, 256u), 1u);
        set_args(ARG_SELECT, 0u, 1u);
        set_args(ARG_SELECT_ONE, 0u, 1u);
        set_args(ARG_RADIX, 0u, 1u);
        set_args(ARG_RADIX_ONE, 0u, 1u);
        set_wide(ARG_NEW, 0u);
        set_args(ARG_GATHER, a * blocks(n, 256u), 4u * $MG$);
        set_args(ARG_JOIN, a * blocks(4u * $M$, 256u), 1u);
        set_args(ARG_SUMM16, a * $M$ / 16u, 1u);
        set_args(ARG_SUMM8, a * $M$ / 8u, 1u);
        set_args(ARG_SUMM_ATT, a * $MG$, 4u);
        set_args(ARG_ONE, a, 1u);
        set_args(ARG_SUMM16_3, a * $M$ / 16u, 3u);
        set_args(ARG_SUMM16_2, a * $M$ / 16u, 2u);
        set_args(ARG_ROWS16_3, a * blocks(n, 16u), 3u);
        set_args(ARG_ROWS16_2, a * blocks(n, 16u), 2u);
        go = a;
        r_wg = r;
    }
    let a = workgroupUniformLoad(&go);
    let r = workgroupUniformLoad(&r_wg);
    if (a == 1u) {
        seq[lid] = seq[lid] + W[$round$ + r * 128u + lid];
    }
}
"#;

/// A layer's queries, keys and values: 16 rows a workgroup, normed (norm1), through the input projection.
const QKV_WGSL: &str = r#"
var<workgroup> xt: array<vec4<f32>, 512>;

fn fetch(row: u32, n: u32, i: u32) -> f32 {
    return select(0.0, seq[min(row, n - 1u) * 128u + i], row < n);
}

fn put(r: u32, n: u32, o: u32, v: vec4<f32>) {
    if (r < n) { qkv[r * 384u + o] = v.x; }
    if (r + 1u < n) { qkv[(r + 1u) * 384u + o] = v.y; }
    if (r + 2u < n) { qkv[(r + 2u) * 384u + o] = v.z; }
    if (r + 3u < n) { qkv[(r + 3u) * 384u + o] = v.w; }
}

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let n = atomicLoad(&ctrl[TOKENS]);
    let r0 = wg.x * 16u;
    for (var q = 0u; q < 4u; q++) {
        let r = r0 + 4u * q;
        xt[lid * 4u + q] = vec4<f32>(fetch(r, n, lid), fetch(r + 1u, n, lid), fetch(r + 2u, n, lid), fetch(r + 3u, n, lid));
    }
    workgroupBarrier();
    norm_tile($L_norm1_weight$, $L_norm1_bias$, lid);
    for (var part = 0u; part < 3u; part++) {
        let o = part * 128u + lid;
        $P$
        put(r0, n, o, a0);
        put(r0 + 4u, n, o, a1);
        put(r0 + 8u, n, o, a2);
        put(r0 + 12u, n, o, a3);
    }
}
"#;

/// A layer's attention: a workgroup 64 rows of a head, a thread a row; the keys and values in tiles of 32, the
/// softmax online. A dispatch may be a part of it (K124): its workgroups then start at the control block's `PART`,
/// and each row's sums are the same whichever dispatch takes it. The keys are the rows' own (`NK` n, `KEY` qkv) in
/// the full form; in the summary form (T3.4s) the rows' keys are the summaries' and the camera's (`NK` m or m + 1,
/// `KEY` their place in the hidden buffer), and the summaries' own attention runs on that buffer.
const ATTEND_WGSL: &str = r#"
var<workgroup> kt: array<vec4<f32>, 256>;
var<workgroup> vt: array<vec4<f32>, 256>;
var<workgroup> n_wg: u32;
var<workgroup> part_wg: u32;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    if (lid == 0u) {
        n_wg = atomicLoad(&ctrl[TOKENS]);
        part_wg = atomicLoad(&ctrl[PART]);
    }
    let n = workgroupUniformLoad(&n_wg);
    let nk = $NK$;
    let h = wg.y;
    let i = (wg.x + workgroupUniformLoad(&part_wg)) * 64u + lid;
    let base = min(i, n - 1u) * 384u + h * 32u;
    $Q_LOAD$
    var m = -3.0e38;
    var l = 0.0;
    for (var j0 = 0u; j0 < nk; j0 += 32u) {
        workgroupBarrier();
        for (var e = lid; e < 256u; e += 64u) {
            let at = min(j0 + e / 8u, nk - 1u) * 384u + h * 32u + (e % 8u) * 4u;
            kt[e] = vec4<f32>($KEY$at + 128u], $KEY$at + 129u], $KEY$at + 130u], $KEY$at + 131u]);
            vt[e] = vec4<f32>($KEY$at + 256u], $KEY$at + 257u], $KEY$at + 258u], $KEY$at + 259u]);
        }
        workgroupBarrier();
        $TILE$
    }
    if (i < n) {
        $O_STORE$
    }
}
"#;

/// The summary form (T3.4s), the summaries look at the rows, first: of a chunk of 256 rows and a head, a thread a
/// summary: its query (the layer's own, written when the model is loaded, scaled) against the chunk's keys, the
/// softmax online; the chunk's largest score, its sum and its output, unnormalized, written to the hidden buffer by
/// chunk, head and summary (`SP`).
const GATHER_WGSL: &str = r#"
var<workgroup> kt: array<vec4<f32>, 256>;
var<workgroup> vt: array<vec4<f32>, 256>;
var<workgroup> n_wg: u32;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    if (lid == 0u) {
        n_wg = atomicLoad(&ctrl[TOKENS]);
    }
    let n = workgroupUniformLoad(&n_wg);
    let c = wg.x;
    let h = wg.y % 4u;
    let s = (wg.y / 4u) * 64u + lid;
    let nk = min(n, (c + 1u) * 256u);
    let base = $L_gather_query$ + s * 128u + h * 32u;
    $Q_LOAD$
    var m = -3.0e38;
    var l = 0.0;
    for (var j0 = c * 256u; j0 < nk; j0 += 32u) {
        workgroupBarrier();
        for (var e = lid; e < 256u; e += 64u) {
            let at = min(j0 + e / 8u, nk - 1u) * 384u + h * 32u + (e % 8u) * 4u;
            kt[e] = vec4<f32>(qkv[at + 128u], qkv[at + 129u], qkv[at + 130u], qkv[at + 131u]);
            vt[e] = vec4<f32>(qkv[at + 256u], qkv[at + 257u], qkv[at + 258u], qkv[at + 259u]);
        }
        workgroupBarrier();
        $TILE$
    }
    let at = $SP$ + ((c * 4u + h) * $M$ + s) * 34u;
    hid[at] = m;
    hid[at + 1u] = l;
    $O_PART$
}
"#;

/// The summaries look at the rows, second: a thread a summary and a head: the chunks' parts joined in their order,
/// each scaled to the largest score; the output written as the summaries' attention (`SA`), and the summary's own
/// vector (the layer's learned one) set as its state (`SX`).
const JOIN_WGSL: &str = r#"
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let s = gid.x / 4u;
    let h = gid.x % 4u;
    if (s >= $M$) {
        return;
    }
    let chunks = blocks(atomicLoad(&ctrl[TOKENS]), 256u);
    var top = -3.0e38;
    for (var c = 0u; c < chunks; c++) {
        top = max(top, hid[$SP$ + ((c * 4u + h) * $M$ + s) * 34u]);
    }
    var l = 0.0;
    var o: array<f32, 32>;
    for (var c = 0u; c < chunks; c++) {
        let at = $SP$ + ((c * 4u + h) * $M$ + s) * 34u;
        let w = exp(hid[at] - top);
        l = l + hid[at + 1u] * w;
        for (var f = 0u; f < 32u; f++) {
            o[f] = o[f] + hid[at + 2u + f] * w;
        }
    }
    for (var f = 0u; f < 32u; f++) {
        let k = s * 128u + h * 32u + f;
        hid[$SA$ + k] = o[f] / l;
        hid[$SX$ + k] = W[$L_summary$ + k];
    }
}
"#;

/// The camera's row as a key of the rows' attention (T3.4s): normed (norm1), through the self-attention's key and
/// value projections, after the summaries' keys.
const CAMERA_KV_WGSL: &str = r#"
var<workgroup> xs: array<f32, 128>;
var<workgroup> red: array<f32, 128>;

@compute @workgroup_size(128)
fn main(@builtin(local_invocation_index) lid: u32) {
    xs[lid] = seq[lid];
    workgroupBarrier();
    norm_rows($L_norm1_weight$, $L_norm1_bias$, lid);
    let w = $L_self_attn_in_proj_weight_T$ + 128u + lid;
    var ak = W[$L_self_attn_in_proj_bias$ + 128u + lid];
    var av = W[$L_self_attn_in_proj_bias$ + 256u + lid];
    for (var i = 0u; i < 128u; i += 4u) {
        let k0 = W[w + i * 384u];
        let k1 = W[w + (i + 1u) * 384u];
        let k2 = W[w + (i + 2u) * 384u];
        let k3 = W[w + (i + 3u) * 384u];
        let v0 = W[w + i * 384u + 128u];
        let v1 = W[w + (i + 1u) * 384u + 128u];
        let v2 = W[w + (i + 2u) * 384u + 128u];
        let v3 = W[w + (i + 3u) * 384u + 128u];
        ak = ak + k0 * xs[i] + k1 * xs[i + 1u] + k2 * xs[i + 2u] + k3 * xs[i + 3u];
        av = av + v0 * xs[i] + v1 * xs[i + 1u] + v2 * xs[i + 2u] + v3 * xs[i + 3u];
    }
    hid[$SQ$ + $M$ * 384u + 128u + lid] = ak;
    hid[$SQ$ + $M$ * 384u + 256u + lid] = av;
}
"#;

/// A layer's output projection added to its rows: 16 rows a workgroup.
const OUT_WGSL: &str = r#"
var<workgroup> xt: array<vec4<f32>, 512>;

fn fetch(row: u32, n: u32, i: u32) -> f32 {
    return select(0.0, att[min(row, n - 1u) * 128u + i], row < n);
}

fn add(r: u32, n: u32, o: u32, v: vec4<f32>) {
    if (r < n) { seq[r * 128u + o] = seq[r * 128u + o] + v.x; }
    if (r + 1u < n) { seq[(r + 1u) * 128u + o] = seq[(r + 1u) * 128u + o] + v.y; }
    if (r + 2u < n) { seq[(r + 2u) * 128u + o] = seq[(r + 2u) * 128u + o] + v.z; }
    if (r + 3u < n) { seq[(r + 3u) * 128u + o] = seq[(r + 3u) * 128u + o] + v.w; }
}

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let n = atomicLoad(&ctrl[TOKENS]);
    let r0 = wg.x * 16u;
    for (var q = 0u; q < 4u; q++) {
        let r = r0 + 4u * q;
        xt[lid * 4u + q] = vec4<f32>(fetch(r, n, lid), fetch(r + 1u, n, lid), fetch(r + 2u, n, lid), fetch(r + 3u, n, lid));
    }
    workgroupBarrier();
    $P$
    add(r0, n, lid, a0);
    add(r0 + 4u, n, lid, a1);
    add(r0 + 8u, n, lid, a2);
    add(r0 + 12u, n, lid, a3);
}
"#;

/// A layer's feed-forward part, first half: 16 rows a workgroup, normed (norm2), through linear1 and the ReLU.
const FF1_WGSL: &str = r#"
var<workgroup> xt: array<vec4<f32>, 512>;

fn fetch(row: u32, n: u32, i: u32) -> f32 {
    return select(0.0, seq[min(row, n - 1u) * 128u + i], row < n);
}

fn put(r: u32, n: u32, o: u32, v: vec4<f32>) {
    let u = max(v, vec4<f32>(0.0));
    if (r < n) { hid[r * 256u + o] = u.x; }
    if (r + 1u < n) { hid[(r + 1u) * 256u + o] = u.y; }
    if (r + 2u < n) { hid[(r + 2u) * 256u + o] = u.z; }
    if (r + 3u < n) { hid[(r + 3u) * 256u + o] = u.w; }
}

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let n = atomicLoad(&ctrl[TOKENS]);
    let r0 = wg.x * 16u;
    for (var q = 0u; q < 4u; q++) {
        let r = r0 + 4u * q;
        xt[lid * 4u + q] = vec4<f32>(fetch(r, n, lid), fetch(r + 1u, n, lid), fetch(r + 2u, n, lid), fetch(r + 3u, n, lid));
    }
    workgroupBarrier();
    norm_tile($L_norm2_weight$, $L_norm2_bias$, lid);
    for (var part = 0u; part < 2u; part++) {
        let o = part * 128u + lid;
        $P$
        put(r0, n, o, a0);
        put(r0 + 4u, n, o, a1);
        put(r0 + 8u, n, o, a2);
        put(r0 + 12u, n, o, a3);
    }
}
"#;

/// A layer's feed-forward part, second half: 8 rows a workgroup, linear2 added to the rows.
const FF2_WGSL: &str = r#"
var<workgroup> xt: array<vec4<f32>, 512>;

fn fetch(row: u32, n: u32, i: u32) -> f32 {
    return select(0.0, hid[min(row, n - 1u) * 256u + i], row < n);
}

fn add(r: u32, n: u32, o: u32, v: vec4<f32>) {
    if (r < n) { seq[r * 128u + o] = seq[r * 128u + o] + v.x; }
    if (r + 1u < n) { seq[(r + 1u) * 128u + o] = seq[(r + 1u) * 128u + o] + v.y; }
    if (r + 2u < n) { seq[(r + 2u) * 128u + o] = seq[(r + 2u) * 128u + o] + v.z; }
    if (r + 3u < n) { seq[(r + 3u) * 128u + o] = seq[(r + 3u) * 128u + o] + v.w; }
}

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let n = atomicLoad(&ctrl[TOKENS]);
    let r0 = wg.x * 8u;
    for (var half = 0u; half < 2u; half++) {
        let i = half * 128u + lid;
        for (var q = 0u; q < 2u; q++) {
            let r = r0 + 4u * q;
            xt[i * 2u + q] = vec4<f32>(fetch(r, n, i), fetch(r + 1u, n, i), fetch(r + 2u, n, i), fetch(r + 3u, n, i));
        }
    }
    workgroupBarrier();
    $P$
    add(r0, n, lid, a0);
    add(r0 + 4u, n, lid, a1);
}
"#;

/// A head of 8 rows (`head`: a LayerNorm, a layer of 128 and its ReLU, a layer of K outputs): `outs` holds a row's
/// K outputs in a row.
const HEAD8_WGSL: &str = r#"
var<workgroup> xt: array<vec4<f32>, 256>;
var<workgroup> hs: array<vec4<f32>, 256>;
var<workgroup> outs: array<f32, 128>;

fn head8(lid: u32) {
    norm_tile($H_0_weight$, $H_0_bias$, lid);
    $P$
    hs[lid * 2u] = max(a0, vec4<f32>(0.0));
    hs[lid * 2u + 1u] = max(a1, vec4<f32>(0.0));
    workgroupBarrier();
    for (var t = lid; t < 8u * $K$; t += 128u) {
        let row = t / $K$;
        let j = t % $K$;
        let q = row / 4u;
        let c = row % 4u;
        var v = W[$H_3_bias$ + j];
        for (var i = 0u; i < 128u; i += 4u) {
            let w0 = W[$H_3_weight$ + j * 128u + i];
            let w1 = W[$H_3_weight$ + j * 128u + i + 1u];
            let w2 = W[$H_3_weight$ + j * 128u + i + 2u];
            let w3 = W[$H_3_weight$ + j * 128u + i + 3u];
            v = v + w0 * hs[i * 2u + q][c] + w1 * hs[(i + 1u) * 2u + q][c] + w2 * hs[(i + 2u) * 2u + q][c] + w3 * hs[(i + 3u) * 2u + q][c];
        }
        outs[t] = v;
    }
    workgroupBarrier();
}
"#;

/// The decision to stop, after the round's pass from the second round on: the camera's vector through the stop head;
/// a positive logit ends the query, and the rest of the round's dispatches are sized to nothing.
const STOP_WGSL: &str = r#"
var<workgroup> xs: array<f32, 128>;
var<workgroup> hs: array<f32, 128>;
var<workgroup> red: array<f32, 128>;
var<workgroup> go: u32;

@compute @workgroup_size(128)
fn main(@builtin(local_invocation_index) lid: u32) {
    if (lid == 0u) {
        go = atomicLoad(&ctrl[ALIVE]);
    }
    if (workgroupUniformLoad(&go) == 0u) {
        return;
    }
    xs[lid] = seq[lid];
    workgroupBarrier();
    norm_rows($stop_0_weight$, $stop_0_bias$, lid);
    var acc = W[$stop_1_bias$ + lid];
    for (var i = 0u; i < 128u; i++) {
        acc += W[$stop_1_weight_T$ + i * 128u + lid] * xs[i];
    }
    hs[lid] = max(acc, 0.0);
    workgroupBarrier();
    if (lid == 0u) {
        var v = W[$stop_3_bias$];
        for (var i = 0u; i < 128u; i++) {
            v += W[$stop_3_weight$ + i] * hs[i];
        }
        if (v > 0.0) {
            atomicStore(&ctrl[ALIVE], 0u);
            set_args(ARG_NOTES, 0u, 1u);
            set_args(ARG_SLOTS, 0u, 1u);
            set_args(ARG_TRIS, 0u, 1u);
            set_wide(ARG_TRIS8, 0u);
            set_args(ARG_FACES, 0u, 1u);
            set_args(ARG_OBJECTS, 0u, 1u);
        }
    }
}
"#;

/// The note's requests: each vector of the note (8 a workgroup) through the ask head, a logit for each triangle of its
/// run; an unread triangle with a positive logit is asked for, with its chance (the order past the cap).
const ASK_WGSL: &str = r#"
fn fetch(c: u32, i: u32) -> f32 {
    return seq[(1u + min(c, P.c - 1u)) * 128u + i];
}

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let c0 = wg.x * 8u;
    for (var q = 0u; q < 2u; q++) {
        let c = c0 + 4u * q;
        xt[lid * 2u + q] = vec4<f32>(fetch(c, lid), fetch(c + 1u, lid), fetch(c + 2u, lid), fetch(c + 3u, lid));
    }
    workgroupBarrier();
    head8(lid);
    let c = c0 + lid / 16u;
    let t = c * 16u + lid % 16u;
    if (c < P.c && t < P.t && born[t] == 0u && outs[lid] > 0.0) {
        atomicOr(&flags[t], 1u);
        prio[t] = sigmoid(outs[lid]);
    }
}
"#;

/// The read faces' requests: each face read (8 a workgroup) through the follow head; the likeliest of its seven
/// requests (the first of equal ones): nothing, the rest of its face, the triangles after or before it in the array,
/// the rest of its object.
const FOLLOW_WGSL: &str = r#"
fn fetch(s: u32, n: u32, i: u32) -> f32 {
    return seq[(1u + P.c + min(min(s, n - 1u), P.slots - 1u)) * 128u + i];
}

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let n = atomicLoad(&ctrl[SLOTS_N]);
    let s0 = wg.x * 8u;
    for (var q = 0u; q < 2u; q++) {
        let s = s0 + 4u * q;
        xt[lid * 2u + q] = vec4<f32>(fetch(s, n, lid), fetch(s + 1u, n, lid), fetch(s + 2u, n, lid), fetch(s + 3u, n, lid));
    }
    workgroupBarrier();
    head8(lid);
    let s = s0 + lid;
    if (lid < 8u && s < n && s < P.slots) {
        var c = 0u;
        var best = outs[lid * 7u];
        for (var j = 1u; j < 7u; j++) {
            if (outs[lid * 7u + j] > best) {
                best = outs[lid * 7u + j];
                c = j;
            }
        }
        let f = slot_face[s];
        let start = i32(face_tris[f]);
        let end = i32(face_tris[f + 1u]);
        var lo = 0;
        var hi = 0;
        if (c == 1u) { lo = start; hi = end; }
        if (c == 2u) { lo = end; hi = end + $NEAR0$; }
        if (c == 3u) { lo = end; hi = end + $NEAR1$; }
        if (c == 4u) { lo = start - $NEAR0$; hi = start; }
        if (c == 5u) { lo = start - $NEAR1$; hi = start; }
        hi = min(max(hi, 0), i32(P.t));
        lo = min(max(lo, 0), hi);
        for (var t = u32(lo); t < u32(hi); t++) {
            atomicOr(&flags[t], 2u);
        }
        if (c == 6u) {
            atomicStore(&obj_req[face_object[f]], 1u);
        }
    }
}
"#;

/// What each unread triangle is in the round: asked for by a read face or of an object asked for (1), by the note
/// alone (2), or not (0); their counts.
const MARK_WGSL: &str = r#"
var<workgroup> ca: atomic<u32>;
var<workgroup> cb: atomic<u32>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    if (lid == 0u) {
        atomicStore(&ca, 0u);
        atomicStore(&cb, 0u);
    }
    workgroupBarrier();
    let t = gid.x;
    if (t < P.t) {
        let fl = atomicLoad(&flags[t]);
        var kind = 0u;
        if (born[t] == 0u) {
            if ((fl & 2u) != 0u || atomicLoad(&obj_req[tri_object[t]]) != 0u) {
                kind = 1u;
                atomicAdd(&ca, 1u);
            } else if ((fl & 1u) != 0u) {
                kind = 2u;
                atomicAdd(&cb, 1u);
            }
        }
        atomicStore(&flags[t], kind);
    }
    workgroupBarrier();
    if (lid == 0u) {
        atomicAdd(&ctrl[COUNT_A], atomicLoad(&ca));
        atomicAdd(&ctrl[COUNT_B], atomicLoad(&cb));
    }
}
"#;

/// The objects asked for are forgotten once the round's triangles are marked.
const CLEAR_OBJECTS_WGSL: &str = r#"
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x <= P.o) {
        atomicStore(&obj_req[gid.x], 0u);
    }
}
"#;

/// The cap: if the triangles asked for pass what the query may still read, the model's own order decides. What the
/// read faces asked for comes first, in the array's order (mode 1 when they alone fill it); then the note's requests
/// from the likeliest down, equal ones in the array's order (mode 2: the chance at the edge is found by a radix select).
const PLAN_WGSL: &str = r#"
@compute @workgroup_size(1)
fn main() {
    if (atomicLoad(&ctrl[ALIVE]) == 0u) {
        return;
    }
    let read = atomicLoad(&ctrl[READ_N]);
    let remain = select(0u, P.budget - read, P.budget > read);
    let a = atomicLoad(&ctrl[COUNT_A]);
    let b = atomicLoad(&ctrl[COUNT_B]);
    var mode = 0u;
    var take = 0u;
    if (a + b > remain) {
        if (a >= remain) {
            mode = 1u;
            take = remain;
        } else {
            mode = 2u;
            take = remain - a;
        }
    }
    atomicStore(&ctrl[MODE], mode);
    atomicStore(&ctrl[TAKE], take);
    atomicStore(&ctrl[PREFIX], 0u);
    atomicStore(&ctrl[MASK], 0u);
    let tb = blocks(P.t, 256u);
    set_args(ARG_SELECT, select(0u, tb, mode != 0u), 1u);
    set_args(ARG_SELECT_ONE, select(0u, 1u, mode != 0u), 1u);
    set_args(ARG_RADIX, select(0u, tb, mode == 2u), 1u);
    set_args(ARG_RADIX_ONE, select(0u, 1u, mode == 2u), 1u);
}
"#;

/// A pass of the radix select: the histogram of a byte of the chances of the note's requests that share the bytes
/// found so far.
const HIST_WGSL: &str = r#"
var<workgroup> lh: array<atomic<u32>, 256>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    atomicStore(&lh[lid], 0u);
    workgroupBarrier();
    let t = gid.x;
    let prefix = atomicLoad(&ctrl[PREFIX]);
    let mask = atomicLoad(&ctrl[MASK]);
    if (t < P.t && atomicLoad(&flags[t]) == 2u) {
        let key = bitcast<u32>(prio[t]);
        if ((key & mask) == prefix) {
            atomicAdd(&lh[(key >> $SHIFT$) & 255u], 1u);
        }
    }
    workgroupBarrier();
    let c = atomicLoad(&lh[lid]);
    if (c != 0u) {
        atomicAdd(&hist[lid], c);
    }
}
"#;

/// The byte of the chance at the edge, from the histogram: from the highest down to where the requests to take are
/// reached; the histogram is cleared.
const PICK_WGSL: &str = r#"
@compute @workgroup_size(1)
fn main() {
    var take = atomicLoad(&ctrl[TAKE]);
    var acc = 0u;
    var digit = 0u;
    for (var b = 0u; b < 256u; b++) {
        let d = 255u - b;
        let c = atomicLoad(&hist[d]);
        if (acc + c >= take) {
            digit = d;
            take = take - acc;
            break;
        }
        acc += c;
    }
    atomicStore(&ctrl[TAKE], take);
    atomicStore(&ctrl[PREFIX], atomicLoad(&ctrl[PREFIX]) | (digit << $SHIFT$));
    atomicStore(&ctrl[MASK], atomicLoad(&ctrl[MASK]) | (255u << $SHIFT$));
    for (var b = 0u; b < 256u; b++) {
        atomicStore(&hist[b], 0u);
    }
}
"#;

/// The scans: the items of a workgroup of 256 that meet a predicate (two counts at once, `pred`), their sums by
/// workgroup (`partial`), the exclusive prefix of the sums, and each item's rank among those before it.
const SCAN_SUM_WGSL: &str = r#"
var<workgroup> sh: array<vec2<u32>, 256>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wg: vec3<u32>) {
    sh[lid] = pred(gid.x);
    workgroupBarrier();
    for (var stride = 128u; stride > 0u; stride = stride / 2u) {
        if (lid < stride) {
            sh[lid] = sh[lid] + sh[lid + stride];
        }
        workgroupBarrier();
    }
    if (lid == 0u) {
        partial[wg.x] = sh[0];
    }
}
"#;

const SCAN_TOP_WGSL: &str = r#"
var<workgroup> sh: array<vec2<u32>, 256>;
var<workgroup> go: u32;

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_index) lid: u32) {
    if (lid == 0u) {
        go = $GO$;
    }
    if (workgroupUniformLoad(&go) == 0u) {
        return;
    }
    let nb = blocks($ITEMS$, 256u);
    var carry = vec2<u32>(0u);
    for (var base = 0u; base < nb; base += 256u) {
        let i = base + lid;
        let v = select(vec2<u32>(0u), partial[min(i, nb - 1u)], i < nb);
        sh[lid] = v;
        workgroupBarrier();
        for (var off = 1u; off < 256u; off = off * 2u) {
            let add = select(vec2<u32>(0u), sh[select(0u, lid - off, lid >= off)], lid >= off);
            workgroupBarrier();
            sh[lid] = sh[lid] + add;
            workgroupBarrier();
        }
        if (i < nb) {
            partial[i] = carry + sh[lid] - v;
        }
        carry = carry + sh[255];
        workgroupBarrier();
    }
    if (lid == 0u) {
        $AFTER$
    }
}
"#;

/// An item's rank among the items before it that meet the predicate: within its workgroup, plus the workgroups before.
const RANK_WGSL: &str = r#"
var<workgroup> sh: array<vec2<u32>, 256>;

fn rank_of(lid: u32, v: vec2<u32>) -> vec2<u32> {
    sh[lid] = v;
    workgroupBarrier();
    for (var off = 1u; off < 256u; off = off * 2u) {
        let add = select(vec2<u32>(0u), sh[select(0u, lid - off, lid >= off)], lid >= off);
        workgroupBarrier();
        sh[lid] = sh[lid] + add;
        workgroupBarrier();
    }
    return sh[lid] - v;
}
"#;

/// The selection's predicate: mode 1 the triangles a read face asked for; mode 2 the note's requests whose chance is
/// the edge's.
const SELECT_PRED_WGSL: &str = r#"
fn pred(t: u32) -> vec2<u32> {
    if (t >= P.t) {
        return vec2<u32>(0u);
    }
    let mode = atomicLoad(&ctrl[MODE]);
    let kind = atomicLoad(&flags[t]);
    let hit = (mode == 1u && kind == 1u) || (mode == 2u && kind == 2u && bitcast<u32>(prio[t]) == atomicLoad(&ctrl[PREFIX]));
    return vec2<u32>(select(0u, 1u, hit), 0u);
}
"#;

/// The faces' predicate: a face of which the round read a triangle, and of those the faces read for the first time.
const FACE_PRED_WGSL: &str = r#"
fn pred(f: u32) -> vec2<u32> {
    if (f >= P.f) {
        return vec2<u32>(0u);
    }
    let fresh = atomicLoad(&face_new[f]) != 0u;
    return vec2<u32>(select(0u, 1u, fresh), select(0u, 1u, fresh && face_slot[f] == 0u));
}
"#;

/// The round's reads: each triangle asked for is read unless the cap keeps it out (`PLAN_WGSL`); its face is marked.
const APPLY_WGSL: &str = r#"
var<workgroup> kept_wg: atomic<u32>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wg: vec3<u32>) {
    if (lid == 0u) {
        atomicStore(&kept_wg, 0u);
    }
    let t = gid.x;
    let mode = atomicLoad(&ctrl[MODE]);
    let take = atomicLoad(&ctrl[TAKE]);
    let edge = atomicLoad(&ctrl[PREFIX]);
    let r = atomicLoad(&ctrl[ROUND]);
    var kind = 0u;
    var key = 0u;
    if (t < P.t) {
        kind = atomicLoad(&flags[t]);
        key = bitcast<u32>(prio[t]);
    }
    let hit = (mode == 1u && kind == 1u) || (mode == 2u && kind == 2u && key == edge);
    var rank = rank_of(lid, vec2<u32>(select(0u, 1u, hit), 0u)).x;
    if (mode != 0u) {
        rank = rank + partial[wg.x].x;
    }
    var keep = false;
    if (mode == 0u) {
        keep = kind != 0u;
    } else if (mode == 1u) {
        keep = kind == 1u && rank < take;
    } else {
        keep = kind == 1u || (kind == 2u && (key > edge || (key == edge && rank < take)));
    }
    if (t < P.t) {
        if (keep) {
            born[t] = r + 1u;
            atomicStore(&face_new[tri_face[t]], 1u);
            atomicAdd(&kept_wg, 1u);
        }
        atomicStore(&flags[t], 0u);
    }
    workgroupBarrier();
    if (lid == 0u) {
        atomicAdd(&ctrl[KEPT], atomicLoad(&kept_wg));
    }
}
"#;

/// The records of the round's reads: 8 triangles a workgroup, their raw numbers through the record's two layers.
const ENCODE_WGSL: &str = r#"
var<workgroup> xt: array<vec4<f32>, $RAW2$>;
var<workgroup> hs: array<vec4<f32>, 256>;
var<workgroup> any_wg: u32;

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let t0 = (wg.y * 32768u + wg.x) * 8u;
    let r = atomicLoad(&ctrl[ROUND]);
    if (lid == 0u) {
        var any = 0u;
        for (var k = 0u; k < 8u; k++) {
            let t = t0 + k;
            if (t < P.t && born[t] == r + 1u) {
                any = 1u;
            }
        }
        any_wg = any;
    }
    if (workgroupUniformLoad(&any_wg) == 0u) {
        return;
    }
    let last = P.t - 1u;
    for (var e = lid; e < $RAW2$; e += 128u) {
        let i = e / 2u;
        let t = t0 + 4u * (e % 2u);
        xt[e] = vec4<f32>(raw_number(i, min(t, last)), raw_number(i, min(t + 1u, last)), raw_number(i, min(t + 2u, last)), raw_number(i, min(t + 3u, last)));
    }
    workgroupBarrier();
    $P_FIRST$
    hs[lid * 2u] = max(a0, vec4<f32>(0.0));
    hs[lid * 2u + 1u] = max(a1, vec4<f32>(0.0));
    workgroupBarrier();
    $P_SECOND$
    var out = array<f32, 8>(b0.x, b0.y, b0.z, b0.w, b1.x, b1.y, b1.z, b1.w);
    for (var k = 0u; k < 8u; k++) {
        let t = t0 + k;
        if (t < P.t && born[t] == r + 1u) {
            enc[t * 128u + lid] = out[k];
        }
    }
}
"#;

/// The faces the round read: their list, and a row each for those read for the first time, in the order of their
/// faces after the rows of the faces read before.
const FACE_APPLY_WGSL: &str = r#"
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wg: vec3<u32>) {
    let f = gid.x;
    let v = pred(f);
    let rank = rank_of(lid, v) + partial[wg.x];
    if (v.x == 1u) {
        new_list[rank.x] = f;
    }
    if (v.y == 1u) {
        let slot = atomicLoad(&ctrl[SLOTS_N]) + rank.y;
        if (slot < P.slots) {
            face_slot[f] = slot + 1u;
            slot_face[slot] = f;
        }
    }
}
"#;

/// A face the round read (a workgroup each): its row, plus the records of its triangles read in the round, in their
/// order.
const FACE_ADD_WGSL: &str = r#"
@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let k = wg.y * 32768u + wg.x;
    if (k >= atomicLoad(&ctrl[NEW_FACES])) {
        return;
    }
    let f = new_list[k];
    let s = face_slot[f];
    let r = atomicLoad(&ctrl[ROUND]);
    if (s != 0u) {
        // A face read for the first time starts from nothing (its row holds an earlier query's).
        let row = 1u + P.c + s - 1u;
        var acc = select(seq[row * 128u + lid], 0.0, s - 1u >= atomicLoad(&ctrl[SLOTS_N]));
        for (var t = face_tris[f]; t < face_tris[f + 1u]; t++) {
            if (born[t] == r + 1u) {
                acc += enc[t * 128u + lid];
            }
        }
        seq[row * 128u + lid] = acc;
    }
    if (lid == 0u) {
        atomicStore(&face_new[f], 0u);
    }
}
"#;

/// A round ends: the triangles and faces read are counted; a round that read nothing ends the query.
const END_WGSL: &str = r#"
@compute @workgroup_size(1)
fn main() {
    if (atomicLoad(&ctrl[ALIVE]) == 0u) {
        return;
    }
    let kept = atomicLoad(&ctrl[KEPT]);
    atomicStore(&ctrl[READ_N], atomicLoad(&ctrl[READ_N]) + kept);
    atomicStore(&ctrl[SLOTS_N], atomicLoad(&ctrl[SLOTS_N]) + atomicLoad(&ctrl[NEW_SLOTS]));
    if (kept == 0u) {
        atomicStore(&ctrl[ALIVE], 0u);
    } else {
        atomicAdd(&ctrl[READS], 1u);
    }
    for (var k = COUNT_A; k <= NEW_SLOTS; k++) {
        atomicStore(&ctrl[k], 0u);
    }
    atomicStore(&ctrl[ROUND], atomicLoad(&ctrl[ROUND]) + 1u);
}
"#;

/// The query ends: the score head runs over the faces read, unless the query was refused.
const FINISH_WGSL: &str = r#"
@compute @workgroup_size(1)
fn main() {
    let n = min(atomicLoad(&ctrl[SLOTS_N]), P.slots);
    let refused = atomicLoad(&ctrl[REFUSED]) != 0u;
    set_args(ARG_SCORE, select(blocks(n, 8u), 0u, refused), 1u);
}
"#;

/// The score of each face read (8 a workgroup): its logit, and the list's mask over the scene's faces.
const SCORE_WGSL: &str = r#"
fn fetch(s: u32, n: u32, i: u32) -> f32 {
    return seq[(1u + P.c + min(s, n - 1u)) * 128u + i];
}

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let n = min(atomicLoad(&ctrl[SLOTS_N]), P.slots);
    let s0 = wg.x * 8u;
    for (var q = 0u; q < 2u; q++) {
        let s = s0 + 4u * q;
        xt[lid * 2u + q] = vec4<f32>(fetch(s, n, lid), fetch(s + 1u, n, lid), fetch(s + 2u, n, lid), fetch(s + 3u, n, lid));
    }
    workgroupBarrier();
    head8(lid);
    let s = s0 + lid;
    if (lid < 8u && s < n) {
        let f = slot_face[s];
        let logit = outs[lid];
        face_logit[f] = logit;
        listed[f] = select(0u, 1u, sigmoid(logit) >= P.threshold);
    }
}
"#;

/// The note at a scene's loading, first half: each triangle of the runs (8 a workgroup), its raw numbers through the
/// writer's two layers to a short vector, then whether it is of the scene (a run past the last triangle is padded).
const NOTE_TRI_WGSL: &str = r#"
var<workgroup> xt: array<vec4<f32>, $RAW2$>;
var<workgroup> hs: array<vec4<f32>, 256>;

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let t0 = (wg.y * 32768u + wg.x) * 8u;
    if (t0 >= P.c * 16u) {
        return;
    }
    let last = P.t - 1u;
    for (var e = lid; e < $RAW2$; e += 128u) {
        let i = e / 2u;
        let t = t0 + 4u * (e % 2u);
        xt[e] = vec4<f32>(raw_number(i, min(t, last)), raw_number(i, min(t + 1u, last)), raw_number(i, min(t + 2u, last)), raw_number(i, min(t + 3u, last)));
    }
    workgroupBarrier();
    $P_FIRST$
    hs[lid * 2u] = max(a0, vec4<f32>(0.0));
    hs[lid * 2u + 1u] = max(a1, vec4<f32>(0.0));
    workgroupBarrier();
    if (lid < 32u) {
        let o = lid;
        $P_SECOND$
        var out = array<f32, 8>(b0.x, b0.y, b0.z, b0.w, b1.x, b1.y, b1.z, b1.w);
        for (var k = 0u; k < 8u; k++) {
            let t = t0 + k;
            let there = t < P.t;
            pieces[t * 33u + o] = select(0.0, out[k], there);
            if (o == 0u) {
                pieces[t * 33u + 32u] = select(0.0, 1.0, there);
            }
        }
    }
}
"#;

/// The note's second half: each run's 16 short vectors (4 runs a workgroup) through the writer's run layers, plus the
/// note's kind.
const NOTE_RUN_WGSL: &str = r#"
var<workgroup> xt: array<vec4<f32>, 528>;
var<workgroup> hs: array<vec4<f32>, 256>;

fn fetch(c: u32, i: u32) -> f32 {
    return pieces[min(c, P.c - 1u) * 528u + i];
}

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let c0 = wg.x * 4u;
    for (var i = lid; i < 528u; i += 128u) {
        xt[i] = vec4<f32>(fetch(c0, i), fetch(c0 + 1u, i), fetch(c0 + 2u, i), fetch(c0 + 3u, i));
    }
    workgroupBarrier();
    for (var part = 0u; part < 2u; part++) {
        let o = part * 128u + lid;
        $P_FIRST$
        hs[o] = max(a0, vec4<f32>(0.0));
    }
    workgroupBarrier();
    $P_SECOND$
    let out = b0 + W[$note_kind$ + lid];
    var v = array<f32, 4>(out.x, out.y, out.z, out.w);
    for (var k = 0u; k < 4u; k++) {
        let c = c0 + k;
        if (c < P.c) {
            note0[c * 128u + lid] = v[k];
        }
    }
}
"#;

/// The sine and cosine the shaders take (`sincos` of `COMMON`), on the CPU: the same integer steps, the same
/// polynomials. Its tests hold it to f64's.
pub fn sincos(a: f32) -> (f32, f32) {
    let x = a.abs();
    let (mut r, mut q) = (x, 0u32);
    if x > std::f32::consts::FRAC_PI_4 {
        let bits = x.to_bits();
        let m = (bits & 0x7F_FFFF) | 0x80_0000;
        let s = (bits >> 23) as i32 - 150;
        let wide = |g: u32| -> (u32, u32) {
            let p = m as u64 * g as u64;
            (p as u32, (p >> 32) as u32)
        };
        let (g2, g1, g0) = (wide(0xFC27_57D1), wide(0x4E44_1529), wide(0xA2F9_836E));
        let w1 = g2.1.wrapping_add(g1.0);
        let c1 = (w1 < g2.1) as u32;
        let w2a = g1.1.wrapping_add(g0.0);
        let c2a = (w2a < g1.1) as u32;
        let w2 = w2a.wrapping_add(c1);
        let c2b = (w2 < w2a) as u32;
        let w = [g2.0, w1, w2, g0.1.wrapping_add(c2a).wrapping_add(c2b), 0];
        let bits_at = |at: u32| -> u32 {
            let (i, b) = ((at / 32) as usize, at % 32);
            if b == 0 { w[i] } else { (w[i] >> b) | (w[i + 1] << (32 - b)) }
        };
        let point = (96 - s) as u32;
        let frac = bits_at(point - 32);
        q = bits_at(point).wrapping_add(frac >> 31);
        r = (frac as i32) as f32 * 3.657_295_2e-10;
    }
    let z = r * r;
    let sn = ((-1.951_529_6e-4 * z + 8.332_161e-3) * z - 1.666_665_5e-1) * z * r + r;
    let cs = ((2.443_315_7e-5 * z - 1.388_731_6e-3) * z + 4.166_664_6e-2) * z * z - 0.5 * z + 1.0;
    let (s, c) = match q & 3 {
        0 => (sn, cs),
        1 => (cs, -sn),
        2 => (-sn, -cs),
        _ => (-cs, sn),
    };
    (if a < 0.0 { -s } else { s }, c)
}

/// A shader's text: the common part, the parts it takes, its body, with each `$NAME$` replaced by its value; again
/// while one is left, as a generated part (`product`) names the weights.
fn source(parts: &[&str], values: &HashMap<String, String>) -> Result<String, String> {
    let mut text: String = std::iter::once(COMMON).chain(parts.iter().copied()).collect();
    for _ in 0..4 {
        if !text.contains('$') {
            return Ok(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(at) = rest.find('$') {
            out.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let end = after.find('$').ok_or("an unclosed $ in a shader")?;
            let key = &after[..end];
            out.push_str(values.get(key).ok_or_else(|| format!("the shader's {key} has no value"))?);
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        text = out;
    }
    Err("a shader's values name each other".into())
}

/// The code of a layer's product over a tile: `{name}0`.. (a vec4 of four rows each, `q` of them; a scalar if `q` is
/// 0) start at the bias (`W[{bias} + {out}]`) and take, for each input i, the weight `W[{weights} + i * stride + out]`
/// times the tile's input i (`{tile}[i * q + k]`). The inputs go four at a time, their four weights asked for together
/// (the loop is latency-bound where the workgroups are few); the sums run in the inputs' order.
#[allow(clippy::too_many_arguments)]
fn product(name: &str, q: usize, tile: &str, inputs: usize, weights: &str, stride: usize, out: &str, bias: &str) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let at = |k: usize, i: &str| if q == 0 { format!("{tile}[{i}]") } else { format!("{tile}[({i}) * {q}u + {k}u]") };
    let accs: Vec<String> = if q == 0 { vec![name.to_string()] } else { (0..q).map(|k| format!("{name}{k}")).collect() };
    for a in &accs {
        let _ = writeln!(s, "var {a} = {}(W[{bias} + {out}]);", if q == 0 { "f32" } else { "vec4<f32>" });
    }
    let whole = inputs / 4 * 4;
    if whole > 0 {
        let _ = writeln!(s, "for (var i = 0u; i < {whole}u; i += 4u) {{");
        for u in 0..4 {
            let _ = writeln!(s, "    let w{u} = W[{weights} + (i + {u}u) * {stride}u + {out}];");
        }
        for (k, a) in accs.iter().enumerate() {
            let terms: Vec<String> = (0..4).map(|u| format!("w{u} * {}", at(k, &format!("i + {u}u")))).collect();
            let _ = writeln!(s, "    {a} = {a} + {};", terms.join(" + "));
        }
        let _ = writeln!(s, "}}");
    }
    for i in whole..inputs {
        let _ = writeln!(s, "{{");
        let _ = writeln!(s, "    let w = W[{weights} + {i}u * {stride}u + {out}];");
        for (k, a) in accs.iter().enumerate() {
            let _ = writeln!(s, "    {a} = {a} + w * {};", at(k, &format!("{i}u")));
        }
        let _ = writeln!(s, "}}");
    }
    s
}

/// The attention's code for a tile of 32 keys of a head (`kt`, `vt`: 8 vec4 a key), a thread a row: the 32 scores
/// (a key past the rows scores nothing), the tile's largest, the online softmax's correction, and the row's sum and
/// output (`l`, `o0`..`o7`) carried on; every sum in the keys' order.
fn attend_tile() -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    for j in 0..32 {
        let dots: Vec<String> = (0..8).map(|k| format!("dot(q{k}, kt[{}u])", 8 * j + k)).collect();
        let _ = writeln!(s, "let s{j} = select(-3.0e38, {}, j0 + {j}u < nk);", dots.join(" + "));
    }
    let mut level: Vec<String> = (0..32).map(|j| format!("s{j}")).collect();
    while level.len() > 1 {
        level = level.chunks(2).map(|c| format!("max({}, {})", c[0], c[1])).collect();
    }
    let _ = writeln!(s, "let top = {};", level[0]);
    let _ = writeln!(s, "let mn = max(m, top);");
    let _ = writeln!(s, "let corr = exp(m - mn);");
    for j in 0..32 {
        let _ = writeln!(s, "let p{j} = exp(s{j} - mn);");
    }
    let ps: Vec<String> = (0..32).map(|j| format!("p{j}")).collect();
    let _ = writeln!(s, "l = l * corr + {};", ps.join(" + "));
    for k in 0..8 {
        let terms: Vec<String> = (0..32).map(|j| format!("p{j} * vt[{}u]", 8 * j + k)).collect();
        let _ = writeln!(s, "o{k} = o{k} * corr + {};", terms.join(" + "));
    }
    let _ = writeln!(s, "m = mn;");
    s
}

/// The places of the summary form's arrays in the hidden buffer (T3.4s; floats), for m summaries and a pass of `rows`
/// rows at most: the summaries' state (`SX`, m x 128), their queries, keys and values and the camera's key and value
/// after them (`SQ`, (m + 1) x 384), their attention's output (`SA`, m x 128), their feed-forward's hidden values
/// (`SH`, m x 256), the gather's parts by chunk of 256 rows, head and summary (`SP`, 34 each), and the end. The rows'
/// feed-forward writes the same buffer once the summaries' arrays are read.
fn summary_places(m: usize, rows: usize) -> [usize; 6] {
    let sq = m * 128;
    let sa = sq + (m + 1) * 384;
    let sh = sa + m * 128;
    let sp = sh + m * 256;
    [0, sq, sa, sh, sp, sp + rows.div_ceil(256) * 4 * m * 34]
}

/// A dispatch of a query: its pipeline and how it is sized: a fixed count, or the words of the control block.
#[derive(Clone, Copy)]
enum Size {
    One,
    Notes,
    Tris8Load,
    Runs,
    Args(u32),
}

/// What a dispatch of a query costs, for the budget of a frame that takes a part of the query (K124): its
/// multiply-adds by row of the pass, by vector of the note, by face read or by triangle of the scene, or next to
/// nothing. The full attention costs by pair of rows, and is the only dispatch a frame may take a part of. The new
/// forms' attention (T3.4s) costs by row of its round (`Known`): its rows are read before it, as the full form's are,
/// and it is taken whole.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cost {
    Fixed,
    Rows(f64),
    Notes(f64),
    Slots(f64),
    Triangles(f64),
    Attend,
    Known(f64),
}

/// The multiply-adds of the attention by pair of rows: the query's and the key's product and the value's sum, over
/// the heads.
const PAIR: f64 = 2.0 * D as f64;
/// The rows a workgroup of the attention takes (of each head).
const ATTEND_ROWS: u32 = 64;
/// What a dispatch costs whatever its size (ms): a query of some 150 dispatches of a small scene takes ~1.5 ms.
const DISPATCH_MS: f64 = 0.01;

/// A dispatch of a query: its pipeline, its size, its name, its cost and the round whose rows it runs over.
struct Stage {
    pipeline: wgpu::ComputePipeline,
    size: Size,
    name: String,
    cost: Cost,
    round: usize,
}

/// How fast the card runs the model, for the budget of a frame (K124): the time of a multiply-add (ms), learned from
/// the frames' own GPU times. It starts at twice what an RTX 3060 takes, so the first frames stay under the budget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    rate: f64,
}

impl Default for Pace {
    fn default() -> Self {
        Self { rate: 9.0e-10 }
    }
}

impl Pace {
    /// A frame's part of a query took `measured` ms on the GPU where `predicted` was expected: the rate moves a
    /// quarter of the way (in ratio) towards what was measured. A part too short to tell is passed over.
    pub fn learn(&mut self, predicted: f64, measured: f64) {
        if predicted >= 0.5 && measured > 0.0 {
            self.rate = (self.rate * (measured / predicted).clamp(0.25, 4.0).powf(0.25)).clamp(1.0e-11, 1.0e-7);
        }
    }
}

/// How far a query in flight has come (K124): the plan's next dispatch, the workgroups of it already dispatched (the
/// attention's), the rows of the last round whose rows are known and that round, whether the query has ended its
/// rounds (no rows are left to attend), and whether the control block is being read for the next round's rows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Course {
    at: usize,
    done: u32,
    rows: u32,
    known: usize,
    dead: bool,
    reading: bool,
}

/// What a frame takes of a query in flight: a dispatch of the plan whole, a part of an attention (its first
/// workgroup and how many), or the control block copied to be read for the next round's rows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Run(usize),
    Attend { at: usize, first: u32, groups: u32 },
    Rows,
}

impl Course {
    /// A query's start: the first round's rows are the camera's vector and the note's.
    fn new(notes: u32) -> Course {
        Course { at: 0, done: 0, rows: 1 + notes, known: 0, dead: false, reading: false }
    }

    /// The rows of the next round, read from the control block: none ends the rounds.
    fn rows_read(&mut self, rows: u32) {
        (self.reading, self.known) = (false, self.known + 1);
        if rows == 0 {
            self.dead = true;
        } else {
            self.rows = rows;
        }
    }

    fn finished(&self, plan: &[(Cost, usize)]) -> bool {
        self.at == plan.len()
    }

    /// The time a dispatch is expected to take (ms): its multiply-adds at the pace's rate over the fixed cost.
    fn ms(&self, cost: Cost, notes: u32, triangles: u32, rate: f64) -> f64 {
        let slots = self.rows.saturating_sub(1 + notes) as f64;
        let work = match cost {
            Cost::Fixed => 0.0,
            Cost::Rows(k) => k * self.rows as f64,
            Cost::Notes(k) => k * notes as f64,
            Cost::Slots(k) => k * slots,
            Cost::Triangles(k) => k * triangles as f64,
            Cost::Attend => PAIR * self.rows as f64 * self.rows as f64,
            Cost::Known(k) => k * self.rows as f64,
        };
        DISPATCH_MS + work * rate
    }

    /// What the next frame takes of the query within `budget` ms, and the time it is expected to take: the plan's
    /// dispatches in order, each whole but the attention, of which the frame takes the workgroups that fit; the
    /// first thing a frame takes is taken whatever it costs (a workgroup of an attention at least), so the query
    /// always goes on. An attention of a round whose rows are not known stops the frame: the control block is read
    /// (`Op::Rows`), and nothing more is taken until its rows come (`rows_read`). The attention of a round after
    /// the query's end has no rows and is passed over.
    fn take(&mut self, plan: &[(Cost, usize)], notes: u32, triangles: u32, budget: f64, rate: f64) -> (Vec<Op>, f64) {
        let (mut ops, mut spent) = (Vec::new(), 0.0);
        while !self.reading && self.at < plan.len() {
            let (cost, round) = plan[self.at];
            if cost == Cost::Attend {
                if self.dead {
                    self.at += 1;
                    continue;
                }
                if round > self.known {
                    ops.push(Op::Rows);
                    self.reading = true;
                    break;
                }
                let groups = self.rows.div_ceil(ATTEND_ROWS);
                let each = PAIR * ATTEND_ROWS as f64 * self.rows as f64 * rate;
                let mut fit = ((budget - spent - DISPATCH_MS) / each).floor().max(0.0) as u32;
                if fit == 0 && ops.is_empty() {
                    fit = 1;
                }
                let take = fit.min(groups - self.done);
                if take == 0 {
                    break;
                }
                ops.push(Op::Attend { at: self.at, first: self.done, groups: take });
                spent += DISPATCH_MS + take as f64 * each;
                self.done += take;
                if self.done < groups {
                    break;
                }
                (self.at, self.done) = (self.at + 1, 0);
            } else {
                if let Cost::Known(_) = cost {
                    if self.dead {
                        self.at += 1;
                        continue;
                    }
                    if round > self.known {
                        ops.push(Op::Rows);
                        self.reading = true;
                        break;
                    }
                }
                let ms = self.ms(cost, notes, triangles, rate);
                if spent + ms > budget && !ops.is_empty() {
                    break;
                }
                ops.push(Op::Run(self.at));
                spent += ms;
                self.at += 1;
            }
        }
        (ops, spent)
    }
}

/// The states of a buffer read without waiting: free, copied to in an encoder not yet submitted, being mapped, mapped.
const PEEK_FREE: u8 = 0;
const PEEK_COPIED: u8 = 1;
const PEEK_MAPPING: u8 = 2;
const PEEK_READY: u8 = 3;

/// A query spread over frames (K124; docs/mimari/okuyan-model-cikarim.md "7."): the camera and threshold it was
/// asked with, how far it has come, the buffer its control block is read through between the rounds (its own: a
/// flight given up leaves no reading behind), the frames it has taken a part of and when it began.
pub struct Flight {
    pub camera: ReaderCamera,
    pub threshold: f32,
    course: Course,
    started: bool,
    rows: wgpu::Buffer,
    rows_state: Arc<AtomicU8>,
    pub frames: u32,
    pub began: std::time::Instant,
}

impl Flight {
    /// Starts reading the control block a frame copied (`Reader::advance`), once the frame's encoder is submitted.
    pub fn map_rows(&self) {
        if self.rows_state.compare_exchange(PEEK_COPIED, PEEK_MAPPING, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            let state = Arc::clone(&self.rows_state);
            self.rows.slice(..).map_async(wgpu::MapMode::Read, move |done| state.store(if done.is_ok() { PEEK_READY } else { PEEK_FREE }, Ordering::Release));
        }
    }
}

/// What a frame took of a query in flight (`Reader::advance`): whether the query ended in it, the time its part is
/// expected to take on the GPU (ms), and whether its passes are timed (the timestamps wait to be resolved).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Advanced {
    pub finished: bool,
    pub predicted: f64,
    pub timed: bool,
}

/// A buffer the timestamps of a frame's part of a query are read through without waiting.
struct Ticks {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
}

/// The reading model on a device: the weights' buffer, the layout every shader shares, and the pipelines of the
/// loading and of a query in the order they run (`plan`); the first workgroups a part of an attention may start at
/// (`bases`), and the buffers the frames' timestamps are read through (`ticks`).
pub struct Reader {
    pub adapter: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    weights: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    sizes_layout: wgpu::BindGroupLayout,
    note: Vec<(wgpu::ComputePipeline, Size)>,
    plan: Vec<Stage>,
    costs: Vec<(Cost, usize)>,
    bases: wgpu::Buffer,
    ticks: Vec<Ticks>,
    pub steps: usize,
    pub cap: f64,
    pub unit: f32,
    attention: Attention,
    timer: Option<(wgpu::QuerySet, wgpu::Buffer, wgpu::Buffer, f64)>,
}

/// A scene on the GPU: its counts, its arrays and the note its loading wrote, the buffers of a query, the bind group
/// every shader takes, and what a drawing of the list takes: the corners of the faces' triangles, each triangle's face
/// and the list as a mask over the faces (1 listed). The peek buffer and its state read the last query's answer without
/// waiting (`Reader::copy_peek`).
pub struct ReaderScene {
    faces: usize,
    triangles: u32,
    notes: u32,
    slots: u32,
    box_about: [f32; 27],
    pub refused: Option<String>,
    params: wgpu::Buffer,
    born: wgpu::Buffer,
    ctrl: wgpu::Buffer,
    sizes: wgpu::Buffer,
    sizes_group: wgpu::BindGroup,
    slot_face: wgpu::Buffer,
    face_logit: wgpu::Buffer,
    clears: Vec<wgpu::Buffer>,
    pub corners: wgpu::Buffer,
    pub triangle_faces: wgpu::Buffer,
    pub listed: wgpu::Buffer,
    group: wgpu::BindGroup,
    peek: wgpu::Buffer,
    peek_state: Arc<AtomicU8>,
}

impl ReaderScene {
    pub fn triangles(&self) -> u32 {
        self.triangles
    }

    pub fn faces(&self) -> usize {
        self.faces
    }
}

/// What the last query of a loaded scene gave, read without waiting (the window's AI view): the faces and triangles it
/// read, its passes, the rows of a refused query (more than the form's limit, `most`; else 0), the faces of its list
/// (ascending) and its pass's time on the GPU (ms, by timestamps) if the device takes them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peek {
    pub faces_read: u32,
    pub triangles_read: u32,
    pub triangles: u32,
    pub passes: u32,
    pub refused: u32,
    pub most: u32,
    pub listed: Vec<u32>,
    pub gpu_ms: Option<f64>,
    /// Of a query spread over frames (K124): the frames from its start to its end and their time (ms). The window
    /// fills it, and the GPU time of such a query is the sum of its parts' once they are all read.
    pub spread: Option<(u32, f64)>,
}

/// What a query gives back for the parity: each triangle's round after which it was read (0 not read), the faces read
/// with their score logits, the last pass, the rows of a refused query, the round trip (ms), the pass's GPU time and,
/// of a query spread over submissions (`Reader::query_spread`), the submissions that took a part of it.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub born: Vec<u32>,
    pub faces: Vec<(u32, f32)>,
    pub last: u32,
    pub refused: u32,
    pub listed: Vec<u32>,
    pub trip_ms: f64,
    pub gpu_ms: Option<f64>,
    pub parts: u32,
}

impl Reader {
    /// The reading model on a device of its own (no window): the parity and the timing.
    pub fn new(backend: Option<Backend>, model: &ReaderModel) -> Result<Reader, String> {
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
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("reader"),
            required_features: timestamps,
            required_limits: limits(&adapter.limits()),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| e.to_string())?;
        Reader::on(&device, &queue, model, format!("{} ({:?})", info.name, info.backend), !timestamps.is_empty())
    }

    /// The pipelines and the weights on a device that is there (the window's); `timestamps` if it takes them.
    pub fn on(device: &wgpu::Device, queue: &wgpu::Queue, model: &ReaderModel, adapter: String, timestamps: bool) -> Result<Reader, String> {
        let have = device.limits();
        if (have.max_storage_buffers_per_shader_stage as usize) < BINDINGS || (have.max_buffers_and_acceleration_structures_per_shader_stage as usize) < BINDINGS + 1 {
            return Err(format!("the device binds {} storage buffers and {} buffers to a shader; the reading model's take {BINDINGS} and {}", have.max_storage_buffers_per_shader_stage, have.max_buffers_and_acceleration_structures_per_shader_stage, BINDINGS + 1));
        }
        let (device, queue) = (device.clone(), queue.clone());
        // The weights, then the matrices the threads read by output written transposed (input-major), so that
        // neighbouring threads read neighbouring weights.
        let mut values = model.values.clone();
        let mut keys: HashMap<String, String> = HashMap::new();
        let mut names: Vec<&String> = model.tensors.keys().collect();
        names.sort();
        for name in names {
            let (at, shape) = &model.tensors[name];
            let key = name.replace('.', "_");
            keys.insert(key.clone(), at.to_string());
            if let [rows, cols] = shape[..] {
                let t = values.len();
                values.extend((0..cols).flat_map(|c| (0..rows).map(move |r| model.values[at + r * cols + c])));
                keys.insert(format!("{key}_T"), t.to_string());
            }
        }
        // The summary form (T3.4s), by layer: the summaries' queries of the rows, which depend on the weights alone
        // (the learned summaries through the gather's norm and query projection, scaled as the attention scales,
        // in f64), and the rows' projections as one matrix: the self-attention's queries, the gather's keys and
        // values. The places of the summary form's arrays in the hidden buffer (`summary_places`).
        let m = match model.attention {
            Attention::Summary { m, .. } => m,
            Attention::Full => 64,
        };
        if let Attention::Summary { .. } = model.attention {
            for l in 0..model.layers {
                let t = |name: &str| model.slice(&format!("trunk.layers.{l}.{name}"));
                let (summary, g, b) = (t("summary")?, t("gather_norm.weight")?, t("gather_norm.bias")?);
                let (w, wb) = (t("gather.in_proj_weight")?, t("gather.in_proj_bias")?);
                let at = values.len();
                for row in summary.chunks(D) {
                    let mean = row.iter().map(|&x| x as f64).sum::<f64>() / D as f64;
                    let var = row.iter().map(|&x| (x as f64 - mean).powi(2)).sum::<f64>() / D as f64;
                    let normed: Vec<f64> = (0..D).map(|i| (row[i] as f64 - mean) / (var + 1e-5).sqrt() * g[i] as f64 + b[i] as f64).collect();
                    values.extend((0..D).map(|o| ((wb[o] as f64 + (0..D).map(|i| w[o * D + i] as f64 * normed[i]).sum::<f64>()) / 32f64.sqrt()) as f32));
                }
                keys.insert(format!("trunk_layers_{l}_gather_query"), at.to_string());
                let (sw, sb) = (t("self_attn.in_proj_weight")?, t("self_attn.in_proj_bias")?);
                let at = values.len();
                values.extend((0..D).flat_map(|i| (0..3 * D).map(move |o| if o < D { sw[o * D + i] } else { w[o * D + i] })));
                keys.insert(format!("trunk_layers_{l}_rows_in_T"), at.to_string());
                let at = values.len();
                values.extend((0..3 * D).map(|o| if o < D { sb[o] } else { wb[o] }));
                keys.insert(format!("trunk_layers_{l}_rows_in_bias"), at.to_string());
            }
        }
        let places = summary_places(m, 0);
        for (key, v) in [("M", m), ("MG", m / 64), ("SX", places[0]), ("SQ", places[1]), ("SA", places[2]), ("SH", places[3]), ("SP", places[4])] {
            keys.insert(key.into(), format!("{v}u"));
        }
        let float = |x: f32| format!("{x:?}");
        let mut about = 0;
        for (name, prefix) in [("camera_numbers", "CAM"), ("box_numbers", "BOX"), ("count_numbers", "COUNT")] {
            let (items, waves, scale) = model.numbers(name)?;
            keys.insert(format!("{prefix}_SIZE"), format!("{}u", items * (1 + 2 * waves)));
            keys.insert(format!("{prefix}_WAVES"), format!("{waves}u"));
            keys.insert(format!("{prefix}_SCALE"), float(scale));
            about += items * (1 + 2 * waves);
        }
        keys.insert("ABOUT".into(), format!("{about}u"));
        keys.insert("NEAR0".into(), model.near[0].to_string());
        keys.insert("NEAR1".into(), model.near[1].to_string());
        // The raw numbers of a triangle: the record's (`raw`) and the writer's (`note_raw`).
        let raw_keys = |prefix: &str| -> Result<HashMap<String, String>, String> {
            let mut k = keys.clone();
            let names = if prefix.is_empty() { ["corner_numbers", "place_numbers", "order_numbers"] } else { ["note_corners", "note_place", "note_order"] };
            let mut raw = 0;
            for (name, part) in names.into_iter().zip(["CORNER", "PLACE", "ORDER"]) {
                let (items, waves, scale) = model.numbers(name)?;
                k.insert(format!("{part}_SIZE"), format!("{}u", items * (1 + 2 * waves)));
                k.insert(format!("{part}_WAVES"), format!("{waves}u"));
                k.insert(format!("{part}_SCALE"), float(scale));
                k.insert(format!("{part}_FREQ"), keys[&format!("{}_frequency", name)].clone() + "u");
                raw += items * (1 + 2 * waves);
            }
            k.insert("RAW".into(), format!("{raw}u"));
            k.insert("RAW8".into(), format!("{}u", 8 * raw));
            Ok(k)
        };
        let raw = raw_keys("")?;
        let note_raw = raw_keys("note_")?;
        let entries: Vec<wgpu::BindGroupLayoutEntry> = (0..BINDINGS as u32)
            .map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: if binding == 0 { wgpu::BufferBindingType::Uniform } else { wgpu::BufferBindingType::Storage { read_only: false } },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("reader"), entries: &entries });
        let sizes_entry = [wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        }];
        let sizes_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("reader sizes"), entries: &sizes_entry });
        let plain = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("reader"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let sizing = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("reader sizing"), bind_group_layouts: &[Some(&layout), Some(&sizes_layout)], immediate_size: 0 });
        // The shaders that size the dispatches bind the sizes (group 1) and are dispatched directly; the rest are
        // dispatched by the sizes and do not bind them.
        let build_in = |label: &str, parts: &[&str], values: &HashMap<String, String>, sizes: bool| -> Result<wgpu::ComputePipeline, String> {
            let text = source(parts, values).map_err(|e| format!("{label}: {e}"))?;
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(text.into()) });
            let layout = if sizes { &sizing } else { &plain };
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(label), layout: Some(layout), module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
            match block_on(scope.pop()) {
                Some(e) => Err(format!("the shader {label}: {e}")),
                None => Ok(pipeline),
            }
        };
        let build = |label: &str, parts: &[&str], values: &HashMap<String, String>| build_in(label, parts, values, false);
        let sizer = |label: &str, parts: &[&str], values: &HashMap<String, String>| build_in(label, parts, values, true);
        let with = |base: &HashMap<String, String>, extra: &[(&str, String)]| {
            let mut k = base.clone();
            for (key, v) in extra {
                k.insert(key.to_string(), v.clone());
            }
            k
        };
        let norm = |r: u32| NORM_WGSL.replace("$R$", &format!("{r}u"));
        let tile_norm = |r: u32| TILE_NORM_WGSL.replace("$R$", &format!("{r}u")).replace("$Q$", &format!("{}u", r / 4));
        let raw_size = model.raw_size("")?;
        let note_size = model.raw_size("note_")?;
        let head = |name: &str, k: usize| -> HashMap<String, String> {
            let mut m = keys.clone();
            for (from, to) in [("H_0_weight", "0_weight"), ("H_0_bias", "0_bias"), ("H_1_weight_T", "1_weight_T"), ("H_1_bias", "1_bias"), ("H_3_weight", "3_weight"), ("H_3_bias", "3_bias")] {
                m.insert(from.to_string(), keys[&format!("{name}_{to}")].clone());
            }
            m.insert("K".into(), format!("{k}u"));
            m.insert("P".into(), product("a", 2, "xt", D, "$H_1_weight_T$", D, "lid", "$H_1_bias$"));
            m
        };
        let head8 = |label: &str, name: &str, k: usize, body: &str| build(label, &[&tile_norm(8), HEAD8_WGSL, body], &head(name, k));
        let note = vec![
            (
                build(
                    "note triangles",
                    &[RAW_WGSL, NOTE_TRI_WGSL],
                    &with(
                        &note_raw,
                        &[
                            ("RAW2", format!("{}u", 2 * note_size)),
                            ("P_FIRST", product("a", 2, "xt", note_size, "$note_record_0_weight_T$", D, "lid", "$note_record_0_bias$")),
                            ("P_SECOND", product("b", 2, "hs", D, "$note_record_2_weight_T$", PIECE, "o", "$note_record_2_bias$")),
                        ],
                    ),
                )?,
                Size::Tris8Load,
            ),
            (
                build(
                    "note runs",
                    &[NOTE_RUN_WGSL],
                    &with(
                        &keys,
                        &[
                            ("P_FIRST", product("a", 1, "xt", RUN * (PIECE + 1), "$note_0_weight_T$", 2 * D, "o", "$note_0_bias$")),
                            ("P_SECOND", product("b", 1, "hs", 2 * D, "$note_2_weight_T$", D, "lid", "$note_2_bias$")),
                        ],
                    ),
                )?,
                Size::Runs,
            ),
        ];
        let about = keys["ABOUT"].trim_end_matches('u').parse::<usize>().map_err(|_| "the camera's numbers")?;
        let start = with(
            &keys,
            &[
                ("ABOUT_PAD", format!("{}u", about.next_multiple_of(4))),
                ("P_FIRST", product("a", 0, "ab", about, "$camera_0_weight_T$", D, "lid", "$camera_0_bias$")),
                ("P_SECOND", product("b", 0, "hs", D, "$camera_2_weight_T$", D, "lid", "$camera_2_bias$")),
            ],
        );
        // An attention's queries (scaled) and output by the buffer they are in: the rows' (`qkv`, `att`) or the
        // summaries' (their places in the hidden buffer).
        let q_load = |src: &str| -> String {
            (0..8)
                .map(|k| format!("let q{k} = vec4<f32>({src}base + {a}u], {src}base + {b}u], {src}base + {c}u], {src}base + {d}u]) * 0.17677669529663687;\nvar o{k} = vec4<f32>(0.0);\n", a = 4 * k, b = 4 * k + 1, c = 4 * k + 2, d = 4 * k + 3))
                .collect()
        };
        let o_store = |dst: &str| -> String {
            (0..8).map(|k| format!("{{ let v = o{k} / l; let at = i * 128u + h * 32u + {}u; {dst}at] = v.x; {dst}at + 1u] = v.y; {dst}at + 2u] = v.z; {dst}at + 3u] = v.w; }}\n", 4 * k)).collect()
        };
        // The gather's queries are scaled already; its output is the chunk's, unnormalized.
        let gather_load: String = (0..8)
            .map(|k| format!("let q{k} = vec4<f32>(W[base + {a}u], W[base + {b}u], W[base + {c}u], W[base + {d}u]);\nvar o{k} = vec4<f32>(0.0);\n", a = 4 * k, b = 4 * k + 1, c = 4 * k + 2, d = 4 * k + 3))
            .collect();
        let gather_part: String = (0..8).map(|k| format!("hid[at + {a}u] = o{k}.x; hid[at + {b}u] = o{k}.y; hid[at + {c}u] = o{k}.z; hid[at + {d}u] = o{k}.w;\n", a = 2 + 4 * k, b = 3 + 4 * k, c = 4 + 4 * k, d = 5 + 4 * k)).collect();
        // A shader of the rows made a shader of the summaries: its rows are the m summaries, its arrays theirs.
        let on_summaries = |text: &str| -> String {
            text.replace("atomicLoad(&ctrl[TOKENS])", "$M$")
                .replace("atomicLoad(&ctrl[PART])", "0u")
                .replace("hid[", "hid[$SH$ + ")
                .replace("qkv[", "hid[$SQ$ + ")
                .replace("att[", "hid[$SA$ + ")
                .replace("seq[", "hid[$SX$ + ")
        };
        // What the dispatches cost (`Cost`): the multiply-adds of a row through a layer's products, of a vector or a
        // face through a head, of a triangle through the record's layers (at most: only the round's reads go
        // through them) or through a scan. The summaries' own dispatches are of m rows: next to nothing.
        let (d, ff) = (D as f64, FF as f64);
        let head_cost = d * d + d * RUN as f64;
        let scan = Cost::Triangles(8.0);
        let stage = |pipeline: wgpu::ComputePipeline, size: Size, name: String, cost: Cost, round: usize| Stage { pipeline, size, name, cost, round };
        let mut plan = vec![
            stage(build("start", &[START_WGSL], &start)?, Size::One, "start".to_string(), Cost::Fixed, 0),
            stage(build("note copy", &[COPY_NOTES_WGSL], &keys)?, Size::Notes, "note copy".to_string(), Cost::Notes(d), 0),
        ];
        let begin = sizer("begin", &[BEGIN_WGSL], &keys)?;
        let mut layers: Vec<Vec<(wgpu::ComputePipeline, Size, String, Cost)>> = Vec::new();
        // The summary form's projections take a part (a third of the queries, keys and values, a half of the
        // feed-forward's hidden values) a workgroup, the part its second index: few rows have their work spread wider.
        let by_part = |text: &str| -> String { text.replace("for (var part = 0u; part < 3u; part++) {", "{\n        let part = wg.y;").replace("for (var part = 0u; part < 2u; part++) {", "{\n        let part = wg.y;") };
        let (qkv_parts, ff1_parts) = (by_part(QKV_WGSL), by_part(FF1_WGSL));
        let (summ_qkv, summ_attend, summ_out, summ_ff1, summ_ff2) = (on_summaries(&qkv_parts), on_summaries(ATTEND_WGSL), on_summaries(OUT_WGSL), on_summaries(&ff1_parts), on_summaries(FF2_WGSL));
        for l in 0..model.layers {
            let mut k = keys.clone();
            for (key, v) in keys.iter() {
                if let Some(rest) = key.strip_prefix(&format!("trunk_layers_{l}_")) {
                    k.insert(format!("L_{rest}"), v.clone());
                }
            }
            let named = |key: &str| k.get(key).cloned().ok_or_else(|| format!("{}: no tensor {key}", model.dir.display()));
            let out = with(&k, &[("P", product("a", 4, "xt", D, "$L_self_attn_out_proj_weight_T$", D, "lid", "$L_self_attn_out_proj_bias$"))]);
            let ff1 = with(&k, &[("P", product("a", 4, "xt", D, "$L_linear1_weight_T$", FF, "o", "$L_linear1_bias$"))]);
            let ff2 = with(&k, &[("P", product("a", 2, "xt", FF, "$L_linear2_weight_T$", D, "lid", "$L_linear2_bias$"))]);
            let mut layer = Vec::new();
            match model.attention {
                Attention::Full => {
                    let qkv = with(&k, &[("P", product("a", 4, "xt", D, "$L_self_attn_in_proj_weight_T$", 3 * D, "o", "$L_self_attn_in_proj_bias$"))]);
                    let attend = with(&k, &[("NK", "n".into()), ("KEY", "qkv[".into()), ("Q_LOAD", q_load("qkv[")), ("TILE", attend_tile()), ("O_STORE", o_store("att["))]);
                    layer.push((build("qkv", &[&tile_norm(16), QKV_WGSL], &qkv)?, Size::Args(ARG_ROWS16), format!("qkv {l}"), Cost::Rows(3.0 * d * d)));
                    layer.push((build("attend", &[ATTEND_WGSL], &attend)?, Size::Args(ARG_ATTEND), format!("attention {l}"), Cost::Attend));
                }
                Attention::Summary { m, camera } => {
                    let (mf, keys_n) = (m as f64, m + camera as usize);
                    let rows_in = with(&k, &[("P", product("a", 4, "xt", D, "$L_rows_in_T$", 3 * D, "o", "$L_rows_in_bias$"))]);
                    let gather = with(&k, &[("Q_LOAD", gather_load.clone()), ("TILE", attend_tile()), ("O_PART", gather_part.clone())]);
                    let s_out_g = with(&k, &[("P", product("a", 4, "xt", D, "$L_gather_out_proj_weight_T$", D, "lid", "$L_gather_out_proj_bias$"))]);
                    let s_qkv = with(
                        &k,
                        &[("P", product("a", 4, "xt", D, "$L_mix_in_proj_weight_T$", 3 * D, "o", "$L_mix_in_proj_bias$")), ("L_norm1_weight", named("L_mix_norm_weight")?), ("L_norm1_bias", named("L_mix_norm_bias")?)],
                    );
                    let s_att = with(&k, &[("NK", "n".into()), ("KEY", "hid[$SQ$ + ".into()), ("Q_LOAD", q_load("hid[$SQ$ + ")), ("TILE", attend_tile()), ("O_STORE", o_store("hid[$SA$ + "))]);
                    let s_out_m = with(&k, &[("P", product("a", 4, "xt", D, "$L_mix_out_proj_weight_T$", D, "lid", "$L_mix_out_proj_bias$"))]);
                    let s_ff1 = with(
                        &k,
                        &[("P", product("a", 4, "xt", D, "$L_summary_ff_0_weight_T$", FF, "o", "$L_summary_ff_0_bias$")), ("L_norm2_weight", named("L_summary_norm_weight")?), ("L_norm2_bias", named("L_summary_norm_bias")?)],
                    );
                    let s_ff2 = with(&k, &[("P", product("a", 2, "xt", FF, "$L_summary_ff_2_weight_T$", D, "lid", "$L_summary_ff_2_bias$"))]);
                    let lend = with(
                        &k,
                        &[("P", product("a", 4, "xt", D, "$L_self_attn_in_proj_weight_T$", 3 * D, "o", "$L_self_attn_in_proj_bias$")), ("L_norm1_weight", named("L_lend_norm_weight")?), ("L_norm1_bias", named("L_lend_norm_bias")?)],
                    );
                    let attend = with(&k, &[("NK", format!("{keys_n}u")), ("KEY", "hid[$SQ$ + ".into()), ("Q_LOAD", q_load("qkv[")), ("TILE", attend_tile()), ("O_STORE", o_store("att["))]);
                    layer.push((build("rows in", &[&tile_norm(16), &qkv_parts], &rows_in)?, Size::Args(ARG_ROWS16_3), format!("rows in {l}"), Cost::Rows(3.0 * d * d)));
                    layer.push((build("gather", &[GATHER_WGSL], &gather)?, Size::Args(ARG_GATHER), format!("gather {l}"), Cost::Known(mf * 2.0 * d)));
                    layer.push((build("join", &[JOIN_WGSL], &k)?, Size::Args(ARG_JOIN), format!("join {l}"), Cost::Fixed));
                    layer.push((build("summaries out", &[&summ_out], &s_out_g)?, Size::Args(ARG_SUMM16), format!("summaries out {l}"), Cost::Fixed));
                    layer.push((build("summaries qkv", &[&tile_norm(16), &summ_qkv], &s_qkv)?, Size::Args(ARG_SUMM16_3), format!("summaries qkv {l}"), Cost::Fixed));
                    layer.push((build("summaries attend", &[&summ_attend], &s_att)?, Size::Args(ARG_SUMM_ATT), format!("summaries attention {l}"), Cost::Fixed));
                    layer.push((build("summaries mix out", &[&summ_out], &s_out_m)?, Size::Args(ARG_SUMM16), format!("summaries mix out {l}"), Cost::Fixed));
                    layer.push((build("summaries ff1", &[&tile_norm(16), &summ_ff1], &s_ff1)?, Size::Args(ARG_SUMM16_2), format!("summaries feed {l} a"), Cost::Fixed));
                    layer.push((build("summaries ff2", &[&summ_ff2], &s_ff2)?, Size::Args(ARG_SUMM8), format!("summaries feed {l} b"), Cost::Fixed));
                    layer.push((build("summaries keys", &[&tile_norm(16), &summ_qkv], &lend)?, Size::Args(ARG_SUMM16_3), format!("summaries keys {l}"), Cost::Fixed));
                    if camera {
                        layer.push((build("camera key", &[&norm(1), CAMERA_KV_WGSL], &k)?, Size::Args(ARG_ONE), format!("camera key {l}"), Cost::Fixed));
                    }
                    layer.push((build("attend", &[ATTEND_WGSL], &attend)?, Size::Args(ARG_ATTEND), format!("attention {l}"), Cost::Known(keys_n as f64 * 2.0 * d)));
                }
            }
            layer.push((build("out", &[OUT_WGSL], &out)?, Size::Args(ARG_ROWS16), format!("out {l}"), Cost::Rows(d * d)));
            // The summary form's feed-forward takes its two halves in workgroups of their own.
            let (ff1_text, ff1_size) = match model.attention {
                Attention::Full => (FF1_WGSL, ARG_ROWS16),
                Attention::Summary { .. } => (ff1_parts.as_str(), ARG_ROWS16_2),
            };
            layer.push((build("ff1", &[&tile_norm(16), ff1_text], &ff1)?, Size::Args(ff1_size), format!("feed {l} a"), Cost::Rows(d * ff)));
            layer.push((build("ff2", &[FF2_WGSL], &ff2)?, Size::Args(ARG_ROWS8), format!("feed {l} b"), Cost::Rows(d * ff)));
            layers.push(layer);
        }
        let stop = sizer("stop", &[&norm(1), STOP_WGSL], &keys)?;
        let ask = head8("ask", "ask", RUN, ASK_WGSL)?;
        let follow = head8("follow", "follow", FOLLOW, FOLLOW_WGSL)?;
        let mark = build("mark", &[MARK_WGSL], &keys)?;
        let clear_objects = build("clear objects", &[CLEAR_OBJECTS_WGSL], &keys)?;
        let plan_select = sizer("plan", &[PLAN_WGSL], &keys)?;
        let mut radix = Vec::new();
        for p in 0..4 {
            let k = with(&keys, &[("SHIFT", format!("{}u", 24 - 8 * p))]);
            radix.push((build("histogram", &[HIST_WGSL], &k)?, build("pick", &[PICK_WGSL], &k)?));
        }
        let select_sum = build("select sum", &[SELECT_PRED_WGSL, SCAN_SUM_WGSL], &keys)?;
        let select_top = build("select top", &[SCAN_TOP_WGSL], &with(&keys, &[("ITEMS", "P.t".into()), ("AFTER", String::new()), ("GO", "1u".into())]))?;
        let apply = build("apply", &[RANK_WGSL, APPLY_WGSL], &keys)?;
        let encode = build(
            "encode",
            &[RAW_WGSL, ENCODE_WGSL],
            &with(
                &raw,
                &[
                    ("RAW2", format!("{}u", 2 * raw_size)),
                    ("P_FIRST", product("a", 2, "xt", raw_size, "$record_0_weight_T$", D, "lid", "$record_0_bias$")),
                    ("P_SECOND", product("b", 2, "hs", D, "$record_2_weight_T$", D, "lid", "$record_2_bias$")),
                ],
            ),
        )?;
        let face_sum = build("face sum", &[FACE_PRED_WGSL, SCAN_SUM_WGSL], &keys)?;
        let after = "atomicStore(&ctrl[NEW_FACES], carry.x); atomicStore(&ctrl[NEW_SLOTS], carry.y); set_wide(ARG_NEW, carry.x);".to_string();
        let face_top = sizer("face top", &[SCAN_TOP_WGSL], &with(&keys, &[("ITEMS", "P.f".into()), ("AFTER", after), ("GO", "atomicLoad(&ctrl[ALIVE])".into())]))?;
        let face_apply = build("face apply", &[FACE_PRED_WGSL, RANK_WGSL, FACE_APPLY_WGSL], &keys)?;
        let face_add = build("face add", &[FACE_ADD_WGSL], &keys)?;
        let end = sizer("end", &[END_WGSL], &keys)?;
        let finish = sizer("finish", &[FINISH_WGSL], &keys)?;
        let score = head8("score", "score", 1, SCORE_WGSL)?;
        // A round's rows are known once its `begin` has run: the dispatches from the round's first query, key and
        // value on are of the round.
        for r in 0..=model.steps {
            plan.push(stage(begin.clone(), Size::One, format!("begin {r}"), Cost::Fixed, r));
            for layer in &layers {
                for (p, size, name, cost) in layer {
                    plan.push(stage(p.clone(), *size, format!("{name} r{r}"), *cost, r));
                }
            }
            if r == model.steps {
                break;
            }
            if r >= 1 {
                plan.push(stage(stop.clone(), Size::One, format!("stop r{r}"), Cost::Fixed, r));
            }
            let mut push = |p: &wgpu::ComputePipeline, size: Size, name: &str, cost: Cost| plan.push(stage(p.clone(), size, format!("{name} r{r}"), cost, r));
            push(&ask, Size::Args(ARG_NOTES), "ask", Cost::Notes(head_cost));
            push(&follow, Size::Args(ARG_SLOTS), "follow", Cost::Slots(head_cost));
            push(&mark, Size::Args(ARG_TRIS), "mark", scan);
            push(&clear_objects, Size::Args(ARG_OBJECTS), "clear objects", Cost::Fixed);
            push(&plan_select, Size::One, "plan", Cost::Fixed);
            for (hist, pick) in &radix {
                push(hist, Size::Args(ARG_RADIX), "histogram", scan);
                push(pick, Size::Args(ARG_RADIX_ONE), "pick", Cost::Fixed);
            }
            push(&select_sum, Size::Args(ARG_SELECT), "select sum", scan);
            push(&select_top, Size::Args(ARG_SELECT_ONE), "select top", Cost::Fixed);
            push(&apply, Size::Args(ARG_TRIS), "apply", scan);
            push(&encode, Size::Args(ARG_TRIS8), "encode", Cost::Triangles(raw_size as f64 * d + d * d));
            push(&face_sum, Size::Args(ARG_FACES), "face sum", scan);
            push(&face_top, Size::One, "face top", Cost::Fixed);
            push(&face_apply, Size::Args(ARG_FACES), "face apply", scan);
            push(&face_add, Size::Args(ARG_NEW), "face add", Cost::Slots(8.0 * d));
            push(&end, Size::One, "end", Cost::Fixed);
        }
        plan.push(stage(finish, Size::One, "finish".to_string(), Cost::Fixed, model.steps));
        plan.push(stage(score, Size::Args(ARG_SCORE), "score".to_string(), Cost::Slots(head_cost), model.steps));
        let costs = plan.iter().map(|s| (s.cost, s.round)).collect();
        let words: Vec<u32> = values.iter().map(|x| x.to_bits()).collect();
        let weights = device.create_buffer(&wgpu::BufferDescriptor { label: Some("reader weights"), size: (4 * words.len()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        queue.write_buffer(&weights, 0, bytemuck::cast_slice(&words));
        // The first workgroup a part of an attention may start at: a word each, copied to the control block.
        let firsts: Vec<u32> = (0..model.attention.tokens_most().div_ceil(ATTEND_ROWS as usize) as u32).collect();
        let bases = device.create_buffer(&wgpu::BufferDescriptor { label: Some("attention parts"), size: (4 * firsts.len()) as u64, usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        queue.write_buffer(&bases, 0, bytemuck::cast_slice(&firsts));
        let ticks = (0..4)
            .map(|_| Ticks {
                buffer: device.create_buffer(&wgpu::BufferDescriptor { label: Some("part ticks"), size: 2 * wgpu::QUERY_SIZE as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
                state: Arc::new(AtomicU8::new(PEEK_FREE)),
            })
            .collect();
        let timer = timestamps.then(|| {
            let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("reader query"), ty: wgpu::QueryType::Timestamp, count: 2 });
            let size = 2 * wgpu::QUERY_SIZE as u64;
            let resolved = device.create_buffer(&wgpu::BufferDescriptor { label: Some("resolved"), size, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
            let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("ticks"), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            (set, resolved, read, queue.get_timestamp_period() as f64)
        });
        Ok(Reader { adapter, device, queue, weights, layout, sizes_layout, note, plan, costs, bases, ticks, steps: model.steps, cap: model.cap, unit: model.unit, attention: model.attention, timer })
    }

    /// The names of the query's dispatches in order.
    pub fn stage_names(&self) -> Vec<String> {
        self.plan.iter().map(|s| s.name.clone()).collect()
    }

    /// A scene on the GPU, its note written (one submission, waited for). A scene the model cannot read (no
    /// triangles, more than `TRIANGLES_MOST`, a note with more vectors than a pass takes) is loaded refused: its
    /// queries list nothing and say why.
    pub fn load(&self, scene: &SceneFaces) -> ReaderScene {
        let faces = scene.faces();
        let t = scene.face_triangles.last().copied().unwrap_or(0) as usize;
        let objects = scene.face_object.iter().max().map_or(0, |&o| o as usize + 1);
        let notes = t.div_ceil(RUN);
        let refused = if t == 0 {
            Some(t!("no triangles in the scene", "sahnede üçgen yok").to_string())
        } else if t > TRIANGLES_MOST {
            Some(tf!("{t} triangles; at most {TRIANGLES_MOST}", "{t} üçgen; en çok {TRIANGLES_MOST}"))
        } else if scene.face_object.len() != faces {
            Some(t!("the faces have no bodies", "yüzlerin cisimleri yok").to_string())
        } else if 1 + notes > self.attention.tokens_most() {
            Some(tf!("the note's {notes} vectors are over a pass's {} rows", "notun {notes} vektörü bir geçişin {} satırını aşar", self.attention.tokens_most()))
        } else {
            None
        };
        // A refused scene keeps its drawing buffers; its query buffers are of a scene of one triangle.
        let (tt, ff, oo, cc) = if refused.is_some() { (1, 1, 1, 1) } else { (t, faces, objects, notes) };
        let slots = (self.attention.tokens_most() - 1 - cc).min(ff).max(1);
        let rows = 1 + cc + slots;
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let buffer = |label: &str, bytes: usize, usage: wgpu::BufferUsages| self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: (bytes.max(16) as u64).next_multiple_of(4), usage, mapped_at_creation: false });
        let filled = |label: &str, data: &[u8]| {
            let b = buffer(label, data.len(), storage);
            if !data.is_empty() {
                self.queue.write_buffer(&b, 0, data);
            }
            b
        };
        let corners = filled("corners", bytemuck::cast_slice(&scene.corners));
        let face_of: Vec<u32> = (0..faces).flat_map(|f| std::iter::repeat_n(f as u32, (scene.face_triangles[f + 1] - scene.face_triangles[f]) as usize)).collect();
        let triangle_faces = filled("triangle faces", bytemuck::cast_slice(&face_of));
        let listed = buffer("listed", 4 * faces.max(1), storage);
        // The scene's raw numbers as the model divides them: the corners by the unit and the places by the count, in
        // f32 on the CPU, where the division is exact as PyTorch's (a shader's is not).
        let scaled: Vec<f32> = if refused.is_some() { vec![0.0; 9] } else { scene.corners.iter().flat_map(|c| [c[0] / self.unit, c[1] / self.unit, c[2] / self.unit]).collect() };
        let place: Vec<f32> = (0..tt).map(|k| k as f32 / tt as f32).collect();
        let tri_object: Vec<u32> = if refused.is_some() { vec![0] } else { face_of.iter().map(|&f| scene.face_object[f as usize]).collect() };
        let tri_face = if refused.is_some() { filled("tri face", bytemuck::cast_slice(&[0u32])) } else { triangle_faces.clone() };
        let face_tris = if refused.is_some() { filled("face tris", bytemuck::cast_slice(&[0u32, 1])) } else { filled("face tris", bytemuck::cast_slice(&scene.face_triangles)) };
        let face_object = if refused.is_some() { filled("face object", bytemuck::cast_slice(&[0u32])) } else { filled("face object", bytemuck::cast_slice(&scene.face_object)) };
        // The box of the corners and the counts (the camera's layers take them with the camera's numbers).
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for c in &scene.corners {
            for k in 0..3 {
                lo[k] = lo[k].min(c[k]);
                hi[k] = hi[k].max(c[k]);
            }
        }
        let ends = [lo, hi];
        let mut box_about = [0.0f32; 27];
        let mut k = 0;
        for i in 0..2 {
            for j in 0..2 {
                for m in 0..2 {
                    for (axis, end) in [i, j, m].into_iter().enumerate() {
                        box_about[k] = ends[end][axis] / self.unit;
                        k += 1;
                    }
                }
            }
        }
        box_about[24] = (t as f32).log2();
        box_about[25] = (faces as f32).log2();
        box_about[26] = (objects as f32).log2();
        let params = buffer("params", size_of::<Params>(), wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let ctrl = buffer("control", 4 * word::WORDS, storage);
        let sizes = buffer("dispatch sizes", 4 * ARG_WORDS, storage | wgpu::BufferUsages::INDIRECT);
        let sizes_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("reader sizes"), layout: &self.sizes_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: sizes.as_entire_binding() }] });
        let born = buffer("born", 4 * tt, storage);
        let flags = buffer("flags", 4 * tt, storage);
        let obj_req = buffer("objects asked", 4 * (oo + 1), storage);
        let face_slot = buffer("face slot", 4 * ff, storage);
        let slot_face = buffer("slot face", 4 * slots, storage);
        let face_new = buffer("face new", 4 * ff, storage);
        let hist = buffer("histogram", 4 * 256, storage);
        let face_logit = buffer("face logit", 4 * faces.max(1), storage);
        let buffers = [
            &params,
            &self.weights,
            &tri_face,
            &filled("tri object", bytemuck::cast_slice(&tri_object)),
            &filled("tri scaled", bytemuck::cast_slice(&scaled)),
            &filled("tri place", bytemuck::cast_slice(&place)),
            &face_tris,
            &face_object,
            &buffer("note", 4 * D * cc, storage),
            &buffer("pieces", 4 * RUN * (PIECE + 1) * cc, storage),
            &buffer("rows", 4 * D * rows, storage),
            &buffer("qkv", 4 * 3 * D * rows, storage),
            &buffer("attention", 4 * D * rows, storage),
            &buffer(
                "hidden",
                4 * (FF * rows).max(match self.attention {
                    Attention::Summary { m, .. } => summary_places(m, rows)[5],
                    Attention::Full => 0,
                }),
                storage,
            ),
            &buffer("records", 4 * D * tt, storage),
            &buffer("chance", 4 * tt, storage),
            &born,
            &flags,
            &obj_req,
            &face_slot,
            &slot_face,
            &face_new,
            &buffer("new faces", 4 * ff, storage),
            &buffer("partial", 8 * tt.max(ff).div_ceil(256), storage),
            &hist,
            &ctrl,
            &listed,
            &face_logit,
        ];
        let entries: Vec<wgpu::BindGroupEntry> = buffers.iter().enumerate().map(|(k, b)| wgpu::BindGroupEntry { binding: k as u32, resource: b.as_entire_binding() }).collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("reader scene"), layout: &self.layout, entries: &entries });
        let peek = buffer("peek", 4 * word::WORDS + 2 * wgpu::QUERY_SIZE as usize + 4 * faces.max(1), wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let budget = ((self.cap as f32 * tt as f32).floor() as u32).max(1);
        let scene = ReaderScene {
            faces,
            triangles: face_of.len() as u32,
            notes: cc as u32,
            slots: slots as u32,
            box_about,
            refused,
            params,
            born,
            ctrl,
            sizes,
            sizes_group,
            slot_face,
            face_logit,
            clears: vec![flags, obj_req, face_slot, face_new, hist],
            corners,
            triangle_faces,
            listed,
            group,
            peek,
            peek_state: Arc::new(AtomicU8::new(PEEK_FREE)),
        };
        self.write_params(&scene, &ReaderCamera([0.0; 11]), 1.0, budget, tt, ff, oo);
        if scene.refused.is_none() {
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("note") });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("note"), timestamp_writes: None });
                pass.set_bind_group(0, &scene.group, &[]);
                for (pipeline, size) in &self.note {
                    pass.set_pipeline(pipeline);
                    let (x, y) = match size {
                        Size::Tris8Load => {
                            let n = (16 * cc).div_ceil(8) as u32;
                            (n.min(32768), n.div_ceil(32768))
                        }
                        Size::Runs => (cc.div_ceil(4) as u32, 1),
                        _ => (1, 1),
                    };
                    pass.dispatch_workgroups(x, y, 1);
                }
            }
            self.queue.submit([encoder.finish()]);
        }
        scene
    }

    /// The uniform of a scene's query: its counts, the cap, the slots, the camera's numbers (the eye divided by the
    /// unit), the box and the counts.
    #[allow(clippy::too_many_arguments)]
    fn write_params(&self, scene: &ReaderScene, camera: &ReaderCamera, threshold: f32, budget: u32, t: usize, f: usize, o: usize) {
        let mut about = [0.0f32; 40];
        let c = &camera.0;
        for k in 0..3 {
            about[k] = c[k] / self.unit;
        }
        about[3..11].copy_from_slice(&c[3..11]);
        about[11..38].copy_from_slice(&scene.box_about);
        let params = Params {
            t: t as u32,
            f: f as u32,
            o: o as u32,
            c: scene.notes,
            budget,
            slots: scene.slots,
            tokens_most: self.attention.tokens_most() as u32,
            steps: self.steps as u32,
            threshold,
            pad: [0; 3],
            about,
        };
        self.queue.write_buffer(&scene.params, 0, bytemuck::bytes_of(&params));
    }

    /// A query of a loaded scene put in an encoder: the camera and threshold written, the query's buffers cleared, one
    /// compute pass, timed if `timed` and the device takes timestamps. The list is written as a mask over the faces
    /// (`ReaderScene::listed`); nothing is read back.
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, scene: &ReaderScene, camera: &ReaderCamera, threshold: f32, timed: bool) {
        encoder.clear_buffer(&scene.listed, 0, None);
        if scene.refused.is_some() {
            return;
        }
        self.begin(encoder, scene, camera, threshold);
        let timestamp_writes = self.timer.as_ref().filter(|_| timed).map(|(set, ..)| wgpu::ComputePassTimestampWrites { query_set: set, beginning_of_pass_write_index: Some(0), end_of_pass_write_index: Some(1) });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("reader query"), timestamp_writes });
        for stage in &self.plan {
            self.dispatch(&mut pass, &stage.pipeline, stage.size, scene);
        }
    }

    /// A query's start put in an encoder: the camera and threshold written and the query's buffers cleared.
    fn begin(&self, encoder: &mut wgpu::CommandEncoder, scene: &ReaderScene, camera: &ReaderCamera, threshold: f32) {
        let (t, f) = (scene.triangles as usize, scene.faces);
        let o = (scene.box_about[26].exp2().round() as usize).max(1);
        let budget = ((self.cap as f32 * t as f32).floor() as u32).max(1);
        self.write_params(scene, camera, threshold, budget, t, f, o);
        encoder.clear_buffer(&scene.born, 0, None);
        for b in &scene.clears {
            encoder.clear_buffer(b, 0, None);
        }
    }

    /// A query that is spread over frames (K124): nothing is put on the GPU until a frame takes a part of it
    /// (`advance`).
    pub fn flight(&self, scene: &ReaderScene, camera: &ReaderCamera, threshold: f32) -> Flight {
        let rows = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("flight rows"), size: 4 * word::WORDS as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Flight { camera: *camera, threshold, course: Course::new(scene.notes), started: false, rows, rows_state: Arc::new(AtomicU8::new(PEEK_FREE)), frames: 0, began: std::time::Instant::now() }
    }

    /// The time a whole query of a scene takes at most (ms), at a pace: every round's attention over the camera's
    /// vector, the note's vectors and as many faces as the scene's rows hold.
    pub fn longest_ms(&self, scene: &ReaderScene, pace: &Pace) -> f64 {
        let rows = (1 + scene.notes + scene.slots) as f64;
        let work: f64 = self
            .costs
            .iter()
            .map(|(cost, _)| match cost {
                Cost::Attend => PAIR * rows * rows,
                Cost::Known(k) => k * rows,
                _ => 0.0,
            })
            .sum();
        self.plan.len() as f64 * DISPATCH_MS + work * pace.rate
    }

    /// A frame's part of a query in flight put in an encoder (K124): the dispatches of the plan from where the
    /// flight stands that are expected to fit `budget` ms on the GPU at the pace (`Course::take`), the attention by
    /// the workgroups that fit, each part of it in a pass of its own after its first workgroup is copied to the
    /// control block. Between the rounds the control block is copied to be read (`Flight::map_rows` once the
    /// encoder is submitted): the next round's rows size its attention's parts, and a frame takes nothing while
    /// they are on their way. The answer is the whole query's: the same dispatches run in the same order over the
    /// same rows. With `timed` and timestamps, the first pass's beginning and the last pass's end are stamped.
    pub fn advance(&self, encoder: &mut wgpu::CommandEncoder, scene: &ReaderScene, flight: &mut Flight, pace: &Pace, budget: f64, timed: bool) -> Advanced {
        flight.frames += 1;
        if !flight.started {
            flight.started = true;
            encoder.clear_buffer(&scene.listed, 0, None);
            if scene.refused.is_some() {
                flight.course.at = self.costs.len();
                return Advanced { finished: true, ..Advanced::default() };
            }
            self.begin(encoder, scene, &flight.camera, flight.threshold);
        }
        if flight.course.reading {
            let _ = self.device.poll(wgpu::PollType::Poll);
            if flight.rows_state.load(Ordering::Acquire) != PEEK_READY {
                return Advanced::default();
            }
            let rows = flight.rows.slice(..).get_mapped_range().ok().map(|bytes| {
                let at = 4 * word::TOKENS as usize;
                u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
            });
            flight.rows.unmap();
            flight.rows_state.store(PEEK_FREE, Ordering::Release);
            // A block that does not map ends the rounds: the query lists what it has read.
            flight.course.rows_read(rows.unwrap_or(0));
        }
        let (ops, predicted) = flight.course.take(&self.costs, scene.notes, scene.triangles, budget, pace.rate);
        let set = self.timer.as_ref().filter(|_| timed && ops.iter().any(|op| !matches!(op, Op::Rows))).map(|(set, ..)| set);
        // The dispatches between two parts of an attention share a pass; a part of an attention has a pass of its
        // own, after its first workgroup is copied to the control block. The first pass stamps its beginning and the
        // last its end.
        let mut pass: Option<wgpu::ComputePass<'static>> = None;
        let mut fresh = true;
        let mut stamps = |end: bool| {
            let begin = std::mem::take(&mut fresh);
            set.filter(|_| begin || end).map(|set| wgpu::ComputePassTimestampWrites { query_set: set, beginning_of_pass_write_index: begin.then_some(0), end_of_pass_write_index: end.then_some(1) })
        };
        for (k, op) in ops.iter().enumerate() {
            match *op {
                Op::Rows => {
                    pass = None;
                    if flight.rows_state.compare_exchange(PEEK_FREE, PEEK_COPIED, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                        encoder.copy_buffer_to_buffer(&scene.ctrl, 0, &flight.rows, 0, 4 * word::WORDS as u64);
                    } else {
                        flight.course.reading = false;
                    }
                }
                Op::Run(at) => {
                    if pass.is_none() {
                        // The pass takes the dispatches up to the next part of an attention: the frame's last if none follows.
                        let end = !ops[k + 1..].iter().any(|op| matches!(op, Op::Attend { .. }));
                        pass = Some(encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("reader part"), timestamp_writes: stamps(end) }).forget_lifetime());
                    }
                    let stage = &self.plan[at];
                    self.dispatch(pass.as_mut().unwrap(), &stage.pipeline, stage.size, scene);
                }
                Op::Attend { at, first, groups } => {
                    pass = None;
                    encoder.copy_buffer_to_buffer(&self.bases, 4 * first as u64, &scene.ctrl, 4 * word::PART as u64, 4);
                    let end = ops[k + 1..].iter().all(|op| matches!(op, Op::Rows));
                    let mut part = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("reader attention"), timestamp_writes: stamps(end) });
                    part.set_pipeline(&self.plan[at].pipeline);
                    part.set_bind_group(0, &scene.group, &[]);
                    part.dispatch_workgroups(groups, HEADS as u32, 1);
                }
            }
        }
        drop(pass);
        Advanced { finished: flight.course.finished(&self.costs), predicted, timed: set.is_some() }
    }

    /// The timestamps of a frame's part (`advance`, timed) resolved and copied, in the frame's encoder, to a buffer
    /// they are read from without waiting: which buffer (`map_ticks` once the encoder is submitted), or none while
    /// every buffer is still being read (the part goes untimed).
    pub fn copy_ticks(&self, encoder: &mut wgpu::CommandEncoder) -> Option<usize> {
        let (set, resolved, ..) = self.timer.as_ref()?;
        let k = self.ticks.iter().position(|t| t.state.compare_exchange(PEEK_FREE, PEEK_COPIED, Ordering::AcqRel, Ordering::Acquire).is_ok())?;
        encoder.resolve_query_set(set, 0..2, resolved, 0);
        encoder.copy_buffer_to_buffer(resolved, 0, &self.ticks[k].buffer, 0, 2 * wgpu::QUERY_SIZE as u64);
        Some(k)
    }

    /// Starts reading the timestamps `copy_ticks` copied, once their encoder is submitted.
    pub fn map_ticks(&self, k: usize) {
        let ticks = &self.ticks[k];
        if ticks.state.compare_exchange(PEEK_COPIED, PEEK_MAPPING, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            let state = Arc::clone(&ticks.state);
            ticks.buffer.slice(..).map_async(wgpu::MapMode::Read, move |done| state.store(if done.is_ok() { PEEK_READY } else { PEEK_FREE }, Ordering::Release));
        }
    }

    /// The GPU times (ms) of the frames' parts whose timestamps have come, by buffer: the device is polled without
    /// waiting.
    pub fn take_ticks(&self) -> Vec<(usize, f64)> {
        let Some((.., period)) = &self.timer else { return Vec::new() };
        let _ = self.device.poll(wgpu::PollType::Poll);
        let mut taken = Vec::new();
        for (k, ticks) in self.ticks.iter().enumerate() {
            if ticks.state.load(Ordering::Acquire) != PEEK_READY {
                continue;
            }
            if let Ok(bytes) = ticks.buffer.slice(..).get_mapped_range() {
                let t: Vec<u64> = bytes.as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b)).collect();
                taken.push((k, t[1].saturating_sub(t[0]) as f64 * period / 1e6));
            }
            ticks.buffer.unmap();
            ticks.state.store(PEEK_FREE, Ordering::Release);
        }
        taken
    }

    /// A dispatch of the query: its pipeline and bind groups (the sizes too for a shader that sizes the dispatches,
    /// which is dispatched directly), sized as `plan` says.
    fn dispatch(&self, pass: &mut wgpu::ComputePass, pipeline: &wgpu::ComputePipeline, size: Size, scene: &ReaderScene) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &scene.group, &[]);
        match size {
            Size::One => {
                pass.set_bind_group(1, &scene.sizes_group, &[]);
                pass.dispatch_workgroups(1, 1, 1);
            }
            Size::Notes => {
                let n = (scene.notes as usize * D).div_ceil(256) as u32;
                pass.dispatch_workgroups(n.min(32768), n.div_ceil(32768), 1);
            }
            Size::Args(at) => pass.dispatch_workgroups_indirect(&scene.sizes, 4 * at as u64),
            Size::Tris8Load | Size::Runs => {}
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

    /// The answer of the last query of a scene copied, in an encoder, to the buffer it is read from without waiting:
    /// the control words, the timestamps the last timed pass resolved and the list's mask. False while the buffer is
    /// still being read. After the encoder is submitted, `map_peek`.
    pub fn copy_peek(&self, encoder: &mut wgpu::CommandEncoder, scene: &ReaderScene) -> bool {
        if scene.peek_state.compare_exchange(PEEK_FREE, PEEK_COPIED, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return false;
        }
        let (count, ticks) = (4 * word::WORDS as u64, 2 * wgpu::QUERY_SIZE as u64);
        encoder.copy_buffer_to_buffer(&scene.ctrl, 0, &scene.peek, 0, count);
        if let Some((_, resolved, ..)) = &self.timer {
            encoder.copy_buffer_to_buffer(resolved, 0, &scene.peek, count, ticks);
        }
        encoder.copy_buffer_to_buffer(&scene.listed, 0, &scene.peek, count + ticks, 4 * scene.faces.max(1) as u64);
        true
    }

    /// Starts reading what `copy_peek` copied, once its encoder is submitted.
    pub fn map_peek(&self, scene: &ReaderScene) {
        if scene.peek_state.compare_exchange(PEEK_COPIED, PEEK_MAPPING, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            let state = Arc::clone(&scene.peek_state);
            scene.peek.slice(..).map_async(wgpu::MapMode::Read, move |done| state.store(if done.is_ok() { PEEK_READY } else { PEEK_FREE }, Ordering::Release));
        }
    }

    /// The answer `map_peek` reads, once it is there: the device is polled without waiting.
    pub fn take_peek(&self, scene: &ReaderScene) -> Option<Peek> {
        let _ = self.device.poll(wgpu::PollType::Poll);
        if scene.peek_state.load(Ordering::Acquire) != PEEK_READY {
            return None;
        }
        let peek = scene.peek.slice(..).get_mapped_range().ok().map(|bytes| {
            let ctrl: Vec<u32> = bytes[..4 * word::WORDS].as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
            let at = 4 * word::WORDS;
            let ticks: Vec<u64> = bytes[at..at + 16].as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b)).collect();
            let mask = &bytes[at + 2 * wgpu::QUERY_SIZE as usize..][..4 * scene.faces];
            Peek {
                faces_read: ctrl[word::SLOTS as usize],
                triangles_read: ctrl[word::READ as usize],
                triangles: scene.triangles,
                passes: ctrl[word::LAST as usize] + 1,
                refused: ctrl[word::REFUSED as usize],
                most: self.attention.tokens_most() as u32,
                listed: mask.as_chunks::<4>().0.iter().enumerate().filter(|(_, w)| u32::from_le_bytes(**w) == 1).map(|(f, _)| f as u32).collect(),
                gpu_ms: self.timer.as_ref().map(|t| ticks[1].saturating_sub(ticks[0]) as f64 * t.3 / 1e6),
                spread: None,
            }
        });
        scene.peek.unmap();
        scene.peek_state.store(PEEK_FREE, Ordering::Release);
        peek
    }

    /// A view of a loaded scene: the pass, then the answer read back (the parity).
    pub fn query(&self, scene: &ReaderScene, camera: &ReaderCamera, threshold: f32) -> Result<Answer, String> {
        let t0 = std::time::Instant::now();
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("reader query") });
        self.encode(&mut encoder, scene, camera, threshold, true);
        self.answer(scene, encoder, t0, true)
    }

    /// A view of a loaded scene asked as a window's frames ask it (K124; the parity of the spread query): a part
    /// within `budget` ms a submission, the control block waited for between the rounds, then the answer read back.
    /// Its GPU time is the sum of its parts'; `Answer::parts` counts the submissions that took a part.
    pub fn query_spread(&self, scene: &ReaderScene, camera: &ReaderCamera, threshold: f32, budget: f64) -> Result<Answer, String> {
        let t0 = std::time::Instant::now();
        let pace = Pace::default();
        let mut flight = self.flight(scene, camera, threshold);
        let (mut gpu, mut parts) = (0.0, 0);
        loop {
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("reader part") });
            let advanced = self.advance(&mut encoder, scene, &mut flight, &pace, budget, true);
            parts += advanced.timed as u32;
            if advanced.finished {
                let mut answer = self.answer(scene, encoder, t0, advanced.timed)?;
                answer.gpu_ms = answer.gpu_ms.map(|ms| ms + gpu).or(self.timer.is_some().then_some(gpu));
                answer.parts = parts;
                return Ok(answer);
            }
            if advanced.timed {
                self.resolve_timer(&mut encoder);
            }
            self.queue.submit([encoder.finish()]);
            flight.map_rows();
            if advanced.timed {
                gpu += self.read_timer()?.unwrap_or(0.0);
            } else {
                self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the GPU did not answer: {e}"))?;
            }
        }
    }

    /// The answer of the query an encoder holds (its last part, of a spread one): the encoder submitted with the
    /// copies of what the query wrote, and those read back. `timed`: the encoder's passes stamped the timer.
    fn answer(&self, scene: &ReaderScene, mut encoder: wgpu::CommandEncoder, t0: std::time::Instant, timed: bool) -> Result<Answer, String> {
        let (tt, ff) = (scene.triangles.max(1) as u64, scene.faces.max(1) as u64);
        let slots = scene.slots as u64;
        let ctrl_bytes = 4 * word::WORDS as u64;
        let read = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("answer"), size: ctrl_bytes + 4 * (tt + slots + 2 * ff), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        encoder.copy_buffer_to_buffer(&scene.ctrl, 0, &read, 0, ctrl_bytes);
        if scene.refused.is_none() {
            encoder.copy_buffer_to_buffer(&scene.born, 0, &read, ctrl_bytes, 4 * tt);
            encoder.copy_buffer_to_buffer(&scene.slot_face, 0, &read, ctrl_bytes + 4 * tt, 4 * slots);
            encoder.copy_buffer_to_buffer(&scene.face_logit, 0, &read, ctrl_bytes + 4 * (tt + slots), 4 * ff);
        }
        encoder.copy_buffer_to_buffer(&scene.listed, 0, &read, ctrl_bytes + 4 * (tt + slots + ff), 4 * ff);
        if timed {
            self.resolve_timer(&mut encoder);
        }
        self.queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the GPU did not answer: {e}"))?;
        let mut answer = Answer::default();
        {
            let bytes = slice.get_mapped_range().map_err(|e| format!("the answer does not map: {e}"))?;
            let words: Vec<u32> = bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
            let ctrl = &words[..word::WORDS];
            answer.last = ctrl[word::LAST as usize];
            answer.refused = ctrl[word::REFUSED as usize];
            if scene.refused.is_none() {
                let at = word::WORDS;
                answer.born = words[at..at + tt as usize].to_vec();
                let n = (ctrl[word::SLOTS as usize] as usize).min(slots as usize);
                let slot_face = &words[at + tt as usize..at + tt as usize + n];
                let logits = &words[at + (tt + slots) as usize..at + (tt + slots + ff) as usize];
                answer.faces = slot_face.iter().map(|&f| (f, f32::from_bits(logits[f as usize]))).collect();
                answer.faces.sort_by_key(|&(f, _)| f);
            }
            let mask = &words[word::WORDS + (tt + slots + ff) as usize..];
            answer.listed = mask.iter().take(scene.faces).enumerate().filter(|(_, w)| **w == 1).map(|(f, _)| f as u32).collect();
        }
        read.unmap();
        answer.trip_ms = t0.elapsed().as_secs_f64() * 1e3;
        answer.gpu_ms = if timed { self.read_timer()? } else { None };
        Ok(answer)
    }

    /// The dispatches of a query each in a pass of its own, timed on the GPU: ms by dispatch (`stage_names`). None
    /// without timestamps.
    pub fn stages(&self, scene: &ReaderScene, camera: &ReaderCamera, threshold: f32) -> Result<Option<Vec<f64>>, String> {
        if self.timer.is_none() || scene.refused.is_some() {
            return Ok(None);
        }
        let k = self.plan.len();
        let set = self.device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("stages"), ty: wgpu::QueryType::Timestamp, count: 2 * k as u32 });
        let size = 2 * k as u64 * wgpu::QUERY_SIZE as u64;
        let resolved = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("stages"), size, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("stage ticks"), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let (t, f) = (scene.triangles as usize, scene.faces);
        let o = (scene.box_about[26].exp2().round() as usize).max(1);
        let budget = ((self.cap as f32 * t as f32).floor() as u32).max(1);
        self.write_params(scene, camera, threshold, budget, t, f, o);
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("stages") });
        encoder.clear_buffer(&scene.listed, 0, None);
        encoder.clear_buffer(&scene.born, 0, None);
        for b in &scene.clears {
            encoder.clear_buffer(b, 0, None);
        }
        for (j, stage) in self.plan.iter().enumerate() {
            let timestamp_writes = Some(wgpu::ComputePassTimestampWrites { query_set: &set, beginning_of_pass_write_index: Some(2 * j as u32), end_of_pass_write_index: Some(2 * j as u32 + 1) });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes });
            self.dispatch(&mut pass, &stage.pipeline, stage.size, scene);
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
}

/// The limits a device of the reading model asks for: the card's buffers as large as it takes them (as the window's),
/// and as many storage buffers a shader as the reading model binds.
pub fn limits(card: &wgpu::Limits) -> wgpu::Limits {
    wgpu::Limits {
        max_buffer_size: card.max_buffer_size,
        max_storage_buffer_binding_size: card.max_storage_buffer_binding_size,
        max_storage_buffers_per_shader_stage: card.max_storage_buffers_per_shader_stage.max(wgpu::Limits::default().max_storage_buffers_per_shader_stage),
        max_buffers_and_acceleration_structures_per_shader_stage: card.max_buffers_and_acceleration_structures_per_shader_stage.max(wgpu::Limits::default().max_buffers_and_acceleration_structures_per_shader_stage),
        ..wgpu::Limits::default()
    }
}

/// The parity (`--reader-parity`; docs/mimari/okuyan-model-cikarim.md "5."): the views `reader.py --export` answered
/// with PyTorch (`parity.tsv` and its arrays) asked again on the GPU, each at the model's threshold. By view: whether the
/// triangles read and their rounds are the same, the largest difference of the score logits of the faces both read,
/// whether the lists are the same; by cell the counts, the GPU times and the views that differ.
pub fn parity_report(export: &Path, backend: Option<Backend>, verbose: bool, stages: bool, spread: Option<f64>) -> Result<(), String> {
    let model = ReaderModel::load(export)?;
    let reader = Reader::new(backend, &model)?;
    let text = std::fs::read_to_string(export.join("parity.tsv")).map_err(|e| format!("{}: {e}", export.join("parity.tsv").display()))?;
    let born = read_npy(&export.join("parity_born.npy"))?.i32s()?;
    let faces = read_npy(&export.join("parity_face.npy"))?.i32s()?;
    let logits = read_npy(&export.join("parity_logit.npy"))?.f32s()?;
    let reads = read_npy(&export.join("parity_reads.npy"))?.i64s()?;
    let counts = read_npy(&export.join("parity_faces.npy"))?.i64s()?;
    println!("adapter {}; model {} ({} layers, {} steps, cap {}, threshold {})", reader.adapter, export.display(), model.layers, model.steps, model.cap, model.threshold);
    if let Some(budget) = spread {
        println!("each query spread over submissions of {budget} ms at most, as a window's frames take it (K124)");
    }
    let mut splits: HashMap<String, crate::infer::Split> = HashMap::new();
    let mut loaded: Option<(String, ReaderScene)> = None;
    // By cell: views, same reads, same lists; the largest logit difference where the reads are the same; GPU ms; the
    // most parts a spread query took.
    struct Cell {
        name: String,
        counts: [usize; 3],
        most: f32,
        times: Vec<f64>,
        parts: u32,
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
        if loaded.as_ref().is_none_or(|(k, _)| *k != key) {
            let (_, faces) = split.scene(s);
            loaded = Some((key, reader.load(&faces)));
        }
        let scene = &loaded.as_ref().unwrap().1;
        let camera = ReaderCamera::of(&split.view_camera[11 * view..11 * view + 11]);
        let answer = match spread {
            Some(budget) => reader.query_spread(scene, &camera, model.threshold, budget)?,
            None => reader.query(scene, &camera, model.threshold)?,
        };
        // The first view of each cell, by dispatch: where its time goes.
        if stages && by_cell.last().is_none_or(|c| c.name != cell)
            && let Some(ms) = reader.stages(scene, &camera, model.threshold)?
        {
            let mut by_name: Vec<(String, f64)> = Vec::new();
            for (name, t) in reader.stage_names().into_iter().zip(ms) {
                let key = name.split(" r").next().unwrap_or(&name).to_string();
                match by_name.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, sum)) => *sum += t,
                    None => by_name.push((key, t)),
                }
            }
            let total: f64 = by_name.iter().map(|(_, t)| t).sum();
            by_name.sort_by(|a, b| b.1.total_cmp(&a.1));
            println!("{cell} {scene_name} view {view}: {total:.3} ms in its dispatches one by one; {}", by_name.iter().take(12).map(|(k, t)| format!("{k} {t:.3}")).collect::<Vec<_>>().join(", "));
        }
        // PyTorch's answer.
        let (b0, b1) = (reads[k] as usize, reads[k + 1] as usize);
        let mut want_born = vec![0u32; scene.triangles as usize];
        for p in b0..b1 {
            want_born[born[2 * p] as usize] = born[2 * p + 1] as u32;
        }
        let (f0, f1) = (counts[k] as usize, counts[k + 1] as usize);
        let want: Vec<(u32, f32)> = (f0..f1).map(|p| (faces[p] as u32, logits[p])).collect();
        let same_reads = answer.born == want_born && answer.last == last;
        let mut most = 0.0f32;
        if same_reads {
            for ((fa, la), (fb, lb)) in answer.faces.iter().zip(&want) {
                if fa == fb {
                    most = most.max((la - lb).abs());
                }
            }
        }
        let threshold_logit = (model.threshold / (1.0 - model.threshold)).ln();
        let want_list: Vec<u32> = want.iter().filter(|(_, l)| 1.0 / (1.0 + (-l).exp()) >= model.threshold).map(|(f, _)| *f).collect();
        let same_list = answer.listed == want_list;
        if verbose || !same_reads {
            let differ = answer.born.iter().zip(&want_born).filter(|(a, b)| a != b).count();
            let near = want.iter().map(|(_, l)| (l - threshold_logit).abs()).fold(f32::INFINITY, f32::min);
            println!(
                "{cell} {scene_name} view {view}: passes {} (PyTorch {}), triangles read {} (PyTorch {}), differing {differ}, faces {} (PyTorch {}), list {} (PyTorch {}){}, logit difference {most:.2e}, nearest logit to the threshold {near:.2e}, GPU {:.3} ms",
                answer.last + 1,
                last + 1,
                answer.born.iter().filter(|&&b| b != 0).count(),
                b1 - b0,
                answer.faces.len(),
                want.len(),
                answer.listed.len(),
                want_list.len(),
                if same_list { "" } else { " DIFFERS" },
                answer.gpu_ms.unwrap_or(f64::NAN)
            );
        }
        if by_cell.last().is_none_or(|c| c.name != cell) {
            by_cell.push(Cell { name: cell.to_string(), counts: [0; 3], most: 0.0, times: Vec::new(), parts: 0 });
        }
        let c = by_cell.last_mut().unwrap();
        c.counts[0] += 1;
        c.counts[1] += same_reads as usize;
        c.counts[2] += same_list as usize;
        c.most = c.most.max(most);
        c.times.push(answer.gpu_ms.unwrap_or(answer.trip_ms));
        c.parts = c.parts.max(answer.parts);
    }
    println!("{:<12} {:>6} {:>12} {:>12} {:>14} {:>10} {:>10}{}", "cell", "views", "same reads", "same list", "logit diff", "GPU ms", "most ms", if spread.is_some() { "   most parts" } else { "" });
    for Cell { name: cell, counts: [views, reads, lists], most, times, parts } in &by_cell {
        let mut sorted = times.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted[sorted.len() / 2];
        let parts = if spread.is_some() { format!(" {parts:>12}") } else { String::new() };
        println!("{cell:<12} {views:>6} {reads:>12} {lists:>12} {most:>14.2e} {median:>10.3} {:>10.3}{parts}", sorted.last().copied().unwrap_or(0.0));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sines_hold_to_f64_however_large_the_argument() {
        // The integer reduction past a quarter turn: arguments as a triangle's index times its frequency are (a
        // million and more); the polynomials alone within it. The worst error stays near f32's resolution.
        let mut worst = 0.0f64;
        let mut x = 0x1234_5678u32;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        let mut values: Vec<f32> = [std::f32::consts::FRAC_PI_4, -std::f32::consts::FRAC_PI_4, std::f32::consts::FRAC_PI_2, std::f32::consts::PI, -std::f32::consts::PI, std::f32::consts::TAU].into();
        values.extend([0.0, 1e-8, -1e-8, 0.5, 0.785, 1.0, 1e5, 12868.0, 100.0, 942_477.8, -1_000_000.0, 3_000_000.0, 16_777_215.0]);
        for _ in 0..200_000 {
            let e = (next() % 26) as i32 - 4;
            let m = (next() as f32 / u32::MAX as f32) * 2.0 - 1.0;
            values.push(m * 2f32.powi(e));
        }
        let mut at = 0.0f32;
        for &a in &values {
            let (s, c) = sincos(a);
            let (ws, wc) = (a as f64).sin_cos();
            let e = (s as f64 - ws).abs().max((c as f64 - wc).abs());
            if e > worst {
                (worst, at) = (e, a);
            }
        }
        assert!(worst < 3e-7, "the worst error {worst:e} at {at:e}: {:?} where f64 has {:?}", sincos(at), (at as f64).sin_cos());
    }

    #[test]
    fn a_shader_takes_its_numbers_by_name() {
        let values: HashMap<String, String> = [("a".to_string(), "12".to_string()), ("b_T".to_string(), "7u".to_string())].into();
        let text = source(&["x = W[$a$ + $b_T$];"], &values).unwrap();
        assert!(text.ends_with("x = W[12 + 7u];"));
        assert!(source(&["$c$"], &values).unwrap_err().contains("c has no value"));
        assert!(source(&["$a"], &values).is_err());
    }

    #[test]
    fn a_camera_is_made_an_orthonormal_frame() {
        let c = ReaderCamera::looking([1.0, 2.0, 3.0], [0.0, 0.0, -2.0], [0.0, 3.0, 0.5], std::f32::consts::FRAC_PI_3, 1.7777778);
        assert_eq!(&c.0[..3], &[1.0, 2.0, 3.0]);
        assert_eq!(&c.0[3..6], &[0.0, 0.0, -1.0]);
        assert_eq!(&c.0[6..9], &[0.0, 1.0, 0.0]);
        assert_eq!(&c.0[9..], &[std::f32::consts::FRAC_PI_3, 1.7777778]);
    }

    /// A plan of three rounds shaped as the model's: light dispatches around each layer's attention, then the score.
    fn rounds() -> Vec<(Cost, usize)> {
        let mut plan = vec![(Cost::Fixed, 0), (Cost::Notes(128.0), 0)];
        for r in 0..3 {
            plan.push((Cost::Fixed, r));
            for _ in 0..2 {
                plan.extend([(Cost::Rows(49_152.0), r), (Cost::Attend, r), (Cost::Rows(16_384.0), r)]);
            }
            plan.push((Cost::Triangles(8.0), r));
        }
        plan.push((Cost::Slots(18_000.0), 2));
        plan
    }

    #[test]
    fn a_flight_takes_each_dispatch_once_within_the_frames_budgets() {
        // K124: a query of three rounds flown at each budget. Its first round has the camera's vector and the note's
        // 3,000; the second is read to have 20,001 rows; the third none: the query has ended.
        let plan = rounds();
        let (notes, triangles, rate) = (3_000, 48_000, 4.5e-10);
        let mut frames_by_budget = Vec::new();
        for budget in [0.05, 1.0, 8.0, 1e9] {
            let mut course = Course::new(notes);
            let mut read = [20_001u32, 0].into_iter();
            let (mut ran, mut parts, mut frames) = (Vec::new(), Vec::<(usize, u32, u32, u32)>::new(), 0);
            while !course.finished(&plan) {
                if course.reading {
                    course.rows_read(read.next().expect("two rounds are read"));
                }
                let rows = course.rows;
                let (ops, spent) = course.take(&plan, notes, triangles, budget, rate);
                frames += 1;
                assert!(!ops.is_empty() || course.finished(&plan), "budget {budget}: a frame takes something");
                // A frame stays within its budget unless the one thing it takes is longer.
                let taken = ops.iter().filter(|op| !matches!(op, Op::Rows)).count();
                assert!(spent <= budget + 1e-9 || taken == 1, "budget {budget}: {spent} ms in {taken} dispatches");
                for (k, op) in ops.iter().enumerate() {
                    match *op {
                        Op::Run(at) => ran.push(at),
                        Op::Attend { at, first, groups } => parts.push((at, first, groups, rows)),
                        // The block is read after everything the frame takes, and nothing follows it.
                        Op::Rows => assert_eq!(k, ops.len() - 1),
                    }
                }
            }
            assert_eq!(read.next(), None, "budget {budget}: both rounds were read");
            // Every dispatch but the attentions ran once, in the plan's order.
            let light: Vec<usize> = (0..plan.len()).filter(|&at| plan[at].0 != Cost::Attend).collect();
            assert_eq!(ran, light, "budget {budget}");
            // The attentions of the two rounds with rows: each one's parts follow one another and cover its
            // workgroups once; the third round's are passed over.
            let attends: Vec<usize> = (0..plan.len()).filter(|&at| plan[at].0 == Cost::Attend).collect();
            for (n, &at) in attends.iter().enumerate() {
                let of: Vec<_> = parts.iter().filter(|p| p.0 == at).collect();
                if n >= 4 {
                    assert!(of.is_empty(), "budget {budget}: the attention {n} has no rows");
                    continue;
                }
                let rows = if n < 2 { 3_001u32 } else { 20_001 };
                let mut next = 0;
                for &&(_, first, groups, known) in &of {
                    assert_eq!((first, known), (next, rows), "budget {budget}: the attention {n}");
                    assert!(groups > 0);
                    next += groups;
                }
                assert_eq!(next, rows.div_ceil(ATTEND_ROWS), "budget {budget}: the attention {n}");
            }
            frames_by_budget.push(frames);
        }
        // Without a budget to keep, a frame ends only where a round's rows are read: three frames. A smaller budget
        // takes more frames.
        assert_eq!(frames_by_budget[3], 3);
        assert!(frames_by_budget[0] > frames_by_budget[1] && frames_by_budget[1] > frames_by_budget[2] && frames_by_budget[2] > 3, "{frames_by_budget:?}");
    }

    #[test]
    fn a_flight_of_the_summary_form_reads_each_rounds_rows_before_its_attention() {
        // T3.4s: the summary form's attention costs by row of its round and is taken whole. A query of three rounds
        // (rows read: 20,001, then none) flown at each budget: the rows of a round are read just before its first
        // dispatch by row of the round, every dispatch runs once in the plan's order, and those by row of the round
        // after the query's end are passed over.
        let mut plan = vec![(Cost::Fixed, 0), (Cost::Notes(128.0), 0)];
        for r in 0..3 {
            plan.push((Cost::Fixed, r));
            for _ in 0..2 {
                plan.extend([(Cost::Rows(49_152.0), r), (Cost::Known(16_384.0), r), (Cost::Fixed, r), (Cost::Known(16_640.0), r), (Cost::Rows(16_384.0), r)]);
            }
            plan.push((Cost::Triangles(8.0), r));
        }
        plan.push((Cost::Slots(18_000.0), 2));
        let known = |at: usize| matches!(plan[at].0, Cost::Known(_));
        let (notes, triangles, rate) = (3_000, 48_000, 4.5e-10);
        for budget in [0.05, 1.0, 8.0, 1e9] {
            let mut course = Course::new(notes);
            let mut read = [20_001u32, 0].into_iter();
            let (mut ran, mut reads) = (Vec::new(), Vec::new());
            while !course.finished(&plan) {
                if course.reading {
                    course.rows_read(read.next().expect("two rounds are read"));
                }
                let (ops, spent) = course.take(&plan, notes, triangles, budget, rate);
                let taken = ops.iter().filter(|op| !matches!(op, Op::Rows)).count();
                assert!(spent <= budget + 1e-9 || taken == 1, "budget {budget}: {spent} ms in {taken} dispatches");
                for op in &ops {
                    match *op {
                        Op::Run(at) => ran.push(at),
                        Op::Attend { .. } => panic!("budget {budget}: the summary form has no attention by pairs"),
                        Op::Rows => reads.push(course.at),
                    }
                }
            }
            assert_eq!(read.next(), None, "budget {budget}: both rounds were read");
            let firsts: Vec<usize> = [1, 2].into_iter().map(|r| (0..plan.len()).find(|&at| plan[at].1 == r && known(at)).unwrap()).collect();
            assert_eq!(reads, firsts, "budget {budget}");
            let want: Vec<usize> = (0..plan.len()).filter(|&at| !(plan[at].1 == 2 && known(at))).collect();
            assert_eq!(ran, want, "budget {budget}");
        }
    }

    #[test]
    fn the_pace_learns_from_the_parts_it_timed() {
        // A part that took twice what was expected moves the rate up, a quarter of the way in ratio; many of them
        // bring it there. A part too short to tell, or one without a time, leaves it.
        let mut pace = Pace::default();
        let start = pace.rate;
        pace.learn(4.0, 8.0);
        assert!((pace.rate / start - 2f64.powf(0.25)).abs() < 1e-12);
        for _ in 0..40 {
            pace.learn(4.0 * pace.rate / start, 8.0);
        }
        assert!((pace.rate / start - 2.0).abs() < 1e-3, "{}", pace.rate / start);
        let before = pace;
        pace.learn(0.2, 5.0);
        pace.learn(4.0, 0.0);
        assert_eq!(pace, before);
    }
}
