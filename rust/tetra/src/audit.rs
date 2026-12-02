//! Contract rules: L1 (local, after every operation in development and tests) and L2 (the whole mesh).
//! docs/mimari/ag-sozlesmesi.md (rule definitions), docs/test-ve-dogrulama.md "Denetim düzeyleri".
//!
//! The auditor never trusts the records: every index is range-checked, so a broken mesh yields violations, not panics.
//! Global scans are allowed here (docs/kod-kurallari.md "Genel tarama yok").

use std::collections::{BTreeMap, BTreeSet};

use crate::grid::{S, strictly_inside};
use crate::mesh::{CUBE_CORNERS, Mesh, Neighbor, TetId, VertexId, cube_corner, face_key};
use crate::predicates::deep::{self, Pos, Sum, insphere, orient3d};
use crate::predicates::{I256, PlaneFrame, orient2d_in_plane_wide, orient3d_det, triangle_normal};

/// L1 rules (local).
pub const L1_RULES: [&str; 6] = ["tet-kose", "tet-yonelim", "komsu-ayna", "komsu-cerceve", "isaret-ayna", "kose-ipucu"];
/// Rules added by L2 (global).
pub const L2_RULES: [&str; 14] = [
    "serbest-liste",
    "kose-tekrar",
    "cerceve-disi",
    "kaplama",
    "euler",
    "kose-yildizi",
    "kenar-halkasi",
    "kisitli-delaunay",
    "isaret-parca",
    "kisit-kenar",
    "kisit-parca",
    "sahip",
    "parca-sahip",
    "kenar-kanat",
];

/// A broken rule, with the tet or vertex it was found at. A warning does not fail an audit: today only
/// `kisitli-delaunay` once the mesh has constraints (K6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub message: String,
    pub tet: Option<TetId>,
    pub vertex: Option<VertexId>,
    pub warning: bool,
}

impl Violation {
    fn at_tet(rule: &'static str, t: TetId, message: String) -> Self {
        Self { rule, message, tet: Some(t), vertex: None, warning: false }
    }

    fn at_vertex(rule: &'static str, v: VertexId, message: String) -> Self {
        Self { rule, message, tet: None, vertex: Some(v), warning: false }
    }

    fn global(rule: &'static str, message: String) -> Self {
        Self { rule, message, tet: None, vertex: None, warning: false }
    }

    /// One line: "rule: message [tet t] [vertex v]", "(warning)" appended for a warning.
    pub fn text(&self) -> String {
        let mut s = format!("{}: {}", self.rule, self.message);
        if let Some(t) = self.tet {
            s.push_str(&format!(" [tet {t}]"));
        }
        if let Some(v) = self.vertex {
            s.push_str(&format!(" [vertex {v}]"));
        }
        if self.warning {
            s.push_str(" (warning)");
        }
        s
    }
}

/// The violations that are errors (not warnings): an audit passes when this is empty.
pub fn errors(violations: &[Violation]) -> Vec<&Violation> {
    violations.iter().filter(|v| !v.warning).collect()
}

/// Runs an audit level: 0 nothing, 1 the L1 rules on every active tet and vertex, 2 (or more) all rules.
pub fn audit(mesh: &Mesh, level: u8) -> Vec<Violation> {
    match level {
        0 => Vec::new(),
        1 => {
            let tets: Vec<TetId> = mesh.active_tets().collect();
            audit_local(mesh, &tets)
        }
        _ => audit_global(mesh),
    }
}

/// L1 on the given tets and the vertices of those tets. Inactive or unknown tets are skipped.
pub fn audit_local(mesh: &Mesh, tets: &[TetId]) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut vertices = BTreeSet::new();
    for &t in tets {
        if (t as usize) < mesh.tets.len() && mesh.tets[t as usize].is_active() {
            check_tet(mesh, t, &mut out);
            for i in 0..4 {
                let v = mesh.tets[t as usize].raw_vertex(i);
                if vertex_exists(mesh, v) {
                    vertices.insert(v as VertexId);
                }
            }
        }
    }
    for v in vertices {
        check_hint(mesh, v, &mut out);
    }
    out
}

/// L2: L1 on the whole mesh and the global rules.
pub fn audit_global(mesh: &Mesh) -> Vec<Violation> {
    let mut out = Vec::new();
    let active: Vec<TetId> = mesh.active_tets().collect();
    for &t in &active {
        check_tet(mesh, t, &mut out);
    }
    for v in 0..mesh.vertices.len() as VertexId {
        if !mesh.vertices[v as usize].is_free() {
            check_hint(mesh, v, &mut out);
        }
    }
    check_free_list(mesh, &mut out);
    check_duplicate_vertices(mesh, &mut out);
    check_frame(mesh, &mut out);

    let sound: Vec<TetId> = active.into_iter().filter(|&t| is_sound(mesh, t)).collect();
    check_coverage(mesh, &sound, &mut out);
    let topology = Topology::new(mesh, &sound);
    check_euler(mesh, &topology, &sound, &mut out);
    check_stars(mesh, &topology, &mut out);
    check_rings(mesh, &topology, &mut out);
    check_delaunay(mesh, &sound, &mut out);
    let marked = check_marks(mesh, &sound, &mut out);
    check_segments(mesh, &topology, &mut out);
    check_facet_coverage(mesh, &marked, &mut out);
    check_owners(mesh, &sound, &mut out);
    check_facet_owners(mesh, &sound, &mut out);
    check_wings(mesh, &topology, &mut out);
    out
}

/// In range and not a free slot.
/// A vertex id in range whose slot is in use and has a position (a deep mark with its point; `Mesh::has_position`).
fn vertex_exists(mesh: &Mesh, raw: i32) -> bool {
    raw >= 0 && (raw as usize) < mesh.vertices.len() && !mesh.vertices[raw as usize].is_free() && mesh.has_position(raw as VertexId)
}

fn tet_exists(mesh: &Mesh, raw: i32) -> bool {
    raw >= 0 && (raw as usize) < mesh.tets.len() && mesh.tets[raw as usize].is_active()
}

/// Active with four distinct existing vertices: safe for geometric and topological checks.
fn is_sound(mesh: &Mesh, t: TetId) -> bool {
    let r = &mesh.tets[t as usize];
    if !r.is_active() || !(0..4).all(|i| vertex_exists(mesh, r.raw_vertex(i))) {
        return false;
    }
    let v = r.vertices();
    (0..4).all(|i| (i + 1..4).all(|j| v[i] != v[j]))
}

/// True if the sequence (x, y, z) is a rotation of (a, c, b): the same face with the opposite orientation.
fn is_reversed(f: [VertexId; 3], g: [VertexId; 3]) -> bool {
    let reversed = [f[0], f[2], f[1]];
    (0..3).any(|k| [g[k], g[(k + 1) % 3], g[(k + 2) % 3]] == reversed)
}

fn check_tet(mesh: &Mesh, t: TetId, out: &mut Vec<Violation>) {
    let r = &mesh.tets[t as usize];
    if !(0..4).all(|i| vertex_exists(mesh, r.raw_vertex(i))) {
        out.push(Violation::at_tet("tet-kose", t, format!("vertex ids {:?} out of range, free or without a position", [0, 1, 2, 3].map(|i| r.raw_vertex(i)))));
        return;
    }
    if !is_sound(mesh, t) {
        out.push(Violation::at_tet("tet-kose", t, format!("repeated vertex in {:?}", r.vertices())));
        return;
    }
    let p = r.vertices().map(|v| mesh.pos(v));
    if orient3d(p[0], p[1], p[2], p[3]) <= 0 {
        out.push(Violation::at_tet("tet-yonelim", t, format!("orient3d of {:?} is not positive", r.vertices())));
    }
    for i in 0..4 {
        let raw = r.raw_neighbor(i);
        if raw >= 0 {
            if !tet_exists(mesh, raw) {
                out.push(Violation::at_tet("komsu-ayna", t, format!("face {i}: neighbor {raw} is not an active tet")));
                continue;
            }
            let u = raw as TetId;
            let j = r.nface(i);
            let ur = &mesh.tets[u as usize];
            if ur.raw_neighbor(j) != t as i32 || ur.nface(j) != i {
                out.push(Violation::at_tet(
                    "komsu-ayna",
                    t,
                    format!("face {i}: neighbor {u} face {j} points to {} face {}", ur.raw_neighbor(j), ur.nface(j)),
                ));
                continue;
            }
            if !is_sound(mesh, u) {
                continue; // reported by the neighbor's own tet-kose
            }
            if !is_reversed(r.face(i), ur.face(j)) {
                out.push(Violation::at_tet(
                    "komsu-ayna",
                    t,
                    format!("face {i} {:?} and neighbor {u} face {j} {:?} are not the same face reversed", r.face(i), ur.face(j)),
                ));
            }
            if r.mark(i) != ur.mark(j) {
                out.push(Violation::at_tet("isaret-ayna", t, format!("face {i} mark {} but neighbor {u} has {}", r.mark(i), ur.mark(j))));
            }
        } else {
            let side = -1 - raw;
            if side > 5 {
                out.push(Violation::at_tet("komsu-cerceve", t, format!("face {i}: invalid frame code {raw}")));
                continue;
            }
            if mesh.frame_side(r.face(i)) != Some(side as u8) || !on_side(mesh, r.face(i), side as u8) {
                out.push(Violation::at_tet("komsu-cerceve", t, format!("face {i} {:?} is not on cube side {side}", r.face(i))));
            }
            if r.mark(i) != -1 {
                out.push(Violation::at_tet("isaret-ayna", t, format!("frame face {i} is marked {}", r.mark(i))));
            }
        }
    }
}

fn on_side(mesh: &Mesh, f: [VertexId; 3], side: u8) -> bool {
    let axis = (side / 2) as usize;
    let bound = if side.is_multiple_of(2) { 0 } else { S };
    f.iter().all(|&v| mesh.position(v)[axis] == bound)
}

fn check_hint(mesh: &Mesh, v: VertexId, out: &mut Vec<Violation>) {
    let raw = mesh.vertices[v as usize].raw_tet();
    if !tet_exists(mesh, raw) || mesh.tets[raw as usize].index_of(v).is_none() {
        out.push(Violation::at_vertex("kose-ipucu", v, format!("hint {raw} is not an active tet containing the vertex")));
    }
}

fn check_free_list(mesh: &Mesh, out: &mut Vec<Violation>) {
    let mut seen = vec![0u32; mesh.tets.len()];
    for &t in &mesh.free {
        if t as usize >= mesh.tets.len() {
            out.push(Violation::at_tet("serbest-liste", t, "free entry out of range".into()));
            continue;
        }
        seen[t as usize] += 1;
        if mesh.tets[t as usize].is_active() {
            out.push(Violation::at_tet("serbest-liste", t, "active tet on the free list".into()));
        }
    }
    for (t, record) in mesh.tets.iter().enumerate() {
        if !record.is_active() && seen[t] != 1 {
            out.push(Violation::at_tet("serbest-liste", t as TetId, format!("free slot listed {} times", seen[t])));
        }
    }
    // Vertex slots, facet records and owner sets (docs/mimari/ag-sozlesmesi.md "Köşe", "Kısıt kayıtları"): a free one
    // is listed exactly once and every listed one is free.
    let lists: [(&str, &[u32], Vec<bool>); 3] = [
        ("vertex slot", &mesh.free_vertices, mesh.vertices.iter().map(|r| r.is_free()).collect()),
        ("facet", &mesh.free_facets, mesh.facets.iter().map(|f| f.is_free()).collect()),
        ("owner set", &mesh.free_owner_sets, mesh.owner_sets.iter().enumerate().map(|(s, set)| s > 0 && set.is_empty()).collect()),
    ];
    for (what, list, free) in lists {
        let mut seen = vec![0u32; free.len()];
        for &x in list {
            match free.get(x as usize) {
                None => out.push(Violation::global("serbest-liste", format!("free {what} {x} out of range"))),
                Some(false) => out.push(Violation::global("serbest-liste", format!("{what} {x} is listed free but in use"))),
                Some(true) => seen[x as usize] += 1,
            }
        }
        for (x, &is_free) in free.iter().enumerate() {
            if is_free && seen[x] != 1 {
                out.push(Violation::global("serbest-liste", format!("free {what} {x} listed {} times", seen[x])));
            }
        }
    }
    for (v, record) in mesh.vertices.iter().enumerate() {
        if record.is_free() && (record.raw_tet() != -1 || mesh.positions[v] != [-1; 3]) {
            out.push(Violation::at_vertex("serbest-liste", v as VertexId, "a free vertex slot holds a hint or a position".into()));
        }
    }
}

fn check_duplicate_vertices(mesh: &Mesh, out: &mut Vec<Violation>) {
    let mut sorted: Vec<(crate::grid::Point, VertexId)> = mesh
        .positions
        .iter()
        .enumerate()
        .filter(|&(v, _)| !mesh.vertices[v].is_free() && !mesh.is_deep(v as VertexId))
        .map(|(v, p)| (*p, v as VertexId))
        .collect();
    sorted.sort_unstable();
    for pair in sorted.windows(2) {
        if pair[0].0 == pair[1].0 {
            out.push(Violation::at_vertex("kose-tekrar", pair[1].1, format!("same position as vertex {}", pair[0].1)));
        }
    }
    // The deep vertices by their points (a deep point is never a grid point).
    let mut deep: Vec<(&deep::Deep, VertexId)> = mesh.deep.iter().map(|(&v, p)| (p, v)).collect();
    deep.sort_unstable();
    for pair in deep.windows(2) {
        if pair[0].0 == pair[1].0 {
            out.push(Violation::at_vertex("kose-tekrar", pair[1].1, format!("same position as vertex {}", pair[0].1)));
        }
    }
}

fn check_frame(mesh: &Mesh, out: &mut Vec<Violation>) {
    if mesh.vertices.len() < CUBE_CORNERS as usize {
        out.push(Violation::global("cerceve-disi", format!("{} vertices, the 8 cube corners are missing", mesh.vertices.len())));
    }
    for (v, record) in mesh.vertices.iter().enumerate() {
        let p = mesh.positions[v];
        if record.is_free() && (v as u32) >= CUBE_CORNERS {
            continue;
        }
        if (v as u32) < CUBE_CORNERS {
            if !record.is_cube_corner() || p != cube_corner(v as u32) {
                out.push(Violation::at_vertex("cerceve-disi", v as VertexId, format!("not cube corner {v} at {:?}", cube_corner(v as u32))));
            }
        } else if mesh.is_deep(v as VertexId) {
            // A deep vertex: the mark in the position column and its point in the table, strictly inside the cube.
            match mesh.deep.get(&(v as VertexId)) {
                None => out.push(Violation::at_vertex("cerceve-disi", v as VertexId, "a deep vertex without its point".into())),
                Some(point) if record.is_cube_corner() || !Pos::Deep(point).strictly_inside() => {
                    out.push(Violation::at_vertex("cerceve-disi", v as VertexId, format!("{} is not strictly inside the cube", Pos::Deep(point))));
                }
                Some(_) => {}
            }
        } else if record.is_cube_corner() || !strictly_inside(&p) {
            out.push(Violation::at_vertex("cerceve-disi", v as VertexId, format!("{p:?} is not strictly inside the cube")));
        }
    }
    for &v in mesh.deep.keys() {
        if mesh.vertices.get(v as usize).is_none_or(|r| r.is_free()) || !mesh.is_deep(v) {
            out.push(Violation::at_vertex("cerceve-disi", v, "a deep point of a vertex that is not deep".into()));
        }
    }
}

fn check_coverage(mesh: &Mesh, sound: &[TetId], out: &mut Vec<Violation>) {
    let whole: i128 = 6 << (3 * crate::grid::S_BITS);
    let covered = if mesh.deep.is_empty() {
        let mut sum = I256::ZERO;
        for &t in sound {
            let p = mesh.tet(t).vertices().map(|v| *mesh.position(v));
            sum = sum + I256::from_i128(orient3d_det(&p[0], &p[1], &p[2], &p[3]));
        }
        sum == I256::from_i128(whole)
    } else {
        // With vertices below the grid the determinants are dyadic: summed exactly at their own scales.
        let volume = |t: &TetId| {
            let p = mesh.tet(*t).vertices().map(|v| mesh.pos(v));
            deep::orient3d_det(p[0], p[1], p[2], p[3])
        };
        Sum::of(sound.iter().map(volume)) == Sum::of([(deep::Int::from_i128(whole), 0)].into_iter())
    };
    if !covered {
        out.push(Violation::global("kaplama", "the orient3d determinants of the tets do not sum to 6 * S^3".into()));
    }
}

/// Global incidence tables of the sound tets.
struct Topology {
    vertex_tets: Vec<Vec<TetId>>,
    edge_tets: BTreeMap<(VertexId, VertexId), Vec<TetId>>,
    faces: usize,
}

impl Topology {
    fn new(mesh: &Mesh, sound: &[TetId]) -> Self {
        let mut vertex_tets = vec![Vec::new(); mesh.vertices.len()];
        let mut edge_tets: BTreeMap<(VertexId, VertexId), Vec<TetId>> = BTreeMap::new();
        let mut faces = BTreeSet::new();
        for &t in sound {
            let v = mesh.tet(t).vertices();
            for i in 0..4 {
                vertex_tets[v[i] as usize].push(t);
                faces.insert(face_key(mesh.tet(t).face(i)));
                for j in i + 1..4 {
                    edge_tets.entry((v[i].min(v[j]), v[i].max(v[j]))).or_default().push(t);
                }
            }
        }
        Self { vertex_tets, edge_tets, faces: faces.len() }
    }
}

fn check_euler(mesh: &Mesh, topology: &Topology, sound: &[TetId], out: &mut Vec<Violation>) {
    let v = mesh.vertices.iter().filter(|r| !r.is_free()).count() as i64;
    let (e, f, t) = (topology.edge_tets.len() as i64, topology.faces as i64, sound.len() as i64);
    if v - e + f - t != 1 {
        out.push(Violation::global("euler", format!("V - E + F - T = {v} - {e} + {f} - {t} = {}, not 1", v - e + f - t)));
    }
}

fn on_cube_boundary(p: &crate::grid::Point) -> bool {
    p.iter().any(|&c| c == 0 || c == S)
}

/// Union-find root with path halving.
fn root(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

fn check_stars(mesh: &Mesh, topology: &Topology, out: &mut Vec<Violation>) {
    for (v, star) in topology.vertex_tets.iter().enumerate() {
        let v = v as VertexId;
        if star.is_empty() && mesh.vertices[v as usize].is_free() {
            continue;
        }
        if star.is_empty() {
            out.push(Violation::at_vertex("kose-yildizi", v, "the vertex is in no tet".into()));
            continue;
        }
        if let Some(problem) = star_problem(mesh, v, star) {
            out.push(Violation::at_vertex("kose-yildizi", v, problem));
        }
    }
}

/// The link of v must be a sphere (interior vertex) or a disk (vertex on the cube boundary), and the star must be
/// connected through faces containing v.
fn star_problem(mesh: &Mesh, v: VertexId, star: &[TetId]) -> Option<String> {
    let boundary = mesh.pos(v).grid().is_some_and(on_cube_boundary);
    let triangles: Vec<[VertexId; 3]> = star
        .iter()
        .map(|&t| mesh.tet(t).face(mesh.tet(t).index_of(v).expect("star tet contains v")))
        .collect();
    let mut edges: BTreeMap<(VertexId, VertexId), Vec<usize>> = BTreeMap::new();
    let mut link_vertices = BTreeSet::new();
    for (k, f) in triangles.iter().enumerate() {
        for e in 0..3 {
            let (a, b) = (f[e], f[(e + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push(k);
            link_vertices.insert(a);
        }
    }
    let chi = link_vertices.len() as i64 - edges.len() as i64 + triangles.len() as i64;
    let expected_chi = if boundary { 1 } else { 2 };
    if chi != expected_chi {
        return Some(format!("link Euler characteristic {chi}, expected {expected_chi}"));
    }
    if let Some((e, users)) = edges.iter().find(|(_, users)| users.len() > 2 || (!boundary && users.len() != 2)) {
        return Some(format!("link edge {e:?} is in {} link triangles", users.len()));
    }
    let mut parent: Vec<usize> = (0..triangles.len()).collect();
    for users in edges.values() {
        if users.len() == 2 {
            let (a, b) = (root(&mut parent, users[0]), root(&mut parent, users[1]));
            parent[a] = b;
        }
    }
    let components = (0..triangles.len()).filter(|&k| root(&mut parent, k) == k).count();
    if components != 1 {
        return Some(format!("link has {components} components"));
    }
    // Connected through the records' adjacency.
    let members: BTreeSet<TetId> = star.iter().copied().collect();
    let mut seen = BTreeSet::from([star[0]]);
    let mut queue = vec![star[0]];
    while let Some(t) = queue.pop() {
        let r = mesh.tet(t);
        for i in 0..4 {
            if r.vertex(i) == v {
                continue;
            }
            if let Neighbor::Tet(u) = r.neighbor(i)
                && members.contains(&u) && seen.insert(u) {
                    queue.push(u);
                }
        }
    }
    if seen.len() != star.len() {
        return Some(format!("{} of {} star tets reachable through faces at the vertex", seen.len(), star.len()));
    }
    None
}

fn check_rings(mesh: &Mesh, topology: &Topology, out: &mut Vec<Violation>) {
    for (&(a, b), ring) in &topology.edge_tets {
        if let Some(problem) = ring_problem(mesh, a, b, ring) {
            out.push(Violation::global("kenar-halkasi", format!("edge ({a}, {b}): {problem}")));
        }
    }
}

/// The tets around an interior edge must form one closed cycle of at least 3 tets; around an edge on the cube
/// boundary, one open chain ending at two frame faces.
fn ring_problem(mesh: &Mesh, a: VertexId, b: VertexId, ring: &[TetId]) -> Option<String> {
    // A deep vertex lies strictly inside the cube: an edge at one is not on the boundary.
    let boundary = match (mesh.pos(a), mesh.pos(b)) {
        (Pos::Grid(pa), Pos::Grid(pb)) => (0..3).any(|axis| [0, S].iter().any(|&bound| pa[axis] == bound && pb[axis] == bound)),
        _ => false,
    };
    let members: BTreeSet<TetId> = ring.iter().copied().collect();
    let mut adjacency: BTreeMap<TetId, Vec<TetId>> = BTreeMap::new();
    let mut frame_exits = 0;
    for &t in ring {
        let r = mesh.tet(t);
        let mut degree = 0;
        for i in 0..4 {
            if r.vertex(i) == a || r.vertex(i) == b {
                continue;
            }
            match r.neighbor(i) {
                Neighbor::Tet(u) if members.contains(&u) => {
                    adjacency.entry(t).or_default().push(u);
                    degree += 1;
                }
                Neighbor::Tet(u) => return Some(format!("tet {t} leads to {u} outside the ring")),
                Neighbor::Frame(_) => {
                    frame_exits += 1;
                    degree += 1;
                }
            }
        }
        if degree != 2 {
            return Some(format!("tet {t} has {degree} faces at the edge"));
        }
        if let Some(n) = adjacency.get(&t)
            && n.len() == 2 && n[0] == n[1] {
                return Some(format!("tet {t} meets {} through both faces at the edge", n[0]));
            }
    }
    if boundary && frame_exits != 2 {
        return Some(format!("boundary edge with {frame_exits} frame faces, expected 2"));
    }
    if !boundary && (frame_exits != 0 || ring.len() < 3) {
        return Some(format!("interior ring of {} tets with {frame_exits} frame faces", ring.len()));
    }
    let mut seen = BTreeSet::from([ring[0]]);
    let mut queue = vec![ring[0]];
    while let Some(t) = queue.pop() {
        for &u in adjacency.get(&t).map(Vec::as_slice).unwrap_or(&[]) {
            if seen.insert(u) {
                queue.push(u);
            }
        }
    }
    (seen.len() != ring.len()).then(|| format!("ring falls apart: {} of {} tets connected", seen.len(), ring.len()))
}

/// The neighbor across face i if the mirror is consistent and the neighbor is sound.
fn mirrored_neighbor(mesh: &Mesh, t: TetId, i: usize) -> Option<(TetId, usize)> {
    let r = mesh.tet(t);
    let raw = r.raw_neighbor(i);
    if !tet_exists(mesh, raw) {
        return None;
    }
    let (u, j) = (raw as TetId, r.nface(i));
    (mesh.tet(u).raw_neighbor(j) == t as i32 && is_sound(mesh, u)).then_some((u, j))
}

/// Local Delaunay test of every unmarked inner face. Once the mesh has constraints, recovery flips and the protected-edge
/// rule may break it, so it is a warning (K6).
fn check_delaunay(mesh: &Mesh, sound: &[TetId], out: &mut Vec<Violation>) {
    let warning = !mesh.segments.is_empty() || !mesh.facets.is_empty();
    for &t in sound {
        let r = mesh.tet(t);
        let p = r.vertices().map(|v| mesh.pos(v));
        for i in 0..4 {
            let Some((u, j)) = mirrored_neighbor(mesh, t, i) else { continue };
            if u < t || r.mark(i) != -1 {
                continue;
            }
            let q = mesh.pos(mesh.tet(u).vertex(j));
            if insphere(p[0], p[1], p[2], p[3], q) > 0 {
                let mut v = Violation::at_tet(
                    "kisitli-delaunay",
                    t,
                    format!("vertex {} of neighbor {u} is inside the circumsphere (face {i})", mesh.tet(u).vertex(j)),
                );
                v.warning = warning;
                out.push(v);
            }
        }
    }
}

/// Checks marked faces against their facets (`isaret-parca`) and returns, per facet, its marked faces.
fn check_marks(mesh: &Mesh, sound: &[TetId], out: &mut Vec<Violation>) -> Vec<Vec<[VertexId; 3]>> {
    let mut per_facet = vec![Vec::new(); mesh.facets.len()];
    let mut seen = BTreeSet::new();
    for &t in sound {
        let r = mesh.tet(t);
        for i in 0..4 {
            let mark = r.mark(i);
            if mark < 0 || matches!(r.neighbor(i), Neighbor::Frame(_)) || !seen.insert(face_key(r.face(i))) {
                continue;
            }
            let Some(facet) = mesh.facets.get(mark as usize).filter(|f| !f.is_free()) else {
                out.push(Violation::at_tet("isaret-parca", t, format!("face {i} is marked with missing or free facet {mark}")));
                continue;
            };
            let off_plane: Vec<VertexId> = r
                .face(i)
                .into_iter()
                .filter(|&v| facet.side(mesh.pos(v)) != 0)
                .collect();
            if !off_plane.is_empty() {
                out.push(Violation::at_tet("isaret-parca", t, format!("face {i}: vertices {off_plane:?} are off the plane of facet {mark}")));
            } else if !centroid_in_region(mesh, facet, r.face(i)) {
                out.push(Violation::at_tet("isaret-parca", t, format!("face {i} {:?} lies outside the region of facet {mark}", r.face(i))));
            }
            per_facet[mark as usize].push(r.face(i));
        }
    }
    per_facet
}

/// True if the centroid of the in-plane face lies in the closed region of the facet (some triangle of its in-plane
/// triangulation holds it; exact, every point scaled by 3). In a valid mesh whose segments are edges (`kisit-kenar`) a
/// face's interior meets no segment, so a face with its centroid in the region lies wholly in it.
fn centroid_in_region(mesh: &Mesh, facet: &crate::mesh::Facet, face: [VertexId; 3]) -> bool {
    let Some(frame) = PlaneFrame::from_normal(facet.normal) else { return false };
    if face.iter().chain(facet.triangles.iter().flatten()).any(|&v| mesh.is_deep(v)) {
        let at = |t: [VertexId; 3]| t.map(|v| mesh.pos(v));
        return facet.triangles.iter().any(|&t| deep::centroid_in_triangle(&frame, at(face), at(t)));
    }
    let scaled = |v: VertexId, k: i128| mesh.position(v).map(|c| c as i128 * k);
    let c = face.iter().fold([0i128; 3], |acc, &v| {
        let p = scaled(v, 1);
        [acc[0] + p[0], acc[1] + p[1], acc[2] + p[2]]
    });
    facet.triangles.iter().any(|t| {
        let p = t.map(|v| scaled(v, 3));
        (0..3).all(|k| orient2d_in_plane_wide(&frame, &p[k], &p[(k + 1) % 3], &c) >= 0)
    })
}

fn check_segments(mesh: &Mesh, topology: &Topology, out: &mut Vec<Violation>) {
    for (&(a, b), segment) in &mesh.segments {
        if !topology.edge_tets.contains_key(&(a.min(b), a.max(b))) {
            out.push(Violation::global("kisit-kenar", format!("segment {} ({a}, {b}) is not a mesh edge", segment.id)));
        }
    }
}

/// A marked facet's faces must cover its region: equal doubled areas projected along the dominant normal axis (with
/// each face in the region, `isaret-parca`, and the faces disjoint, this is an exact cover). A facet not marked yet
/// (its object is being placed, docs/mimari/yuzey-yerlestirme.md) has no marked face.
fn check_facet_coverage(mesh: &Mesh, marked: &[Vec<[VertexId; 3]>], out: &mut Vec<Violation>) {
    for (f, facet) in mesh.facets.iter().enumerate() {
        if facet.is_free() && mesh.free_facets.contains(&(f as u32)) {
            continue;
        }
        let Some(frame) = PlaneFrame::from_normal(facet.normal) else {
            out.push(Violation::global("kisit-parca", format!("facet {f} has a zero normal")));
            continue;
        };
        let area = |tris: &[[VertexId; 3]]| -> u128 {
            tris.iter()
                .map(|t| {
                    let p = t.map(|v| *mesh.position(v));
                    triangle_normal(&p[0], &p[1], &p[2])[frame.dropped_axis()].unsigned_abs()
                })
                .sum()
        };
        // With a corner below the grid the doubled areas are dyadic: summed exactly at their own scales.
        let deep_area = |tris: &[[VertexId; 3]]| Sum::of(tris.iter().map(|t| deep::area2_along(frame.dropped_axis(), mesh.pos(t[0]), mesh.pos(t[1]), mesh.pos(t[2]))));
        let below = facet.triangles.iter().chain(&marked[f]).flatten().any(|&v| mesh.is_deep(v));
        if !facet.marked && !marked[f].is_empty() {
            out.push(Violation::global("kisit-parca", format!("facet {f} is not marked yet but {} faces carry its mark", marked[f].len())));
        } else if facet.marked && below {
            let (region, covered) = (deep_area(&facet.triangles), deep_area(&marked[f]));
            if region != covered {
                out.push(Violation::global("kisit-parca", format!("facet {f}: region area {region:?}, marked faces cover {covered:?}")));
            }
        } else if facet.marked {
            let (region, covered) = (area(&facet.triangles), area(&marked[f]));
            if region != covered {
                out.push(Violation::global("kisit-parca", format!("facet {f}: region area {region}, marked faces cover {covered}")));
            }
        }
    }
}

fn check_owners(mesh: &Mesh, sound: &[TetId], out: &mut Vec<Violation>) {
    if mesh.owner_sets.first().is_none_or(|s| !s.is_empty()) {
        out.push(Violation::global("sahip", "owner set 0 must be the empty set".into()));
    }
    // The counts of the sets (docs/mimari/aitlik.md "Sahip kümesi") are the numbers of active tets that hold them.
    let mut counts = vec![0u32; mesh.owner_sets.len()];
    for t in mesh.active_tets() {
        if let Some(c) = counts.get_mut(mesh.tet(t).owner() as usize) {
            *c += 1;
        }
    }
    if counts != mesh.owner_counts {
        out.push(Violation::global("sahip", format!("owner set counts {:?}, the tets hold {counts:?}", mesh.owner_counts)));
    }
    let set = |t: TetId| mesh.owner_sets.get(mesh.tet(t).owner() as usize);
    for &t in sound {
        let Some(own) = set(t) else {
            out.push(Violation::at_tet("sahip", t, format!("owner set {} does not exist", mesh.tet(t).owner())));
            continue;
        };
        if mesh.free_owner_sets.contains(&mesh.tet(t).owner()) {
            out.push(Violation::at_tet("sahip", t, format!("owner set {} is free", mesh.tet(t).owner())));
        }
        for i in 0..4 {
            let r = mesh.tet(t);
            if let Neighbor::Frame(_) = r.neighbor(i) {
                if !own.is_empty() {
                    out.push(Violation::at_tet("sahip", t, format!("tet at the cube boundary has owners {own:?}")));
                }
                continue;
            }
            let Some((u, _)) = mirrored_neighbor(mesh, t, i) else { continue };
            if u < t {
                continue;
            }
            let Some(theirs) = set(u) else { continue };
            let mut expected: BTreeSet<u32> = own.iter().copied().collect();
            let mark = r.mark(i);
            if mark >= 0 {
                // Crossing toggles every owner of the facet once (docs/mimari/kesin-temas.md "7."); an open object is
                // in no set (docs/mimari/yarik.md "5.").
                let Some(facet) = mesh.facets.get(mark as usize) else { continue };
                for o in facet.owners.iter().map(|&(o, _)| o).filter(|o| !mesh.open_objects.contains(o)).collect::<BTreeSet<u32>>() {
                    if !expected.remove(&o) {
                        expected.insert(o);
                    }
                }
            }
            if theirs.iter().copied().collect::<BTreeSet<u32>>() != expected {
                out.push(Violation::at_tet("sahip", t, format!("face {i}: neighbor {u} has owners {theirs:?}, expected {expected:?}")));
            }
        }
    }
}

/// `parca-sahip` (docs/mimari/kesin-temas.md "6."): a facet's owner list is not empty, strictly ascending by object,
/// and its first owner faces the facet's way (the plane is that owner's). Across each marked face the owner sets agree
/// with each owner's way: the owner is in the set on its inner side and not in the set on its outer side.
fn check_facet_owners(mesh: &Mesh, sound: &[TetId], out: &mut Vec<Violation>) {
    for (f, facet) in mesh.facets.iter().enumerate() {
        if facet.is_free() && mesh.free_facets.contains(&(f as u32)) {
            continue;
        }
        let message = match facet.owners.first() {
            None => format!("facet {f} has no owner"),
            Some(&(o, false)) => format!("the first owner {o} of facet {f} does not face the facet's way"),
            _ if facet.owners.windows(2).any(|w| w[0].0 >= w[1].0) => format!("the owners {:?} of facet {f} are not strictly ascending", facet.owners),
            _ => continue,
        };
        out.push(Violation::global("parca-sahip", message));
    }
    let set = |t: TetId| mesh.owner_sets.get(mesh.tet(t).owner() as usize);
    for &t in sound {
        let r = mesh.tet(t);
        for i in 0..4 {
            let Some(facet) = usize::try_from(r.mark(i)).ok().and_then(|m| mesh.facets.get(m)) else { continue };
            let Some((u, _)) = mirrored_neighbor(mesh, t, i) else { continue };
            let (Some(mine), Some(theirs)) = (set(t), set(u)) else { continue };
            let apex = facet.side(mesh.pos(r.vertex(i)));
            if u < t || apex == 0 {
                continue;
            }
            for &(o, same) in &facet.owners {
                // An open object has no inside.
                if mesh.open_objects.contains(&o) {
                    continue;
                }
                // The apex of t on the owner's inner side puts t inside it.
                let (inner, outer) = if (apex < 0) == same { (mine, theirs) } else { (theirs, mine) };
                if !inner.contains(&o) || outer.contains(&o) {
                    let message = format!("face {i} of facet {}: owner {o} has inner set {inner:?} and outer set {outer:?}", r.mark(i));
                    out.push(Violation::at_tet("parca-sahip", t, message));
                }
            }
        }
    }
}

/// `kenar-kanat` (docs/mimari/kesin-temas.md "6."): a segment's wings are existing facets, and every object owning one
/// of them owns exactly two (with multiplicity: a slit's facet is there twice); an open object owns two, or one on its
/// open boundary (docs/mimari/yarik.md "5."), where the segment may have that wing alone. Each wing facet's in-plane
/// triangulation holds the segment in as many triangles as it is a wing, and no other facet's does. Around a segment
/// that is a mesh edge the marked faces carry exactly its marked wings.
fn check_wings(mesh: &Mesh, topology: &Topology, out: &mut Vec<Violation>) {
    let rule = "kenar-kanat";
    let count = |items: &mut dyn Iterator<Item = u32>| -> BTreeMap<u32, u32> {
        let mut n = BTreeMap::new();
        for x in items {
            *n.entry(x).or_insert(0) += 1;
        }
        n
    };
    // The facets whose in-plane triangles hold each edge, with the number of those triangles.
    let mut holding: BTreeMap<(VertexId, VertexId), BTreeMap<u32, u32>> = BTreeMap::new();
    for (f, facet) in mesh.facets.iter().enumerate() {
        for t in &facet.triangles {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *holding.entry((a.min(b), a.max(b))).or_default().entry(f as u32).or_insert(0) += 1;
            }
        }
    }
    for (&(a, b), s) in &mesh.segments {
        let name = format!("segment {} ({a}, {b})", s.id);
        let open_wing = |f: &u32| mesh.facets.get(*f as usize).is_some_and(|x| !x.is_free() && x.owners.iter().all(|(o, _)| mesh.open_objects.contains(o)));
        if s.wings.len() < 2 && !(s.wings.len() == 1 && open_wing(&s.wings[0])) {
            out.push(Violation::global(rule, format!("{name} has {} wings", s.wings.len())));
            continue;
        }
        if let Some(f) = s.wings.iter().find(|&&f| mesh.facets.get(f as usize).is_none_or(|x| x.is_free())) {
            out.push(Violation::global(rule, format!("{name}: wing {f} is no facet")));
            continue;
        }
        let wings = count(&mut s.wings.iter().copied());
        let owners = count(&mut s.wings.iter().flat_map(|&f| mesh.facets[f as usize].owners.iter().map(|&(o, _)| o).collect::<BTreeSet<u32>>()));
        let odd: Vec<(u32, u32)> = owners.into_iter().filter(|&(o, n)| n != 2 && !(n == 1 && mesh.open_objects.contains(&o))).collect();
        if !odd.is_empty() {
            out.push(Violation::global(rule, format!("{name}: wings {:?}; objects with other than two of them {odd:?}", s.wings)));
        }
        let held = holding.get(&(a, b)).cloned().unwrap_or_default();
        if held != wings {
            out.push(Violation::global(rule, format!("{name}: wings {wings:?}, but the facet triangles holding it {held:?}")));
        }
        let Some(tets) = topology.edge_tets.get(&(a, b)) else { continue };
        let mut faces: BTreeMap<[VertexId; 3], i32> = BTreeMap::new();
        for &t in tets {
            let r = mesh.tet(t);
            for i in (0..4).filter(|&i| r.vertex(i) != a && r.vertex(i) != b) {
                faces.insert(face_key(r.face(i)), r.mark(i));
            }
        }
        let around = count(&mut faces.values().filter_map(|&m| u32::try_from(m).ok()));
        let marked: BTreeMap<u32, u32> = wings.into_iter().filter(|&(f, _)| mesh.facets[f as usize].marked).collect();
        if around != marked {
            out.push(Violation::global(rule, format!("{name}: the marked faces around it carry {around:?}, its marked wings are {marked:?}")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{Facet, Segment, VertexRecord, frame_code};
    use crate::ops::tests::split_1_to_4;

    fn rules(violations: &[Violation]) -> BTreeSet<&'static str> {
        violations.iter().map(|v| v.rule).collect()
    }

    /// The audit of the broken mesh reports `rule` and nothing outside `allowed`.
    fn assert_breaks(mesh: &Mesh, rule: &str, allowed: &[&str]) {
        let found = rules(&audit_global(mesh));
        assert!(found.contains(rule), "{rule} not reported; got {found:?}");
        let extra: Vec<_> = found.iter().filter(|r| **r != rule && !allowed.contains(r)).collect();
        assert!(extra.is_empty(), "{rule}: unexpected {extra:?} in {found:?}");
    }

    fn cube() -> Mesh {
        Mesh::new_cube(7)
    }

    /// An inner face of the cube mesh: (t, i, u, j).
    fn inner_face(mesh: &Mesh) -> (TetId, usize, TetId, usize) {
        for t in mesh.active_tets() {
            for i in 0..4 {
                if let Neighbor::Tet(u) = mesh.tet(t).neighbor(i) {
                    return (t, i, u, mesh.tet(t).nface(i));
                }
            }
        }
        unreachable!()
    }

    fn frame_face(mesh: &Mesh) -> (TetId, usize, u8) {
        for t in mesh.active_tets() {
            for i in 0..4 {
                if let Neighbor::Frame(side) = mesh.tet(t).neighbor(i) {
                    return (t, i, side);
                }
            }
        }
        unreachable!()
    }

    #[test]
    fn the_cube_passes_every_rule_and_covers_exactly_six_s_cubed() {
        let mesh = cube();
        assert_eq!(audit_global(&mesh), Vec::new());
        assert_eq!(audit(&mesh, 1), Vec::new());
        let mut sum = 0i128;
        for t in mesh.active_tets() {
            let p = mesh.tet(t).vertices().map(|v| *mesh.position(v));
            sum += orient3d_det(&p[0], &p[1], &p[2], &p[3]);
        }
        assert_eq!(sum, 6 << 120);
    }

    #[test]
    fn breaks_tet_kose() {
        let mut mesh = cube();
        let v0 = mesh.tets[0].vertex(0);
        mesh.tets[0].set_vertex(1, v0);
        assert_breaks(&mesh, "tet-kose", &["kaplama", "euler", "kose-yildizi", "kenar-halkasi", "kose-ipucu"]);
        // A tet on a free vertex slot (T5.3a): the slot is freed and listed, but the split's tets still hold it.
        let mut mesh = split_cube();
        mesh.vertices[8] = VertexRecord::FREE;
        mesh.positions[8] = [-1; 3];
        mesh.free_vertices.push(8);
        assert_breaks(&mesh, "tet-kose", &["kaplama", "euler", "kose-yildizi", "kenar-halkasi", "kisitli-delaunay"]);
    }

    #[test]
    fn breaks_tet_yonelim() {
        let mut mesh = cube();
        let (a, b) = (mesh.tets[0].vertex(2), mesh.tets[0].vertex(3));
        mesh.tets[0].set_vertex(2, b);
        mesh.tets[0].set_vertex(3, a);
        // Swapping two vertices also changes which faces lie on the cube sides.
        assert_breaks(&mesh, "tet-yonelim", &["komsu-ayna", "komsu-cerceve", "kaplama", "kose-yildizi", "kenar-halkasi"]);
    }

    #[test]
    fn breaks_komsu_ayna() {
        let mut mesh = cube();
        let (t, i, u, j) = inner_face(&mesh);
        let other = mesh.active_tets().find(|&w| w != t && w != u).unwrap();
        mesh.tets[t as usize].set_neighbor(i, other as i32, j);
        assert_breaks(&mesh, "komsu-ayna", &["kose-yildizi", "kenar-halkasi"]);
    }

    #[test]
    fn breaks_komsu_cerceve() {
        let mut mesh = cube();
        let (t, i, side) = frame_face(&mesh);
        mesh.tets[t as usize].set_neighbor(i, frame_code((side + 2) % 6), 0);
        assert_breaks(&mesh, "komsu-cerceve", &[]);
        mesh.tets[t as usize].set_neighbor(i, -9, 0);
        assert_breaks(&mesh, "komsu-cerceve", &[]);
    }

    #[test]
    fn breaks_isaret_ayna() {
        let mut mesh = cube();
        let (t, i, _, _) = inner_face(&mesh);
        mesh.tets[t as usize].set_mark(i, 0);
        assert_breaks(&mesh, "isaret-ayna", &["isaret-parca"]);
        let mut mesh = cube();
        let (t, i, _) = frame_face(&mesh);
        mesh.tets[t as usize].set_mark(i, 0);
        assert_breaks(&mesh, "isaret-ayna", &[]);
    }

    #[test]
    fn breaks_kose_ipucu() {
        let mut mesh = cube();
        let t = mesh.active_tets().find(|&t| !mesh.tet(t).vertices().contains(&1)).unwrap();
        mesh.vertices[1].set_tet(t);
        assert_breaks(&mesh, "kose-ipucu", &[]);
        assert_eq!(rules(&audit_local(&mesh, &[t, mesh.vertices[2].raw_tet() as TetId])), BTreeSet::new());
        let with_1 = mesh.active_tets().find(|&t| mesh.tet(t).vertices().contains(&1)).unwrap();
        assert_eq!(rules(&audit_local(&mesh, &[with_1])), BTreeSet::from(["kose-ipucu"]));
    }

    #[test]
    fn breaks_serbest_liste() {
        let mut mesh = cube();
        mesh.free.push(3);
        assert_breaks(&mesh, "serbest-liste", &[]);
        let mut mesh = cube();
        mesh.tets.push(crate::mesh::TetRecord::FREE);
        assert_breaks(&mesh, "serbest-liste", &[]);
        // Vertex slots, facets and owner sets (T5.3a): a listed one in use, a free one not listed, out of range.
        let mut mesh = cube();
        mesh.free_vertices.push(3);
        assert_breaks(&mesh, "serbest-liste", &[]);
        let mut mesh = cube();
        mesh.vertices.push(VertexRecord::FREE);
        mesh.positions.push([-1; 3]);
        assert_breaks(&mesh, "serbest-liste", &[]);
        let mut mesh = cube();
        mesh.vertices.push(VertexRecord::FREE);
        mesh.positions.push([5; 3]);
        mesh.free_vertices.push(8);
        assert_breaks(&mesh, "serbest-liste", &[]);
        let mut mesh = cube();
        mesh.free_facets.push(0);
        assert_breaks(&mesh, "serbest-liste", &[]);
        let mut mesh = cube();
        mesh.facets.push(Facet::free());
        assert_breaks(&mesh, "serbest-liste", &["kisit-parca", "parca-sahip"]);
        let mut mesh = cube();
        mesh.free_owner_sets.push(0);
        assert_breaks(&mesh, "serbest-liste", &["sahip"]);
        let mut mesh = cube();
        mesh.owner_sets.push(Vec::new());
        mesh.owner_counts.push(0);
        assert_breaks(&mesh, "serbest-liste", &[]);
    }

    /// The cube with tet 0 split at its centroid (vertex 8 strictly inside).
    fn split_cube() -> Mesh {
        let mut mesh = cube();
        let v = mesh.tet(0).vertices().map(|k| *mesh.position(k));
        let p = [0, 1, 2].map(|i| (v[0][i] + v[1][i] + v[2][i] + v[3][i]) / 4);
        split_1_to_4(&mut mesh, 0, p);
        mesh
    }

    #[test]
    fn breaks_kisitli_delaunay_after_a_split() {
        let mesh = split_cube();
        assert_eq!(rules(&audit_global(&mesh)), BTreeSet::from(["kisitli-delaunay"]));
    }

    fn add_isolated_vertex(mesh: &mut Mesh, p: crate::grid::Point) {
        mesh.vertices.push(VertexRecord::new(0, -1, -1, 0));
        mesh.positions.push(p);
    }

    #[test]
    fn breaks_kose_tekrar() {
        let mut mesh = split_cube();
        let p = mesh.positions[8];
        add_isolated_vertex(&mut mesh, p);
        assert_breaks(&mesh, "kose-tekrar", &["kisitli-delaunay", "euler", "kose-yildizi", "kose-ipucu"]);
    }

    #[test]
    fn breaks_cerceve_disi() {
        let mut mesh = cube();
        let hint = mesh.vertices[3].raw_tet() as TetId;
        mesh.vertices[3] = VertexRecord::new(0, -1, -1, 0); // the cube-corner flag is gone
        mesh.vertices[3].set_tet(hint);
        assert_breaks(&mesh, "cerceve-disi", &[]);
        let mut mesh = cube();
        add_isolated_vertex(&mut mesh, [0, S / 2, S / 2]);
        assert_breaks(&mesh, "cerceve-disi", &["euler", "kose-yildizi", "kose-ipucu"]);
    }

    #[test]
    fn breaks_kaplama() {
        // A seventh tet duplicating tet 0: the cube is covered twice there.
        let mut mesh = cube();
        let copy = mesh.tets[0];
        mesh.tets.push(copy);
        assert_breaks(&mesh, "kaplama", &["komsu-ayna", "euler", "kose-yildizi", "kenar-halkasi", "sahip"]);
    }

    #[test]
    fn breaks_euler_and_kose_yildizi_with_a_vertex_in_no_tet() {
        let mut mesh = cube();
        add_isolated_vertex(&mut mesh, [S / 3, S / 3, S / 2]);
        assert_breaks(&mesh, "euler", &["kose-yildizi", "kose-ipucu"]);
        assert_breaks(&mesh, "kose-yildizi", &["euler", "kose-ipucu"]);
    }

    #[test]
    fn breaks_kenar_halkasi() {
        // A wrong neighbor across a face cuts the rings of that face's edges.
        let mut mesh = cube();
        let (t, i, u, j) = inner_face(&mesh);
        let other = mesh.active_tets().find(|&w| w != t && w != u).unwrap();
        mesh.tets[t as usize].set_neighbor(i, other as i32, j);
        assert_breaks(&mesh, "kenar-halkasi", &["komsu-ayna", "kose-yildizi"]);
    }

    /// A facet in the plane of an inner face of the cube (the face's own triangle as its region).
    fn facet_of_inner_face(mesh: &Mesh) -> (TetId, usize, TetId, usize, Facet) {
        let (t, i, u, j) = inner_face(mesh);
        let f = mesh.tet(t).face(i);
        let p = f.map(|v| *mesh.position(v));
        let normal = triangle_normal(&p[0], &p[1], &p[2]);
        let offset = (0..3).map(|k| normal[k] * p[0][k] as i128).sum();
        (t, i, u, j, Facet { owners: vec![(0, true)], normal, offset, triangles: vec![f], marked: true })
    }

    #[test]
    fn breaks_isaret_parca() {
        let mut mesh = cube();
        let (t, i, u, j, mut facet) = facet_of_inner_face(&mesh);
        facet.offset += 1; // the plane misses the face
        mesh.facets.push(facet);
        mesh.tets[t as usize].set_mark(i, 0);
        mesh.tets[u as usize].set_mark(j, 0);
        assert_breaks(&mesh, "isaret-parca", &["sahip", "parca-sahip"]);

        // In the plane and with the region's area, but outside the region: the inner faces (0, 1, 7) and (0, 6, 7) of
        // the Kuhn mesh both lie in the plane y = z; mark the first with a facet whose region is the second.
        let mut mesh = cube();
        let (t, i) = mesh
            .active_tets()
            .flat_map(|t| (0..4).map(move |i| (t, i)))
            .find(|&(t, i)| face_key(mesh.tet(t).face(i)) == [0, 1, 7])
            .unwrap();
        let Neighbor::Tet(u) = mesh.tet(t).neighbor(i) else { unreachable!() };
        let j = mesh.tet(t).nface(i);
        let f = mesh.tet(t).face(i);
        let p = f.map(|v| *mesh.position(v));
        let normal = triangle_normal(&p[0], &p[1], &p[2]);
        let region = if normal == [0, -(S as i128 * S as i128), S as i128 * S as i128] { [0, 7, 6] } else { [0, 6, 7] };
        mesh.facets.push(Facet { owners: vec![(0, true)], normal, offset: 0, triangles: vec![region], marked: true });
        mesh.tets[t as usize].set_mark(i, 0);
        mesh.tets[u as usize].set_mark(j, 0);
        assert_breaks(&mesh, "isaret-parca", &["sahip", "parca-sahip"]);
        assert!(audit_global(&mesh).iter().any(|v| v.message.contains("outside the region")));
    }

    #[test]
    fn breaks_kisit_parca() {
        let mut mesh = cube();
        let (_, _, _, _, facet) = facet_of_inner_face(&mesh);
        mesh.facets.push(facet); // nothing is marked with it
        assert_breaks(&mesh, "kisit-parca", &[]);
    }

    #[test]
    fn a_consistent_mark_without_an_owner_change_breaks_the_owner_rules() {
        // The facet, its plane and the marked face agree, but crossing the face does not change the owner set, and its
        // owner is on neither side.
        let mut mesh = cube();
        let (t, i, u, j, facet) = facet_of_inner_face(&mesh);
        mesh.facets.push(facet);
        mesh.tets[t as usize].set_mark(i, 0);
        mesh.tets[u as usize].set_mark(j, 0);
        assert_eq!(rules(&audit_global(&mesh)), BTreeSet::from(["sahip", "parca-sahip"]));
    }

    /// Two unmarked facets of object 0 in the cube side z = 0, each one triangle, and the segment between them.
    fn two_facets_on_the_bottom(mesh: &mut Mesh, triangles: [[VertexId; 3]; 2], (a, b): (VertexId, VertexId)) {
        mesh.facets = triangles.iter().map(|&t| Facet::of_object(0, [0, 0, -1], 0, vec![t])).collect();
        mesh.segments.clear();
        mesh.segments.insert((a, b), Segment { id: 0, wings: vec![0, 1], parent: -1, depth: 0, protected: true, recovery: None });
    }

    #[test]
    fn breaks_kisit_kenar() {
        let mut mesh = cube();
        // Corners 1 and 2 are not joined in the Kuhn subdivision (the z = 0 face is split along 0-3).
        two_facets_on_the_bottom(&mut mesh, [[0, 1, 2], [1, 3, 2]], (1, 2));
        assert_breaks(&mesh, "kisit-kenar", &[]);
        two_facets_on_the_bottom(&mut mesh, [[0, 1, 3], [0, 3, 2]], (0, 3));
        assert_eq!(audit_global(&mesh), Vec::new());
    }

    /// A box placed in the cube: no rule has an error.
    fn placed_box() -> Mesh {
        let objects = crate::scenes::object_scene(crate::scenes::ObjectKind::Box, 0, 1);
        let (_, prepared) = crate::surface::prepare_scene(&objects).unwrap();
        let mut mesh = cube();
        let mut ins = crate::ops::Inserter::new(mesh.seed);
        crate::recover::place_object(&mut mesh, &mut ins, 0, prepared[0].surface.as_ref().unwrap()).unwrap();
        assert!(errors(&audit_global(&mesh)).is_empty());
        mesh
    }

    #[test]
    fn breaks_parca_sahip() {
        // A facet whose normal points into the box: its plane and region are the same, the owner sets are not on its
        // owner's sides.
        let mut mesh = placed_box();
        let f = &mut mesh.facets[2];
        f.normal = f.normal.map(|x| -x);
        f.offset = -f.offset;
        f.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        assert_breaks(&mesh, "parca-sahip", &["kisitli-delaunay"]);
        // An owner twice, and a first owner facing the other way.
        let mut mesh = placed_box();
        mesh.facets[3].owners.push((0, true));
        assert_breaks(&mesh, "parca-sahip", &["kisitli-delaunay"]);
        let mut mesh = placed_box();
        mesh.facets[4].owners[0].1 = false;
        assert_breaks(&mesh, "parca-sahip", &["kisitli-delaunay"]);
    }

    #[test]
    fn breaks_kenar_kanat() {
        // A third wing of the box: three wings of one object, and one more than the facet triangles and the marked
        // faces around the segment.
        let mut mesh = placed_box();
        let s = mesh.segments.values_mut().next().unwrap();
        s.wings.push(s.wings[0]);
        assert_breaks(&mesh, "kenar-kanat", &["kisitli-delaunay"]);
        // One wing only.
        let mut mesh = placed_box();
        mesh.segments.values_mut().next().unwrap().wings.pop();
        assert_breaks(&mesh, "kenar-kanat", &["kisitli-delaunay"]);
        // Two wings of the box, but one is a facet that does not hold the segment.
        let mut mesh = placed_box();
        let s = mesh.segments.values_mut().next().unwrap();
        let far = (0..6).find(|f| !s.wings.contains(f)).unwrap();
        s.wings[1] = far;
        assert_breaks(&mesh, "kenar-kanat", &["kisitli-delaunay"]);
    }

    #[test]
    fn breaks_sahip() {
        let mut mesh = cube();
        mesh.owner_sets.push(vec![5]);
        mesh.tets[0].set_owner(1);
        assert_breaks(&mesh, "sahip", &[]);
        let mut mesh = cube();
        mesh.tets[0].set_owner(9);
        assert_breaks(&mesh, "sahip", &[]);
        // A tet on a free set, and a count that is not the number of tets holding the set (T5.3a).
        let mut mesh = cube();
        mesh.owner_sets.push(Vec::new());
        mesh.owner_counts.push(0);
        mesh.free_owner_sets.push(1);
        mesh.tets[0].set_owner(1);
        assert_breaks(&mesh, "sahip", &[]);
        let mut mesh = cube();
        mesh.owner_counts[0] = 5;
        assert_breaks(&mesh, "sahip", &[]);
    }

    #[test]
    fn every_rule_has_a_breaking_test() {
        // Keeps the rule lists and the tests above in step: each name appears in an assert_breaks call or the split
        // test of this module.
        let source = include_str!("audit.rs");
        let tests = &source[source.find("mod tests").unwrap()..];
        for rule in L1_RULES.iter().chain(L2_RULES.iter()) {
            assert!(tests.contains(&format!("fn breaks_{}", rule.replace('-', "_"))) || tests.contains(&format!("\"{rule}\", &")),
                "no breaking test for {rule}");
        }
    }
}
