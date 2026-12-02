// The scene pass of the viewer (docs/mimari/kabuk.md "6."). Only display transforms are done here: the camera's
// projection, the clip plane, colour and shading (K6). The positions come from the core in display
// coordinates: the cube is [-0.5, 0.5]^3.
//
// Every layer is drawn straight from the core's arrays: a record per instance (the vertex ids of an edge, a triangle,
// a marked face ...) and the positions in a storage buffer, three f32 a vertex; the vertex stage looks the corners up.
// Nothing is expanded on the CPU.
//
// Colours follow the source project's viewer (kaynak:web/js/view.js). It builds its HSL colours in linear space and
// writes them to the screen as sRGB; its hexadecimal constants are sRGB already. So a colour from `hsl` is `encode`d
// at the end of its fragment stage and a constant is written as it is.

struct Globals {
    view_proj: mat4x4<f32>,
    // The free camera's position.
    eye: vec4<f32>,
    // The direction to the light, which hangs beside the camera.
    light: vec4<f32>,
    // The clip plane: its axis (0 x, 1 y, 2 z; below 0 none) and its place on it.
    clip: vec4<f32>,
    // The scene's size in pixels (x, y).
    view: vec4<f32>,
    // Colour modes: the edges' (x: 0 one colour, 1 degree) and the marked faces' (y: 0 facet, 1 object).
    modes: vec4<u32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var<storage, read> positions: array<f32>;

const GOLDEN: f32 = 0.618034;
const PI: f32 = 3.14159265;
// Where a hidden primitive's corners go: outside the clip volume.
const HIDDEN: vec4<f32> = vec4<f32>(0.0, 0.0, 2.0, 1.0);

fn position_of(v: u32) -> vec3<f32> {
    return vec3<f32>(positions[3u * v], positions[3u * v + 1u], positions[3u * v + 2u]);
}

fn project(p: vec3<f32>) -> vec4<f32> {
    return globals.view_proj * vec4<f32>(p, 1.0);
}

// Whether a point lies beyond the clip plane.
fn beyond(p: vec3<f32>) -> bool {
    let axis = i32(globals.clip.x);
    return axis >= 0 && p[axis] > globals.clip.y;
}

// A colour from its hue, saturation and lightness (draw.rs `hsl`).
fn hsl(hue: f32, saturation: f32, lightness: f32) -> vec3<f32> {
    let chroma = (1.0 - abs(2.0 * lightness - 1.0)) * saturation;
    let k = (vec3<f32>(0.0, 8.0, 4.0) + fract(hue) * 12.0) % 12.0;
    return lightness - chroma / 2.0 * clamp(min(k - 3.0, 9.0 - k), vec3<f32>(-1.0), vec3<f32>(1.0));
}

// A linear colour as the screen takes it.
fn encode(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, 12.92 * x, x <= vec3<f32>(0.0031308));
}

fn object_color(object: u32) -> vec3<f32> {
    return hsl(f32(object) * GOLDEN + 0.1, 0.65, 0.55);
}

// The hue of a facet of an object (draw.rs `facet_hue`), shared by the surfaces and the camera view.
fn facet_hue(object: u32, facet: u32) -> f32 {
    return fract(f32(object) * 0.31 + f32(facet) * GOLDEN);
}

// The light of the viewer's scene on a surface with normal n: an ambient light and one beside the camera.
fn lit(color: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    return color * (0.9 + 1.6 * max(dot(n, globals.light.xyz), 0.0)) / PI;
}

struct Colored {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

struct Shaded {
    @builtin(position) clip: vec4<f32>,
    // Linear, before the light.
    @location(0) color: vec4<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) at: vec3<f32>,
};

// A surface seen from either side: the normal turns to the camera.
@fragment
fn fs_two_sided(in: Shaded) -> @location(0) vec4<f32> {
    var n = normalize(in.normal);
    if dot(n, globals.eye.xyz - in.at) < 0.0 {
        n = -n;
    }
    return vec4<f32>(encode(lit(in.color.rgb, n)), in.color.a);
}

@fragment
fn fs_color(in: Colored) -> @location(0) vec4<f32> {
    return in.color;
}

// An edge of the mesh: instance = its two vertices and the number of tets around it. Hidden unless both ends pass
// the clip plane.
@vertex
fn vs_edge(@builtin(vertex_index) corner: u32, @location(0) edge: vec3<u32>) -> Colored {
    var out: Colored;
    let a = position_of(edge.x);
    let b = position_of(edge.y);
    out.clip = select(project(select(a, b, corner == 1u)), HIDDEN, beyond(a) || beyond(b));
    // One colour, or the degree: 3 blue to 8 and more red.
    let degree = clamp((f32(edge.z) - 3.0) / 5.0, 0.0, 1.0);
    let color = select(vec3<f32>(0.784, 0.827, 0.878), encode(hsl(0.66 * (1.0 - degree), 0.75, 0.6)), globals.modes.x == 1u);
    out.color = vec4<f32>(color, 0.55);
    return out;
}

// A triangle named by three vertices, for the layers below.
fn shaded_triangle(corner: u32, corners: vec3<u32>, color: vec4<f32>) -> Shaded {
    let a = position_of(corners.x);
    let b = position_of(corners.y);
    let c = position_of(corners.z);
    var out: Shaded;
    out.at = select(select(a, b, corner == 1u), c, corner == 2u);
    out.clip = project(out.at);
    out.normal = cross(b - a, c - a);
    out.color = color;
    return out;
}

// A triangle of an object's surface: three vertices, object, rest facet and optional sRGB colour.
@vertex
fn vs_triangle(@builtin(vertex_index) corner: u32, @location(0) corners: vec3<u32>, @location(1) object: u32, @location(2) facet: u32, @location(3) material: u32) -> Shaded {
    if material != 0u {
        let rgb = unpack4x8unorm(material).rgb;
        let linear = select(pow((rgb + 0.055) / 1.055, vec3<f32>(2.4)), rgb / 12.92, rgb <= vec3<f32>(0.04045));
        return shaded_triangle(corner, corners, vec4<f32>(linear, 1.0));
    }
    return shaded_triangle(corner, corners, vec4<f32>(hsl(facet_hue(object, facet), 0.6, 0.55), 0.6));
}

// A triangle of an object out of the mesh: in its facet's hue without the light, lighter, hatched by `fs_hatched`.
@vertex
fn vs_unmeshed(@builtin(vertex_index) corner: u32, @location(0) corners: vec3<u32>, @location(1) object: u32, @location(2) facet: u32, @location(3) material: u32) -> Colored {
    var out: Colored;
    out.clip = project(position_of(select(select(corners.x, corners.y, corner == 1u), corners.z, corner == 2u)));
    out.color = vec4<f32>(encode(hsl(facet_hue(object, select(facet, 0u, facet == 0xffffffffu)), 0.6, 0.55)), 0.45);
    if material != 0u {
        out.color = vec4<f32>(unpack4x8unorm(material).rgb, 0.45);
    }
    return out;
}

// Every other diagonal band of the screen is left out.
@fragment
fn fs_hatched(in: Colored) -> @location(0) vec4<f32> {
    if (in.clip.x + in.clip.y) % 10.0 < 5.0 {
        discard;
    }
    return in.color;
}

// A marked face of the mesh: instance = its three vertices, its facet and its object. Hidden if its centroid lies
// beyond the clip plane.
@vertex
fn vs_marked(@builtin(vertex_index) corner: u32, @location(0) corners: vec3<u32>, @location(1) facet: u32, @location(2) object: u32) -> Shaded {
    let color = select(hsl(f32(facet) * GOLDEN, 0.6, 0.55), object_color(object), globals.modes.y == 1u);
    var out = shaded_triangle(corner, corners, vec4<f32>(color, 0.5));
    let centroid = (position_of(corners.x) + position_of(corners.y) + position_of(corners.z)) / 3.0;
    if beyond(centroid) {
        out.clip = HIDDEN;
    }
    return out;
}

// A line between two vertices in one colour: the constraint edges of the surfaces (white) and the creases of the
// objects out of the mesh (pink). Instance = its two vertices; the third word is not read.
fn line_between(corner: u32, ends: vec2<u32>, color: vec4<f32>) -> Colored {
    var out: Colored;
    out.clip = project(position_of(select(ends.x, ends.y, corner == 1u)));
    out.color = color;
    return out;
}

@vertex
fn vs_surface_edge(@builtin(vertex_index) corner: u32, @location(0) ends: vec2<u32>) -> Colored {
    return line_between(corner, ends, vec4<f32>(1.0));
}

@vertex
fn vs_crease(@builtin(vertex_index) corner: u32, @location(0) ends: vec2<u32>) -> Colored {
    return line_between(corner, ends, vec4<f32>(1.0, 0.561, 0.671, 1.0));
}

// A constraint (sub)segment of the mesh by its status: instance = its two vertices and the status (bits 0-1 how it
// became an edge: 0 missing, 1 by itself, 2 one flip, 3 flips; bit 2 a subsegment of a split; bit 3 a piece of an
// intersection curve). Hidden if both ends lie beyond the clip plane.
@vertex
fn vs_segment(@builtin(vertex_index) corner: u32, @location(0) segment: vec3<u32>) -> Colored {
    var status = array<vec3<f32>, 4>(vec3<f32>(1.0, 0.231, 0.188), vec3<f32>(0.608, 0.898, 0.392), vec3<f32>(0.298, 0.788, 0.941), vec3<f32>(0.780, 0.490, 1.0));
    var color = status[segment.z & 3u];
    if (segment.z & 4u) != 0u {
        color = vec3<f32>(1.0, 0.624, 0.110);
    }
    var out = line_between(corner, segment.xy, vec4<f32>(color, 1.0));
    if beyond(position_of(segment.x)) && beyond(position_of(segment.y)) {
        out.clip = HIDDEN;
    }
    return out;
}

// The pieces of intersection curves among the constraint segments, in gold.
@vertex
fn vs_curve(@builtin(vertex_index) corner: u32, @location(0) segment: vec3<u32>) -> Colored {
    var out = line_between(corner, segment.xy, vec4<f32>(1.0, 0.839, 0.039, 1.0));
    if (segment.z & 8u) == 0u || (beyond(position_of(segment.x)) && beyond(position_of(segment.y))) {
        out.clip = HIDDEN;
    }
    return out;
}

// The colour of a vertex by its flags: a cube corner white, then by its kind (input, edge, facet and volume Steiner
// point, intersection point).
fn vertex_color(flags: u32) -> vec3<f32> {
    var kinds = array<vec3<f32>, 5>(vec3<f32>(1.0, 0.820, 0.4), vec3<f32>(0.937, 0.278, 0.435), vec3<f32>(0.024, 0.839, 0.627), vec3<f32>(0.478, 0.635, 1.0), vec3<f32>(1.0, 0.624, 0.110));
    return select(kinds[min((flags >> 1u) & 7u, 4u)], vec3<f32>(1.0), (flags & 1u) != 0u);
}

// A vertex as a square of `size` pixels: instance = the vertex (its flags), six corners.
fn square(corner: u32, vertex: u32, flags: u32, size: f32, shown: bool) -> Colored {
    var offsets = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    let p = position_of(vertex);
    var out: Colored;
    let centre = project(p);
    out.clip = centre + vec4<f32>(offsets[corner] * size / globals.view.xy * centre.w, 0.0, 0.0);
    if !shown || flags == 0xffffffffu || beyond(p) {
        out.clip = HIDDEN;
    }
    out.color = vec4<f32>(vertex_color(flags), 1.0);
    return out;
}

// Every vertex of the mesh, four pixels wide.
@vertex
fn vs_vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) vertex: u32, @location(0) flags: u32) -> Colored {
    return square(corner, vertex, flags, 4.0, true);
}

// The Steiner points of the edges and the facets and the intersection points, nine pixels wide.
@vertex
fn vs_steiner(@builtin(vertex_index) corner: u32, @builtin(instance_index) vertex: u32, @location(0) flags: u32) -> Colored {
    let kind = (flags >> 1u) & 7u;
    return square(corner, vertex, flags, 9.0, (flags & 1u) == 0u && (kind == 1u || kind == 2u || kind == 4u));
}

// A vertex with its own colour: the cube, the cells and the lines of a camera view.
@vertex
fn vs_color(@location(0) position: vec3<f32>, @location(1) color: vec4<f32>) -> Colored {
    var out: Colored;
    out.clip = project(position);
    out.color = color;
    return out;
}

// A point with its own colour as a square eleven pixels wide: the eye of a camera view. Instance = the point.
@vertex
fn vs_point(@builtin(vertex_index) corner: u32, @location(0) position: vec3<f32>, @location(1) color: vec4<f32>) -> Colored {
    var offsets = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    var out: Colored;
    let centre = project(position);
    out.clip = centre + vec4<f32>(offsets[corner] * 11.0 / globals.view.xy * centre.w, 0.0, 0.0);
    out.color = color;
    return out;
}

// The GPU oracle of a camera view (oracle.rs): a triangle whose colour is the id of its facet, written as it is. The
// id is not interpolated: every pixel of the triangle gets the bytes of its first vertex.
struct Id {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) id: vec4<f32>,
};

@vertex
fn vs_id(@location(0) position: vec3<f32>, @location(1) id: vec4<f32>) -> Id {
    var out: Id;
    out.clip = project(position);
    out.id = id;
    return out;
}

@fragment
fn fs_id(in: Id) -> @location(0) vec4<f32> {
    return in.id;
}

// The AI view (T3.4c2, T3.4e; docs/mimari/model.md "3.", yapay-zeka-gorusu.md "4."): the corners of the scene's
// faces' triangles, each triangle's face, the model's list as a mask over the faces (written on the GPU by the model's
// pass, infer.rs), the faces the last exact view sees as a mask (1 seen), and the view's mode: 0 the model's view (the
// listed faces), 1 the exact view (the seen faces), 2 the difference (both). Instance = a triangle; a triangle beyond
// the clip plane is hidden. The faces a mode shows are opaque, in their face's hue; in the difference a seen face the
// model missed is red and a listed face that is not seen is yellow (`vs_model`). The faces it does not show are faint
// and grey, the context of the outside look (`vs_model_rest`).
struct AiMode { mode: u32, pad0: u32, pad1: u32, pad2: u32 };
@group(1) @binding(1) var<storage, read> model_corners: array<vec4<f32>>;
@group(1) @binding(2) var<storage, read> model_faces: array<u32>;
@group(1) @binding(3) var<storage, read> model_listed: array<u32>;
@group(1) @binding(4) var<storage, read> model_seen: array<u32>;
@group(1) @binding(5) var<uniform> ai: AiMode;

const MISSED: vec3<f32> = vec3<f32>(0.9, 0.08, 0.06);
const EXTRA: vec3<f32> = vec3<f32>(0.95, 0.8, 0.1);

// A corner of a triangle of the model's faces, shown if the mode shows its face (or, `shown` false, if it does not).
fn model_corner(corner: u32, t: u32, shown: bool) -> Shaded {
    let face = model_faces[t];
    let a = model_corners[3u * t].xyz;
    let b = model_corners[3u * t + 1u].xyz;
    let c = model_corners[3u * t + 2u].xyz;
    let listed = model_listed[face] == 1u;
    let seen = model_seen[face] == 1u;
    let shows = select(select(listed || seen, seen, ai.mode == 1u), listed, ai.mode == 0u);
    var hue = hsl(fract(f32(face) * GOLDEN), 0.6, 0.55);
    if ai.mode == 2u && seen && !listed {
        hue = MISSED;
    }
    if ai.mode == 2u && listed && !seen {
        hue = EXTRA;
    }
    var out: Shaded;
    out.at = select(select(a, b, corner == 1u), c, corner == 2u);
    out.normal = cross(b - a, c - a);
    out.color = select(vec4<f32>(0.55, 0.57, 0.62, 0.16), vec4<f32>(hue, 1.0), shown);
    out.clip = select(HIDDEN, project(out.at), shows == shown && !(beyond(a) && beyond(b) && beyond(c)));
    return out;
}

@vertex
fn vs_model(@builtin(vertex_index) corner: u32, @builtin(instance_index) t: u32) -> Shaded {
    return model_corner(corner, t, true);
}

@vertex
fn vs_model_rest(@builtin(vertex_index) corner: u32, @builtin(instance_index) t: u32) -> Shaded {
    return model_corner(corner, t, false);
}
