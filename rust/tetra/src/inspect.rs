//! Draw packet, statistics and violation text for the viewer (T1.2); inspection queries (T1.4); constraint segments
//! and placement statistics (T3.2, facets T3.3); visibility answers (T4.1c); poses, vertex keys and step reports
//! (T5.1a). docs/mimari/goruntuleyici.md, docs/mimari/hareket.md "9. Wasm".

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::audit::Violation;
use crate::grid::to_display;
use crate::mesh::{Mesh, Neighbor, Segment, VertexId, face_key};
use crate::recover::PlacementStats;
use crate::walk::{edge_ring, find_edge};

/// Format version of the packet layout.
pub const PACKET_VERSION: u32 = 3;
/// Header length in u32 words.
pub const HEADER_WORDS: usize = 19;

/// Header word indices. Offsets are in u32 words from the start of the packet.
pub mod header {
    pub const WORDS: usize = 0;
    pub const VERSION: usize = 1;
    pub const MESH_VERSION: usize = 2;
    pub const VERTICES: usize = 3;
    pub const TETS: usize = 4;
    pub const EDGES: usize = 5;
    pub const MARKED: usize = 6;
    /// f32 x 3 per vertex, the cube mapped to [-0.5, 0.5]^3.
    pub const POSITIONS: usize = 7;
    /// u32 per vertex: the vertex record's flags.
    pub const VERTEX_FLAGS: usize = 8;
    /// u32 x 4 per active tet: its vertices.
    pub const TET_VERTICES: usize = 9;
    /// u32 x 2 per active tet: owner set, the low word of the creating operation's number (`born`).
    pub const TET_INFO: usize = 10;
    /// u32 x 3 per edge: the two vertices and the number of tets around the edge.
    pub const EDGE_LIST: usize = 11;
    /// u32 x 5 per marked face: three vertices, facet, object.
    pub const MARKED_LIST: usize = 12;
    /// u32 per active tet: its slot id.
    pub const TET_IDS: usize = 13;
    /// The low word of the last operation's number (tets with `born` equal to it are its result; a tet's age is the
    /// difference modulo 2^32).
    pub const OP_SEQ: usize = 14;
    /// Number of constraint (sub)segments.
    pub const SEGMENTS: usize = 15;
    /// u32 x 3 per constraint (sub)segment: the two vertices and its status (`segment_status`).
    pub const SEGMENT_LIST: usize = 16;
    /// Number of owner sets (`Mesh::owner_sets`; set 0 is the empty set outside every object).
    pub const OWNER_SETS: usize = 17;
    /// Per owner set in id order: its number of objects, then the objects ascending.
    pub const OWNER_SET_LIST: usize = 18;
}

/// Status of a constraint (sub)segment (a, b) for drawing: bits 0-1 how it became an edge (0 missing, 1 R0 natural,
/// 2 R1, 3 R2), bit 2 set for a subsegment of a split (docs/mimari/yuzey-yerlestirme.md "2. Kısıt kenarları"), bit 3
/// set for a subsegment of an intersection curve (`crosses`).
pub fn segment_status(mesh: &Mesh, a: VertexId, b: VertexId, s: &Segment) -> u32 {
    let how = s.recovery.map_or(0, |r| r as u32 + 1);
    how | if s.depth > 0 { 4 } else { 0 } | if crosses(mesh, a, b, s) { 8 } else { 0 }
}

/// Whether the edge (a, b) of segment s is a piece of an intersection curve (docs/mimari/ic-ice-gecme.md "6."): four
/// wings, two of each of two objects, alternating around the edge's ring. A contact edge (two objects that touch
/// along it) has their wings in turn: A, A, B, B.
pub fn crosses(mesh: &Mesh, a: VertexId, b: VertexId, s: &Segment) -> bool {
    if s.wings.len() != 4 {
        return false;
    }
    let Some(e) = find_edge(mesh, a, b) else { return false };
    let ring = edge_ring(mesh, e, a, b);
    let mut objects = Vec::with_capacity(4);
    for (j, &t) in ring.iter().enumerate() {
        let next = ring[(j + 1) % ring.len()];
        let r = mesh.tet(t);
        let Some(i) = (0..4).find(|&i| r.neighbor(i) == Neighbor::Tet(next) && ![a, b].contains(&r.vertex(i))) else { return false };
        if r.mark(i) >= 0 {
            objects.push(mesh.facets[r.mark(i) as usize].object());
        }
    }
    objects.len() == 4 && objects[0] == objects[2] && objects[1] == objects[3] && objects[0] != objects[1]
}

/// Edges of the active tets with their degree (number of tets around the edge), sorted.
pub fn edge_degrees(mesh: &Mesh) -> BTreeMap<(VertexId, VertexId), u32> {
    let mut edges = BTreeMap::new();
    for t in mesh.active_tets() {
        let v = mesh.tet(t).vertices();
        for i in 0..4 {
            for j in i + 1..4 {
                *edges.entry((v[i].min(v[j]), v[i].max(v[j]))).or_insert(0) += 1;
            }
        }
    }
    edges
}

/// Mean degree of the interior edges (edges not on the cube boundary, i.e. whose ends do not share a cube side), or
/// 0 without interior edges. docs/mimari/on-deney.md: about 5.2 for random points.
pub fn interior_edge_mean_degree(mesh: &Mesh) -> f64 {
    let (mut sum, mut count) = (0u64, 0u64);
    for (&(a, b), &degree) in &edge_degrees(mesh) {
        // A deep vertex lies on a constraint inside the cube, never on its boundary.
        let on_boundary = match (mesh.pos(a).grid(), mesh.pos(b).grid()) {
            (Some(pa), Some(pb)) => (0..3).any(|axis| [0, crate::grid::S].iter().any(|&bound| pa[axis] == bound && pb[axis] == bound)),
            _ => false,
        };
        if !on_boundary {
            sum += degree as u64;
            count += 1;
        }
    }
    if count == 0 { 0.0 } else { sum as f64 / count as f64 }
}

/// Marked faces, each once: (outward vertices from the first tet met, facet).
fn marked_faces(mesh: &Mesh) -> Vec<([VertexId; 3], i32)> {
    let mut seen = BTreeSet::new();
    let mut faces = Vec::new();
    for t in mesh.active_tets() {
        let r = mesh.tet(t);
        for i in 0..4 {
            if r.mark(i) >= 0 && !matches!(r.neighbor(i), Neighbor::Frame(_)) && seen.insert(face_key(r.face(i))) {
                faces.push((r.face(i), r.mark(i)));
            }
        }
    }
    faces
}

/// Writes the draw packet into `out` (cleared first): a header of `HEADER_WORDS` u32 words, then the arrays.
pub fn draw_packet(mesh: &Mesh, out: &mut Vec<u32>) {
    out.clear();
    out.resize(HEADER_WORDS, 0);
    let tets: Vec<_> = mesh.active_tets().collect();
    let edges = edge_degrees(mesh);
    let marked = marked_faces(mesh);
    let set = |out: &mut Vec<u32>, field: usize| {
        let at = out.len() as u32;
        out[field] = at;
    };

    // A deep vertex is drawn at the grid point of its cell: f32 holds fewer bits than the grid.
    set(out, header::POSITIONS);
    for (v, p) in mesh.positions.iter().enumerate() {
        let p = if mesh.is_deep(v as VertexId) && mesh.has_position(v as VertexId) { mesh.near(v as VertexId) } else { *p };
        out.extend(to_display(&p).map(f32::to_bits));
    }
    set(out, header::VERTEX_FLAGS);
    out.extend(mesh.vertices.iter().map(|v| v.flags() as u32));
    set(out, header::TET_VERTICES);
    for &t in &tets {
        out.extend(mesh.tet(t).vertices());
    }
    set(out, header::TET_INFO);
    for &t in &tets {
        out.extend([mesh.tet(t).owner(), mesh.tet(t).born()]);
    }
    set(out, header::EDGE_LIST);
    for (&(a, b), &degree) in &edges {
        out.extend([a, b, degree]);
    }
    set(out, header::MARKED_LIST);
    for (f, facet) in &marked {
        let object = mesh.facets.get(*facet as usize).map_or(u32::MAX, |x| x.object());
        out.extend([f[0], f[1], f[2], *facet as u32, object]);
    }
    set(out, header::TET_IDS);
    out.extend(&tets);
    set(out, header::SEGMENT_LIST);
    for (&(a, b), s) in &mesh.segments {
        out.extend([a, b, segment_status(mesh, a, b, s)]);
    }
    set(out, header::OWNER_SET_LIST);
    for set in &mesh.owner_sets {
        out.push(set.len() as u32);
        out.extend(set);
    }

    out[header::WORDS] = out.len() as u32;
    out[header::VERSION] = PACKET_VERSION;
    // The counters' low words: the viewer compares versions for a change and reads ages modulo 2^32.
    out[header::MESH_VERSION] = mesh.mesh_version as u32;
    out[header::VERTICES] = mesh.vertices.len() as u32;
    out[header::TETS] = tets.len() as u32;
    out[header::EDGES] = edges.len() as u32;
    out[header::MARKED] = marked.len() as u32;
    out[header::OP_SEQ] = mesh.op_seq as u32;
    out[header::SEGMENTS] = mesh.segments.len() as u32;
    out[header::OWNER_SETS] = mesh.owner_sets.len() as u32;
}

/// Tet record as JSON: vertices, raw neighbors, marks, owner set, creating operation, slot generation.
pub fn tet_json(mesh: &Mesh, t: crate::mesh::TetId) -> String {
    let r = mesh.tet(t);
    let list = |f: &dyn Fn(usize) -> i64| (0..4).map(|i| f(i).to_string()).collect::<Vec<_>>().join(",");
    format!(
        "{{\"tet\":{t},\"vertices\":[{}],\"neighbors\":[{}],\"marks\":[{}],\"owner\":{},\"born\":{},\"generation\":{}}}",
        list(&|i| r.vertex(i) as i64),
        list(&|i| r.raw_neighbor(i) as i64),
        list(&|i| r.mark(i) as i64),
        r.owner(),
        r.born(),
        r.generation()
    )
}

/// The segment walk from vertex a to vertex b as JSON (docs/mimari/goruntuleyici.md "Paneller", İnceleme):
/// {from, to, end, events}; each event is {kind, tet, vertices, along} with kind "tet", "face" (also `face` and
/// `mark`), "edge" (vertices from the first towards the second when along) or "vertex".
pub fn walk_json(mesh: &Mesh, a: VertexId, b: VertexId) -> Result<String, crate::error::MeshError> {
    use crate::walk::{Endpoint, Visit, WalkEnd, walk_segment};
    let mut events = Vec::new();
    let result = walk_segment(mesh, Endpoint::Vertex(a), Endpoint::Vertex(b), |e| {
        events.push(event_json(mesh, e));
        Visit::Continue
    })?;
    let end = match result.end {
        WalkEnd::Reached => "reached",
        WalkEnd::Stopped => "stopped",
    };
    Ok(format!("{{\"from\":{a},\"to\":{b},\"end\":\"{end}\",\"events\":[{}]}}", events.join(",")))
}

/// A walk event as JSON {kind, tet, vertices, along}, with face and mark for a face.
pub fn event_json(mesh: &Mesh, e: &crate::walk::WalkEvent) -> String {
    use crate::walk::WalkEvent;
    let list = |v: &[VertexId]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
    match *e {
        WalkEvent::Tet { tet } => format!("{{\"kind\":\"tet\",\"tet\":{tet},\"vertices\":[{}],\"along\":true}}", list(&mesh.tet(tet).vertices())),
        WalkEvent::Face { tet, face, mark, along } => format!(
            "{{\"kind\":\"face\",\"tet\":{tet},\"face\":{face},\"mark\":{mark},\"vertices\":[{}],\"along\":{along}}}",
            list(&mesh.tet(tet).face(face))
        ),
        WalkEvent::Edge { tet, edge, along } => format!("{{\"kind\":\"edge\",\"tet\":{tet},\"vertices\":[{}],\"along\":{along}}}", list(&edge)),
        WalkEvent::Vertex { tet, v } => format!("{{\"kind\":\"vertex\",\"tet\":{tet},\"vertices\":[{v}],\"along\":false}}"),
    }
}

/// The sight between vertices a and b as JSON {from, to, visible, events, blocker}; the blocker is null or {kind
/// ("surface"), object, event} (docs/mimari/gorunurluk.md "1. Sorgu").
pub fn sight_json(vis: &mut crate::visibility::Visibility, mesh: &Mesh, a: VertexId, b: VertexId) -> Result<String, crate::error::MeshError> {
    use crate::visibility::Blocker;
    let sight = vis.visible(mesh, a, b)?;
    let blocker = match sight.blocker {
        None => "null".to_string(),
        Some(Blocker::Surface { object, at }) => format!("{{\"kind\":\"surface\",\"object\":{object},\"event\":{}}}", event_json(mesh, &at)),
    };
    Ok(format!("{{\"from\":{a},\"to\":{b},\"visible\":{},\"events\":{},\"blocker\":{blocker}}}", sight.visible(), sight.events))
}

/// The vertices visible from o as JSON {observer, visible (in flood order), reached, candidates}
/// (docs/mimari/gorunurluk.md "3. Bir köşeden görünen köşeler").
pub fn visible_from_json(vis: &mut crate::visibility::Visibility, mesh: &Mesh, o: VertexId) -> Result<String, crate::error::MeshError> {
    let mut out = Vec::new();
    let stats = vis.visible_from(mesh, o, &mut out)?;
    Ok(format!(
        "{{\"observer\":{o},\"visible\":{},\"reached\":{},\"candidates\":{}}}",
        ids_json(&out),
        stats.reached,
        stats.candidates
    ))
}

/// An object's preparation report as JSON (docs/mimari/glb-ice-aktarma.md "Rapor"); `open` counts the edges of the
/// open boundary (K66); `rejected` is null or {rule, message}; `placement` is null or the placement statistics (`placement_json`).
pub fn report_json(id: usize, r: &crate::surface::Report, placement: Option<&PlacementStats>) -> String {
    let rejected = match &r.rejected {
        Some(e) => format!("{{\"rule\":{},\"message\":{}}}", json_string(e.rule), json_string(&e.message)),
        None => "null".into(),
    };
    let placement = placement.map_or("null".to_string(), placement_json);
    format!(
        "{{\"id\":{id},\"name\":{},\"input_vertices\":{},\"input_triangles\":{},\"welded_vertices\":{},\"dropped_repeated\":{},\"dropped_collinear\":{},\"facets\":{},\"segments\":{},\"flipped\":{},\"open\":{},\"rejected\":{rejected},\"placement\":{placement}}}",
        json_string(&r.name),
        r.input_vertices,
        r.input_triangles,
        r.welded_vertices,
        r.dropped_repeated,
        r.dropped_collinear,
        r.facets,
        r.segments,
        r.flipped,
        r.open
    )
}

/// Placement statistics as JSON (docs/mimari/yuzey-yerlestirme.md "5. İstatistik").
pub fn placement_json(s: &PlacementStats) -> String {
    format!(
        "{{\"vertices\":{},\"segments\":{},\"natural\":{},\"later\":{},\"by_flip\":{},\"by_flips\":{},\"split\":{},\"r1\":{},\"r2\":{},\"r3\":{},\"flips\":{},\"edge_steiner\":{},\"max_depth\":{},\"facets\":{},\"facets_natural\":{},\"facets_by_flips\":{},\"facets_split\":{},\"f1\":{},\"f2\":{},\"facet_steiner\":{},\"inside_tets\":{},\"steiner_warning\":{},\"intersection_points\":{},\"shared_points\":{},\"shared_segments\":{},\"shared_facets\":{}}}",
        s.vertices,
        s.segments,
        s.natural,
        s.later,
        s.by_flip,
        s.by_flips,
        s.split,
        s.r1,
        s.r2,
        s.r3,
        s.flips,
        s.edge_steiner,
        s.max_depth,
        s.facets,
        s.facets_natural,
        s.facets_by_flips,
        s.facets_split,
        s.f1,
        s.f2,
        s.facet_steiner,
        s.inside_tets,
        s.steiner_warning(),
        s.intersection_points,
        s.shared_points,
        s.shared_segments,
        s.shared_facets
    )
}

/// Object inputs as JSON {objects: [{name, positions: [x, y, z, ...], triangles: [a, b, c, ...]}]}; f64 values are
/// written in their shortest round-trip form. `tools/fixtures.js` writes glb files from it.
pub fn objects_json(objects: &[crate::surface::ObjectInput]) -> String {
    let list = objects
        .iter()
        .map(|o| {
            let positions = o.positions.iter().flatten().map(|c| format!("{c:?}")).collect::<Vec<_>>().join(",");
            let triangles = o.triangles.iter().flatten().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
            format!("{{\"name\":{},\"positions\":[{positions}],\"triangles\":[{triangles}]}}", json_string(&o.name))
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"objects\":[{list}]}}")
}

/// A motion scene as JSON {name, seed, points, objects: [{name, positions, triangles}], steps: [[[object, qx, qy, qz,
/// qw, tx, ty, tz], ...], ...]} (f64 in shortest round-trip form).
pub fn motion_json(scene: &crate::scenes::MotionScene) -> String {
    let objects = objects_json(&scene.objects);
    let steps = scene
        .steps
        .iter()
        .map(|step| {
            let poses = step
                .iter()
                .map(|(o, p)| {
                    let values: Vec<String> = p.q.iter().chain(&p.t).map(|x| format!("{x:?}")).collect();
                    format!("[{o},{}]", values.join(","))
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("[{poses}]")
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"name\":\"{}\",\"seed\":{},\"points\":{},{},\"steps\":[{steps}]}}",
        scene.kind.name(),
        scene.seed,
        scene.points,
        &objects[1..objects.len() - 1]
    )
}

/// The world's poses as JSON {step, scene: null or {centre, half}, poses: [{object, name, q: [x, y, z, w], t: [x, y,
/// z], centre: [x, y, z]}]} (f64 in shortest round-trip form; `scene` the mapping's centre and the cube's half edge in
/// world units, `centre` an object's rotation centre).
pub fn poses_json(world: &crate::world::World) -> String {
    let f = |v: &[f64]| format!("[{}]", v.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(","));
    let list = world
        .poses()
        .iter()
        .enumerate()
        .map(|(k, p)| {
            let name = json_string(&world.objects()[k].name);
            let removed = world.is_removed(k as u32);
            format!("{{\"object\":{k},\"name\":{name},\"removed\":{removed},\"q\":{},\"t\":{},\"centre\":{}}}", f(&p.q), f(&p.t), f(&world.centre(k as u32)))
        })
        .collect::<Vec<_>>()
        .join(",");
    // The scene's centre and the cube's half edge in world units (K14: the longest edge of the rest bounding box).
    let scene = world.map().map_or("null".to_string(), |m| {
        format!("{{\"centre\":{},\"half\":{:?}}}", f(&m.center), (crate::grid::S / 2) as f64 / m.scale)
    });
    format!("{{\"step\":{},\"scene\":{scene},\"poses\":[{list}]}}", world.steps())
}

/// The gap mode of a world as JSON {level: null or the level of the gap's boundary, envelope: null or the width of
/// the envelope boundary in world units (K68), objects: [the objects placed with a gap, ascending]} (`World::gap`,
/// `World::gap_envelope`, `World::gapped`; docs/mimari/yarik.md "14.").
pub fn gap_json(world: &crate::world::World) -> String {
    let level = world.gap().map_or("null".to_string(), |l| l.to_string());
    let envelope = world.gap_envelope().map_or("null".to_string(), |e| format!("{:?}", e.width));
    let objects = world.gapped().iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    format!("{{\"level\":{level},\"envelope\":{envelope},\"objects\":[{objects}]}}")
}

/// A vertex key as JSON: {kind: "corner", code: [0, k, 0]}, {kind: "input", code: [1, object, vertex]} or {kind:
/// "scene", code: [2, point, 0]}; null without a key. `code` is what `world_vertex_by_key` takes.
pub fn key_json(key: Option<crate::world::VertexKey>) -> String {
    use crate::world::VertexKey;
    match key {
        None => "null".into(),
        Some(key) => {
            let kind = match key {
                VertexKey::Corner(_) => "corner",
                VertexKey::Input { .. } => "input",
                VertexKey::ScenePoint(_) => "scene",
            };
            let (c, a, b) = key.code();
            format!("{{\"kind\":\"{kind}\",\"code\":[{c},{a},{b}]}}")
        }
    }
}

/// The last step's report as JSON {step, applied, mode, local, path, components, moved, affected, k, points, curves, overlaps:
/// [{objects: [a, b], relation}], events: [{change, objects, relation}], contacts: [{objects: [a, b], element}],
/// rejected: null or {rule, message}}; null before the first step. `mode` is "rebuild" or "local"; `path` is the path in
/// a word ("rebuild", or the lowest rung of a local step's components: "local", "extended", "unmeshed"); `components`
/// are the sharing components a local step placed as [{objects, path, reason, left}]: the objects placed, the rung, the
/// error of the first failed attempt or null, and the objects that left the mesh (docs/mimari/olcek.md "6.").
/// `local` is null or {removed: [fill, flips, cone], kept, added, absorbed, absorbedOnSegments,
/// absorbedInFacets, lifted, sceneAbsent, residuals, cleaned, residualTotal, records, components}. `relation` is "crossing" (objects ascending) or "containing" (the outer object
/// first), `change` "started" or "ended" (docs/mimari/ic-ice-gecme.md "7. Örtüşme olayları"), `element` "face",
/// "edge" or "vertex" (docs/mimari/kesin-temas.md "7. Temaslar"). Before `rejected` come `unmeshed`, the objects out of
/// the mesh after the step as [{object, rule, message}], and `attempts`, the object sets the step tried
/// (docs/mimari/kanitli-yerlestirme.md "9. Tam adım"). `overlaps` and `contacts` are the world's now (the report does
/// not copy them, T6.3d4): those after the step until an object is added or removed.
pub fn step_json(world: &crate::world::World) -> String {
    let Some(r) = world.report() else { return "null".into() };
    let rejected = match &r.rejected {
        Some(e) => format!("{{\"rule\":{},\"message\":{}}}", json_string(e.rule), json_string(&e.message)),
        None => "null".into(),
    };
    let overlap = |o: &crate::world::Overlap| format!("\"objects\":[{},{}],\"relation\":\"{}\"", o.objects[0], o.objects[1], o.relation.name());
    let overlaps = world.overlaps().iter().map(|o| format!("{{{}}}", overlap(o))).collect::<Vec<_>>().join(",");
    let events = r.events.iter().map(|e| format!("{{\"change\":\"{}\",{}}}", e.change.name(), overlap(&e.overlap))).collect::<Vec<_>>().join(",");
    let contacts = world
        .contacts()
        .iter()
        .map(|c| format!("{{\"objects\":[{},{}],\"element\":\"{}\"}}", c.objects[0], c.objects[1], c.element.name()))
        .collect::<Vec<_>>()
        .join(",");
    let unmeshed = unmeshed_json(&r.unmeshed);
    let local = local_json(r.local.as_ref());
    format!(
        "{{\"step\":{},\"applied\":{},\"mode\":\"{}\",\"local\":{local},\"path\":\"{}\",\"components\":{},\"moved\":{},\"affected\":{},\"k\":{},\"points\":{},\"curves\":{},\"overlaps\":[{overlaps}],\"events\":[{events}],\"contacts\":[{contacts}],\"unmeshed\":{unmeshed},\"attempts\":{},\"rejected\":{rejected}}}",
        r.step,
        r.rejected.is_none(),
        r.mode.name(),
        r.path(),
        components_json(&r.components),
        ids_json(&r.moved),
        ids_json(&r.affected),
        r.k,
        r.points,
        r.curves,
        r.attempts
    )
}

/// The sharing components of a local change as JSON: [{objects, path, reason, left}] (`world::ComponentReport`).
fn components_json(components: &[crate::world::ComponentReport]) -> String {
    let one = |c: &crate::world::ComponentReport| {
        let reason = c.reason.as_deref().map_or("null".into(), json_string);
        format!("{{\"objects\":{},\"path\":\"{}\",\"reason\":{reason},\"left\":{}}}", ids_json(&c.objects), c.rung.name(), ids_json(&c.left))
    };
    format!("[{}]", components.iter().map(one).collect::<Vec<_>>().join(","))
}

/// What the local update of a step or a change did, as JSON (null when it did not carry it out).
fn local_json(local: Option<&crate::world::LocalReport>) -> String {
    match local {
        Some(l) => format!(
            "{{\"removed\":[{},{},{}],\"kept\":{},\"added\":{},\"absorbed\":{},\"absorbedOnSegments\":{},\"absorbedInFacets\":{},\"lifted\":{},\"sceneAbsent\":{},\"residuals\":{},\"cleaned\":{},\"residualTotal\":{},\"records\":{},\"components\":{}}}",
            l.removed[0], l.removed[1], l.removed[2], l.kept, l.added, l.absorbed, l.absorbed_on_segments, l.absorbed_in_facets, l.lifted, l.scene_absent, l.residuals, l.cleaned, l.residual_total, l.records, l.components
        ),
        None => "null".into(),
    }
}

/// The objects out of the mesh as a JSON list of {object, rule, message}.
fn unmeshed_json(unmeshed: &[crate::world::Unmeshed]) -> String {
    let list = unmeshed
        .iter()
        .map(|u| format!("{{\"object\":{},\"rule\":{},\"message\":{}}}", u.object, json_string(u.error.rule), json_string(&u.error.message)))
        .collect::<Vec<_>>()
        .join(",");
    format!("[{list}]")
}

/// The report of the last object change as JSON (`world_text` kind 5; docs/mimari/olcek.md "4."): {kind ("add" |
/// "remove"), objects, mode, affected, local, path, components, unmeshed, attempts}, the path and the components
/// as in a step's report (`step_json`); null before the first.
pub fn change_json(report: Option<&crate::world::ChangeReport>) -> String {
    let Some(r) = report else { return "null".into() };
    format!(
        "{{\"kind\":\"{}\",\"objects\":{},\"mode\":\"{}\",\"affected\":{},\"local\":{},\"path\":\"{}\",\"components\":{},\"unmeshed\":{},\"attempts\":{}}}",
        r.kind.name(),
        ids_json(&r.objects),
        r.mode.name(),
        ids_json(&r.affected),
        local_json(r.local.as_ref()),
        r.path(),
        components_json(&r.components),
        unmeshed_json(&r.unmeshed),
        r.attempts
    )
}

/// Format version of the surface packet (3: the triangles of the representations with their shared facets, T5.10d;
/// 4: the objects out of the mesh, T5.16c).
pub const SURFACE_PACKET_VERSION: u32 = 4;
/// Header length of the surface packet in u32 words.
pub const SURFACE_HEADER_WORDS: usize = 12;

/// Header word indices of the surface packet (docs/mimari/goruntuleyici.md "Yüzey paketi").
pub mod surface_header {
    pub const WORDS: usize = 0;
    pub const VERSION: usize = 1;
    pub const OBJECTS: usize = 2;
    pub const VERTICES: usize = 3;
    pub const TRIANGLES: usize = 4;
    pub const SEGMENTS: usize = 5;
    /// f32 x 3 per surface vertex (all objects in turn), display coordinates.
    pub const POSITIONS: usize = 6;
    /// u32 x 8 per triangle: three vertices (packet-wide), facet (of the object's representation, at the pose), object
    /// id, glb triangle (`u32::MAX` for a star triangle, K30), rest facet (`u32::MAX` if the glb triangle is dropped at
    /// rest), shared facet (its index in the shared list, `u32::MAX` if the object has the facet alone).
    pub const TRIANGLE_LIST: usize = 7;
    /// u32 x 3 per constraint edge: two vertices (packet-wide), object id.
    pub const SEGMENT_LIST: usize = 8;
    pub const SHARED: usize = 9;
    /// Per shared facet: the number of its owners k, then k x (object id, facet of its representation), objects
    /// ascending. Each owner's representation holds its triangles; the first owner's are drawn
    /// (docs/mimari/kesin-temas.md "8.").
    pub const SHARED_LIST: usize = 10;
    /// The objects out of the mesh (docs/mimari/kanitli-yerlestirme.md "9. Tam adım"): their number, then per object
    /// its id, its vertex count v and triangle count t, f32 x 3 x v display positions and u32 x 4 x t triangles (three
    /// vertices of the object, the rest facet or `u32::MAX`). They are not in the lists above: the mesh does not hold
    /// them; the viewer draws them apart.
    pub const UNMESHED_LIST: usize = 11;
}

/// Writes the surface packet of a world into `out` (cleared first): the triangles of the objects' representations at
/// their poses (docs/mimari/ic-ice-gecme.md "4."; split where they touch or cross others) with facets, glb triangles and
/// rest facets (`World::origins`), the shared facets with their owners, and the constraint edges, for drawing (a shell
/// of the gap mode by its pieces in the input triangles, `intersect::drawn`; their crossings after its vertices); then the
/// objects out of the mesh with their triangles at their poses: those of the prepared surface, or the input triangles
/// with each vertex rounded on its own for an object that preparation rejected at its pose.
pub fn surface_packet(world: &crate::world::World, out: &mut Vec<u32>) {
    use surface_header as h;
    out.clear();
    out.resize(SURFACE_HEADER_WORDS, 0);
    let arrangement = world.arrangement();
    let reps = &arrangement.representations;
    let mut shared: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for (k, sf) in arrangement.shared_facets.iter().enumerate() {
        for &(object, facet, _) in &sf.owners {
            shared.insert((object, facet), k as u32);
        }
    }
    // The surface of each object in the mesh: its representation, or its shell in the gap mode (`World::representation`).
    let surfaces: Vec<&crate::surface::Surface> = (0..reps.len() as u32).map(|o| world.representation(o)).collect();
    // A shell is drawn by its pieces, each in one input triangle (`intersect::drawn`, T6.23c): the kept part of a facet
    // is triangulated as a whole.
    let shells: BTreeSet<u32> = world.gapped().into_iter().collect();
    let drawings: Vec<Option<crate::intersect::Drawn>> = (0..reps.len() as u32)
        .map(|o| {
            let whole = world.prepared().get(o as usize).and_then(|p| p.surface.as_deref()).filter(|_| shells.contains(&o))?;
            Some(crate::intersect::drawn(whole, surfaces[o as usize]))
        })
        .collect();
    let mut bases = Vec::new();
    let mut base = 0u32;
    out[h::POSITIONS] = out.len() as u32;
    for (s, drawing) in surfaces.iter().zip(&drawings) {
        bases.push(base);
        base += s.vertices.len() as u32;
        for p in &s.vertices {
            out.extend(to_display(p).map(f32::to_bits));
        }
        for r in drawing.iter().flat_map(|d| &d.points) {
            out.extend(crate::grid::to_display_f64(r.to_f64()).map(f32::to_bits));
            base += 1;
        }
    }
    out[h::TRIANGLE_LIST] = out.len() as u32;
    let mut triangles = 0;
    for (id, ((s, &b), drawing)) in surfaces.iter().zip(&bases).zip(&drawings).enumerate() {
        let record = |out: &mut Vec<u32>, tri: [u32; 3], facet: u32, input: u32| {
            let [glb, rest] = world.origins().get(id).and_then(|o| o.get(input as usize)).copied().unwrap_or([input, facet]);
            let sf = shared.get(&(id as u32, facet)).copied().unwrap_or(u32::MAX);
            out.extend([tri[0] + b, tri[1] + b, tri[2] + b, facet, id as u32, glb, rest, sf]);
        };
        match (drawing, world.prepared().get(id).and_then(|p| p.surface.as_deref())) {
            (Some(d), Some(whole)) => {
                for piece in &d.triangles {
                    record(out, piece.vertices, s.facet_of[piece.kept as usize], whole.input_triangle[piece.whole as usize]);
                    triangles += 1;
                }
            }
            _ => {
                for (t, tri) in s.triangles.iter().enumerate() {
                    record(out, *tri, s.facet_of[t], s.input_triangle[t]);
                    triangles += 1;
                }
            }
        }
    }
    out[h::SEGMENT_LIST] = out.len() as u32;
    let mut segments = 0;
    for (id, (s, &b)) in surfaces.iter().zip(&bases).enumerate() {
        for seg in &s.segments {
            out.extend([seg.vertices[0] + b, seg.vertices[1] + b, id as u32]);
            segments += 1;
        }
    }
    out[h::SHARED_LIST] = out.len() as u32;
    for sf in &arrangement.shared_facets {
        out.push(sf.owners.len() as u32);
        out.extend(sf.owners.iter().flat_map(|&(object, facet, _)| [object, facet]));
    }
    out[h::UNMESHED_LIST] = out.len() as u32;
    out.push(world.unmeshed().len() as u32);
    for u in world.unmeshed() {
        let o = u.object as usize;
        let rest_of = |input: u32| world.origins().get(o).and_then(|g| g.get(input as usize)).map_or(u32::MAX, |g| g[1]);
        let (points, triangles): (Vec<crate::grid::Point>, Vec<[u32; 4]>) = match world.prepared()[o].surface.as_ref() {
            Some(s) => (s.vertices.clone(), s.triangles.iter().zip(&s.input_triangle).map(|(t, &input)| [t[0], t[1], t[2], rest_of(input)]).collect()),
            None => {
                let object = &world.objects()[o];
                let posed = world.poses()[o].apply(&object.positions, world.centre(u.object));
                let rounded: Result<Vec<_>, _> = match world.map() {
                    Some(map) => posed.iter().map(|p| map.to_grid(*p)).collect(),
                    None => Ok(Vec::new()),
                };
                match rounded {
                    Ok(points) if !points.is_empty() => (points, object.triangles.iter().enumerate().map(|(t, v)| [v[0], v[1], v[2], rest_of(t as u32)]).collect()),
                    _ => (Vec::new(), Vec::new()),
                }
            }
        };
        out.extend([u.object, points.len() as u32, triangles.len() as u32]);
        for p in &points {
            out.extend(to_display(p).map(f32::to_bits));
        }
        out.extend(triangles.iter().flatten());
    }
    out[h::WORDS] = out.len() as u32;
    out[h::VERSION] = SURFACE_PACKET_VERSION;
    out[h::OBJECTS] = reps.len() as u32;
    out[h::VERTICES] = base;
    out[h::TRIANGLES] = triangles;
    out[h::SEGMENTS] = segments;
    out[h::SHARED] = arrangement.shared_facets.len() as u32;
}

/// Format version of the camera packet (3: the owners of each visible part, T5.10d).
pub const CAMERA_PACKET_VERSION: u32 = 3;
/// Header length of the camera packet in u32 words.
pub const CAMERA_HEADER_WORDS: usize = 22;
/// Number of statistics words of the camera packet.
pub const CAMERA_STAT_WORDS: usize = 13;

/// Header word indices of the camera packet (docs/mimari/goruntuleyici.md "Kamera paketi").
pub mod camera_header {
    pub const WORDS: usize = 0;
    pub const VERSION: usize = 1;
    pub const PARTS: usize = 2;
    pub const RINGS: usize = 3;
    pub const RING_CORNERS: usize = 4;
    pub const CELLS: usize = 5;
    pub const CELL_CORNERS: usize = 6;
    pub const TRACES: usize = 7;
    pub const SILHOUETTES: usize = 8;
    /// u32 x 6 per visible part: mesh facet, object and facet within it (the surface packet's facet) of the owner
    /// whose face is seen (`seen_owner`), number of rings, that owner's seen side (0 outer, 1 inner; K26), number of
    /// owners.
    pub const PART_LIST: usize = 9;
    /// u32 per ring, parts in turn: number of corners.
    pub const RING_LIST: usize = 10;
    /// f32 x 3 per ring corner, rings in turn, display coordinates.
    pub const RING_CORNER_LIST: usize = 11;
    /// u32 x 4 per visible cell: object, facet within its object, number of corners, seen side (of its part's seen
    /// owner).
    pub const CELL_LIST: usize = 12;
    /// f32 x 3 per cell corner, cells in turn, display coordinates (a convex polygon per cell).
    pub const CELL_CORNER_LIST: usize = 13;
    /// u32 + f32 x 6 per trace: mesh facet, then its two ends in display coordinates.
    pub const TRACE_LIST: usize = 14;
    /// u32 x 2 per silhouette: its end vertices.
    pub const SILHOUETTE_LIST: usize = 15;
    /// f32 x 3 x 5: the eye, then where the four corner rays leave the cube, in corner order.
    pub const FRUSTUM: usize = 16;
    /// u32 x CAMERA_STAT_WORDS: reached tets, walls, candidates, silhouettes, wedges, traces, cells, visible facets,
    /// links, components, witness rays, conflicts, unresolved components.
    pub const STATS: usize = 17;
    /// Number of owner records.
    pub const OWNERS: usize = 18;
    /// u32 x 3 per owner of each part, parts in turn, objects ascending: object, facet within it, seen side
    /// (docs/mimari/kesin-temas.md "8.").
    pub const OWNER_LIST: usize = 19;
}

/// Display coordinates of an f64 grid position (as `to_display`).
fn display_f64(p: &[f64; 3]) -> [f32; 3] {
    p.map(|c| (c / crate::grid::S as f64 - 0.5) as f32)
}

/// Where the four corner rays of a frustum from the eye at grid position `e` leave the cube, in corner order (grid
/// coordinates as f64, for display): what the camera packet draws of the frustum, and the view through the membranes
/// too.
pub fn frustum_ends(e: &[f64; 3], frustum: &crate::visibility::Frustum) -> [[f64; 3]; 4] {
    frustum.corners().map(|c| {
        let reach = (0..3)
            .filter(|&k| c[k] != 0)
            .map(|k| if c[k] > 0 { (crate::grid::S as f64 - e[k]) / c[k] as f64 } else { e[k] / -c[k] as f64 })
            .fold(f64::INFINITY, f64::min);
        [0, 1, 2].map(|k| e[k] + reach * c[k] as f64)
    })
}

/// Writes the camera packet of the last view of `view` in `world` into `out` (cleared first;
/// docs/mimari/goruntuleyici.md "Kamera paketi"): the visible parts with their owners and rings, the visible cells as
/// convex polygons for filling, the traces, the silhouettes, the frustum and the statistics. A facet's number within
/// an object is its index in the object's placement (`Placement::facets`), the facet of the surface packet.
pub fn camera_packet(
    world: &crate::world::World,
    view: &crate::visibility::PartView,
    camera: &crate::visibility::Camera,
    stats: &crate::visibility::ViewStats,
    out: &mut Vec<u32>,
) {
    use crate::visibility::{owner_sides, seen_owner};
    use camera_header as h;
    out.clear();
    out.resize(CAMERA_HEADER_WORDS, 0);
    let mesh = world.mesh();
    let mut local: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for (object, p) in world.placements().iter().enumerate() {
        for (k, &f) in p.facets.iter().enumerate() {
            local.insert((f, object as u32), k as u32);
        }
    }
    let eye = camera.eye.pos(mesh);
    let owner = |f: u32, (object, inner): (u32, bool)| [object, local[&(f, object)], inner as u32];
    let floats = |out: &mut Vec<u32>, p: &[f64; 3]| out.extend(display_f64(p).map(f32::to_bits));
    let parts = view.parts();
    out[h::PART_LIST] = out.len() as u32;
    for part in parts {
        let [object, facet, inner] = owner(part.facet, part.seen());
        out.extend([part.facet, object, facet, part.rings.len() as u32, inner, part.owners.len() as u32]);
    }
    out[h::RING_LIST] = out.len() as u32;
    let rings: Vec<_> = parts.iter().flat_map(|p| &p.rings).collect();
    out.extend(rings.iter().map(|r| r.len() as u32));
    out[h::RING_CORNER_LIST] = out.len() as u32;
    for corner in rings.iter().copied().flatten() {
        floats(out, &corner.position);
    }
    let cells: Vec<_> = view.cells().iter().filter(|c| c.visible).collect();
    out[h::CELL_LIST] = out.len() as u32;
    for c in &cells {
        let [object, facet, inner] = owner(c.facet, seen_owner(&owner_sides(mesh, c.facet, eye)));
        out.extend([object, facet, c.corners.len() as u32, inner]);
    }
    out[h::CELL_CORNER_LIST] = out.len() as u32;
    for p in cells.iter().flat_map(|c| &c.corners) {
        floats(out, p);
    }
    out[h::TRACE_LIST] = out.len() as u32;
    for t in view.traces() {
        out.push(t.facet);
        floats(out, &t.ends[0]);
        floats(out, &t.ends[1]);
    }
    out[h::SILHOUETTE_LIST] = out.len() as u32;
    let silhouettes = view.flood().silhouettes();
    for s in silhouettes {
        out.extend(s.ends);
    }
    out[h::FRUSTUM] = out.len() as u32;
    let e = eye.to_f64();
    floats(out, &e);
    for end in frustum_ends(&e, &camera.frustum) {
        floats(out, &end);
    }
    out[h::STATS] = out.len() as u32;
    let f = &stats.flood;
    out.extend([
        f.reached,
        f.walls,
        f.candidates,
        f.silhouettes,
        stats.wedges,
        stats.traces,
        stats.cells,
        stats.visible_facets,
        stats.links,
        stats.components,
        stats.witnesses,
        stats.conflicts,
        stats.unresolved,
    ]);
    out[h::OWNER_LIST] = out.len() as u32;
    for part in parts {
        for &o in &part.owners {
            out.extend(owner(part.facet, o));
        }
    }
    out[h::WORDS] = out.len() as u32;
    out[h::VERSION] = CAMERA_PACKET_VERSION;
    out[h::PARTS] = parts.len() as u32;
    out[h::RINGS] = rings.len() as u32;
    out[h::RING_CORNERS] = rings.iter().map(|r| r.len() as u32).sum();
    out[h::CELLS] = cells.len() as u32;
    out[h::CELL_CORNERS] = cells.iter().map(|c| c.corners.len() as u32).sum();
    out[h::TRACES] = view.traces().len() as u32;
    out[h::SILHOUETTES] = silhouettes.len() as u32;
    out[h::OWNERS] = parts.iter().map(|p| p.owners.len() as u32).sum();
}

/// A list of tet ids as a JSON array.
pub fn ids_json(ids: &[crate::mesh::TetId]) -> String {
    format!("[{}]", ids.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(","))
}

/// The bytes the tet, vertex and position arrays of a mesh hold (their capacity, docs/mimari/olcek.md "2.").
pub fn array_bytes(mesh: &Mesh) -> [usize; 3] {
    use std::mem::size_of;
    [
        mesh.tets.capacity() * size_of::<crate::mesh::TetRecord>(),
        mesh.vertices.capacity() * size_of::<crate::mesh::VertexRecord>(),
        mesh.positions.capacity() * size_of::<crate::grid::Point>(),
    ]
}

/// Mesh statistics as a JSON object: counts, counters, log length, constraint records, vertices by kind
/// (`vertex_kinds`: input, edge, facet and volume Steiner points, intersection points; cube corners left out), the
/// bytes of the tet, vertex and position arrays (`array_bytes`) and the edge degree distribution. `vertices` counts the
/// vertices in use, free slots (T5.3) left out.
pub fn stats_json(mesh: &Mesh) -> String {
    let edges = edge_degrees(mesh);
    let mut faces = BTreeSet::new();
    for t in mesh.active_tets() {
        for i in 0..4 {
            faces.insert(face_key(mesh.tet(t).face(i)));
        }
    }
    let mut degrees: BTreeMap<u32, u32> = BTreeMap::new();
    for &d in edges.values() {
        *degrees.entry(d).or_insert(0) += 1;
    }
    let mut kinds = [0u32; crate::mesh::VERTEX_KINDS];
    // Free slots (T5.3) are no vertices.
    for v in mesh.vertices.iter().filter(|v| !v.is_free() && !v.is_cube_corner()) {
        kinds[v.kind() as usize] += 1;
    }
    let bytes = array_bytes(mesh);
    let mut s = format!(
        "{{\"digest\":\"{:016x}\",\"vertices\":{},\"edges\":{},\"faces\":{},\"tets\":{},\"free_slots\":{},\"marked_faces\":{},\"op_seq\":{},\"mesh_version\":{},\"log_lines\":{},\"interior_edge_mean_degree\":{:.4},\"facets\":{},\"segments\":{},\"vertex_kinds\":[{},{},{},{},{}],\"tet_bytes\":{},\"vertex_bytes\":{},\"position_bytes\":{},\"edge_degrees\":{{",
        mesh.digest(),
        mesh.vertices.len() - mesh.free_vertices.len(),
        edges.len(),
        faces.len(),
        mesh.tet_count(),
        mesh.free.len(),
        marked_faces(mesh).len(),
        mesh.op_seq,
        mesh.mesh_version,
        mesh.log.len(),
        interior_edge_mean_degree(mesh),
        mesh.facets.len(),
        mesh.segments.len(),
        kinds[0],
        kinds[1],
        kinds[2],
        kinds[3],
        kinds[4],
        bytes[0],
        bytes[1],
        bytes[2],
    );
    for (k, (degree, count)) in degrees.iter().enumerate() {
        let _ = write!(s, "{}\"{degree}\":{count}", if k > 0 { "," } else { "" });
    }
    s.push_str("}}");
    s
}

/// A violation as a JSON object {rule, message, tet, vertex} (absent tet or vertex as null).
pub fn violation_json(v: &Violation) -> String {
    let id = |x: Option<u32>| x.map_or("null".to_string(), |x| x.to_string());
    format!(
        "{{\"rule\":{},\"message\":{},\"tet\":{},\"vertex\":{},\"warning\":{}}}",
        json_string(v.rule),
        json_string(&v.message),
        id(v.tet),
        id(v.vertex),
        v.warning
    )
}

/// A JSON string literal.
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_packet_layout() {
        let mesh = Mesh::new_cube(1);
        let mut p = Vec::new();
        draw_packet(&mesh, &mut p);
        assert_eq!(p[header::WORDS] as usize, p.len());
        assert_eq!(p[header::VERSION], PACKET_VERSION);
        assert_eq!([p[header::VERTICES], p[header::TETS], p[header::EDGES], p[header::MARKED]], [8, 6, 19, 0]);
        let pos = p[header::POSITIONS] as usize;
        assert_eq!(p[header::VERTEX_FLAGS] as usize, pos + 24);
        // Corner 7 is (S, S, S) -> (0.5, 0.5, 0.5).
        assert_eq!(f32::from_bits(p[pos + 21]), 0.5);
        assert_eq!(f32::from_bits(p[pos]), -0.5);
        let edges = p[header::EDGE_LIST] as usize;
        let degree_sum: u32 = (0..19).map(|e| p[edges + 3 * e + 2]).sum();
        assert_eq!(degree_sum, 36);
        // The main diagonal 0-7 is in all six tets.
        assert!((0..19).any(|e| p[edges + 3 * e..edges + 3 * e + 3] == [0, 7, 6]));
        assert_eq!(p[header::TET_IDS] as usize + 6, p[header::SEGMENT_LIST] as usize);
        assert_eq!((p[header::SEGMENTS], p[header::SEGMENT_LIST]), (0, p[header::OWNER_SET_LIST]));
        // One owner set, the empty one outside every object: its length 0.
        assert_eq!((p[header::OWNER_SETS], &p[p[header::OWNER_SET_LIST] as usize..]), (1, &[0][..]));
    }

    #[test]
    fn placed_segments_are_in_the_packet_with_their_status() {
        use crate::mesh::Recovery;
        let mut mesh = Mesh::new_cube(1);
        let base = Segment { id: 0, wings: vec![0, 0], parent: -1, depth: 0, protected: false, recovery: None };
        mesh.segments.insert((0, 7), base.clone());
        mesh.segments.insert((1, 2), Segment { recovery: Some(Recovery::Natural), protected: true, ..base.clone() });
        mesh.segments.insert((3, 4), Segment { recovery: Some(Recovery::Flips), protected: true, depth: 2, parent: 0, ..base });
        let mut p = Vec::new();
        draw_packet(&mesh, &mut p);
        let at = p[header::SEGMENT_LIST] as usize;
        assert_eq!(p[header::SEGMENTS], 3);
        assert_eq!(p[at..at + 9], [0, 7, 0, 1, 2, 1, 3, 4, 3 | 4]);
        assert_eq!(p[header::OWNER_SET_LIST] as usize, at + 9);
    }

    #[test]
    fn surface_packet_and_report_of_a_box() {
        use crate::scenes::{MotionKind, ObjectKind, motion_scene, object_scene};
        use crate::world::World;
        let mut objects = object_scene(ObjectKind::Box, 0, 1);
        objects.extend(object_scene(ObjectKind::MixedBox, 0, 1));
        let (_, prepared) = crate::surface::prepare_scene(&objects).unwrap();
        let mut w = World::new(1);
        w.add_object(objects[0].clone()).unwrap();
        assert!(w.add_object(objects[1].clone()).is_err());
        let mut p = Vec::new();
        surface_packet(&w, &mut p);
        use surface_header as h;
        assert_eq!(p[h::WORDS] as usize, p.len());
        // The mixed box is refused and left out.
        assert_eq!([p[h::OBJECTS], p[h::VERTICES], p[h::TRIANGLES], p[h::SEGMENTS], p[h::SHARED]], [1, 8, 12, 12, 0]);
        assert_eq!(p[h::TRIANGLE_LIST] as usize, p[h::POSITIONS] as usize + 24);
        assert_eq!(p[h::SEGMENT_LIST] as usize, p[h::TRIANGLE_LIST] as usize + 96);
        assert_eq!(p[h::SHARED_LIST] as usize, p[h::SEGMENT_LIST] as usize + 36);
        let first = &p[p[h::TRIANGLE_LIST] as usize..][..8];
        assert_eq!(first[3..], [0, 0, 0, 0, u32::MAX], "facet, object, glb triangle, rest facet and shared facet of the first triangle");
        // The sliding box at rest stands on the base: the face they share is in both representations, with its owners.
        let scene = motion_scene(MotionKind::SlidingBox, 1);
        let mut w = World::new(scene.seed);
        for r in w.add_objects(scene.objects) {
            r.unwrap();
        }
        surface_packet(&w, &mut p);
        assert_eq!([p[h::OBJECTS], p[h::SHARED]], [2, 1]);
        let list = &p[p[h::SHARED_LIST] as usize..][..5];
        assert_eq!([list[0], list[1], list[3]], [2, 0, 1], "two owners, the base first");
        let triangles: Vec<&[u32]> = p[p[h::TRIANGLE_LIST] as usize..][..8 * p[h::TRIANGLES] as usize].chunks(8).collect();
        let of = |object: u32, facet: u32| triangles.iter().filter(|t| t[4] == object && t[3] == facet).collect::<Vec<_>>();
        let (base, small) = (of(list[1], list[2]), of(list[3], list[4]));
        assert!(!base.is_empty() && base.len() == small.len() && base.iter().chain(&small).all(|t| t[7] == 0));
        assert_eq!(triangles.iter().filter(|t| t[7] == 0).count(), base.len() + small.len());
        let json = report_json(0, &prepared[0].report, None);
        assert_eq!(json, "{\"id\":0,\"name\":\"box\",\"input_vertices\":8,\"input_triangles\":12,\"welded_vertices\":8,\"dropped_repeated\":0,\"dropped_collinear\":0,\"facets\":6,\"segments\":12,\"flipped\":false,\"open\":0,\"rejected\":null,\"placement\":null}");
        let mixed = report_json(1, &prepared[1].report, None);
        assert!(mixed.ends_with(",\"open\":0,\"rejected\":{\"rule\":\"karisik-yon\",\"message\":\"mixed-box: edge (1, 7) runs the same way in input triangles 2 and 3: the orientation is not consistent\"},\"placement\":null}"), "{mixed}");
        // An open box is accepted with the edges of its open boundary (K66).
        let (_, open) = crate::surface::prepare_scene(&object_scene(ObjectKind::OpenBox, 0, 1)).unwrap();
        assert!(report_json(2, &open[0].report, None).contains(",\"flipped\":false,\"open\":3,\"rejected\":null,"));
        let stats = PlacementStats {
            vertices: 8,
            segments: 12,
            natural: 11,
            split: 1,
            r3: 1,
            edge_steiner: 4,
            max_depth: 3,
            facets: 6,
            facets_natural: 5,
            facets_split: 1,
            f2: 2,
            facet_steiner: 1,
            inside_tets: 9,
            ..Default::default()
        };
        assert!(report_json(0, &prepared[0].report, Some(&stats)).ends_with(",\"placement\":{\"vertices\":8,\"segments\":12,\"natural\":11,\"later\":0,\"by_flip\":0,\"by_flips\":0,\"split\":1,\"r1\":0,\"r2\":0,\"r3\":1,\"flips\":0,\"edge_steiner\":4,\"max_depth\":3,\"facets\":6,\"facets_natural\":5,\"facets_by_flips\":0,\"facets_split\":1,\"f1\":0,\"f2\":2,\"facet_steiner\":1,\"inside_tets\":9,\"steiner_warning\":true,\"intersection_points\":0,\"shared_points\":0,\"shared_segments\":0,\"shared_facets\":0}}"));
        let json = objects_json(&object_scene(ObjectKind::Box, 0, 1));
        assert!(json.starts_with("{\"objects\":[{\"name\":\"box\",\"positions\":[-1.5,-1.0,-2.0,1.5,"), "{json}");
    }

    #[test]
    fn walk_json_of_a_cube_diagonal() {
        let mesh = Mesh::new_cube(1);
        let json = walk_json(&mesh, 0, 7).unwrap();
        assert!(json.starts_with("{\"from\":0,\"to\":7,\"end\":\"reached\",\"events\":[{\"kind\":\"vertex\","), "{json}");
        assert!(json.contains("{\"kind\":\"edge\",\"tet\":") && json.contains("\"vertices\":[0,7],\"along\":true}"), "{json}");
        assert!(json.ends_with("\"vertices\":[7],\"along\":false}]}"), "{json}");
        let json = walk_json(&mesh, 1, 6).unwrap();
        assert_eq!(json.matches("\"kind\":\"face\"").count(), 2, "{json}");
        assert_eq!(walk_json(&mesh, 0, 99).unwrap_err().rule, "kose-yok");
    }

    #[test]
    fn sight_and_visible_from_json() {
        let mesh = Mesh::new_cube(1);
        let mut vis = crate::visibility::Visibility::new(1);
        assert_eq!(sight_json(&mut vis, &mesh, 0, 7).unwrap(), "{\"from\":0,\"to\":7,\"visible\":true,\"events\":3,\"blocker\":null}");
        assert_eq!(visible_from_json(&mut vis, &mesh, 0).unwrap(), "{\"observer\":0,\"visible\":[4,7,6,2,5,3,1],\"reached\":6,\"candidates\":7}");
        assert_eq!(sight_json(&mut vis, &mesh, 0, 99).unwrap_err().rule, "kose-yok");
    }

    #[test]
    fn stats_and_violation_json() {
        let mesh = Mesh::new_cube(1);
        // Kuhn: 6 cube edges in one tet, 6 cube edges and 6 face diagonals in two, the main diagonal in six.
        assert_eq!(
            stats_json(&mesh),
            format!("{{\"digest\":\"{:016x}\",\"vertices\":8,\"edges\":19,\"faces\":18,\"tets\":6,\"free_slots\":0,\"marked_faces\":0,\"op_seq\":0,\"mesh_version\":0,\"log_lines\":1,\"interior_edge_mean_degree\":6.0000,\"facets\":0,\"segments\":0,\"vertex_kinds\":[0,0,0,0,0],\"tet_bytes\":{},\"vertex_bytes\":{},\"position_bytes\":{},\"edge_degrees\":{{\"1\":6,\"2\":12,\"6\":1}}}}", mesh.digest(), 64 * mesh.tets.capacity(), 32 * mesh.vertices.capacity(), 24 * mesh.positions.capacity())
        );
        assert!(mesh.tets.capacity() >= 6 && mesh.vertices.capacity() >= 8);
        let v = Violation { rule: "kose-ipucu", message: "a \"quoted\"\nline".into(), tet: None, vertex: Some(3), warning: false };
        assert_eq!(violation_json(&v), "{\"rule\":\"kose-ipucu\",\"message\":\"a \\\"quoted\\\"\\nline\",\"tet\":null,\"vertex\":3,\"warning\":false}");
    }
}
