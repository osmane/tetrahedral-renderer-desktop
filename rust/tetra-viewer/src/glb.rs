//! The glb reader (T0.7a; kaynak:docs/mimari/glb-ice-aktarma.md "Okuyucu"): the reader of the source project
//! (kaynak:web/js/glb.js) in Rust (K6). It takes the bytes of a file and opens none, and needs no window. It reads the
//! mesh instances of the scene as objects: their world positions (f64) and triangle indices. Every geometric decision
//! (mapping, rounding, welding, checks, orientation) is the core's: a mirrored node gives an inward surface that the
//! core turns with a warning.
//!
//! The positions are those of the source project's reader bit for bit: the world matrix is built and multiplied in
//! f64 in the same order, and a position is transformed with the same sums. The JSON chunk is read by `json.rs` and
//! the data of a `data:` address by the base64 reader below; there is no outside crate (K8).

use tetra::surface::{ObjectInput, split_into_parts};

use crate::json::Json;

const MAGIC: u32 = 0x4654_6c67; // 'glTF'
const CHUNK_JSON: u32 = 0x4e4f_534a;
const CHUNK_BIN: u32 = 0x004e_4942;

/// Refused for good (kaynak K15), with what they are.
const REJECTED_EXTENSIONS: [(&str, &str); 4] = [
    ("KHR_draco_mesh_compression", "Draco compression"),
    ("EXT_meshopt_compression", "meshopt compression"),
    ("KHR_meshopt_compression", "meshopt compression"),
    ("KHR_mesh_quantization", "quantized vertices"),
];

const MODE_NAMES: [&str; 4] = ["points", "lines", "line loop", "line strip"];

/// Where a primitive's vertices are among its object's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrimitiveSource {
    pub primitive: u32,
    pub first_vertex: u32,
    pub vertices: u32,
}

/// Where an object comes from: its node, the node's mesh and the triangle primitives read of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub node: u32,
    pub mesh: u32,
    pub primitives: Vec<PrimitiveSource>,
}

/// One mesh instance of the scene: the name of its node (else of its mesh), the positions of its primitives in world
/// coordinates and their triangles, by vertices of the object.
#[derive(Clone, Debug, PartialEq)]
pub struct GlbObject {
    pub name: String,
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub source: Source,
    /// A uniform, untextured, opaque material base colour, encoded as sRGB for display.
    pub base_color: Option<[u8; 3]>,
}

impl GlbObject {
    /// The object as the core takes it.
    pub fn into_input(self) -> ObjectInput {
        ObjectInput { name: self.name, positions: self.positions, triangles: self.triangles }
    }
}

/// What a file holds: its objects in node order (depth first), and the reader's warnings (primitives skipped).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glb {
    pub objects: Vec<GlbObject>,
    pub warnings: Vec<String>,
}

impl Glb {
    /// The objects as the core takes them.
    pub fn inputs(self) -> Vec<ObjectInput> {
        self.objects.into_iter().map(GlbObject::into_input).collect()
    }

    /// The objects split into their parts by the core (K102; `tetra::surface::split_into_parts`,
    /// docs/mimari/girdi-parcalari.md): the inputs in node order, in a node in part order, and the nodes as groups. A
    /// node of one part is its object as it is. One the core does not split (a position that is not finite, an index
    /// past its vertices) is one input, and the core refuses it as before.
    pub fn parts(self) -> Parts {
        let mut parts = Parts { warnings: self.warnings, ..Parts::default() };
        for object in self.objects {
            let (name, source, base_color) = (object.name.clone(), object.source.clone(), object.base_color);
            let first = parts.inputs.len();
            let input = object.into_input();
            let sources = match split_into_parts(&input) {
                Ok(split) => split
                    .into_iter()
                    .map(|p| {
                        parts.inputs.push(p.input);
                        PartSource { input_vertices: p.input_vertices, input_triangles: p.input_triangles, turned: p.turned }
                    })
                    .collect(),
                Err(_) => {
                    let whole = PartSource { input_vertices: (0..input.positions.len() as u32).collect(), input_triangles: (0..input.triangles.len() as u32).collect(), turned: 0 };
                    parts.inputs.push(input);
                    vec![whole]
                }
            };
            parts.groups.push(Group { name, source, base_color, first, parts: sources });
        }
        parts
    }
}

/// Where a part comes from in its node's object: the input vertices and triangles it holds, and how many of its
/// triangles were turned (`tetra::surface::InputPart` without its input).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartSource {
    pub input_vertices: Vec<u32>,
    pub input_triangles: Vec<u32>,
    pub turned: u32,
}

/// A node of a file as a group of parts (K102; docs/mimari/girdi-parcalari.md "5."): its object's name, source and
/// colour, and its parts, `Parts::inputs[first..first + parts.len()]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub source: Source,
    pub base_color: Option<[u8; 3]>,
    pub first: usize,
    pub parts: Vec<PartSource>,
}

impl Group {
    /// The parts whose orientation was turned.
    pub fn turned(&self) -> usize {
        self.parts.iter().filter(|p| p.turned > 0).count()
    }
}

/// A file's objects as the core loads them (`Glb::parts`): every node's parts, the nodes, the reader's warnings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    pub inputs: Vec<ObjectInput>,
    pub groups: Vec<Group>,
    pub warnings: Vec<String>,
}

impl Parts {
    /// The group of input k.
    pub fn group_of(&self, k: usize) -> usize {
        self.groups.partition_point(|g| g.first <= k) - 1
    }
}

/// Reads a glb file. A file it does not read gives a clear message (kaynak K15): compression and quantization, sparse
/// accessors, positions that are not FLOAT or are normalized, data in another file, a file that is not glb or is cut
/// short.
pub fn read(bytes: &[u8]) -> Result<Glb, String> {
    let u32_at = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    if bytes.len() < 20 || u32_at(0) != MAGIC {
        return Err("not a glb file (no glTF header)".into());
    }
    if u32_at(4) != 2 {
        return Err(format!("glb version {} is not supported (2 expected)", u32_at(4)));
    }
    let length = u32_at(8) as usize;
    if length > bytes.len() {
        return Err(format!("glb is truncated: {} of {length} bytes", bytes.len()));
    }
    let (mut json, mut bin) = (None, None);
    let mut at = 12;
    while at + 8 <= length {
        let (chunk, kind) = (u32_at(at) as usize, u32_at(at + 4));
        let end = at + 8 + chunk;
        if end > bytes.len() {
            return Err("glb chunk runs past the end of the file".into());
        }
        let body = &bytes[at + 8..end];
        if kind == CHUNK_JSON && json.is_none() {
            // As a TextDecoder reads it: a byte order mark goes, a bad sequence is U+FFFD.
            let text = String::from_utf8_lossy(body);
            // A JSON chunk that holds null is taken as none, as `json === null` takes it.
            json = Some(Json::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)).map_err(|e| format!("glb {e}"))?).filter(|j| *j != Json::Null);
        } else if kind == CHUNK_BIN && bin.is_none() {
            bin = Some(body);
        }
        at = end;
    }
    let json = json.ok_or("glb has no JSON chunk")?;
    Gltf::new(&json, bin)?.read()
}

/// A glb sample of the viewer's list (tools/test/fixtures/glb/index.json): its name, its file and what the core does
/// with it (`accepted`, `flipped`, `open`, the rule it is refused by, or `reader`: the reader refuses it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub name: String,
    pub file: String,
    pub expect: String,
}

impl Sample {
    /// The sample as the source project's list shows it: its name, and what is expected of it unless it is accepted.
    pub fn label(&self) -> String {
        if self.expect == "accepted" { self.name.clone() } else { format!("{} ({})", self.name, self.expect) }
    }
}

/// The folder of the samples in the repository.
pub const SAMPLE_DIR: &str = "tools/test/fixtures/glb";

/// The glb samples the Scene and Objects panels offer (T0.7b): the repository's tools/test/fixtures/glb/ with its list.
/// Unlike the reader, this looks at the file system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleFolder {
    pub dir: std::path::PathBuf,
    pub samples: Vec<Sample>,
}

impl SampleFolder {
    /// The folder looked for from the working folder up, then from the executable's folder up; why there is none.
    pub fn find() -> Result<Self, String> {
        let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
        for dir in starts.iter().flatten().flat_map(|start| start.ancestors()) {
            let dir = dir.join(SAMPLE_DIR);
            if let Ok(text) = std::fs::read_to_string(dir.join("index.json")) {
                return samples(&text).map(|samples| Self { dir, samples }).map_err(|e| tf!("the glb samples could not be read: {e}", "glb örnekleri okunamadı: {e}"));
            }
        }
        Err(tf!(
            "no glb samples: {SAMPLE_DIR}/index.json was found neither above the working folder nor above the executable's folder",
            "glb örnekleri yok: {SAMPLE_DIR}/index.json ne çalışma klasöründen ne yürütülebilirin klasöründen yukarıda bulundu"
        ))
    }

    /// The file of a sample.
    pub fn path(&self, sample: &Sample) -> std::path::PathBuf {
        self.dir.join(&sample.file)
    }
}

/// The samples of an index.json text, in its order.
pub fn samples(text: &str) -> Result<Vec<Sample>, String> {
    let json = Json::parse(text)?;
    let items = json.as_array().ok_or("index.json: not a list")?;
    items
        .iter()
        .map(|item| {
            let field = |key: &str| item.get(key).and_then(Json::as_str).map(str::to_string).ok_or_else(|| format!("index.json: an entry without its {key}"));
            Ok(Sample { name: field("name")?, file: field("file")?, expect: field("expect")? })
        })
        .collect()
}

/// The two FNV-1a hashes (32 bits) of an object's positions and of its indices, over their little-endian bytes, as
/// `positions-indices` in hexadecimal: `objectHash` of the source project's reader gives the same for the same object.
pub fn object_hash(object: &GlbObject) -> String {
    let fnv = |bytes: &mut dyn Iterator<Item = u8>| bytes.fold(0x811c_9dc5_u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    let positions = fnv(&mut object.positions.iter().flatten().flat_map(|c| c.to_le_bytes()));
    let indices = fnv(&mut object.triangles.iter().flatten().flat_map(|i| i.to_le_bytes()));
    format!("{positions:08x}-{indices:08x}")
}

/// The list of a JSON value, empty if it has none (`gltf.list ?? []`).
fn list<'a>(value: &'a Json, key: &str) -> &'a [Json] {
    value.given(key).and_then(Json::as_array).unwrap_or(&[])
}

fn rejected(extension: &str) -> Option<&'static str> {
    REJECTED_EXTENSIONS.iter().find(|(name, _)| *name == extension).map(|(_, what)| *what)
}

/// The bytes of a buffer: the BIN chunk for buffer 0 without an address, or the data of a `data:` address.
fn buffer_bytes<'a>(buffer: &Json, i: usize, bin: Option<&'a [u8]>) -> Result<std::borrow::Cow<'a, [u8]>, String> {
    let Some(uri) = buffer.get("uri") else {
        return match bin {
            Some(bin) if i == 0 => Ok(bin.into()),
            _ => Err(format!("buffer {i} has no data")),
        };
    };
    let external = || format!("buffer {i} refers to the external file {uri}; only data inside the glb is read");
    // /^data:[^,]*;base64,(.*)$/: the first comma ends ";base64", and the data has no line ends.
    let text = uri.as_str().ok_or_else(external)?;
    let (head, data) = text.split_once(',').ok_or_else(external)?;
    if !head.starts_with("data:") || !head.ends_with(";base64") || data.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return Err(external());
    }
    base64(data).map(Into::into).ok_or_else(|| format!("buffer {i}: its base64 data is not correctly encoded"))
}

/// Forgiving base64 (`atob`): white space is dropped, the padding may be left out.
fn base64(text: &str) -> Option<Vec<u8>> {
    let mut digits: Vec<u8> = text.bytes().filter(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')).collect();
    if digits.len().is_multiple_of(4) {
        for _ in 0..2 {
            if digits.last() == Some(&b'=') {
                digits.pop();
            }
        }
    }
    if digits.len() % 4 == 1 {
        return None;
    }
    let value = |b: u8| match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::with_capacity(digits.len() * 3 / 4);
    for group in digits.chunks(4) {
        let mut bits = 0u32;
        for &b in group {
            bits = bits << 6 | value(b)? as u32;
        }
        // A short group holds 2 or 3 digits: 1 or 2 bytes.
        bits <<= 6 * (4 - group.len());
        out.extend_from_slice(&bits.to_be_bytes()[1..group.len()]);
    }
    Some(out)
}

/// An accessor's data: the accessor, its bytes from its first element on, its stride and its count.
struct View<'a> {
    accessor: &'a Json,
    data: &'a [u8],
    stride: usize,
    count: usize,
}

impl View<'_> {
    fn f32_at(&self, at: usize) -> f64 {
        f32::from_le_bytes([self.data[at], self.data[at + 1], self.data[at + 2], self.data[at + 3]]) as f64
    }

    fn of(&self, key: &str) -> Option<f64> {
        self.accessor.get(key).and_then(Json::as_f64)
    }
}

struct Gltf<'a> {
    gltf: &'a Json,
    buffers: Vec<std::borrow::Cow<'a, [u8]>>,
}

/// Column-major 4 x 4 matrices in f64 (glTF "Transformations").
type Matrix = [f64; 16];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

impl<'a> Gltf<'a> {
    fn new(gltf: &'a Json, bin: Option<&'a [u8]>) -> Result<Self, String> {
        for name in list(gltf, "extensionsRequired").iter().chain(list(gltf, "extensionsUsed")) {
            if let Some(what) = name.as_str().and_then(rejected) {
                return Err(format!("{name}: {what} is not supported"));
            }
        }
        let buffers = list(gltf, "buffers").iter().enumerate().map(|(i, b)| buffer_bytes(b, i, bin)).collect::<Result<_, _>>()?;
        Ok(Self { gltf, buffers })
    }

    fn item(&self, key: &str, index: &Json) -> Option<&'a Json> {
        self.gltf.get(key)?.at(index)
    }

    /// The data of accessor `index`, checked to lie inside its buffer view and its buffer.
    fn accessor_view(&self, index: &Json) -> Result<View<'_>, String> {
        let accessor = self.item("accessors", index).ok_or_else(|| format!("accessor {index} does not exist"))?;
        if accessor.get("sparse").is_some_and(Json::truthy) {
            return Err(format!("accessor {index} is sparse; sparse accessors are not supported"));
        }
        let view_index = accessor.get("bufferView").ok_or_else(|| format!("accessor {index} has no buffer view"))?;
        let view = self.item("bufferViews", view_index).ok_or_else(|| format!("buffer view {view_index} does not exist"))?;
        let buffer_index = view.get("buffer").unwrap_or(&Json::Null);
        let buffer = buffer_index.as_index().and_then(|b| self.buffers.get(b)).ok_or_else(|| format!("buffer {buffer_index} does not exist"))?;
        let kind = accessor.get("type").and_then(Json::as_str).unwrap_or("");
        let component = accessor.get("componentType").unwrap_or(&Json::Null);
        let components = match kind {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" | "MAT2" => 4,
            "MAT3" => 9,
            "MAT4" => 16,
            _ => 0,
        };
        let bytes = match component.as_f64() {
            Some(5120.0 | 5121.0) => 1,
            Some(5122.0 | 5123.0) => 2,
            Some(5125.0 | 5126.0) => 4,
            _ => 0,
        };
        let element = components * bytes;
        if element == 0 {
            return Err(format!("accessor {index}: unknown type {}/{component}", accessor.get("type").unwrap_or(&Json::Null)));
        }
        // A size given is a whole number; a missing one is the default (`?? default`).
        let size = |value: Option<&Json>, default: usize| match value {
            None => Some(default),
            Some(v) => v.as_index(),
        };
        let bad = || format!("accessor {index} runs past its buffer view");
        let stride = size(view.given("byteStride"), element).ok_or_else(bad)?;
        let view_offset = size(view.given("byteOffset"), 0).ok_or_else(bad)?;
        let view_length = size(view.given("byteLength"), 0).ok_or_else(bad)?;
        let start = view_offset + size(accessor.given("byteOffset"), 0).ok_or_else(bad)?;
        let count = size(accessor.given("count"), 0).ok_or_else(bad)?;
        let end = start + if count > 0 { stride * (count - 1) + element } else { 0 };
        if end > view_offset + view_length || end > buffer.len() {
            return Err(bad());
        }
        Ok(View { accessor, data: &buffer[start..], stride, count })
    }

    /// The objects of the scene, depth first from its root nodes (those of the scene `scene` names, else of the first,
    /// else the nodes that are no node's child). The walk keeps its own stack: a deep hierarchy does not take the
    /// thread's.
    fn read(&self) -> Result<Glb, String> {
        let gltf = self.gltf;
        let nodes = list(gltf, "nodes");
        let scene = gltf.given("scenes").and_then(|s| s.at(gltf.given("scene").unwrap_or(&Json::Number(0.0))));
        let roots: Vec<Json> = match scene {
            Some(scene) => list(scene, "nodes").to_vec(),
            None => {
                let children: Vec<&Json> = nodes.iter().flat_map(|n| list(n, "children")).collect();
                (0..nodes.len()).map(|i| Json::Number(i as f64)).filter(|i| !children.contains(&i)).collect()
            }
        };
        let mut glb = Glb::default();
        // A node, how deep it is and its parent's world matrix; the ancestors of the node being visited.
        let mut stack: Vec<(&Json, usize, Matrix)> = roots.iter().rev().map(|n| (n, 0, IDENTITY)).collect();
        let mut path: Vec<usize> = Vec::new();
        let mut on_path = vec![false; nodes.len()];
        while let Some((n, depth, parent)) = stack.pop() {
            for gone in path.drain(depth..) {
                on_path[gone] = false;
            }
            let (index, node) = n.as_index().and_then(|i| Some((i, nodes.get(i)?))).ok_or_else(|| format!("node {n} does not exist"))?;
            if on_path[index] {
                return Err(format!("node {n} is its own ancestor"));
            }
            let world = multiply(&parent, &local_matrix(node));
            if let Some(mesh) = node.get("mesh") {
                glb.objects.push(self.read_mesh(index, node, mesh, &world, &mut glb.warnings)?);
            }
            path.push(index);
            on_path[index] = true;
            stack.extend(list(node, "children").iter().rev().map(|child| (child, depth + 1, world)));
        }
        Ok(glb)
    }

    /// One object: every triangle primitive of the node's mesh, transformed by the node's world matrix.
    fn read_mesh(&self, n: usize, node: &Json, mesh_index: &Json, world: &Matrix, warnings: &mut Vec<String>) -> Result<GlbObject, String> {
        let mesh = self.item("meshes", mesh_index).ok_or_else(|| format!("node {n}: mesh {mesh_index} does not exist"))?;
        let name = match (node.given("name"), mesh.given("name")) {
            (Some(name), _) | (None, Some(name)) => name.to_string(),
            (None, None) => format!("node {n}"),
        };
        let (mut positions, mut triangles, mut primitives) = (Vec::new(), Vec::new(), Vec::new());
        let mut colors = Vec::new();
        for (p, primitive) in list(mesh, "primitives").iter().enumerate() {
            let at = format!("{name}: primitive {p}");
            if let Some(extensions) = primitive.given("extensions") {
                for extension in extensions.keys() {
                    if let Some(what) = rejected(extension) {
                        return Err(format!("{at}: {extension} ({what}) is not supported"));
                    }
                }
            }
            let mode = primitive.given("mode").unwrap_or(&Json::Number(4.0));
            if mode.as_f64().is_some_and(|m| m < 4.0) {
                let what = mode.as_index().and_then(|m| MODE_NAMES.get(m)).unwrap_or(&"undefined");
                warnings.push(format!("{at}: mode {mode} ({what}) is skipped"));
                continue;
            }
            let Some(position) = primitive.get("attributes").and_then(|a| a.get("POSITION")) else {
                warnings.push(format!("{at}: no POSITION attribute, skipped"));
                continue;
            };
            let view = self.accessor_view(position)?;
            if view.accessor.get("type").and_then(Json::as_str) != Some("VEC3") || view.of("componentType") != Some(5126.0) || view.accessor.get("normalized").is_some_and(Json::truthy) {
                return Err(format!("{at}: POSITION must be FLOAT VEC3 (quantized vertices are not supported)"));
            }
            let first = positions.len() as u32;
            for i in 0..view.count {
                let at = i * view.stride;
                let [x, y, z] = [view.f32_at(at), view.f32_at(at + 4), view.f32_at(at + 8)];
                // The sums in the order of the source project's reader: the same bits.
                positions.push([
                    world[0] * x + world[4] * y + world[8] * z + world[12],
                    world[1] * x + world[5] * y + world[9] * z + world[13],
                    world[2] * x + world[6] * y + world[10] * z + world[14],
                ]);
            }
            let order: Vec<u32> = match primitive.get("indices") {
                None => (0..view.count as u32).collect(),
                Some(indices) => {
                    let index = self.accessor_view(indices)?;
                    let width = match index.of("componentType") {
                        Some(5121.0) => 1,
                        Some(5123.0) => 2,
                        Some(5125.0) => 4,
                        _ => 0,
                    };
                    if index.accessor.get("type").and_then(Json::as_str) != Some("SCALAR") || width == 0 {
                        return Err(format!("{at}: indices must be unsigned integer scalars"));
                    }
                    let order: Vec<u32> = (0..index.count)
                        .map(|i| {
                            let d = &index.data[i * index.stride..];
                            match width {
                                1 => d[0] as u32,
                                2 => u16::from_le_bytes([d[0], d[1]]) as u32,
                                _ => u32::from_le_bytes([d[0], d[1], d[2], d[3]]),
                            }
                        })
                        .collect();
                    if let Some(bad) = order.iter().find(|&&i| i as usize >= view.count) {
                        return Err(format!("{at}: index {bad} is past {} vertices", view.count));
                    }
                    order
                }
            };
            let faces = primitive_triangles(&order, mode)?;
            if !faces.is_empty() {
                colors.push(self.base_color(primitive));
            }
            for [a, b, c] in faces {
                // As `Uint32Array.from` keeps them: modulo 2^32.
                triangles.push([first.wrapping_add(a), first.wrapping_add(b), first.wrapping_add(c)]);
            }
            primitives.push(PrimitiveSource { primitive: p as u32, first_vertex: first, vertices: view.count as u32 });
        }
        let mesh = mesh_index.as_index().unwrap_or(0) as u32;
        let base_color = colors.first().copied().flatten().filter(|&color| colors.iter().all(|one| *one == Some(color)));
        Ok(GlbObject { name, positions, triangles, source: Source { node: n as u32, mesh, primitives }, base_color })
    }

    fn base_color(&self, primitive: &Json) -> Option<[u8; 3]> {
        let material = self.item("materials", primitive.get("material")?)?;
        if material.get("alphaMode").is_some_and(|mode| mode.as_str() != Some("OPAQUE")) || primitive.get("attributes")?.get("COLOR_0").is_some() {
            return None;
        }
        let pbr = material.get("pbrMetallicRoughness")?;
        if pbr.get("baseColorTexture").is_some() {
            return None;
        }
        let rgba = pbr.get("baseColorFactor")?.as_array()?;
        let [r, g, b, _] = rgba else { return None };
        let mut rgb = [0; 3];
        for (dst, src) in rgb.iter_mut().zip([r, g, b]) {
            let linear = src.as_f64()?;
            if !(0.0..=1.0).contains(&linear) { return None }
            let srgb = if linear <= 0.0031308 { 12.92 * linear } else { 1.055 * linear.powf(1.0 / 2.4) - 0.055 };
            *dst = (srgb * 255.0).round() as u8;
        }
        Some(rgb)
    }
}

/// The triangles of a primitive (glTF 2.0 "Primitive"): 4 lists, 5 strips, 6 fans.
fn primitive_triangles(order: &[u32], mode: &Json) -> Result<Vec<[u32; 3]>, String> {
    let n = order.len();
    Ok(match mode.as_f64() {
        Some(4.0) => order.as_chunks::<3>().0.to_vec(),
        Some(5.0) => (0..n.saturating_sub(2)).map(|i| if i % 2 == 0 { [order[i], order[i + 1], order[i + 2]] } else { [order[i + 1], order[i], order[i + 2]] }).collect(),
        Some(6.0) => (1..n.saturating_sub(1)).map(|i| [order[0], order[i], order[i + 1]]).collect(),
        _ => return Err(format!("primitive mode {mode} is not a glTF mode")),
    })
}

/// A node's own matrix: `matrix`, else its translation, rotation (a quaternion) and scale.
fn local_matrix(node: &Json) -> Matrix {
    // A missing value is NaN, as `undefined` is in JavaScript's sums.
    let numbers = |key: &str, default: &[f64]| -> Vec<f64> {
        match node.given(key) {
            Some(values) => (0..default.len()).map(|i| values.as_array().and_then(|v| v.get(i)).and_then(Json::as_f64).unwrap_or(f64::NAN)).collect(),
            None => default.to_vec(),
        }
    };
    if node.get("matrix").is_some_and(Json::truthy) {
        return numbers("matrix", &IDENTITY).try_into().expect("16 numbers");
    }
    let (t, r, s) = (numbers("translation", &[0.0; 3]), numbers("rotation", &[0.0, 0.0, 0.0, 1.0]), numbers("scale", &[1.0; 3]));
    let ([tx, ty, tz], [x, y, z, w], [sx, sy, sz]) = ([t[0], t[1], t[2]], [r[0], r[1], r[2], r[3]], [s[0], s[1], s[2]]);
    [
        (1.0 - 2.0 * (y * y + z * z)) * sx,
        (2.0 * (x * y + z * w)) * sx,
        (2.0 * (x * z - y * w)) * sx,
        0.0,
        (2.0 * (x * y - z * w)) * sy,
        (1.0 - 2.0 * (x * x + z * z)) * sy,
        (2.0 * (y * z + x * w)) * sy,
        0.0,
        (2.0 * (x * z + y * w)) * sz,
        (2.0 * (y * z - x * w)) * sz,
        (1.0 - 2.0 * (x * x + y * y)) * sz,
        0.0,
        tx,
        ty,
        tz,
        1.0,
    ]
}

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[4 * k + row] * b[4 * col + k];
            }
            out[4 * col + row] = sum;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_read_as_atob_reads_it() {
        assert_eq!(base64("AAECAw==").unwrap(), [0, 1, 2, 3]);
        assert_eq!(base64("AAECAw").unwrap(), [0, 1, 2, 3]);
        assert_eq!(base64(" AA EC\nAw== ").unwrap(), [0, 1, 2, 3]);
        assert_eq!(base64("/w==").unwrap(), [255]);
        assert_eq!(base64("").unwrap(), [] as [u8; 0]);
        for bad in ["A", "AAE*", "AA=A", "AAAAA"] {
            assert!(base64(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_node_matrix_is_built_as_in_the_source_project() {
        // A quarter turn about z, scaled by 2 and moved: the corner of box-in-a-hierarchy.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let node = Json::parse(&format!("{{\"rotation\":[0,0,{s:?},{s:?}],\"scale\":[2,2,2],\"translation\":[10,0,0]}}")).unwrap();
        let parent = Json::parse("{\"translation\":[0,-5,1]}").unwrap();
        let world = multiply(&multiply(&IDENTITY, &local_matrix(&parent)), &local_matrix(&node));
        let p = [-1.5, -1.0, -2.0];
        let q: Vec<f64> = (0..3).map(|r| world[r] * p[0] + world[4 + r] * p[1] + world[8 + r] * p[2] + world[12 + r]).collect();
        assert!(q.iter().zip([12.0, -8.0, -3.0]).all(|(a, b)| (a - b).abs() < 1e-12), "{q:?}");
        // A matrix given whole is taken as it is.
        let given = Json::parse("{\"matrix\":[2,0,0,0,0,2,0,0,0,0,2,0,1,2,3,1],\"translation\":[9,9,9]}").unwrap();
        assert_eq!(local_matrix(&given)[12..], [1.0, 2.0, 3.0, 1.0]);
    }
}
