//! The gap at a crossing (docs/mimari/yarik.md; K59, K60, K62): the open shell in the mesh (T6.19b), the gap mode of a
//! world (T6.19c; `check_mode` after every change, the rows of tools/test/fixtures/yarik.txt), the measurement of
//! T6.17b ("12. Ölçüm") and the count of T6.18b (docs/mimari/koruma-kenarlari.md "8.").
//!
//! The surface with the gap is the core's (`tetra::intersect::gapped`): the object keeps the triangles that meet no
//! other surface; a triangle that meets one is left out whole (level 0, boundary (i) of the paper) or split at the
//! midpoints of its edges down to level d, where the cells that still meet one are left out (boundary (ii)). The
//! object is placed as an open object of the mesh (`Mesh::open_objects`): it is in no owner set and an edge of its
//! open boundary has one wing.
//!
//! The measurement goes beyond what the core does, to compare the contracts of the paper's "5.":
//! - S2 with the shell as a closed wall: the camera on a copy of the mesh that does not name the object open (its
//!   marks then stop the flood as a closed object's, as in the measurement of T6.17b). In the core an open shell is
//!   an open wall (K65).
//! - S1: the owner sets of the object are written from the oracle (`label`): a tet is inside iff its centroid is
//!   inside the object's whole surface. Where two tets of the gap differ, a face without a mark parts them (the
//!   membrane).
//! - S3: the membrane is marked (`cap`): each of its faces becomes a facet of the object, and the surface is closed
//!   again in the mesh by faces the mesh already had. Nothing is recovered for it.
//! - Exact contacts of the object are not kept apart from crossings: a cell that touches is left out too.
//!
//! The envelope boundary (T6.22a; docs/mimari/yarik-zarfi.md): the measurement of T6.17b compares it with the cells
//! (`Boundary`), `the_envelope_in_a_sunk_tiled_city` measures it in the gap mode of a world (`World::set_gap_envelope`, K68)
//! with each step cut into its parts, and `check_mode` holds its shells clear of the envelope of their walls.
//!
//! The same lattice counts the guard edges of T6.18b: the cells of a floor in one piece that the boxes on it open, and
//! what a step of one box opens and closes (`the_lattice_cells_of_a_floor_step`).
//!
//! The open walls (K65; T6.21a measured them, T6.21b put them in force; docs/mimari/acik-yuzeyler.md "8."): the tet
//! camera on the mesh as the core has it sees the shells and they hide what lies behind them. It agrees with exact
//! ray casting on the shells (what the open surfaces are) in every sampled direction, and its agreement with the whole
//! surfaces is reported (K60), in the measurement of T6.17b and in the gap mode of the sunk tiled city; the pair query
//! agrees with the shells where the segment meets no edge of them.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use common::crossing::{TURNS, touching_pairs, turned_together};
use common::oracle::{Ray, RayCaster, directions, seen_in};
use common::stall::{self, Class};
use tetra::audit;
use tetra::grid::Point;
use tetra::intersect::{Aabb, Arrangement, Envelope, Gapped, Representation, check_drawn, crosses, drawn, enveloped, gapped, intersect_parts, meet_properly, meets, outside_solid, within};
use tetra::mesh::{Facet, Mesh, Neighbor, OpKind, Recovery, TetId, VertexId, VertexKind};
use tetra::ops::{Inserter, Remover, mesh_op};
use tetra::owner::owner_index;
use tetra::predicates::{I256, orient3d, triangle_normal};
use tetra::recover::{Lifter, Placement, PlacementStats, Refusal, Shared, place_local, place_object, place_representation_diagnosed};
use tetra::rng::Rng;
use tetra::scenes::{City, CityLayout, FLOOR_GAP, MotionKind, MotionScene, ObjectKind, SceneKind, city_scene, motion_scene, object_scene, scene_points};
use tetra::surface::Surface;
use tetra::visibility::{Camera, Eye, Frustum, PartView, ViewPhase, Visibility};
use tetra::world::{DEEP_STEINER, GapEnvelope, OPEN_LEVEL, Pose, Rung, UpdateMode, World, place_all, place_all_diagnosed};

type Tri = [Point; 3];

fn f3(p: &Point) -> [f64; 3] {
    p.map(|c| c as f64)
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn corners(s: &Surface, t: usize) -> Tri {
    s.triangles[t].map(|v| s.vertices[v as usize])
}

fn area(t: &Tri) -> f64 {
    norm(triangle_normal(&t[0], &t[1], &t[2]).map(|c| c as f64)) / 2.0
}

/// Two closed triangles have a point in common (exact): they share a corner, or without one they do not stay apart.
fn touch(c: &Tri, u: &Tri) -> bool {
    c.iter().any(|p| u.contains(p)) || !meet_properly(c, u)
}

/// The length of the segment two crossing triangles share (f64, a report).
fn crossing_length(t: &Tri, u: &Tri) -> f64 {
    let plane = |x: &Tri| {
        let n = triangle_normal(&x[0], &x[1], &x[2]).map(|c| c as f64);
        let n = n.map(|c| c / norm(n));
        (n, dot(n, f3(&x[0])))
    };
    // The two ends of the part of triangle x in a plane.
    let cut = |x: &Tri, (n, d): ([f64; 3], f64)| -> Option<[[f64; 3]; 2]> {
        let s = x.map(|p| dot(n, f3(&p)) - d);
        let mut ends = Vec::new();
        for a in 0..3 {
            let b = (a + 1) % 3;
            if s[a] == 0.0 {
                ends.push(f3(&x[a]));
            } else if s[a] * s[b] < 0.0 {
                let w = s[a] / (s[a] - s[b]);
                let (p, q) = (f3(&x[a]), f3(&x[b]));
                ends.push([0, 1, 2].map(|k| p[k] + w * (q[k] - p[k])));
            }
        }
        (ends.len() == 2).then(|| [ends[0], ends[1]])
    };
    let (Some(p), Some(q)) = (cut(t, plane(u)), cut(u, plane(t))) else { return 0.0 };
    let along = sub(p[1], p[0]);
    let length = norm(along);
    if length == 0.0 {
        return 0.0;
    }
    let at = |x: [f64; 3]| dot(sub(x, p[0]), along) / length;
    let (lo, hi) = (at(q[0]).min(at(q[1])), at(q[0]).max(at(q[1])));
    (length.min(hi) - lo.max(0.0)).max(0.0)
}

/// The triangles a gap keeps clear of, with their boxes.
struct Walls {
    triangles: Vec<Tri>,
    boxes: Vec<Aabb>,
    all: Aabb,
}

impl Walls {
    fn of(surfaces: &[&Surface]) -> Self {
        let triangles: Vec<Tri> = surfaces.iter().flat_map(|s| (0..s.triangles.len()).map(move |t| corners(s, t))).collect();
        let boxes: Vec<Aabb> = triangles.iter().map(|t| Aabb::of(t)).collect();
        let all = boxes.iter().fold(Aabb::of(&[]), |acc, b| acc.join(b));
        Self { triangles, boxes, all }
    }

    fn meeting<'a>(&'a self, c: &'a Tri) -> impl Iterator<Item = &'a Tri> + 'a {
        let b = Aabb::of(c);
        let near = b.meets(&self.all);
        self.triangles.iter().zip(&self.boxes).filter(move |(u, ub)| near && b.meets(ub) && touch(c, u)).map(|(u, _)| u)
    }

    fn meet(&self, c: &Tri) -> bool {
        self.meeting(c).next().is_some()
    }
}

/// An object's surface with a gap (`tetra::intersect::gapped`), and what the gap took.
struct Gap {
    surface: Surface,
    /// The facet of the whole surface each facet lies in.
    facet_from: Vec<u32>,
    /// The cut triangles of the whole surface, and its triangles.
    cut: u32,
    of: u32,
    /// The area left out and the whole area; the length of the crossing.
    removed: f64,
    whole: f64,
    curve: f64,
    /// The vertices that are not the object's own: on the open boundary, and inside a facet (the corners of kept
    /// cells; the paper's (ii) triangulates a facet from its boundary alone).
    on_boundary: u32,
    inside: u32,
    /// The edges of the open boundary and the edge-connected pieces.
    open: u32,
    pieces: u32,
}

/// The exact midpoint of two grid points of a posed triangle (posed vertices are multiples of 2^16).
fn midpoint(a: &Point, b: &Point) -> Point {
    [0, 1, 2].map(|k| {
        assert!((a[k] + b[k]) % 2 == 0, "a cell below the grid");
        (a[k] + b[k]) / 2
    })
}

fn root(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        parent[x as usize] = parent[parent[x as usize] as usize];
        x = parent[x as usize];
    }
    x
}

/// A boundary of the gap that the measurements compare: the cells at a level ((i) at 0, boundary (ii) above), or the
/// envelope of the walls (T6.22a; docs/mimari/yarik-zarfi.md), named by the level d of its width edge / 2^d.
#[derive(Clone, Copy, Debug)]
enum Boundary {
    Cells(u32),
    Envelope(Envelope, u32),
}

impl Boundary {
    fn name(&self) -> String {
        match self {
            Boundary::Cells(l) => level_name(*l),
            Boundary::Envelope(e, d) => {
                let how = [(!e.chords).then_some("no chords"), e.per_facet.then_some("per facet"), (e.finer > 0).then_some("a level finer")];
                let how: Vec<&str> = how.into_iter().flatten().collect();
                format!("envelope, w = edge / 2^{d}{}", if how.is_empty() { String::new() } else { format!(" ({})", how.join(", ")) })
            }
        }
    }

    fn build(&self, whole: &Surface, walls: &[&Surface]) -> Gapped {
        match self {
            Boundary::Cells(l) => gapped(whole, walls, *l),
            Boundary::Envelope(e, _) => enveloped(whole, walls, e),
        }
    }
}

/// The longest triangle edge of a surface in L∞ (grid units).
fn longest_edge(s: &Surface) -> i64 {
    (0..s.triangles.len())
        .map(|t| {
            let c = corners(s, t);
            (0..3).flat_map(|e| (0..3).map(move |k| (c[e][k] - c[(e + 1) % 3][k]).abs())).max().unwrap()
        })
        .max()
        .unwrap_or(0)
}

/// The envelope at width edge / 2^d: chords, one triangulation per input triangle (the paper's main experiment).
fn envelope_at(edge: i64, d: u32) -> Boundary {
    Boundary::Envelope(Envelope { per_facet: false, ..Envelope::new(edge >> d) }, d)
}

/// The boundaries measured on an object whose longest edge is `edge`: (i), the cells at levels 2, 4 and 6, the
/// envelope at widths edge / 2^d for the same levels, and at d = 4 without chords, per facet and one level finer.
fn boundaries(edge: i64) -> Vec<Boundary> {
    let mut out: Vec<Boundary> = LEVELS.iter().map(|&l| Boundary::Cells(l)).collect();
    out.extend([2, 4, 6].map(|d| envelope_at(edge, d)));
    let e = Envelope { per_facet: false, ..Envelope::new(edge >> 4) };
    out.extend([Envelope { chords: false, ..e }, Envelope { per_facet: true, ..e }, Envelope { finer: 1, ..e }].map(|e| Boundary::Envelope(e, 4)));
    out
}

/// The surface of an object with a gap along `walls` with a boundary, with what the gap took.
fn gap(whole: &Surface, walls: &[&Surface], boundary: &Boundary) -> Gap {
    let g = boundary.build(whole, walls);
    let s = &g.surface;
    let all = Walls::of(walls);
    let curve = g
        .cut
        .iter()
        .map(|&t| {
            let c = corners(whole, t as usize);
            all.meeting(&c).map(|u| crossing_length(&c, u)).sum::<f64>()
        })
        .sum();
    let area_of = |x: &Surface| (0..x.triangles.len()).map(|t| area(&corners(x, t))).sum::<f64>();
    let on_open: BTreeSet<u32> = s.segments.iter().filter(|e| e.is_open()).flat_map(|e| e.vertices).collect();
    let added = |v: usize| s.source[v] == u32::MAX;
    let on_boundary = (0..s.vertices.len()).filter(|&v| added(v) && on_open.contains(&(v as u32))).count() as u32;
    let inside = (0..s.vertices.len()).filter(|&v| added(v)).count() as u32 - on_boundary;
    let mut piece: Vec<u32> = (0..s.triangles.len() as u32).collect();
    for t in 0..s.triangles.len() as u32 {
        for u in s.neighbors[t as usize] {
            if u != u32::MAX {
                let (x, y) = (root(&mut piece, t), root(&mut piece, u));
                piece[x.max(y) as usize] = x.min(y);
            }
        }
    }
    let pieces = (0..piece.len() as u32).filter(|&t| root(&mut piece, t) == t).count() as u32;
    let (whole_area, kept) = (area_of(whole), area_of(s));
    Gap {
        facet_from: g.facet_from,
        cut: g.cut.len() as u32,
        of: whole.triangles.len() as u32,
        removed: whole_area - kept,
        whole: whole_area,
        curve,
        on_boundary,
        inside,
        open: g.open,
        pieces,
        surface: g.surface,
    }
}

/// The arrangement of `objects` objects of which only `object` is there, with the open surface as its representation.
fn alone(object: u32, objects: usize, surface: &Surface) -> Arrangement {
    let empty = Arc::new(Surface::empty());
    let mut representations: Vec<Representation> =
        (0..objects).map(|_| Representation { surface: Arc::clone(&empty), point_of: Vec::new(), from: Vec::new(), cut: Vec::new() }).collect();
    representations[object as usize] = Representation {
        surface: Arc::new(surface.clone()),
        point_of: vec![u32::MAX; surface.vertices.len()],
        from: (0..surface.triangles.len() as u32).collect(),
        cut: Vec::new(),
    };
    Arrangement { k: 8, points: Vec::new(), curves: Vec::new(), representations, shared_facets: Vec::new(), shared_edges: Vec::new() }
}

/// Places an open surface as the open object `object` in a copy of the mesh (`Mesh::open_objects`), in a rebuild's way
/// or a local change's; within the grid's depth, or with the deep fallback. On a failure the placement's rule and,
/// for a stall, its class (`common::stall`).
fn place_open(mesh: &Mesh, seed: u64, object: u32, surface: &Surface, wholes: &[Surface], local: bool, deep: bool) -> Result<Mesh, String> {
    let arrangement = alone(object, wholes.len(), surface);
    let mut shared = Shared::new(&arrangement);
    let rep = &arrangement.representations[object as usize];
    let mut out = mesh.clone();
    out.open_objects.insert(object);
    let mut ins = Inserter::new(seed);
    ins.set_deep_fallback(deep.then_some(DEEP_STEINER));
    let refusal = if local {
        let (mut lifter, mut stall) = (Lifter::new(seed), None);
        match place_local(&mut out, &mut ins, object, rep, &mut shared, &mut lifter, &mut stall) {
            Ok(_) => return Ok(out),
            Err(error) => Refusal { error, mesh: Some(out), stats: PlacementStats::default(), stall },
        }
    } else {
        match place_representation_diagnosed(&mut out, &mut ins, object, rep, &mut shared, true) {
            Ok(_) => return Ok(out),
            Err(refusal) => *refusal,
        }
    };
    let class = catch_unwind(AssertUnwindSafe(|| stall::diagnose(&arrangement, wholes, object as usize, &refusal))).ok().flatten().map(|d| format!("{:?} {:?} depth {}", d.class(), d.step, d.depth));
    Err(format!("{}{}", refusal.error.rule, class.map_or(String::new(), |c| format!(": {c}"))))
}

/// The vertices, the edge and facet Steiner points among them, and the tets of a mesh.
fn sizes(mesh: &Mesh) -> [i64; 3] {
    let mut out = [0, 0, mesh.tet_count() as i64];
    for v in 0..mesh.vertices.len() {
        let r = &mesh.vertices[v];
        if r.is_free() {
            continue;
        }
        out[0] += 1;
        out[1] += (r.kind() == VertexKind::EdgeSteiner as i32 || r.kind() == VertexKind::FacetSteiner as i32) as i64;
    }
    out
}

/// The contracts the measurement compares read the open boundary as the measurement of T6.17b registered it: a slit,
/// the facet on both sides. Gives every one-winged segment of the object its wing twice and takes the object out of
/// the mesh's open objects, so that its marks are walls.
fn as_slits(mesh: &mut Mesh, object: u32) {
    mesh.open_objects.remove(&object);
    let open: Vec<(VertexId, VertexId, u32)> = mesh.segments.iter().filter(|(_, s)| s.wings.len() == 1 && mesh.facets[s.wings[0] as usize].owns(object)).map(|(&(a, b), s)| (a, b, s.wings[0])).collect();
    mesh_op(mesh, OpKind::Constraint, &format!("object {object}: the open boundary as slits"), |_| Ok(()), |w, ()| {
        for (a, b, f) in open {
            w.segment_set_wings(a, b, vec![f, f]);
        }
    })
    .unwrap();
}

/// Whether p / 4 lies inside a closed surface: exact ray parity along a direction whose line meets no edge or vertex.
/// None if the point is on the surface or every direction meets one.
fn inside(p: &Point, s: &Surface) -> Option<bool> {
    const WAYS: [[i128; 3]; 6] = [[3, 5, 7], [-5, 7, 11], [7, -11, 13], [11, 13, -17], [13, -17, -19], [-17, 19, 23]];
    let cross = |u: [i128; 3], v: [i128; 3]| [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let dot = |u: [i128; 3], v: &[i128; 3]| (0..3).map(|k| u[k] * v[k]).sum::<i128>();
    'way: for d in &WAYS {
        let mut crossings = 0;
        for t in 0..s.triangles.len() {
            let [a, b, c] = corners(s, t);
            let r = |x: &Point| [0, 1, 2].map(|k| (4 * x[k] - p[k]) as i128);
            let (ra, rb, rc) = (r(&a), r(&b), r(&c));
            let s3 = [dot(cross(ra, rb), d), dot(cross(rb, rc), d), dot(cross(rc, ra), d)].map(i128::signum);
            if s3.iter().all(|&x| x > 0) || s3.iter().all(|&x| x < 0) {
                let e = |x: &Point, y: &Point| [0, 1, 2].map(|k| (y[k] - x[k]) as i128);
                let n = cross(e(&a, &b), e(&a, &c));
                let ahead = (0..3).fold(I256::ZERO, |acc, k| acc + I256::mul_i128(n[k], ra[k])).signum();
                if ahead == 0 {
                    return None;
                }
                crossings += (ahead == dot(n, d).signum() as i32) as u32;
            } else if s3.iter().all(|&x| x >= 0) || s3.iter().all(|&x| x <= 0) {
                continue 'way;
            }
        }
        return Some(crossings % 2 == 1);
    }
    None
}

/// The oracle's ownership of an object placed open: every tet whose centroid is inside the object's whole surface gets
/// the object in its owner set (one fill operation). Returns the tets inside, the faces without a mark between a tet
/// inside and one outside (the membrane), and the tets whose centroid no ray decides (taken as outside); and which
/// tets are inside.
fn label(mesh: &mut Mesh, object: u32, whole: &Surface) -> ([u32; 3], Vec<bool>) {
    // With owner sets the object is no open object of the mesh any more: its marks are walls.
    as_slits(mesh, object);
    let hull = Aabb::of(&whole.vertices);
    let mut within = vec![false; mesh.tets.len()];
    let mut unclear = 0;
    let tets: Vec<TetId> = mesh.active_tets().collect();
    for &t in &tets {
        let v = mesh.tet(t).vertices().map(|k| *mesh.position(k));
        let p: Point = [0, 1, 2].map(|k| v.iter().map(|q| q[k]).sum::<i64>());
        if (0..3).any(|k| p[k] < 4 * hull.lo[k] || p[k] > 4 * hull.hi[k]) {
            continue;
        }
        match inside(&p, whole) {
            Some(x) => within[t as usize] = x,
            None => unclear += 1,
        }
    }
    let filled: Vec<TetId> = tets.iter().copied().filter(|&t| within[t as usize]).collect();
    let mut membrane = 0;
    for &t in &filled {
        let r = mesh.tet(t);
        for i in 0..4 {
            if let Neighbor::Tet(u) = r.neighbor(i) {
                membrane += (r.mark(i) < 0 && !within[u as usize]) as u32;
            }
        }
    }
    let mut map: Vec<(u32, Result<u32, usize>)> = Vec::new();
    let mut added: Vec<Vec<u32>> = Vec::new();
    for &t in &filled {
        let old = mesh.tet(t).owner();
        if map.iter().any(|&(o, _)| o == old) {
            continue;
        }
        let mut set = mesh.owner_sets[old as usize].clone();
        if let Err(at) = set.binary_search(&object) {
            set.insert(at, object);
        }
        let new = match owner_index(mesh, &set) {
            Some(k) => Ok(k),
            None => {
                added.push(set);
                Err(added.len() - 1)
            }
        };
        map.push((old, new));
    }
    mesh_op(mesh, OpKind::Fill, &format!("object {object}: the oracle's {} tets", filled.len()), |_| Ok(()), |w, ()| {
        let base: Vec<u32> = added.into_iter().map(|set| w.owner_set_add(set)).collect();
        for &t in &filled {
            let old = w.mesh().tet(t).owner();
            let new = map.iter().find(|&&(o, _)| o == old).unwrap().1;
            w.tet_set_owner(t, new.unwrap_or_else(|k| base[k]));
        }
    })
    .unwrap();
    ([filled.len() as u32, membrane, unclear], within)
}

/// The vector divided by the gcd of its components.
fn reduce(n: [i128; 3]) -> [i128; 3] {
    let gcd = |mut a: u128, mut b: u128| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let g = gcd(gcd(n[0].unsigned_abs(), n[1].unsigned_abs()), n[2].unsigned_abs()) as i128;
    if g == 0 { n } else { n.map(|c| c / g) }
}

/// The membrane as a cap (the paper's "kapak"): in a mesh labelled by `label`, every face without a mark between a tet
/// inside the object and one outside becomes a facet of the object, of that one triangle, facing out, and is marked;
/// its edges become protected segments with the cap's facets as wings (an edge of the open boundary keeps its facet
/// once, beside the cap's). Nothing is recovered: the faces are the mesh's. Returns the cap's facets and the edges
/// around which the object does not have two wings (the cap pinches there).
fn cap(mesh: &mut Mesh, object: u32, within: &[bool]) -> (Vec<u32>, u32) {
    let mut faces: Vec<(TetId, usize, [VertexId; 3])> = Vec::new();
    for t in mesh.active_tets().filter(|&t| within[t as usize]) {
        let r = mesh.tet(t);
        for i in 0..4 {
            let Neighbor::Tet(u) = r.neighbor(i) else { continue };
            if r.mark(i) >= 0 || within[u as usize] {
                continue;
            }
            // Counterclockwise seen from outside the object: the normal points away from the tet inside.
            let [a, b, c] = r.face(i);
            let [pa, pb, pc] = [a, b, c].map(|v| *mesh.position(v));
            let (n, apex) = (triangle_normal(&pa, &pb, &pc), mesh.position(r.vertex(i)));
            let side = (0..3).fold(I256::ZERO, |acc, k| acc + I256::mul_i128(n[k], (apex[k] - pa[k]) as i128)).signum();
            faces.push((t, i, if side > 0 { [a, c, b] } else { [a, b, c] }));
        }
    }
    let mut ids = Vec::new();
    mesh_op(mesh, OpKind::Constraint, &format!("object {object}: the cap's {} facets", faces.len()), |_| Ok(()), |w, ()| {
        for &(_, _, tri) in &faces {
            let [pa, pb, pc] = tri.map(|v| *w.mesh().position(v));
            let normal = reduce(triangle_normal(&pa, &pb, &pc));
            let offset = (0..3).map(|k| normal[k] * pa[k] as i128).sum();
            ids.push(w.facet_add(Facet::of_object(object, normal, offset, vec![tri])));
        }
    })
    .unwrap();
    let mut on: BTreeMap<(VertexId, VertexId), Vec<u32>> = BTreeMap::new();
    for (&(_, _, tri), &f) in faces.iter().zip(&ids) {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            on.entry((a.min(b), a.max(b))).or_default().push(f);
        }
    }
    let mut pinched = 0;
    mesh_op(mesh, OpKind::Constraint, &format!("object {object}: the cap's {} edges", on.len()), |_| Ok(()), |w, ()| {
        for (&(a, b), caps) in &on {
            match w.mesh().segments.get(&(a, b)).map(|s| s.wings.clone()) {
                Some(wings) => {
                    let owned = |f: &u32| w.mesh().facets[*f as usize].owns(object);
                    let mut own: Vec<u32> = wings.iter().copied().filter(owned).collect();
                    own.dedup();
                    let mut all: Vec<u32> = wings.iter().copied().filter(|f| !owned(f)).collect();
                    pinched += (own.len() + caps.len() != 2) as u32;
                    all.extend(own);
                    all.extend(caps);
                    w.segment_set_wings(a, b, all);
                }
                None => {
                    pinched += (caps.len() != 2) as u32;
                    w.segment_add(a, b, [caps[0], caps[caps.len() - 1]]);
                    if caps.len() != 2 {
                        w.segment_set_wings(a, b, caps.clone());
                    }
                    w.segment_protect(a, b, Recovery::Natural);
                }
            }
        }
    })
    .unwrap();
    mesh_op(mesh, OpKind::Mark, &format!("object {object}: the cap"), |_| Ok(()), |w, ()| {
        for (&(t, i, _), &f) in faces.iter().zip(&ids) {
            w.face_mark(t, i, f as i32);
            w.facet_mark(f);
        }
    })
    .unwrap();
    (ids, pinched)
}

/// A facet of an object's whole surface as one number.
fn code(object: u32, facet: u32) -> u32 {
    object * 4096 + facet
}

/// The number that stands for an object's cap among its facets (`code`).
const CAP: u32 = 4095;

/// The facets of the whole surfaces that each mesh facet lies in (`code`): by the placements for the objects placed
/// with their representations, and by its plane for a facet of an object placed open.
fn names(mesh: &Mesh, arrangement: &Arrangement, placements: &[Placement], wholes: &[Surface], open: Option<u32>) -> BTreeMap<u32, Vec<u32>> {
    let mut out: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (o, p) in placements.iter().enumerate() {
        let rep = &arrangement.representations[o];
        for (f, &g) in p.facets.iter().enumerate() {
            let t = rep.surface.facets[f].triangles[0];
            out.entry(g).or_default().push(code(o as u32, wholes[o].facet_of[rep.from[t as usize] as usize]));
        }
    }
    if let Some(b) = open {
        for (g, facet) in mesh.facets.iter().enumerate() {
            if facet.owners.len() == 1 && facet.owns(b) && !out.contains_key(&(g as u32)) {
                let f = wholes[b as usize].facets.iter().position(|w| w.normal == facet.normal && w.offset == facet.offset).expect("the plane of a facet of the whole surface");
                out.insert(g as u32, vec![code(b, f as u32)]);
            }
        }
    }
    out
}

/// Directions cast per camera.
const SAMPLES: usize = 4000;

/// The eyes of the two cameras: cube corners above the scene.
const EYES: [VertexId; 2] = [7, 4];

/// A ray caster on surfaces whose hits are named by `facet` (the object and its facet).
fn caster(e: &Point, surfaces: &[Surface], facet: &dyn Fn(u32, u32) -> u32) -> RayCaster {
    let named: Vec<Placement> = surfaces
        .iter()
        .enumerate()
        .map(|(o, s)| Placement {
            object: o as u32,
            vertices: Vec::new(),
            facets: (0..s.facets.len() as u32).map(|f| facet(o as u32, f)).collect(),
            stats: PlacementStats::default(),
            crossed: Vec::new(),
            outside: Vec::new(),
        })
        .collect();
    RayCaster::new(e, surfaces, &named)
}

/// What a view sees in each direction: the facets of the whole surfaces (`names`), None on a cell boundary.
type Seen = Vec<Option<BTreeSet<u32>>>;

/// What a camera's view on a mesh sees in each direction, with the view's label conflicts; or why there is no view:
/// the camera's error or its panic, or components it left unresolved.
fn camera_view(mesh: &Mesh, names: &BTreeMap<u32, Vec<u32>>, camera: &Camera, ways: &[[i64; 3]]) -> Result<(Seen, u32), String> {
    let mut view = PartView::new(mesh.seed);
    let stats = match catch_unwind(AssertUnwindSafe(|| view.view(mesh, camera))) {
        Ok(Ok(stats)) => stats,
        Ok(Err(e)) => return Err(e.rule.to_string()),
        Err(panic) => return Err(format!("panic ({})", panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())),
    };
    if stats.unresolved > 0 {
        return Err(format!("{} unresolved", stats.unresolved));
    }
    let seen = ways.iter().map(|d| seen_in(&view, d).map(|seen| seen.iter().flat_map(|g| names.get(g).cloned().unwrap_or_default()).collect())).collect();
    Ok((seen, stats.conflicts))
}

/// How far a view agrees with the exact first hits on the whole surfaces (K60): the directions counted, those that
/// see the facet the ray hits first (or nothing where it hits nothing), those where the ray hits object `b` and the
/// view has something else, and of these the ones where the view has the cap of `b` alone.
fn agreement(truth: &[Ray], seen: impl Fn(usize) -> Option<BTreeSet<u32>>, b: u32) -> String {
    let mut out = [0u32; 4];
    for (k, &hit) in truth.iter().enumerate() {
        let Some(seen) = seen(k) else { continue };
        let same = match hit {
            Ray::Boundary => continue,
            Ray::Nothing => seen.is_empty(),
            Ray::Hit(c) => seen.len() == 1 && seen.contains(&c),
        };
        let at_object = !same && matches!(hit, Ray::Hit(c) if c / 4096 == b);
        out[0] += 1;
        out[1] += same as u32;
        out[2] += at_object as u32;
        out[3] += (at_object && seen.len() == 1 && seen.contains(&code(b, CAP))) as u32;
    }
    let cap = if out[3] > 0 { format!(", {} of them on the cap", out[3]) } else { String::new() };
    format!("{:.2}% ({} of {} at the object{cap})", 100.0 * out[1] as f64 / out[0].max(1) as f64, out[2], out[0])
}

/// The meshes of an object placed with a gap, beside the one the placement left: its open surface, the mesh with the
/// oracle's owner sets, and the mesh with the cap and its names.
struct Open<'a> {
    gap: &'a Gap,
    labelled: Option<&'a Mesh>,
    capped: Option<(&'a Mesh, &'a BTreeMap<u32, Vec<u32>>)>,
}

/// The views of the two cameras at object `b`, each in a frustum about the object's whole surface, against exact ray
/// casting on the whole surfaces: the tet camera on `mesh` (`camera`), and if the object has a gap, exact ray casting
/// on the open surface among the others (`cast`: what a view of the open shell sees at best), the tet camera on the
/// mesh as the core has it (`walls`: the shell an open wall, K65; and against the ray casting on the open surface), on
/// a copy that does not name the object open (`slits`: its marks closed walls, as T6.17b measured S2), on the mesh
/// with the oracle's owner sets (`membrane`) and on the mesh with the cap (`cap`). With a gap the view on the core's
/// mesh must run without unresolved components and label conflicts and agree with the ray casting on the open surface
/// in every direction counted (T6.21b).
fn views(what: &str, mesh: &Mesh, names: &BTreeMap<u32, Vec<u32>>, wholes: &[Surface], b: u32, open: Option<&Open>) -> String {
    let hull = Aabb::of(&wholes[b as usize].vertices);
    let centre = [0, 1, 2].map(|k| (hull.lo[k] + hull.hi[k]) as f64 / 2.0);
    let radius = norm(sub(f3(&hull.hi), f3(&hull.lo))) / 2.0;
    EYES.map(|eye| {
        let e = *mesh.position(eye);
        let look = sub(centre, f3(&e));
        let frustum = Frustum::from_view(look, [0.0, 1.0, 0.0], 2.0 * (1.5 * radius / norm(look)).atan(), 1.0).unwrap();
        let camera = Camera { eye: Eye::Vertex(eye), frustum };
        let ways = directions(&frustum, SAMPLES, &mut Rng::new(mesh.seed ^ eye as u64));
        let whole = caster(&e, wholes, &code);
        let truth: Vec<Ray> = ways.iter().map(|d| whole.cast(d)).collect();
        let of_camera = |mesh: &Mesh, names: &BTreeMap<u32, Vec<u32>>| match camera_view(mesh, names, &camera, &ways) {
            Ok((seen, _)) => agreement(&truth, |k| seen[k].clone(), b),
            Err(why) => format!("no view: {why}"),
        };
        let Some(Open { gap, labelled, capped }) = open else { return format!("camera {}", of_camera(mesh, names)) };
        let mut with_gap = wholes.to_vec();
        with_gap[b as usize] = gap.surface.clone();
        let shell = caster(&e, &with_gap, &|o, f| if o == b { code(o, gap.facet_from[f as usize]) } else { code(o, f) });
        let on_shell: Vec<Ray> = ways.iter().map(|d| shell.cast(d)).collect();
        let cast = agreement(&truth, |k| ray_seen(on_shell[k]), b);
        let (seen, conflicts) = camera_view(mesh, names, &camera, &ways).unwrap_or_else(|why| panic!("{what}, eye {eye}: no view: {why}"));
        assert_eq!(conflicts, 0, "{what}, eye {eye}: label conflicts");
        let (agree, counted) = same_rate(&on_shell, &seen);
        assert_eq!(agree, counted, "{what}, eye {eye}: the view and the ray casting on the open surface differ");
        let walls = format!("{} (against the open surface {})", agreement(&truth, |k| seen[k].clone(), b), agreement(&on_shell, |k| seen[k].clone(), b));
        let mut slits = mesh.clone();
        as_slits(&mut slits, b);
        let slits = of_camera(&slits, names);
        let membrane = labelled.map_or("not labelled".into(), |mesh| of_camera(mesh, names));
        let cap = capped.map_or("no cap".into(), |(mesh, names)| of_camera(mesh, names));
        format!("cast {cast}, walls {walls}, slits {slits}, membrane {membrane}, cap {cap}")
    })
    .join(" | ")
}

/// What a cast ray sees as a view would say it: nothing counted on a boundary.
fn ray_seen(ray: Ray) -> Option<BTreeSet<u32>> {
    match ray {
        Ray::Boundary => None,
        Ray::Nothing => Some(BTreeSet::new()),
        Ray::Hit(c) => Some(BTreeSet::from([c])),
    }
}

/// The levels measured: (i), then (ii) at three depths.
const LEVELS: [u32; 4] = [0, 2, 4, 6];

fn level_name(level: u32) -> String {
    if level == 0 { "(i) whole triangles".into() } else { format!("(ii) cells, level {level}") }
}

fn gap_text(g: &Gap, hull: f64) -> String {
    format!(
        "cut {} of {} triangles | area out {:.2}% | mean width {:.3}% of the box diagonal | new vertices {} on the boundary, {} inside | {} open edges, {} pieces, {} facets, {} segments",
        g.cut,
        g.of,
        100.0 * g.removed / g.whole,
        if g.curve > 0.0 { 100.0 * g.removed / g.curve / hull } else { 0.0 },
        g.on_boundary,
        g.inside,
        g.open,
        g.pieces,
        g.surface.facets.len(),
        g.surface.segments.len()
    )
}

fn diagonal(s: &Surface) -> f64 {
    let hull = Aabb::of(&s.vertices);
    norm(sub(f3(&hull.hi), f3(&hull.lo)))
}

/// An open surface placed within the grid's depth, and if that fails with the deep fallback: the mesh and how
/// ("placed", or "placed below the grid" with the failure within it), or the two failures.
fn placed_open(mesh: &Mesh, seed: u64, b: u32, g: &Gap, wholes: &[Surface], local: bool) -> Result<(Mesh, String), String> {
    if g.surface.triangles.is_empty() {
        return Err("nothing is left of the object".into());
    }
    let within = match place_open(mesh, seed, b, &g.surface, wholes, local, false) {
        Ok(mesh) => return Ok((mesh, "placed".into())),
        Err(why) => why,
    };
    match place_open(mesh, seed, b, &g.surface, wholes, local, true) {
        Ok(mesh) => Ok((mesh, format!("placed below the grid (within it: {within})"))),
        Err(why) => Err(format!("within the grid: {within}; below it: {why}")),
    }
}

/// A sub-scene placed in an empty cube at its poses: as today within the grid's depth and with the deep rung, and
/// with a gap in object `b` at each level (the others as they are without it, then the open surface). A row per way.
fn in_an_empty_cube(name: &str, seed: u64, wholes: &[Surface], b: usize, rows: &mut Vec<String>) {
    let refs: Vec<&Surface> = wholes.iter().collect();
    for deep in [false, true] {
        let started = Instant::now();
        let placed = intersect_parts(&refs).map_err(|e| format!("no representation ({})", e.rule)).and_then(|arrangement| {
            let placed = match deep {
                true => place_all(seed, &arrangement).map_err(|(i, e)| format!("object {i} is refused ({})", e.rule)),
                false => place_all_diagnosed(seed, &arrangement).map_err(|(i, r)| format!("object {i} is refused ({})", r.error.rule)),
            };
            placed.map(|(mesh, placements)| (arrangement, mesh, placements))
        });
        let ms = started.elapsed().as_secs_f64() * 1e3;
        let way = if deep { "today, deep rung" } else { "today, grid" };
        rows.push(match placed {
            Ok((arrangement, mesh, placements)) => {
                let [vertices, steiner, tets] = sizes(&mesh);
                let view = views(&format!("{name}, {way}"), &mesh, &names(&mesh, &arrangement, &placements, wholes, None), wholes, b as u32, None);
                let points = arrangement.points.iter().filter(|p| !p.is_free()).count();
                format!("{name} | {way} | placed | Steiner {steiner} ({} below the grid) | vertices {vertices} tets {tets} | {ms:.1} ms | {points} intersection points, k = {} | view {view}", mesh.deep.len(), arrangement.k)
            }
            Err(why) => format!("{name} | {way} | {why} | {ms:.1} ms"),
        });
        println!("{}", rows.last().unwrap());
    }
    let mut without = wholes.to_vec();
    without[b] = Surface::empty();
    let others: Vec<&Surface> = wholes.iter().enumerate().filter(|&(o, _)| o != b).map(|(_, s)| s).collect();
    for boundary in boundaries(longest_edge(&wholes[b])) {
        let started = Instant::now();
        let g = gap(&wholes[b], &others, &boundary);
        let built = started.elapsed().as_secs_f64() * 1e3;
        let arrangement = intersect_parts(&without.iter().collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{name}: the others: {e}"));
        let (base, placements) = place_all_diagnosed(seed, &arrangement).unwrap_or_else(|(i, r)| panic!("{name}: the others: object {i}: {}", r.error));
        let placed = placed_open(&base, seed, b as u32, &g, wholes, false);
        let ms = started.elapsed().as_secs_f64() * 1e3;
        let text = gap_text(&g, diagonal(&wholes[b]));
        rows.push(match placed {
            Ok((mesh, how)) => {
                let [vertices, steiner, tets] = sizes(&mesh);
                let names = names(&mesh, &arrangement, &placements, wholes, Some(b as u32));
                // The oracle's owner sets need grid positions: a mesh that went below the grid is not labelled. The
                // contracts of T6.17b are measured on the cells only.
                let mut marked = None;
                let membrane = if mesh.deep.is_empty() && matches!(boundary, Boundary::Cells(_)) {
                    let mut labelled = mesh.clone();
                    let ([filled, membrane, unclear], within) = label(&mut labelled, b as u32, &wholes[b]);
                    let mut capped = labelled.clone();
                    let (facets, pinched) = cap(&mut capped, b as u32, &within);
                    let mut with_cap = names.clone();
                    with_cap.extend(facets.iter().map(|&f| (f, vec![code(b as u32, CAP)])));
                    let mut broken: BTreeMap<&str, u32> = BTreeMap::new();
                    for v in audit::errors(&audit::audit(&capped, 2)) {
                        *broken.entry(v.rule).or_default() += 1;
                    }
                    marked = Some((labelled, capped, with_cap));
                    format!("inside {filled} tets, membrane {membrane} faces, {unclear} unclear; the cap pinches at {pinched} edges, L2 with it {broken:?}")
                } else {
                    "not labelled".into()
                };
                let open = Open { gap: &g, labelled: marked.as_ref().map(|m| &m.0), capped: marked.as_ref().map(|m| (&m.1, &m.2)) };
                let view = views(&format!("{name}, {}", boundary.name()), &mesh, &names, wholes, b as u32, Some(&open));
                format!("{name} | {} | {how} | Steiner {steiner} ({} below the grid) | vertices {vertices} tets {tets} | {ms:.1} ms ({built:.1} for the gap) | {text} | {membrane} | view {view}", boundary.name(), mesh.deep.len())
            }
            Err(why) => format!("{name} | {} | not placed ({why}) | {ms:.1} ms | {text}", boundary.name()),
        });
        println!("{}", rows.last().unwrap());
    }
}

/// The posed surface of every object of a world: empty for a removed one.
fn posed(w: &World) -> Vec<Surface> {
    (0..w.objects().len() as u32).map(|o| if w.is_removed(o) { Surface::empty() } else { w.prepared()[o as usize].surface.as_deref().cloned().unwrap_or_else(Surface::empty) }).collect()
}

/// The gap as the last rung: the world's step left object `b` out of its mesh; the object is given a gap against the
/// objects in the mesh whose boxes meet its box and placed in a copy of that mesh as a local change places, within
/// the grid's depth (and below it only if that fails). A row per level: what the placement added.
fn in_the_mesh_that_left_it_out(name: &str, w: &World, b: u32, rows: &mut Vec<String>) {
    let wholes = posed(w);
    let out: BTreeSet<u32> = w.unmeshed().iter().map(|u| u.object).collect();
    assert!(out.contains(&b), "{name}: object {b} is out of the mesh");
    let hull = Aabb::of(&wholes[b as usize].vertices);
    let others: Vec<&Surface> = (0..wholes.len() as u32)
        .filter(|o| !out.contains(o) && !wholes[*o as usize].triangles.is_empty() && Aabb::of(&wholes[*o as usize].vertices).meets(&hull))
        .map(|o| &wholes[o as usize])
        .collect();
    let before = sizes(w.mesh());
    for boundary in boundaries(longest_edge(&wholes[b as usize])) {
        let started = Instant::now();
        let g = gap(&wholes[b as usize], &others, &boundary);
        let placed = placed_open(w.mesh(), w.seed(), b, &g, &wholes, true);
        let ms = started.elapsed().as_secs_f64() * 1e3;
        rows.push(match placed {
            Ok((mesh, how)) => {
                let after = sizes(&mesh);
                format!("{name} | {} | {how} | Steiner {:+} | vertices {:+} tets {:+} | {ms:.1} ms | deep vertices {:+} | {} new vertices, {} open edges", boundary.name(), after[1] - before[1], after[0] - before[0], after[2] - before[2], mesh.deep.len() as i64 - w.mesh().deep.len() as i64, g.on_boundary + g.inside, g.open)
            }
            Err(why) => format!("{name} | {} | not placed ({why}) | {ms:.1} ms", boundary.name()),
        });
        println!("{}", rows.last().unwrap());
    }
}

/// The world of a motion scene at rest with its scene points, in the local mode.
fn world_of(scene: &MotionScene, deep: bool) -> World {
    let mut w = World::new(scene.seed);
    w.set_mode(UpdateMode::Local);
    w.set_deep_rung(deep);
    for r in w.add_objects(scene.objects.clone()) {
        r.unwrap();
    }
    w.set_scene(scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap()).unwrap();
    w.build(None).unwrap();
    w
}

/// The class of the first rung's stall of the last step (`World::diagnose_next_step`), if it reads.
fn first_rung_class(w: &World) -> Option<Class> {
    let r = w.refusals().iter().find(|r| r.rung == Rung::Local)?;
    catch_unwind(AssertUnwindSafe(|| stall::diagnose(&r.arrangement, &r.surfaces, r.object as usize, &r.refusal))).ok().flatten().map(|d| d.class())
}

#[test]
fn an_open_shell_is_placed_and_taken_out_again() {
    // T6.19b (docs/mimari/yarik.md "5."): a box turned into another one is given a gap and placed as an open object of
    // the mesh, at the whole-triangle boundary and at a cell level. With it the mesh passes L2: the shell is in no
    // owner set (the sets are those of the other box alone), an edge of its open boundary has one wing, and scene
    // points go in around it. A camera looks at it: the shell is seen (K65). Taken out again, it leaves no record
    // and the mesh passes L2. The gap is a function of the surfaces: built again, it is the same surface.
    use common::crossing::{STILL, cube};
    use common::placed::{add_scene_points, check_owners};
    let objects = vec![cube("a", [1.0; 3], STILL, [0.0; 3]), cube("b", [0.5; 3], ([1.0, -1.0, 0.3], 0.95), [1.62, 0.11, -0.07])];
    let surfaces = common::prepare_unshifted(&objects);
    assert!(tetra::intersect::crosses(&surfaces[1], &surfaces[0]));
    let clean = |mesh: &Mesh, what: &str| {
        let errors: Vec<String> = audit::errors(&audit::audit(mesh, 2)).iter().map(|v| v.text()).collect();
        assert!(errors.is_empty(), "{what}: {errors:#?}");
    };
    for level in [0u32, 3] {
        let what = format!("level {level}");
        let g = gapped(&surfaces[1], &[&surfaces[0]], level);
        assert_eq!(g, gapped(&surfaces[1], &[&surfaces[0]], level), "{what}");
        assert!(g.open > 0 && !g.surface.triangles.is_empty(), "{what}");
        let mut mesh = Mesh::new_cube(common::SEED);
        let mut ins = Inserter::new(common::SEED);
        place_object(&mut mesh, &mut ins, 0, &surfaces[0]).unwrap();
        let before = (mesh.facets.iter().filter(|f| !f.is_free()).count(), mesh.segments.len());
        // An open surface is refused unless the mesh names its object open.
        assert_eq!(place_object(&mut mesh, &mut ins, 1, &g.surface).unwrap_err().rule, "acik-yuzey", "{what}");
        mesh.open_objects.insert(1);
        let placement = place_object(&mut mesh, &mut ins, 1, &g.surface).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(placement.crossed.is_empty() && placement.outside.is_empty() && placement.stats.inside_tets == 0, "{what}");
        clean(&mesh, &what);
        let one_winged = mesh.segments.values().filter(|s| s.wings.len() == 1).count() as u32;
        assert!(one_winged >= g.open && mesh.segments.values().all(|s| s.wings.len() != 1 || mesh.facets[s.wings[0] as usize].owns(1)), "{what}");
        add_scene_points(&mut mesh, 300, 5);
        clean(&mesh, &what);
        check_owners(&mesh, &[&surfaces[0]], &what);
        // The view from a cube corner at the box: it runs, and it sees the open shell.
        let hull = Aabb::of(&surfaces[1].vertices);
        let look = [0, 1, 2].map(|k| (hull.lo[k] + hull.hi[k]) as f64 / 2.0 - mesh.position(7)[k] as f64);
        let camera = Camera { eye: Eye::Vertex(7), frustum: Frustum::from_view(look, [0.0, 1.0, 0.0], 0.5, 1.0).unwrap() };
        let mut view = PartView::new(common::SEED);
        let stats = view.view(&mesh, &camera).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(stats.unresolved == 0 && stats.conflicts == 0, "{what}: {stats:?}");
        assert!(view.parts().iter().any(|p| mesh.facets[p.facet as usize].owns(1)), "{what}: no part of the open shell is seen");
        // Out again.
        let mut remover = tetra::ops::Remover::new(common::SEED);
        tetra::unplace::unplace(&mut mesh, &mut remover, &[(1, &placement.facets, &placement.vertices)], &|_| false).unwrap_or_else(|e| panic!("{what}: {e}"));
        mesh.open_objects.remove(&1);
        clean(&mesh, &what);
        assert_eq!((mesh.facets.iter().filter(|f| !f.is_free()).count(), mesh.segments.len()), before, "{what}: the shell left records");
        assert!(mesh.facets.iter().all(|f| !f.owns(1)), "{what}");
        check_owners(&mesh, &[&surfaces[0]], &what);
    }
}

#[test]
#[ignore]
fn the_gap_on_sample_cases() {
    // Release, a measurement (T6.17b, T6.21b; ~1.5 min): the cases of docs/mimari/yarik.md "12.". Two tables: each case's
    // sub-scene placed in an empty cube, as today and with the gap; and, for the steps that leave an object out of the
    // mesh without the deep rung, the object with the gap placed in the mesh that left it out, beside what the deep
    // rung does there. The camera's panics on the meshes with the oracle's owner sets are part of the result: they are
    // caught and reported (their messages go to stderr).
    let (mut cube, mut last) = (Vec::new(), Vec::new());

    // B-6: the turned touching pair without a representation.
    {
        let (turn, axis, angle) = TURNS[2];
        let (pair, objects) = touching_pairs().into_iter().find(|(name, _)| name == "edge to edge 1 [-1.0, 1.0, 0.0]").expect("the pair of B-6");
        let name = format!("B-6 {turn} {pair}");
        let mut w = World::new(common::SEED);
        for r in w.add_objects(objects.clone()) {
            r.unwrap();
        }
        w.set_poses(&turned_together(&objects, axis, angle)).unwrap();
        let out = w.unmeshed().first().expect("a box out of the mesh").clone();
        in_an_empty_cube(&name, common::SEED, &posed(&w), out.object as usize, &mut cube);
        last.push(format!("{name} | today, deep rung | object {} out of the mesh ({})", out.object, out.error.rule));
        in_the_mesh_that_left_it_out(&name, &w, out.object, &mut last);
    }

    // The cylinder through two boxes: steps 67 and 96 (B-5), in a world without the deep rung and one with it.
    {
        let scene = motion_scene(MotionKind::CylinderTwoBoxes, 100);
        let (mut grid, mut deep) = (world_of(&scene, false), world_of(&scene, true));
        for (k, step) in scene.steps.iter().enumerate() {
            grid.set_poses(step).unwrap();
            let started = Instant::now();
            deep.set_poses(step).unwrap();
            let ms = started.elapsed().as_secs_f64() * 1e3;
            if ![67, 96].contains(&(k + 1)) {
                continue;
            }
            let name = format!("cylinder step {}", k + 1);
            in_an_empty_cube(&name, scene.seed, &posed(&grid), 2, &mut cube);
            // The world with the deep rung holds the cylinder, the other one left it out: their meshes differ by it
            // (and, after step 67, by their histories).
            let (with, without) = (sizes(deep.mesh()), sizes(grid.mesh()));
            last.push(format!(
                "{name} | today, deep rung | {} | Steiner {:+} | vertices {:+} tets {:+} | {ms:.1} ms | deep vertices {:+}",
                deep.report().unwrap().path(),
                with[1] - without[1],
                with[0] - without[0],
                with[2] - without[2],
                deep.mesh().deep.len()
            ));
            match grid.unmeshed().first() {
                Some(u) if u.object == 2 => in_the_mesh_that_left_it_out(&name, &grid, 2, &mut last),
                other => last.push(format!("{name} | without the deep rung the step is {} with {other:?} out", grid.report().unwrap().path())),
            }
        }
    }

    // The sunk tiled city: the steps of `the_stalls_of_a_sunk_tiled_city_are_classed` (local.rs), without the deep
    // rung. The first step that leaves its box out of the mesh in each of three classes of the first rung's stall
    // (recovery, the unclassed F2, the shallow kink), and the first two steps that stay on the first rung.
    {
        const COMMON: [u32; 10] = [33, 34, 35, 36, 37, 38, 41, 42, 43, 46];
        let n = 200u32;
        let city = City::boxes(CityLayout::SunkTiles, n, 1);
        let mut w = World::new(city.seed);
        w.set_deep_rung(false);
        let refused = w.add_objects(city_scene(&city)).into_iter().filter(|r| r.is_err()).count();
        println!("sunk tiles {n}: {refused} refused by the load");
        let (columns, tiles) = (city.columns(), city.parcels());
        let mut parcels: Vec<u32> = COMMON.to_vec();
        parcels.extend(0..n);
        let mut seen = BTreeSet::new();
        parcels.retain(|p| seen.insert(*p));
        let mut wanted = vec![Class::Recovery, Class::Other, Class::ShallowKink];
        let mut ordinary = 0;
        let mut classes: BTreeMap<String, u32> = BTreeMap::new();
        'boxes: for &p in &parcels {
            let Some(object) = (0..w.objects().len() as u32).find(|&o| !w.is_removed(o) && w.objects()[o as usize].name == format!("box-{p}")) else { continue };
            for k in 1..=3u32 {
                if wanted.is_empty() && ordinary >= 2 {
                    break 'boxes;
                }
                let pose = Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] };
                let before = sizes(w.mesh());
                w.diagnose_next_step();
                w.set_poses(&[(object, pose)]).unwrap();
                let path = w.report().unwrap().path().to_string();
                // The sub-scene: the tiles within a parcel of the box's, then the box.
                let near = |t: u32| (t % columns).abs_diff(p % columns) <= 1 && (t / columns).abs_diff(p / columns) <= 1;
                let around: Vec<u32> = (0..tiles).filter(|&t| near(t) && !w.is_removed(t)).chain([object]).collect();
                let sub_scene = |w: &World| -> Vec<Surface> { around.iter().map(|&o| w.prepared()[o as usize].surface.as_deref().expect("a posed surface").clone()).collect() };
                if path == "local" {
                    if ordinary < 2 && k == 2 {
                        ordinary += 1;
                        in_an_empty_cube(&format!("city box-{p} step {k} (first rung)"), city.seed, &sub_scene(&w), around.len() - 1, &mut cube);
                    }
                    continue;
                }
                let class = first_rung_class(&w);
                *classes.entry(format!("{path}: {class:?}")).or_default() += 1;
                let out: Vec<u32> = w.unmeshed().iter().map(|u| u.object).collect();
                if out == [object] && class.is_some_and(|c| wanted.contains(&c)) {
                    let class = class.unwrap();
                    wanted.retain(|c| *c != class);
                    let name = format!("city box-{p} step {k} ({class:?})");
                    in_an_empty_cube(&name, city.seed, &sub_scene(&w), around.len() - 1, &mut cube);
                    in_the_mesh_that_left_it_out(&name, &w, object, &mut last);
                    // What the deep rung does from the same mesh: the step again with it.
                    let without = sizes(w.mesh());
                    let deep_before = w.mesh().deep.len() as i64;
                    w.set_deep_rung(true);
                    let started = Instant::now();
                    w.set_poses(&[(object, pose)]).unwrap();
                    let ms = started.elapsed().as_secs_f64() * 1e3;
                    w.set_deep_rung(false);
                    let after = sizes(w.mesh());
                    last.push(format!(
                        "{name} | today, deep rung, the step again | {}, out {:?} | Steiner {:+} | vertices {:+} tets {:+} | {ms:.1} ms | deep vertices {:+} | the box at its pose before the step held Steiner {:+} vertices {:+} tets {:+} more than the mesh without it",
                        w.report().unwrap().path(),
                        w.unmeshed().iter().map(|u| u.object).collect::<Vec<_>>(),
                        after[1] - without[1],
                        after[0] - without[0],
                        after[2] - without[2],
                        w.mesh().deep.len() as i64 - deep_before,
                        before[1] - without[1],
                        before[0] - without[0],
                        before[2] - without[2]
                    ));
                    println!("{}", last.last().unwrap());
                }
                for o in w.unmeshed().iter().map(|u| u.object).collect::<Vec<_>>() {
                    w.remove_object(o).unwrap();
                }
                continue 'boxes;
            }
        }
        println!("sunk tiles {n}: the steps off the first rung by path and class of the first rung's stall: {classes:?}; classes not met: {wanted:?}");
    }

    println!("\nIn an empty cube:");
    cube.iter().for_each(|row| println!("{row}"));
    println!("\nIn the mesh that left the object out:");
    last.iter().for_each(|row| println!("{row}"));
}

/// What a world holds after a change with the gap mode on, or with open input (T6.19c, T6.21c; docs/mimari/yarik.md
/// "14.", docs/mimari/acik-yuzeyler.md "6."): its mesh passes L2; its arrangement is the oracle's without the objects
/// that have a gap; an object has a shell exactly if it is open, or an earlier open object touches or crosses it, or
/// the mode is on and an earlier object crosses it (or it is listed out of the mesh then); every shell is the gap of
/// the object's posed surface against its walls at the mode's level (with the mode off `OPEN_LEVEL`; or with the cut
/// triangles left out whole, the fallback), with its components inside a solid wall left out (T6.23c2, checked on the
/// mesh's owner sets: `check_solid`), touches no wall and is an open object of the mesh (none if nothing is left).
/// Returns the objects with a shell.
fn check_mode(w: &World, what: &str) -> Vec<u32> {
    let level = w.gap().unwrap_or(OPEN_LEVEL);
    let errors: Vec<String> = audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect();
    assert!(errors.is_empty(), "{what}: {errors:#?}");
    common::compare::same_as_oracle(w, what);
    let wholes = posed(w);
    let boxes: Vec<Aabb> = wholes.iter().map(|s| Aabb::of(&s.vertices)).collect();
    let out: BTreeSet<u32> = w.unmeshed().iter().map(|u| u.object).collect();
    let shells = w.gapped();
    let placed: Vec<u32> = shells.iter().copied().filter(|&x| !w.representation(x).triangles.is_empty()).collect();
    assert_eq!(w.mesh().open_objects.iter().copied().collect::<Vec<u32>>(), placed, "{what}: the open objects of the mesh");
    let there = |o: u32| !wholes[o as usize].triangles.is_empty();
    let near = |o: u32, x: u32| o != x && there(o) && boxes[o as usize].meets(&boxes[x as usize]);
    for x in (0..wholes.len() as u32).filter(|&x| there(x)) {
        let (sx, open) = (&wholes[x as usize], |o: u32| wholes[o as usize].is_open());
        let held = open(x) || (0..x).any(|o| near(o, x) && if open(o) { meets(sx, &wholes[o as usize]) } else { w.gap().is_some() && crosses(sx, &wholes[o as usize]) });
        assert_eq!(shells.contains(&x) || (held && out.contains(&x)), held, "{what}: object {x} is held: {held}; out of the mesh: {:?}", w.unmeshed());
    }
    for &x in &shells {
        // The walls: the objects in the mesh whose boxes meet the object's; of those with a shell, the earlier ones.
        let walls: Vec<&Surface> =
            (0..wholes.len() as u32).filter(|&o| near(o, x) && !out.contains(&o) && (!shells.contains(&o) || o < x)).map(|o| &wholes[o as usize]).collect();
        let shell = w.representation(x);
        // The object's own width, or the mode's (T6.23e).
        let envelope = w.gap_envelope().filter(|_| w.gap().is_some()).map(|e| GapEnvelope { width: w.gap_width(x).unwrap_or(e.width), ..e }.in_grid(w.map().expect("a world with shells has a mapping")));
        let levels: &[u32] = if level == 0 || envelope.is_some() { &[0] } else { &[level, 0] };
        // The solid walls (K72): closed, marked solid.
        let solid_ids: Vec<u32> = (0..wholes.len() as u32).filter(|&o| near(o, x) && !out.contains(&o) && (!shells.contains(&o) || o < x) && w.is_solid(o) && !wholes[o as usize].is_open()).collect();
        let solid: Vec<&Surface> = solid_ids.iter().map(|&o| &wholes[o as usize]).collect();
        let whole = &wholes[x as usize];
        let mut built: Vec<(bool, Gapped)> = envelope.iter().map(|e| (true, enveloped(whole, &walls, e))).collect();
        built.extend(levels.iter().map(|&l| (false, gapped(whole, &walls, l))));
        let is_shell = |kept: &Surface| *kept == *shell || (kept.triangles.is_empty() && shell.triangles.is_empty());
        let found = built.into_iter().find(|(_, g)| !g.surface.triangles.is_empty() && is_shell(&outside_solid(whole, g.clone(), &solid).surface));
        let Some((of_envelope, unfiltered)) = found else { panic!("{what}: the shell of object {x} is not the gap of its surface") };
        check_solid(w, &unfiltered, shell, &solid_ids, &format!("{what}: object {x}"));
        if shell.triangles.is_empty() {
            // Inside solid walls only: nothing in the mesh.
            assert!(w.placements()[x as usize].facets.is_empty(), "{what}: the empty shell of object {x} has a placement");
            continue;
        }
        let all = Walls::of(&walls);
        assert!((0..shell.triangles.len()).all(|t| !all.meet(&corners(shell, t))), "{what}: the shell of object {x} touches a wall");
        if let Some(e) = envelope.filter(|_| of_envelope) {
            // The margin: every kept triangle is farther than w from every wall (T6.22a).
            assert!((0..shell.triangles.len()).all(|t| all.triangles.iter().all(|u| !within(&corners(shell, t), u, e.width))), "{what}: the shell of object {x} meets the envelope");
        }
        // The drawing: pieces in the input triangles that add up to the kept area exactly (T6.23c).
        if let Err(m) = check_drawn(&wholes[x as usize], shell, &drawn(&wholes[x as usize], shell)) {
            panic!("{what}: the drawing of the shell of object {x}: {m}");
        }
        let placement = &w.placements()[x as usize];
        assert!(!placement.facets.is_empty() && placement.crossed.is_empty() && placement.outside.is_empty(), "{what}: the placement of the shell of object {x}");
        assert!(placement.facets.iter().all(|&f| w.mesh().facets[f as usize].owns(x)), "{what}: the facets of the shell of object {x}");
    }
    shells
}

/// The rule of the solid walls on the mesh's owner sets, apart from `intersect::inside_closed` (T6.23c2): a component
/// of the gap's kept triangles (joined across their edges) is in the shell exactly if the tet at one of its vertices is
/// owned by no solid wall. A solid wall that is itself held has no owner fill in the mesh: then nothing is checked.
/// Returns the components kept and left out.
fn check_solid(w: &World, g: &Gapped, shell: &Surface, solid: &[u32], what: &str) -> [usize; 2] {
    if solid.is_empty() || solid.iter().any(|o| w.gapped().contains(o)) {
        return [0, 0];
    }
    let mesh = w.mesh();
    let s = &g.surface;
    let mut rng = Rng::new(1);
    let hint = mesh.vertices[0].raw_tet() as TetId;
    let mut seen = vec![false; s.triangles.len()];
    let (mut kept, mut counts) = (0usize, [0usize; 2]);
    for first in 0..s.triangles.len() {
        if seen[first] {
            continue;
        }
        let (mut size, mut stack) = (0usize, vec![first]);
        seen[first] = true;
        while let Some(t) = stack.pop() {
            size += 1;
            for &u in &s.neighbors[t] {
                if u != u32::MAX && !seen[u as usize] {
                    seen[u as usize] = true;
                    stack.push(u as usize);
                }
            }
        }
        let p = s.vertices[s.triangles[first][0] as usize];
        let at = tetra::walk::locate(mesh, &p, hint, &mut rng).unwrap_or_else(|e| panic!("{what}: {e}"));
        let owners = &mesh.owner_sets[mesh.tet(at.tet).owner() as usize];
        let inside = owners.iter().any(|o| solid.contains(o));
        counts[inside as usize] += 1;
        if !inside {
            kept += size;
        }
    }
    assert_eq!(kept, shell.triangles.len(), "{what}: the shell keeps the components outside the solid walls {solid:?}");
    counts
}

/// A camera at a cube corner looking at an object with a shell runs on the world's mesh without unresolved components
/// and label conflicts, and sees a part of the shell (K65).
fn check_view(w: &World, target: u32, what: &str) {
    let mesh = w.mesh();
    assert!(w.gapped().contains(&target), "{what}: object {target} has a shell");
    let hull = Aabb::of(&w.prepared()[target as usize].surface.as_deref().expect("a posed surface").vertices);
    let look = [0, 1, 2].map(|k| (hull.lo[k] + hull.hi[k]) as f64 / 2.0 - mesh.position(7)[k] as f64);
    let camera = Camera { eye: Eye::Vertex(7), frustum: Frustum::from_view(look, [0.0, 1.0, 0.0], 0.5, 1.0).unwrap() };
    let mut view = PartView::new(w.seed());
    let stats = view.view(mesh, &camera).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(stats.unresolved == 0 && stats.conflicts == 0, "{what}: {stats:?}");
    assert!(view.parts().iter().any(|p| mesh.facets[p.facet as usize].owns(target)), "{what}: no part of the shell of object {target} is seen");
}

/// Directions cast per camera of `check_views`.
const VIEW_SAMPLES: usize = 2000;

/// Cameras at the cube corners 0 and 3 (below the scene) and 7 and 4 (above it), each in a frustum about object
/// `target`: every view runs on the world's mesh without unresolved components and label conflicts and agrees with
/// exact ray casting on the surfaces in the mesh (the shells among them) in every direction counted (K65, T6.21c).
/// Returns whether a part of `target` is seen from below and from above.
fn check_views(w: &World, target: u32, what: &str) -> [bool; 2] {
    let mesh = w.mesh();
    let wholes = posed(w);
    let surfaces: Vec<Surface> = (0..wholes.len() as u32).map(|o| w.representation(o).clone()).collect();
    let hull = Aabb::of(&wholes[target as usize].vertices);
    let centre = [0, 1, 2].map(|k| (hull.lo[k] + hull.hi[k]) as f64 / 2.0);
    let radius = norm(sub(f3(&hull.hi), f3(&hull.lo))) / 2.0;
    let mut seen_from = [false; 2];
    for eye in [0, 3, 7, 4] {
        let e = *mesh.position(eye);
        let look = sub(centre, f3(&e));
        let frustum = Frustum::from_view(look, [0.0, 1.0, 0.0], 2.0 * (1.5 * radius / norm(look)).atan(), 1.0).unwrap();
        let camera = Camera { eye: Eye::Vertex(eye), frustum };
        let ways = directions(&frustum, VIEW_SAMPLES, &mut Rng::new(mesh.seed ^ eye as u64));
        let caster = RayCaster::new(&e, &surfaces, w.placements());
        let truth: Vec<Ray> = ways.iter().map(|d| caster.cast(d)).collect();
        let mut view = PartView::new(mesh.seed);
        let stats = view.view(mesh, &camera).unwrap_or_else(|e| panic!("{what}, eye {eye}: {e}"));
        assert_eq!((stats.unresolved, stats.conflicts), (0, 0), "{what}, eye {eye}: unresolved components and label conflicts");
        let seen: Vec<Option<BTreeSet<u32>>> = ways.iter().map(|d| seen_in(&view, d)).collect();
        let (agree, counted) = same_rate(&truth, &seen);
        assert_eq!(agree, counted, "{what}, eye {eye}: the view and the ray casting on the surfaces in the mesh differ");
        assert!(counted as usize > VIEW_SAMPLES / 2, "{what}, eye {eye}: {counted} directions counted");
        if view.parts().iter().any(|p| mesh.facets[p.facet as usize].owns(target)) {
            seen_from[(eye >= 4) as usize] = true;
        }
    }
    seen_from
}

/// An object scene moved by `by` (world units).
fn moved_scene(kind: ObjectKind, name: &str, by: [f64; 3]) -> tetra::surface::ObjectInput {
    let mut o = object_scene(kind, 0, 1).remove(0);
    o.name = name.into();
    o.positions.iter_mut().for_each(|p| (0..3).for_each(|k| p[k] += by[k]));
    o
}

#[test]
fn open_input_in_a_world() {
    // T6.21c (K66; docs/mimari/acik-yuzeyler.md "6."): open input is held out of the arrangement always and placed as
    // an open object, with the mode off at `OPEN_LEVEL`; of a pair that touch or cross with an open object in it, the
    // later one takes the gap. A plane and a holed plane alone; the ground listed first with a box standing on it, a
    // box sunk through it and one above it, in a local world with scene points: steps take the sunk box out of the
    // ground and back, the ground moves and goes down from under the standing box, a plane added later keeps clear of
    // what it meets, the scene points and the mapping change, the mode goes on and off, the ground is removed. The
    // boxes before a plane keep whole and the plane takes the gap; a world that rebuilds every change. After every
    // change `check_mode`; the views see the planes from both sides and agree with ray casting on the surfaces in the
    // mesh. The whole history gives the same meshes twice.
    let rest = Pose::REST;
    let lift = |z: f64| Pose { q: [0.0, 0.0, 0.0, 1.0], t: [0.0, 0.0, z] };
    let history = || {
        let mut digests = Vec::new();
        let mut seen = |w: &World, shells: &[u32], what: &str| {
            assert_eq!(check_mode(w, what), shells, "{what}: the objects with a shell");
            assert!(w.unmeshed().is_empty(), "{what}: {:?}", w.unmeshed());
            digests.push(w.mesh().digest());
        };
        for kind in [ObjectKind::Plane, ObjectKind::HoledPlane] {
            let mut w = World::new(common::SEED);
            w.set_mode(UpdateMode::Local);
            for r in w.add_objects(object_scene(kind, 0, 1)) {
                r.unwrap();
            }
            w.set_scene(scene_points(SceneKind::Random, 200, 0, common::SEED).unwrap()).unwrap();
            w.build(None).unwrap();
            seen(&w, &[0], kind.name());
            let whole = w.prepared()[0].surface.as_deref().unwrap();
            assert!(whole.is_open() && w.representation(0).triangles.len() == whole.triangles.len(), "{}: the plane is whole", kind.name());
            assert!(w.arrangement().representations[0].surface.triangles.is_empty(), "{}: not in the arrangement", kind.name());
            assert_eq!(check_views(&w, 0, kind.name()), [true, true], "{}: seen from below and from above", kind.name());
        }

        let mut w = World::new(common::SEED);
        w.set_mode(UpdateMode::Local);
        for r in w.add_objects(object_scene(ObjectKind::BoxesOnPlane, 0, 1)) {
            r.unwrap();
        }
        w.set_scene(scene_points(SceneKind::Random, 300, 0, common::SEED).unwrap()).unwrap();
        w.build(None).unwrap();
        seen(&w, &[0, 1, 2], "the boxes on a plane");
        assert_eq!(w.representation(0).triangles.len(), 4, "the ground is whole");
        assert!(w.representation(1).is_open() && w.representation(2).is_open() && !w.representation(3).is_open());
        assert_eq!(check_views(&w, 0, "the ground"), [true, true], "the ground is seen from below and from above");
        check_views(&w, 2, "the sunk box");
        // The sunk box rises through the ground, out of it, onto it and back into it: it has a gap while they meet.
        for (k, z) in [0.4, 0.7, 0.6, 0.0].into_iter().enumerate() {
            let what = format!("step {} (z {z})", k + 1);
            w.set_poses(&[(2, lift(z))]).unwrap();
            let meeting = meets(w.prepared()[2].surface.as_deref().unwrap(), w.prepared()[0].surface.as_deref().unwrap());
            assert_eq!(meeting, k != 1, "{what}");
            seen(&w, if meeting { &[0, 1, 2] } else { &[0, 1] }, &what);
            assert_eq!(w.report().unwrap().path(), "local", "{what}");
        }
        // The ground moves, then goes down from under the standing box, then comes back.
        w.set_poses(&[(0, Pose { q: [0.0, 0.0, 0.02, 1.0], t: [0.1, 0.05, 0.0] })]).unwrap();
        seen(&w, &[0, 1, 2], "the ground moved");
        w.set_poses(&[(0, lift(-0.2))]).unwrap();
        seen(&w, &[0, 2], "the ground down");
        w.set_poses(&[(0, rest)]).unwrap();
        seen(&w, &[0, 1, 2], "the ground back");
        // A lid added on the standing box and through the box above: it keeps clear of both.
        w.add_objects(vec![moved_scene(ObjectKind::Plane, "lid", [-1.0, 0.0, 1.0])]).into_iter().for_each(|r| assert_eq!(r.unwrap(), 4));
        seen(&w, &[0, 1, 2, 4], "a lid");
        assert!(w.representation(4).triangles.len() > 4 && !w.representation(3).is_open(), "the lid has the gap, the box above is whole");
        check_views(&w, 4, "a lid");
        w.set_scene(scene_points(SceneKind::Random, 150, 0, common::SEED + 1).unwrap()).unwrap();
        w.build(None).unwrap();
        seen(&w, &[0, 1, 2, 4], "other scene points");
        w.set_frame([-5.0; 3], [5.0; 3]).unwrap();
        seen(&w, &[0, 1, 2, 4], "another mapping");
        // The mode on: the box above crosses the lid and nothing before it, so it stays whole.
        w.set_gap(Some(4)).unwrap();
        seen(&w, &[0, 1, 2, 4], "the mode on, level 4");
        // Whole triangles: each of the lid's four meets a box, nothing of it is left and it is out of the mesh.
        w.set_gap(Some(0)).unwrap();
        assert_eq!(check_mode(&w, "the mode on, level 0"), [0, 1, 2]);
        assert_eq!(w.unmeshed().iter().map(|u| (u.object, u.error.rule)).collect::<Vec<_>>(), [(4, "yarik-bos")]);
        w.set_gap(None).unwrap();
        seen(&w, &[0, 1, 2, 4], "the mode off");
        // Without the ground the boxes are whole and walls of the lid, which comes after them.
        w.remove_object(0).unwrap();
        seen(&w, &[4], "the ground removed");
        w.remove_object(4).unwrap();
        seen(&w, &[], "the lid removed");
        assert!(w.mesh().open_objects.is_empty() && w.gapped().is_empty());

        // Boxes listed before a plane: they stay whole and in the arrangement, the plane takes the gap.
        let mut objects = object_scene(ObjectKind::BoxesOnPlane, 0, 1);
        let ground = objects.remove(0);
        objects.truncate(2);
        objects.push(ground);
        let mut w = World::new(common::SEED);
        for r in w.add_objects(objects.clone()) {
            r.unwrap();
        }
        seen(&w, &[2], "a plane after the boxes");
        assert!(w.representation(2).triangles.len() > 4 && !w.representation(0).is_open() && !w.representation(1).is_open());
        assert_eq!(check_views(&w, 2, "a plane after the boxes"), [true, true]);

        // A world that rebuilds its mesh at every change places the shells in each new mesh.
        let mut w = World::new(common::SEED);
        w.set_mode(UpdateMode::Rebuild);
        for r in w.add_objects(object_scene(ObjectKind::BoxesOnPlane, 0, 1)) {
            r.unwrap();
        }
        seen(&w, &[0, 1, 2], "rebuilt");
        w.set_poses(&[(2, lift(0.7))]).unwrap();
        assert_eq!(w.report().unwrap().path(), "rebuild");
        seen(&w, &[0, 1], "rebuilt, the sunk box out of the ground");
        digests
    };
    assert_eq!(history(), history(), "the same history gives the same meshes");
}

#[test]
#[ignore]
fn the_open_ground_of_a_city() {
    // Release, a measurement (T6.21c; docs/mimari/acik-yuzeyler.md "6."; ~1 min): the grounded city of 50 boxes whose
    // floor is an open plane (the slab's top face) listed first, so every box stands on it and takes a gap (K66).
    // Loaded with the mode off (`OPEN_LEVEL`) and on at (i) and at levels 2 and 4; nothing else touches or crosses, so
    // the mode adds no gap. A row each: the load, the objects with a gap and the open edges, the mesh; the camera at
    // cube corner 0 that sees the city and those at cube corners 7 and 4 at three boxes: the view's time (best of
    // three), agreement with exact ray casting on the whole surfaces (K60) and on the surfaces in the mesh (every
    // direction counted agrees); a step of each of the three boxes.
    let n = 50u32;
    let city = City::boxes(CityLayout::Grounded, n, 1);
    let mut objects = city_scene(&city);
    let floor = &objects[0].positions;
    let hi = [0, 1].map(|k| floor.iter().map(|p| p[k]).fold(f64::MIN, f64::max));
    objects[0] = tetra::surface::ObjectInput {
        name: "ground".into(),
        positions: vec![[0.0, 0.0, 0.0], [hi[0], 0.0, 0.0], [hi[0], hi[1], 0.0], [0.0, hi[1], 0.0]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    };
    let targets: Vec<u32> = (0..3).map(|k| city.object_on(5 + 17 * k)).collect();
    for level in [None, Some(0), Some(2), Some(4)] {
        let name = level.map_or(format!("mode off (level {OPEN_LEVEL})"), |l| format!("mode on, {}", level_name(l)));
        let mut w = World::new(city.seed);
        w.set_gap(level).unwrap();
        let started = Instant::now();
        for r in w.add_objects(objects.clone()) {
            r.unwrap();
        }
        let load = started.elapsed().as_secs_f64() * 1e3;
        assert!(w.unmeshed().is_empty(), "{name}: {:?}", w.unmeshed());
        assert_eq!(w.gapped().len() as u32, n + 1, "{name}: the ground and every box have a gap");
        let mesh = w.mesh();
        let wholes = posed(&w);
        let shells: Vec<Surface> = (0..wholes.len() as u32).map(|o| w.representation(o).clone()).collect();
        let open_edges: usize = shells.iter().map(|s| s.segments.iter().filter(|s| s.is_open()).count()).sum();
        let [vertices, steiner, tets] = sizes(mesh);
        println!("{name} | load {load:.0} ms, {} with a gap, {open_edges} open edges | vertices {vertices} (Steiner {steiner}) tets {tets} | digest {:016x}", w.gapped().len(), mesh.digest());
        let names = plane_names(mesh, &wholes);
        let mut cameras: Vec<(String, Camera)> = vec![("corner 0, the city".into(), Camera { eye: Eye::Vertex(0), frustum: Frustum::from_view([1.0, 1.0, 1.0], [0.0, 0.0, 1.0], PI / 4.0, 16.0 / 9.0).unwrap() })];
        for &b in &targets {
            let hull = Aabb::of(&wholes[b as usize].vertices);
            let centre = [0, 1, 2].map(|k| (hull.lo[k] + hull.hi[k]) as f64 / 2.0);
            let radius = norm(sub(f3(&hull.hi), f3(&hull.lo))) / 2.0;
            for eye in EYES {
                let look = sub(centre, f3(mesh.position(eye)));
                let frustum = Frustum::from_view(look, [0.0, 1.0, 0.0], 2.0 * (1.5 * radius / norm(look)).atan(), 1.0).unwrap();
                cameras.push((format!("corner {eye}, box {b}"), Camera { eye: Eye::Vertex(eye), frustum }));
            }
        }
        let (mut whole_agree, mut shell_agree) = ((0, 0), (0, 0));
        for (what, camera) in &cameras {
            let e = *mesh.position(camera.eye.vertex().unwrap());
            let ways = directions(&camera.frustum, SAMPLES, &mut Rng::new(mesh.seed ^ camera.eye.vertex().unwrap() as u64));
            let on_wholes: Vec<Ray> = {
                let caster = caster(&e, &wholes, &code);
                ways.iter().map(|d| caster.cast(d)).collect()
            };
            let on_shells: Vec<Ray> = {
                let caster = RayCaster::new(&e, &shells, w.placements());
                ways.iter().map(|d| caster.cast(d)).collect()
            };
            let mut view = PartView::new(mesh.seed);
            let mut best = f64::MAX;
            let mut stats = None;
            for _ in 0..3 {
                let started = Instant::now();
                stats = Some(view.view(mesh, camera).unwrap_or_else(|e| panic!("{name}, {what}: {e}")));
                best = best.min(started.elapsed().as_secs_f64() * 1e3);
            }
            let stats = stats.unwrap();
            let seen_mesh: Vec<Option<BTreeSet<u32>>> = ways.iter().map(|d| seen_in(&view, d)).collect();
            let seen_whole: Vec<Option<BTreeSet<u32>>> =
                seen_mesh.iter().map(|s| s.as_ref().map(|s| s.iter().flat_map(|g| names.get(g).cloned().unwrap_or_default()).collect())).collect();
            let whole = same_rate(&on_wholes, &seen_whole);
            let shell = same_rate(&on_shells, &seen_mesh);
            for (sum, x) in [(&mut whole_agree, whole), (&mut shell_agree, shell)] {
                *sum = (sum.0 + x.0, sum.1 + x.1);
            }
            assert_eq!((stats.unresolved, stats.conflicts), (0, 0), "{name}, {what}: unresolved components and label conflicts");
            assert_eq!(shell.0, shell.1, "{name}, {what}: the view and the ray casting on the surfaces in the mesh differ");
            println!(
                "{name} | {what} | {best:.1} ms, {} silhouettes, {} wedges, against the whole surfaces {}, the surfaces in the mesh {}",
                stats.flood.silhouettes,
                stats.wedges,
                percent(whole),
                percent(shell)
            );
        }
        println!("{name} | all cameras: against the whole surfaces {}, the surfaces in the mesh {}", percent(whole_agree), percent(shell_agree));
        let mut times = Vec::new();
        for &b in &targets {
            let started = Instant::now();
            w.set_poses(&[(b, Pose { q: [0.0, 0.0, 0.0, 1.0], t: [0.3, 0.2, 0.0] })]).unwrap();
            times.push(format!("{:.1}", started.elapsed().as_secs_f64() * 1e3));
            assert!(w.unmeshed().is_empty() && w.report().unwrap().path() == "local", "{name}: the step of box {b}");
        }
        println!("{name} | steps of boxes {targets:?}: {} ms", times.join(", "));
    }
}

#[test]
fn the_floor_of_an_apart_city_holds_nothing_until_a_box_crosses_it() {
    // K55 (docs/mimari/sehir-zemini.md): the apart city on a floor, the envelope (w = 0.1, wider than the floor's gap)
    // given before the objects, as the window loads a city. Nothing crosses the floor: no object is held, the boxes are
    // whole. The middle box steps as the measurement of scale steps it, sinks by less than the gap (still nothing),
    // then by 0.3 into the floor: it alone is held, with a shell against the floor, which comes first and stays whole;
    // back at rest it is whole again. After every change `check_mode`.
    let city = City::boxes(CityLayout::ApartFloor, 9, 3);
    let mut w = World::new(city.seed);
    w.set_mode(UpdateMode::Local);
    w.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    assert!(w.add_objects(city_scene(&city)).iter().all(Result::is_ok));
    let object = city.object_on(city.middle());
    let seen = |w: &World, shells: &[u32], what: &str| {
        assert_eq!(check_mode(w, what), shells, "{what}: the objects with a shell");
        assert!(w.unmeshed().is_empty(), "{what}: {:?}", w.unmeshed());
    };
    seen(&w, &[], "loaded");
    let turned = |k: u32, z: f64| Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.02 * k as f64, 0.0, z] };
    for (k, z, shells) in [(1, 0.0, &[][..]), (2, 0.0, &[]), (3, -0.5 * FLOOR_GAP, &[]), (4, -0.3, &[object]), (5, 0.0, &[])] {
        let what = format!("step {k} (z {z})");
        w.set_poses(&[(object, turned(k, z))]).unwrap();
        assert_eq!(w.report().unwrap().path(), "local", "{what}");
        seen(&w, shells, &what);
    }
}

#[test]
fn the_gap_mode_of_a_world() {
    // T6.19c (docs/mimari/yarik.md "14."; K62): a box turned into another one, in a local world with scene points.
    // With the mode off the two are intersected, as ever. Turned on, the later box is out of the arrangement and in
    // the mesh as a shell; steps take it out of the other box and back in; the level changes; a third box that
    // crosses both is added and gets a gap against both; the first box is removed and the second is whole again; the
    // mapping changes; the mode goes off and the world is the one that never had it. After every change `check_mode`.
    // The whole history gives the same mesh twice.
    use common::crossing::{STILL, cube};
    let history = || {
        let objects = vec![cube("a", [1.0; 3], STILL, [0.0; 3]), cube("b", [0.5; 3], ([1.0, -1.0, 0.3], 0.95), [1.62, 0.11, -0.07])];
        let mut w = World::new(common::SEED);
        w.set_mode(UpdateMode::Local);
        for r in w.add_objects(objects) {
            r.unwrap();
        }
        w.set_scene(scene_points(SceneKind::Random, 300, 0, common::SEED).unwrap()).unwrap();
        w.build(None).unwrap();
        assert!(w.gap().is_none() && w.gapped().is_empty() && !w.arrangement().curves.is_empty());
        let mut digests = vec![w.mesh().digest()];
        let mut seen = |w: &World, shells: &[u32], what: &str| {
            assert_eq!(check_mode(w, what), shells, "{what}: the objects with a shell");
            assert!(w.unmeshed().is_empty(), "{what}: {:?}", w.unmeshed());
            digests.push(w.mesh().digest());
        };
        w.set_gap(Some(2)).unwrap();
        seen(&w, &[1], "the mode on");
        assert!(w.arrangement().curves.is_empty(), "no curve is left");
        check_view(&w, 1, "the mode on");
        // Out of the other box and back into it: the box has a shell while the two cross.
        let mut states = Vec::new();
        for (k, x) in [0.1, 0.2, 0.5, 1.2, 0.6, 0.15, 0.0].into_iter().enumerate() {
            let what = format!("step {} (x {x})", k + 1);
            w.set_poses(&[(1, Pose { q: [0.0, 0.0, 0.0, 1.0], t: [x, 0.0, 0.0] })]).unwrap();
            let crossing = crosses(w.prepared()[1].surface.as_deref().unwrap(), w.prepared()[0].surface.as_deref().unwrap());
            seen(&w, if crossing { &[1] } else { &[] }, &what);
            assert_eq!(w.report().unwrap().unmeshed.len(), 0, "{what}");
            assert_eq!(w.report().unwrap().path(), "local", "{what}");
            states.push(crossing);
        }
        assert_eq!(states, [true, true, false, false, false, true, true], "the steps cross and part");
        // A step that is rejected changes nothing.
        assert_eq!(w.set_poses(&[(1, Pose { q: [0.0, 0.0, 0.0, 1.0], t: [100.0, 0.0, 0.0] })]).unwrap_err().rule, "cerceve-disi");
        seen(&w, &[1], "a rejected step");
        // The first box leaves the mesh at a step (its placement is made to fail): the second is still held, for the
        // first crosses it, and its shell has no wall to keep clear of. The next step brings the first box back and
        // the shell has its gap again.
        w.fail_next_step(0, true, true);
        w.set_poses(&[(0, Pose { q: [0.0, 0.0, 0.0, 1.0], t: [0.0, 0.01, 0.0] })]).unwrap();
        assert_eq!(w.unmeshed().iter().map(|u| u.object).collect::<Vec<u32>>(), [0], "the first box is out of the mesh");
        assert_eq!(check_mode(&w, "the first box out of the mesh"), [1]);
        assert!(w.representation(1).segments.iter().all(|s| !s.is_open()), "the shell is whole");
        w.set_poses(&[(0, Pose::REST)]).unwrap();
        seen(&w, &[1], "the first box back");
        assert!(w.representation(1).segments.iter().any(|s| s.is_open()), "the shell has its gap");
        for level in [0, 4] {
            w.set_gap(Some(level)).unwrap();
            seen(&w, &[1], &format!("level {level}"));
        }
        // A third box through the side of the first and into the second: it keeps clear of both.
        w.add_objects(vec![cube("c", [0.3; 3], STILL, [1.1, 0.0, 0.0])]).into_iter().for_each(|r| assert_eq!(r.unwrap(), 2));
        seen(&w, &[1, 2], "a third box");
        check_view(&w, 2, "a third box");
        w.set_poses(&[(2, Pose { q: [0.0, 0.0, 0.1, 1.0], t: [0.05, 0.02, 0.0] })]).unwrap();
        seen(&w, &[1, 2], "the third box moved");
        // Other scene points: the mesh is built anew and the shells go into it again.
        w.set_scene(scene_points(SceneKind::Random, 150, 0, common::SEED + 1).unwrap()).unwrap();
        w.build(None).unwrap();
        seen(&w, &[1, 2], "other scene points");
        // Without the first box nothing crosses the second: it is whole and a wall of the third.
        w.remove_object(0).unwrap();
        seen(&w, &[2], "the first box removed");
        w.set_frame([-4.0; 3], [4.0; 3]).unwrap();
        seen(&w, &[2], "another mapping");
        w.set_gap(None).unwrap();
        assert!(w.gapped().is_empty() && w.mesh().open_objects.is_empty() && w.unmeshed().is_empty());
        assert!(!w.arrangement().curves.is_empty(), "the two boxes are intersected again");
        let errors: Vec<String> = audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect();
        assert!(errors.is_empty(), "the mode off: {errors:#?}");
        common::compare::same_as_oracle(&w, "the mode off");
        digests.push(w.mesh().digest());
        digests
    };
    assert_eq!(history(), history(), "the same history gives the same meshes");
}

#[test]
fn the_gap_mode_places_the_pair_that_has_no_representation() {
    // T6.19c: the turned touching pair of B-6 has no representation on any grid and leaves a box out of the mesh
    // today. With the mode on the later box is placed with a gap and nothing is out of the mesh.
    let (_, axis, angle) = TURNS[2];
    let (_, objects) = touching_pairs().into_iter().find(|(name, _)| name == "edge to edge 1 [-1.0, 1.0, 0.0]").expect("the pair of B-6");
    let poses = turned_together(&objects, axis, angle);
    let mut w = World::new(common::SEED);
    for r in w.add_objects(objects) {
        r.unwrap();
    }
    w.set_poses(&poses).unwrap();
    assert_eq!(w.unmeshed().len(), 1, "today a box is out of the mesh");
    w.set_gap(Some(2)).unwrap();
    assert_eq!(check_mode(&w, "the pair of B-6"), [1]);
    assert!(w.unmeshed().is_empty(), "{:?}", w.unmeshed());
    // And reached by a step with the mode on.
    w.set_poses(&[(0, Pose::REST), (1, Pose::REST)]).unwrap();
    check_mode(&w, "the pair at rest");
    w.set_poses(&poses).unwrap();
    assert_eq!(check_mode(&w, "the pair of B-6, by a step"), [1]);
    assert!(w.unmeshed().is_empty(), "{:?}", w.unmeshed());
    // A world that rebuilds its mesh every step places the shell in each new mesh.
    let (_, objects) = touching_pairs().into_iter().find(|(name, _)| name == "edge to edge 1 [-1.0, 1.0, 0.0]").expect("the pair of B-6");
    let mut w = World::new(common::SEED);
    w.set_mode(UpdateMode::Rebuild);
    w.set_gap(Some(2)).unwrap();
    for r in w.add_objects(objects) {
        r.unwrap();
    }
    w.set_scene(scene_points(SceneKind::Random, 100, 0, common::SEED).unwrap()).unwrap();
    w.build(None).unwrap();
    check_mode(&w, "the pair at rest, rebuilt");
    w.set_poses(&poses).unwrap();
    assert_eq!(w.report().unwrap().path(), "rebuild");
    assert_eq!(check_mode(&w, "the pair of B-6, rebuilt"), [1]);
    assert!(w.unmeshed().is_empty(), "{:?}", w.unmeshed());
}

const MODE_FIXTURE: &str = include_str!("../../../tools/test/fixtures/yarik.txt");

/// The width of the envelope in the rows of tools/test/fixtures/yarik.txt (world units; K68).
const MODE_ENVELOPE: f64 = 1.0 / 32.0;

/// Every tenth step of a crossing sequence applied in turn to a local world with the gap mode on at level 2, or with
/// the envelope (`MODE_ENVELOPE`): after each, nothing is out of the mesh and no curve is left (and `check_mode`, if
/// asked). The rows of tools/test/fixtures/yarik.txt: the step, the mesh digest and the objects with a gap.
fn mode_run(kind: MotionKind, envelope: bool, check: bool) -> Vec<(usize, u64, Vec<u32>)> {
    let scene = motion_scene(kind, 100);
    let mut w = world_of(&scene, true);
    if envelope {
        w.set_gap_mode(Some(0), Some(GapEnvelope::new(MODE_ENVELOPE))).unwrap();
    } else {
        w.set_gap(Some(2)).unwrap();
    }
    (9..100)
        .step_by(10)
        .map(|k| {
            let what = format!("{} step {}", kind.name(), k + 1);
            w.set_poses(&scene.steps[k]).unwrap();
            if check {
                check_mode(&w, &what);
            }
            assert!(w.unmeshed().is_empty(), "{what}: {:?}", w.unmeshed());
            assert!(w.arrangement().curves.is_empty(), "{what}: a curve is left");
            (k + 1, w.mesh().digest(), w.gapped())
        })
        .collect()
}

#[test]
fn the_gap_mode_through_crossing_motions() {
    // T6.19c, T6.22b: the four crossing sequences (the wall crossing, the balls through, the cylinder through two
    // boxes, the box in a box) with the mode on, with the cells at level 2 and with the envelope (K68). Each is run
    // twice and gives the same meshes; the rows are those of tools/test/fixtures/yarik.txt, which
    // tools/test/yarik.test.js checks in Wasm (--nocapture prints them after a deliberate change).
    let mut mismatches = Vec::new();
    for (kind, envelope) in MotionKind::CROSSING.into_iter().flat_map(|k| [(k, false), (k, true)]) {
        let rows = mode_run(kind, envelope, true);
        assert_eq!(mode_run(kind, envelope, false), rows, "{}: the same sequence gives the same meshes", kind.name());
        assert!(rows.iter().any(|(_, _, held)| !held.is_empty()), "{}: no object ever had a gap", kind.name());
        for (step, digest, held) in rows {
            let objects = if held.is_empty() { "-".to_string() } else { held.iter().map(u32::to_string).collect::<Vec<_>>().join(",") };
            let row = format!("{}{} {step} {digest:016x} {objects}", kind as u32, if envelope { "e" } else { "" });
            println!("{row}");
            if !MODE_FIXTURE.lines().any(|line| line.trim() == row) {
                mismatches.push(row);
            }
        }
    }
    assert!(mismatches.is_empty(), "rows that are not in tools/test/fixtures/yarik.txt: {mismatches:#?}");
    assert_eq!(MODE_FIXTURE.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).count(), 80, "the fixture has a row per step checked");
}

/// The step of the measurements on a city's box (`the_gap_on_sample_cases`): a small turn and a small slide.
fn city_pose(k: u32) -> Pose {
    Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] }
}

#[test]
fn the_gap_mode_in_a_small_city() {
    // T6.19c: nine boxes sunk into a floor slab and into its tiles, loaded with the mode on. Every box crosses the
    // floor under it and has a shell; the floor is whole. Steps of three boxes stay on the first rung. In the city
    // whose boxes stand on the floor nothing crosses: no object has a gap and the mesh is that of the mode off.
    for layout in [CityLayout::Sunk, CityLayout::SunkTiles] {
        let city = City::boxes(layout, 9, 1);
        let mut w = World::new(city.seed);
        w.set_gap(Some(2)).unwrap();
        for r in w.add_objects(city_scene(&city)) {
            r.unwrap();
        }
        let boxes: Vec<u32> = (0..city.objects).map(|p| city.object_on(p)).collect();
        assert_eq!(check_mode(&w, layout.name()), boxes, "{}", layout.name());
        assert!(w.unmeshed().is_empty() && w.arrangement().curves.is_empty(), "{}", layout.name());
        for p in [0u32, 4, 8] {
            for k in 1..=2 {
                let what = format!("{} box-{p} step {k}", layout.name());
                w.set_poses(&[(city.object_on(p), city_pose(k))]).unwrap();
                assert_eq!(w.report().unwrap().path(), "local", "{what}");
                assert_eq!(check_mode(&w, &what), boxes, "{what}");
                assert!(w.unmeshed().is_empty(), "{what}: {:?}", w.unmeshed());
            }
        }
    }
    let city = City::boxes(CityLayout::GroundedTiles, 9, 1);
    let digest = |level: Option<u32>| {
        let mut w = World::new(city.seed);
        w.set_gap(level).unwrap();
        for r in w.add_objects(city_scene(&city)) {
            r.unwrap();
        }
        if level.is_some() {
            assert!(check_mode(&w, "grounded tiles").is_empty());
        }
        w.set_poses(&[(city.object_on(4), Pose { q: [0.0, 0.0, 0.0, 1.0], t: [0.3, 0.0, 0.0] })]).unwrap();
        (w.mesh().digest(), w.unmeshed().len())
    };
    assert_eq!(digest(Some(2)), digest(None), "nothing crosses: the mode changes nothing");
}

#[test]
fn the_envelope_in_a_small_city() {
    // T6.22a (docs/mimari/yarik-zarfi.md): the gap mode with the envelope boundary, an experiment of the world
    // (`World::set_gap_envelope`). Nine boxes sunk into a floor slab and into its tiles: every box has a shell clear of
    // the envelope of its walls (`check_mode`), with one triangulation per input triangle and per facet; steps stay on
    // the first rung. Back to the cells the shells are the cells' again.
    for layout in [CityLayout::Sunk, CityLayout::SunkTiles] {
        let city = City::boxes(layout, 9, 1);
        let mut w = World::new(city.seed);
        w.set_gap(Some(2)).unwrap();
        for r in w.add_objects(city_scene(&city)) {
            r.unwrap();
        }
        let boxes: Vec<u32> = (0..city.objects).map(|p| city.object_on(p)).collect();
        let edge = longest_edge(w.prepared()[boxes[0] as usize].surface.as_deref().unwrap());
        let width = |d: u32| (edge >> d) as f64 / w.map().unwrap().scale;
        for e in [GapEnvelope::new(width(4)), GapEnvelope { per_facet: false, ..GapEnvelope::new(width(3)) }] {
            let what = format!("{}, {e:?}", layout.name());
            w.set_gap_envelope(Some(e)).unwrap();
            assert_eq!(check_mode(&w, &what), boxes, "{what}");
            for p in [0u32, 4] {
                for k in 1..=2 {
                    let what = format!("{what}, box-{p} step {k}");
                    w.set_poses(&[(city.object_on(p), city_pose(k))]).unwrap();
                    assert_eq!(w.report().unwrap().path(), "local", "{what}");
                    assert_eq!(check_mode(&w, &what), boxes, "{what}");
                    assert!(w.unmeshed().is_empty(), "{what}: {:?}", w.unmeshed());
                }
            }
        }
        w.set_gap_envelope(None).unwrap();
        assert_eq!(check_mode(&w, layout.name()), boxes, "{}: the cells again", layout.name());
    }
}

/// The view from cube corner 0 that sees the whole city (as `the_open_walls_in_a_sunk_tiled_city` takes it): the best
/// of three times, the view's statistics, and its agreement with exact ray casting on the whole surfaces (K60) and on
/// the surfaces in the mesh (every direction counted agrees, K65).
fn city_view(w: &World, what: &str) -> String {
    let mesh = w.mesh();
    let wholes = posed(w);
    let shells: Vec<Surface> = (0..wholes.len() as u32).map(|o| w.representation(o).clone()).collect();
    let names = plane_names(mesh, &wholes);
    let camera = Camera { eye: Eye::Vertex(0), frustum: Frustum::from_view([1.0, 1.0, 1.0], [0.0, 0.0, 1.0], PI / 4.0, 16.0 / 9.0).unwrap() };
    let e = *mesh.position(camera.eye.vertex().unwrap());
    let ways = directions(&camera.frustum, SAMPLES, &mut Rng::new(mesh.seed ^ camera.eye.vertex().unwrap() as u64));
    let on_wholes: Vec<Ray> = {
        let caster = caster(&e, &wholes, &code);
        ways.iter().map(|d| caster.cast(d)).collect()
    };
    let on_shells: Vec<Ray> = {
        let caster = RayCaster::new(&e, &shells, w.placements());
        ways.iter().map(|d| caster.cast(d)).collect()
    };
    let mut view = PartView::new(mesh.seed);
    let (mut best, mut stats) = (f64::MAX, None);
    for _ in 0..3 {
        let started = Instant::now();
        stats = Some(view.view(mesh, &camera).unwrap_or_else(|e| panic!("{what}: {e}")));
        best = best.min(started.elapsed().as_secs_f64() * 1e3);
    }
    let stats = stats.unwrap();
    assert_eq!((stats.unresolved, stats.conflicts), (0, 0), "{what}: unresolved components and label conflicts");
    let seen_mesh: Vec<Option<BTreeSet<u32>>> = ways.iter().map(|d| seen_in(&view, d)).collect();
    let seen_whole: Vec<Option<BTreeSet<u32>>> = seen_mesh.iter().map(|s| s.as_ref().map(|s| s.iter().flat_map(|g| names.get(g).cloned().unwrap_or_default()).collect())).collect();
    let shell = same_rate(&on_shells, &seen_mesh);
    assert_eq!(shell.0, shell.1, "{what}: the view and the ray casting on the surfaces in the mesh differ");
    format!("view {best:.0} ms, {} silhouettes, {} wedges, against the whole surfaces {}, the surfaces in the mesh {}", stats.flood.silhouettes, stats.wedges, percent(same_rate(&on_wholes, &seen_whole)), percent(shell))
}

#[test]
#[ignore]
fn the_envelope_in_a_sunk_tiled_city() {
    // Release, a measurement (T6.22a; docs/mimari/yarik-zarfi.md "9."; ~2 min): the sunk tiled city of 200 boxes
    // loaded with the gap mode on, with the cells ((i) and (ii) at levels 2 and 4) and with the envelope (widths
    // edge / 2^d for d = 2, 4, 6, edge the longest triangle edge of the first box; at d = 4 also without chords and
    // per facet). A row each: the load, the shells (new vertices, open edges, area out), the mesh, the view that sees
    // the whole city; then the steps of the first 40 boxes (three each, as `the_gap_mode_in_a_sunk_tiled_city`), each
    // timed in the world and cut into its parts on a copy of the mesh before it: the box's shell taken out (removal),
    // the crossings looked at and the shell built (intersection), the shell's vertices inserted alone (insertion) and
    // the shell placed (insertion and recovery; recovery is the difference); the rest is the world's. At the end the
    // world is checked (`check_mode`) and the residuals counted.
    let n = 200u32;
    let city = City::boxes(CityLayout::SunkTiles, n, 1);
    let (edge, scale) = {
        let mut w = World::new(city.seed);
        for r in w.add_objects(city_scene(&city)) {
            r.unwrap();
        }
        (longest_edge(w.prepared()[city.object_on(0) as usize].surface.as_deref().unwrap()), w.map().unwrap().scale)
    };
    let e4 = Envelope { per_facet: false, ..Envelope::new(edge >> 4) };
    let mut cases = vec![Boundary::Cells(0), Boundary::Cells(2), Boundary::Cells(4)];
    cases.extend([2, 4, 6].map(|d| envelope_at(edge, d)));
    cases.extend([Envelope { chords: false, ..e4 }, Envelope { per_facet: true, ..e4 }].map(|e| Boundary::Envelope(e, 4)));
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    for boundary in cases {
        let name = boundary.name();
        let mut w = World::new(city.seed);
        w.set_gap(Some(if let Boundary::Cells(l) = boundary { l } else { 2 })).unwrap();
        if let Boundary::Envelope(e, _) = boundary {
            w.set_gap_envelope(Some(GapEnvelope { width: e.width as f64 / scale, chords: e.chords, per_facet: e.per_facet })).unwrap();
        }
        let started = Instant::now();
        let refused = w.add_objects(city_scene(&city)).into_iter().filter(|r| r.is_err()).count();
        let load = ms(started);
        let wholes = posed(&w);
        let area_of = |s: &Surface| (0..s.triangles.len()).map(|t| area(&corners(s, t))).sum::<f64>();
        let (mut added, mut open, mut out, mut all) = (0usize, 0usize, 0.0f64, 0.0f64);
        for &o in &w.gapped() {
            let shell = w.representation(o);
            added += shell.source.iter().filter(|&&x| x == u32::MAX).count();
            open += shell.segments.iter().filter(|s| s.is_open()).count();
            out += area_of(&wholes[o as usize]) - area_of(shell);
            all += area_of(&wholes[o as usize]);
        }
        let [vertices, steiner, tets] = sizes(w.mesh());
        println!(
            "{name} | load {load:.0} ms, {refused} refused, {} out of the mesh, {} with a gap | {added} new vertices, {open} open edges, area out {:.2}% | vertices {vertices} (Steiner {steiner}) tets {tets} | {}",
            w.unmeshed().len(),
            w.gapped().len(),
            100.0 * out / all.max(1.0),
            city_view(&w, &name)
        );
        // The steps, each cut into its parts.
        let mut parts = [0.0f64; 6];
        let (mut steps, mut worst, mut removed, mut inserted, mut steiner_added, mut residual) = (0u32, 0.0f64, 0u32, 0usize, 0i64, 0usize);
        let (mut old, mut outside) = (0usize, 0usize);
        let mut paths: BTreeMap<String, u32> = BTreeMap::new();
        for p in 0..40u32 {
            let object = city.object_on(p);
            if w.is_removed(object) || w.unmeshed().iter().any(|u| u.object == object) || !w.gapped().contains(&object) {
                continue;
            }
            for k in 1..=3u32 {
                let pose = city_pose(k);
                // On a copy of the mesh: the shell out, the new one built and placed.
                let mut copy = w.mesh().clone();
                let placement = &w.placements()[object as usize];
                let t = Instant::now();
                let done = tetra::unplace::unplace(&mut copy, &mut Remover::new(w.seed()), &[(object, &placement.facets, &placement.vertices)], &|_| false).unwrap();
                parts[0] += ms(t);
                copy.open_objects.remove(&object);
                removed += done.by_fill + done.by_flips + done.by_cone;
                residual += done.residuals.len();
                let posed_now = w.posed_surfaces(&[(object, pose)]).unwrap();
                let sx = &*posed_now[object as usize];
                let bx = Aabb::of(&sx.vertices);
                let shells = w.gapped();
                let walls: Vec<u32> = (0..posed_now.len() as u32)
                    .filter(|&o| o != object && !w.is_removed(o) && (!shells.contains(&o) || o < object) && !posed_now[o as usize].triangles.is_empty() && Aabb::of(&posed_now[o as usize].vertices).meets(&bx))
                    .collect();
                let wall_surfaces: Vec<&Surface> = walls.iter().map(|&o| &*posed_now[o as usize]).collect();
                let t = Instant::now();
                let crossing = walls.iter().filter(|&&o| o < object).filter(|&&o| crosses(sx, &posed_now[o as usize])).count();
                parts[5] += ms(t);
                let shell = boundary.build(sx, &wall_surfaces);
                parts[1] += ms(t);
                // Delayed removal would keep the old shell's vertices outside the new shell's box (T6.22a, K64).
                let new_box = Aabb::of(&shell.surface.vertices);
                let at = |v: VertexId| w.mesh().position(v);
                old += placement.vertices.len();
                outside += placement.vertices.iter().filter(|&&v| (0..3).any(|k| at(v)[k] < new_box.lo[k] || at(v)[k] > new_box.hi[k])).count();
                assert!(crossing > 0 && !shell.surface.triangles.is_empty(), "{name}: box-{p} step {k}");
                let near = walls.iter().find_map(|&o| w.placements()[o as usize].vertices.first().copied()).and_then(|v| u32::try_from(copy.vertices[v as usize].raw_tet()).ok());
                let mut alone = copy.clone();
                let mut ins = Inserter::new(w.seed());
                ins.set_near(near);
                let t = Instant::now();
                for q in &shell.surface.vertices {
                    let _ = ins.insert_point(&mut alone, *q, None, VertexKind::Input.flags(), -1, -1);
                }
                parts[2] += ms(t);
                let before = sizes(&copy);
                copy.open_objects.insert(object);
                let mut ins = Inserter::new(w.seed());
                ins.set_near(near);
                let (mut lifter, mut stall) = (Lifter::new(w.seed()), None);
                let t = Instant::now();
                tetra::recover::place_open(&mut copy, &mut ins, object, &shell.surface, &mut lifter, &mut stall).unwrap_or_else(|e| panic!("{name}: box-{p} step {k}: {e}"));
                parts[3] += ms(t);
                inserted += shell.surface.vertices.len();
                steiner_added += sizes(&copy)[1] - before[1];
                // The step in the world.
                let t = Instant::now();
                w.set_poses(&[(object, pose)]).unwrap();
                let step = ms(t);
                parts[4] += step;
                worst = worst.max(step);
                steps += 1;
                *paths.entry(w.report().unwrap().path().to_string()).or_default() += 1;
                assert!(w.unmeshed().is_empty(), "{name}: box-{p} step {k}: {:?}", w.unmeshed());
            }
        }
        let each = |x: f64| x / steps.max(1) as f64;
        let rest = parts[4] - parts[0] - parts[1] - parts[3];
        let [vertices, steiner, tets] = sizes(w.mesh());
        println!(
            "{name} | {steps} steps {paths:?} | step {:.2} ms (worst {worst:.1}): removal {:.2}, intersection {:.2} (crossings {:.2}), insertion {:.2}, recovery {:.2}, rest {:.2} | per step {:.1} vertices removed, {:.1} placed, {:.2} Steiner, {:.2} residuals | old shell vertices outside the new shell's box {outside} of {old} | after: vertices {vertices} (Steiner {steiner}) tets {tets}, {} residuals in the list",
            each(parts[4]),
            each(parts[0]),
            each(parts[1]),
            each(parts[5]),
            each(parts[2]),
            each(parts[3] - parts[2]),
            each(rest),
            removed as f64 / steps.max(1) as f64,
            inserted as f64 / steps.max(1) as f64,
            steiner_added as f64 / steps.max(1) as f64,
            residual as f64 / steps.max(1) as f64,
            w.residuals().len()
        );
        check_mode(&w, &name);
    }
}

#[test]
#[ignore]
fn the_gap_mode_in_a_sunk_tiled_city() {
    // Release, a measurement (T6.19c; ~1 min): the sunk tiled city of 200 boxes loaded and stepped with the mode off,
    // and on at the whole-triangle boundary and at level 2. A row each: the load, the mesh, and the steps of the
    // first 40 boxes (three each, as `the_gap_on_sample_cases` steps them) by path, with the objects they leave out
    // of the mesh. With the mode on the world is checked at the end (`check_mode`).
    let n = 200u32;
    let city = City::boxes(CityLayout::SunkTiles, n, 1);
    // The order by size (K62 names the smaller object; docs/mimari/yarik.md "2.", the diagonal of the rest box),
    // counted on the surfaces alone: the parcels whose box is larger than its tile, where the tile would take the
    // gap, and what the gap would leave of such a tile. A tile touches the tiles around it, and a contact is not
    // kept apart from a crossing: the walls are the box and those tiles.
    {
        let mut w = World::new(city.seed);
        for r in w.add_objects(city_scene(&city)) {
            r.unwrap();
        }
        let wholes = posed(&w);
        let boxes: Vec<Aabb> = wholes.iter().map(|s| Aabb::of(&s.vertices)).collect();
        let diagonal = |b: &Aabb| (0..3).map(|k| ((b.hi[k] - b.lo[k]) as f64).powi(2)).sum::<f64>();
        let (mut larger, mut kept, mut removed) = (0, [usize::MAX, 0], [f64::MAX, 0.0f64]);
        for p in 0..n {
            let (tile, tower) = (p as usize, city.object_on(p) as usize);
            if diagonal(&boxes[tower]) <= diagonal(&boxes[tile]) {
                continue;
            }
            larger += 1;
            let walls: Vec<&Surface> = (0..wholes.len()).filter(|&o| o != tile && !wholes[o].triangles.is_empty() && boxes[o].meets(&boxes[tile])).map(|o| &wholes[o]).collect();
            let whole = gap(&wholes[tile], &walls, &Boundary::Cells(0));
            kept = [kept[0].min(whole.surface.triangles.len()), kept[1].max(whole.surface.triangles.len())];
            let cells = gap(&wholes[tile], &walls, &Boundary::Cells(2));
            let share = 100.0 * cells.removed / cells.whole;
            removed = [removed[0].min(share), removed[1].max(share)];
        }
        println!(
            "the order by size: in {larger} of {n} parcels the box is larger than its tile and the tile would take the gap; of such a tile (i) keeps {}..{} of 12 triangles, (ii) level 2 takes {:.0}..{:.0}% of its area",
            kept[0], kept[1], removed[0], removed[1]
        );
    }
    for level in [None, Some(0), Some(2)] {
        let name = level.map_or("mode off".to_string(), |l| format!("mode on, {}", level_name(l)));
        let mut w = World::new(city.seed);
        w.set_gap(level).unwrap();
        let started = Instant::now();
        let refused = w.add_objects(city_scene(&city)).into_iter().filter(|r| r.is_err()).count();
        let load = started.elapsed().as_secs_f64() * 1e3;
        let size = sizes(w.mesh());
        println!(
            "{name} | load {load:.0} ms, {refused} refused, {} out of the mesh, {} with a gap | vertices {} (Steiner {}) tets {} | curves {}",
            w.unmeshed().len(),
            w.gapped().len(),
            size[0],
            size[1],
            size[2],
            w.arrangement().curves.len()
        );
        let mut paths: BTreeMap<String, (u32, f64)> = BTreeMap::new();
        let (mut left, mut worst) = (0, 0.0f64);
        for p in 0..40u32 {
            let object = city.object_on(p);
            if w.is_removed(object) || w.unmeshed().iter().any(|u| u.object == object) {
                continue;
            }
            for k in 1..=3u32 {
                let started = Instant::now();
                w.set_poses(&[(object, city_pose(k))]).unwrap();
                let ms = started.elapsed().as_secs_f64() * 1e3;
                let entry = paths.entry(w.report().unwrap().path().to_string()).or_default();
                (entry.0, entry.1) = (entry.0 + 1, entry.1 + ms);
                worst = worst.max(ms);
                if !w.unmeshed().is_empty() {
                    left += 1;
                    // As the measurement of the stalls does: the object left out is removed and the next box is taken.
                    for o in w.unmeshed().iter().map(|u| u.object).collect::<Vec<_>>() {
                        w.remove_object(o).unwrap();
                    }
                    break;
                }
            }
        }
        let size = sizes(w.mesh());
        let steps: Vec<String> = paths.iter().map(|(path, (count, ms))| format!("{path}: {count} steps, {:.1} ms each", ms / *count as f64)).collect();
        println!("{name} | steps: {} | worst {worst:.1} ms | steps that left an object out: {left} | vertices {} (Steiner {}) tets {}", steps.join("; "), size[0], size[1], size[2]);
        if level.is_some() {
            check_mode(&w, &name);
        }
    }
}

/// The mesh facets named by the facets of the whole surfaces they lie in (`code`), by plane: for each owner, the
/// facet of its whole surface in the facet's plane, facing the owner's way.
fn plane_names(mesh: &Mesh, wholes: &[Surface]) -> BTreeMap<u32, Vec<u32>> {
    let mut out = BTreeMap::new();
    for (g, facet) in mesh.facets.iter().enumerate().filter(|(_, f)| f.marked) {
        let codes = facet
            .owners
            .iter()
            .filter_map(|&(o, same)| {
                let (n, c) = if same { (facet.normal, facet.offset) } else { (facet.normal.map(|x| -x), -facet.offset) };
                wholes[o as usize].facets.iter().position(|w| w.normal == n && w.offset == c).map(|f| code(o, f as u32))
            })
            .collect();
        out.insert(g as u32, codes);
    }
    out
}

/// How often what a view sees is what the rays hit: (agreeing, counted), boundaries left out.
fn same_rate(truth: &[Ray], seen: &[Option<BTreeSet<u32>>]) -> (u32, u32) {
    let mut out = (0, 0);
    for (hit, seen) in truth.iter().zip(seen) {
        let Some(seen) = seen else { continue };
        let same = match *hit {
            Ray::Boundary => continue,
            Ray::Nothing => seen.is_empty(),
            Ray::Hit(c) => seen.len() == 1 && seen.contains(&c),
        };
        out.0 += same as u32;
        out.1 += 1;
    }
    out
}

fn percent((agree, counted): (u32, u32)) -> String {
    format!("{:.2}%", 100.0 * agree as f64 / counted.max(1) as f64)
}

/// The exact answer for the open segment ab against triangles, where it is decided without the walk's edge and vertex
/// cases: Some(false) if it crosses the open inside of a triangle (its ends strictly on two sides of the plane, the
/// triangle's edges strictly on one side of it), Some(true) if it meets no closed triangle but at its ends, None if it
/// touches an edge or a corner, or lies in a triangle's plane and its box meets the triangle's.
fn segment_oracle(a: &Point, b: &Point, tris: &[Tri]) -> Option<bool> {
    let lo = [0, 1, 2].map(|k| a[k].min(b[k]));
    let hi = [0, 1, 2].map(|k| a[k].max(b[k]));
    let mut decided = true;
    for t in tris {
        if (0..3).any(|k| t.iter().all(|p| p[k] < lo[k]) || t.iter().all(|p| p[k] > hi[k])) {
            continue;
        }
        let (sa, sb) = (orient3d(&t[0], &t[1], &t[2], a), orient3d(&t[0], &t[1], &t[2], b));
        if sa * sb > 0 || (sa == 0) != (sb == 0) {
            continue;
        }
        if sa == 0 {
            decided = false;
            continue;
        }
        let s = [0, 1, 2].map(|k| orient3d(a, b, &t[k], &t[(k + 1) % 3]));
        if s.iter().all(|&x| x > 0) || s.iter().all(|&x| x < 0) {
            return Some(false);
        }
        if !(s.contains(&1) && s.contains(&-1)) {
            decided = false;
        }
    }
    decided.then_some(true)
}

#[test]
#[ignore]
fn the_open_walls_in_a_sunk_tiled_city() {
    // Release, a measurement (T6.21a, T6.21b; docs/mimari/acik-yuzeyler.md "5.", "8."; ~4 min): the sunk tiled city
    // of 200 boxes loaded with the gap mode off, and on at (i) and at levels 2 and 4 of (ii). For each: the camera at
    // cube corner 0 that sees the whole city, and the cameras at cube corners 7 and 4 and at the top vertex of six
    // boxes, each against exact ray casting on the whole surfaces (K60) and on the surfaces in the mesh (the shells:
    // every direction counted agrees, K65); the view's time and sizes. Then pairs of vertices near the boxes with a
    // shell: the pair query agrees with the exact answer on the surfaces in the mesh, where the segment meets no edge
    // or corner of them.
    let n = 200u32;
    let city = City::boxes(CityLayout::SunkTiles, n, 1);
    let targets: Vec<u32> = (0..6).map(|k| city.object_on(7 + 31 * k)).collect();
    for level in [None, Some(0), Some(2), Some(4)] {
        let name = level.map_or("mode off".to_string(), |l| format!("mode on, {}", level_name(l)));
        let mut w = World::new(city.seed);
        w.set_gap(level).unwrap();
        for r in w.add_objects(city_scene(&city)) {
            r.unwrap();
        }
        let mesh = w.mesh();
        let wholes = posed(&w);
        let shells: Vec<Surface> = (0..wholes.len() as u32).map(|o| w.representation(o).clone()).collect();
        let open_edges: usize = w.gapped().iter().map(|&o| shells[o as usize].segments.iter().filter(|s| s.is_open()).count()).sum();
        let [vertices, steiner, tets] = sizes(mesh);
        println!("{name} | {} with a gap, {open_edges} open edges | vertices {vertices} (Steiner {steiner}) tets {tets}", w.gapped().len());
        let names = plane_names(mesh, &wholes);
        let mut cameras: Vec<(String, Camera, u32)> =
            vec![("corner 0, the city".into(), Camera { eye: Eye::Vertex(0), frustum: Frustum::from_view([1.0, 1.0, 1.0], [0.0, 0.0, 1.0], PI / 4.0, 16.0 / 9.0).unwrap() }, u32::MAX)];
        for &b in &targets {
            let hull = Aabb::of(&wholes[b as usize].vertices);
            let centre = [0, 1, 2].map(|k| (hull.lo[k] + hull.hi[k]) as f64 / 2.0);
            let radius = norm(sub(f3(&hull.hi), f3(&hull.lo))) / 2.0;
            for eye in EYES {
                let look = sub(centre, f3(mesh.position(eye)));
                let frustum = Frustum::from_view(look, [0.0, 1.0, 0.0], 2.0 * (1.5 * radius / norm(look)).atan(), 1.0).unwrap();
                cameras.push((format!("corner {eye}, box {b}"), Camera { eye: Eye::Vertex(eye), frustum }, b));
            }
            // An eye on the box's surface: its highest vertex in the mesh, looking at its centre (K26: a surface eye
            // sees both sides; with a gap, through it).
            let top = w.placements()[b as usize].vertices.iter().copied().filter(|&v| !mesh.is_deep(v)).max_by_key(|&v| (mesh.position(v)[2], v));
            if let Some(eye) = top {
                let look = sub(centre, f3(mesh.position(eye)));
                let frustum = Frustum::from_view(look, [0.0, 1.0, 0.0], PI / 2.0, 1.0).unwrap();
                cameras.push((format!("vertex {eye} of box {b}"), Camera { eye: Eye::Vertex(eye), frustum }, b));
            }
        }
        let (mut whole_agree, mut shell_agree) = ((0, 0), (0, 0));
        for (what, camera, _) in &cameras {
            let e = *mesh.position(camera.eye.vertex().unwrap());
            let ways = directions(&camera.frustum, SAMPLES, &mut Rng::new(mesh.seed ^ camera.eye.vertex().unwrap() as u64));
            let on_wholes: Vec<Ray> = {
                let caster = caster(&e, &wholes, &code);
                ways.iter().map(|d| caster.cast(d)).collect()
            };
            let on_shells: Vec<Ray> = {
                let caster = RayCaster::new(&e, &shells, w.placements());
                ways.iter().map(|d| caster.cast(d)).collect()
            };
            let mut view = PartView::new(mesh.seed);
            let mut best = f64::MAX;
            let mut stats = None;
            for _ in 0..3 {
                let started = Instant::now();
                stats = Some(view.view(mesh, camera).unwrap_or_else(|e| panic!("{name}, {what}: {e}")));
                best = best.min(started.elapsed().as_secs_f64() * 1e3);
            }
            let stats = stats.unwrap();
            let seen_mesh: Vec<Option<BTreeSet<u32>>> = ways.iter().map(|d| seen_in(&view, d)).collect();
            let seen_whole: Vec<Option<BTreeSet<u32>>> =
                seen_mesh.iter().map(|s| s.as_ref().map(|s| s.iter().flat_map(|g| names.get(g).cloned().unwrap_or_default()).collect())).collect();
            let whole = same_rate(&on_wholes, &seen_whole);
            let shell = same_rate(&on_shells, &seen_mesh);
            let add = |sum: &mut (u32, u32), x: (u32, u32)| *sum = (sum.0 + x.0, sum.1 + x.1);
            add(&mut whole_agree, whole);
            add(&mut shell_agree, shell);
            let mut cells = format!(
                " | {best:.1} ms, {} silhouettes, {} wedges, {} candidates, {} witnesses, {} unresolved, {} conflicts, against the whole surfaces {}, the surfaces in the mesh {}",
                stats.flood.silhouettes,
                stats.wedges,
                stats.flood.candidates,
                stats.witnesses,
                stats.unresolved,
                stats.conflicts,
                percent(whole),
                percent(shell)
            );
            assert_eq!((stats.unresolved, stats.conflicts), (0, 0), "{name}, {what}: unresolved components and label conflicts");
            assert_eq!(shell.0, shell.1, "{name}, {what}: the view and the ray casting on the surfaces in the mesh differ");
            if camera.eye == Eye::Vertex(0) {
                // The city view's phases, as the view profile cuts them (docs/mimari/gorus-hizi.md "1."): each cut's time once.
                let cuts: Vec<String> = ViewPhase::ALL
                    .iter()
                    .map(|&phase| {
                        let started = Instant::now();
                        view.view_until(mesh, camera, phase).unwrap();
                        format!("{} {:.0}", phase.name(), started.elapsed().as_secs_f64() * 1e3)
                    })
                    .collect();
                cells += &format!(
                    " (cut after each phase, ms: {}; beams {}, pruned {}, blind wedges {}, examined {}, sections {})",
                    cuts.join(", "),
                    stats.beams,
                    stats.pruned,
                    stats.blind_wedges,
                    stats.examined,
                    stats.sections
                );
            }
            println!("{name} | {what}{cells}");
        }
        println!("{name} | all cameras: against the whole surfaces {}, the surfaces in the mesh {}", percent(whole_agree), percent(shell_agree));

        // Pairs near the boxes with a shell.
        if level.is_none() {
            continue;
        }
        let tris: Vec<Tri> = shells.iter().flat_map(|s| s.triangles.iter().map(|t| t.map(|v| s.vertices[v as usize]))).collect();
        let usable: Vec<VertexId> = (0..mesh.vertices.len() as VertexId).filter(|&v| !mesh.is_deep(v) && mesh.position(v)[0] >= 0).collect();
        let mut rng = Rng::new(city.seed);
        let mut decided = 0;
        let mut undecided = 0;
        let mut pairs = 0;
        let mut vis = Visibility::new(mesh.seed);
        for &b in w.gapped().iter().step_by(4) {
            let hull = Aabb::of(&wholes[b as usize].vertices);
            let size = (0..3).map(|k| hull.hi[k] - hull.lo[k]).max().unwrap();
            let near: Vec<VertexId> = usable.iter().copied().filter(|&v| (0..3).all(|k| mesh.position(v)[k] >= hull.lo[k] - size && mesh.position(v)[k] <= hull.hi[k] + size)).collect();
            for _ in 0..200 {
                let (a, c) = (near[rng.range(0, near.len() as i64 - 1) as usize], near[rng.range(0, near.len() as i64 - 1) as usize]);
                if a == c {
                    continue;
                }
                pairs += 1;
                let Some(truth) = segment_oracle(mesh.position(a), mesh.position(c), &tris) else {
                    undecided += 1;
                    continue;
                };
                let sight = vis.visible(mesh, a, c).unwrap();
                assert_eq!(sight.visible(), truth, "{name}: the pair {a} -> {c}: {sight:?}");
                decided += 1;
            }
        }
        println!("{name} | {pairs} pairs near the boxes with a shell, {undecided} not decided by the exact answer; the {decided} decided agree with it");
    }
}

/// The cells of the midpoint lattice at a level on the given triangles (T6.18b): each cell's corners.
fn lattice(roots: &[Tri], level: u32) -> Vec<Tri> {
    let mut cells = roots.to_vec();
    for _ in 0..level {
        cells = cells
            .iter()
            .flat_map(|c| {
                let m = [0, 1, 2].map(|k| midpoint(&c[k], &c[(k + 1) % 3]));
                [[c[0], m[0], m[2]], [m[0], c[1], m[1]], [m[2], m[1], c[2]], m]
            })
            .collect();
    }
    cells
}

/// The cells an object's surface meets: those met by a triangle off their plane (the cells its curve passes through,
/// or the boundary of its footprint), and those met only by triangles in their plane (under its footprint).
fn met(cells: &[Tri], boxes: &[Aabb], object: &Surface) -> [BTreeSet<u32>; 2] {
    let hull = Aabb::of(&object.vertices);
    let triangles: Vec<Tri> = (0..object.triangles.len()).map(|t| corners(object, t)).collect();
    let around: Vec<Aabb> = triangles.iter().map(|t| Aabb::of(t)).collect();
    let mut out = [BTreeSet::new(), BTreeSet::new()];
    for (i, c) in cells.iter().enumerate() {
        if !boxes[i].meets(&hull) {
            continue;
        }
        let mut off_plane = None;
        for (u, ub) in triangles.iter().zip(&around) {
            if boxes[i].meets(ub) && touch(c, u) {
                let off = u.iter().any(|p| orient3d(&c[0], &c[1], &c[2], p) != 0);
                off_plane = Some(off_plane == Some(true) || off);
                if off {
                    break;
                }
            }
        }
        match off_plane {
            Some(true) => out[0].insert(i as u32),
            Some(false) => out[1].insert(i as u32),
            None => false,
        };
    }
    out
}

/// The corners of a set of cells, and the edges and corners of its border (the edges in one cell of the set).
fn border(cells: &[Tri], set: &BTreeSet<u32>) -> [usize; 3] {
    let mut uses: BTreeMap<[Point; 2], u32> = BTreeMap::new();
    let mut all: BTreeSet<Point> = BTreeSet::new();
    for &i in set {
        let c = &cells[i as usize];
        all.extend(c);
        for k in 0..3 {
            let (a, b) = (c[k], c[(k + 1) % 3]);
            *uses.entry([a.min(b), a.max(b)]).or_default() += 1;
        }
    }
    let rim: Vec<[Point; 2]> = uses.into_iter().filter(|&(_, n)| n == 1).map(|(e, _)| e).collect();
    let on_rim: BTreeSet<Point> = rim.iter().flatten().copied().collect();
    [all.len(), rim.len(), on_rim.len()]
}

#[test]
#[ignore]
fn the_lattice_cells_of_a_floor_step() {
    // Release, a count (T6.18b; docs/mimari/koruma-kenarlari.md "8."; ~10 s): the cities of `floor_step_measurement`
    // (scale.rs) with the floor in one piece. The triangles of the floor that the boxes meet (its top) carry the
    // midpoint lattice at levels 3 to 8. A cell is crossed by a box if a triangle of the box off the cell's plane
    // meets it (the curve of a sunk box, the boundary of the footprint of a grounded one); it is covered if only a
    // triangle in its plane does. A box opens the cells it crosses and their ring (the cells sharing a corner with
    // them). The middle box takes the ten steps of the scale measurement; nothing is placed, the posed surfaces are
    // read. A row per city and level: the cell's legs in world units; the cells; those crossed by any box at rest and
    // the most boxes crossing one cell; for the middle box over its steps the cells crossed, covered and open, the
    // cells opened and closed by a step, the steps that leave the open set as it was, the corners of the open cells
    // and the edges and corners of their border, and the other boxes that cross a cell it has open.
    println!("city | level | cell legs | cells | crossed at rest (share) | most boxes in a cell | the middle box: crossed | covered | open | opened, closed a step | steps with the same open set | corners; border edges, corners | other boxes in its open cells (most)");
    for (layout, n) in [(CityLayout::Grounded, 50u32), (CityLayout::Grounded, 200), (CityLayout::Sunk, 50), (CityLayout::Sunk, 200)] {
        let city = City::boxes(layout, n, 1);
        let mut w = World::new(city.seed);
        let refused = w.add_objects(city_scene(&city)).into_iter().filter(|r| r.is_err()).count();
        assert_eq!(refused, 0, "{city:?}");
        assert_eq!(w.objects()[0].name, "floor");
        let object = (0..w.objects().len() as u32).rev().find(|&o| w.objects()[o as usize].name.ends_with(&format!("-{}", city.middle()))).unwrap();
        let at_rest = posed(&w);
        let floor = &at_rest[0];
        let others: Vec<&Surface> = at_rest[1..].iter().collect();
        let walls = Walls::of(&others);
        let roots: Vec<Tri> = (0..floor.triangles.len()).map(|t| corners(floor, t)).filter(|c| walls.meet(c)).collect();
        // The surface of the middle box at rest and at each of its ten steps.
        let mut poses: Vec<Surface> = vec![at_rest[object as usize].clone()];
        for k in 1..=10u32 {
            let pose = Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] };
            poses.push(w.posed_surfaces(&[(object, pose)]).unwrap()[object as usize].as_ref().clone());
        }
        let unit = w.map().unwrap().scale;
        for level in 3..=8u32 {
            let cells = lattice(&roots, level);
            let boxes: Vec<Aabb> = cells.iter().map(|c| Aabb::of(c)).collect();
            let mut at: BTreeMap<Point, Vec<u32>> = BTreeMap::new();
            for (i, c) in cells.iter().enumerate() {
                c.iter().for_each(|p| at.entry(*p).or_default().push(i as u32));
            }
            let ring = |set: &BTreeSet<u32>| -> BTreeSet<u32> { set.iter().flat_map(|&i| cells[i as usize].iter().flat_map(|p| at[p].iter().copied())).collect() };
            // The boxes crossing each cell at rest.
            let mut crossing: Vec<Vec<u32>> = vec![Vec::new(); cells.len()];
            for o in 1..at_rest.len() as u32 {
                for i in &met(&cells, &boxes, &at_rest[o as usize])[0] {
                    crossing[*i as usize].push(o);
                }
            }
            let crossed = crossing.iter().filter(|c| !c.is_empty()).count();
            let most = crossing.iter().map(Vec::len).max().unwrap_or(0);
            let sets: Vec<[BTreeSet<u32>; 2]> = poses.iter().map(|s| met(&cells, &boxes, s)).collect();
            let open: Vec<BTreeSet<u32>> = sets.iter().map(|s| ring(&s[0])).collect();
            let steps = (poses.len() - 1) as f64;
            let mean = |f: &dyn Fn(usize) -> usize| (1..poses.len()).map(f).sum::<usize>() as f64 / steps;
            let same = (1..poses.len()).filter(|&k| open[k] == open[k - 1]).count();
            let shape: Vec<[usize; 3]> = open.iter().map(|o| border(&cells, o)).collect();
            let neighbours: Vec<usize> = open.iter().map(|o| o.iter().flat_map(|&i| crossing[i as usize].iter().copied()).filter(|&b| b != object).collect::<BTreeSet<u32>>().len()).collect();
            let legs = [0, 1].map(|k| norm(sub(f3(&cells[0][k]), f3(&cells[0][k + 1]))) / unit);
            println!(
                "{} {n} | {level} | {:.2} x {:.2} | {} | {crossed} ({:.2}%) | {most} | {:.1} | {:.1} | {:.1} | {:.1}, {:.1} | {same} of 10 | {:.1}; {:.1}, {:.1} | {:.1} ({})",
                layout.name(),
                legs[0].min(legs[1]),
                legs[0].max(legs[1]),
                cells.len(),
                100.0 * crossed as f64 / cells.len() as f64,
                mean(&|k| sets[k][0].len()),
                mean(&|k| sets[k][1].len()),
                mean(&|k| open[k].len()),
                mean(&|k| open[k].difference(&open[k - 1]).count()),
                mean(&|k| open[k - 1].difference(&open[k]).count()),
                mean(&|k| shape[k][0]),
                mean(&|k| shape[k][1]),
                mean(&|k| shape[k][2]),
                mean(&|k| neighbours[k]),
                neighbours[1..].iter().max().unwrap()
            );
        }
    }
}

/// A box from lo to hi (world units) as input.
fn box_input(name: &str, lo: [f64; 3], hi: [f64; 3]) -> tetra::surface::ObjectInput {
    let positions = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] })).collect();
    let quads = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
    let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
    tetra::surface::ObjectInput { name: name.into(), positions, triangles }
}

/// The triangles of each shell.
fn shell_sizes(w: &World, boxes: &[u32]) -> Vec<usize> {
    boxes.iter().map(|&b| w.representation(b).triangles.len()).collect()
}

#[test]
fn solid_walls_in_a_small_city() {
    // T6.23c2 (K72): nine boxes sunk into the tiles of a floor, the envelope narrow (w = edge / 64): each shell has a
    // part above its tile and one inside it. With the tiles around box 0 solid, its inner part goes and the others
    // keep theirs (an unmarked wall is hollow, K26); hollow again, the shells are as before. With every tile and the
    // floor solid, steps stay on the first rung and the views from the cube corners agree with exact ray casting on
    // the surfaces in the mesh.
    let city = City::boxes(CityLayout::SunkTiles, 9, 1);
    let mut w = World::new(city.seed);
    w.set_gap(Some(2)).unwrap();
    for r in w.add_objects(city_scene(&city)) {
        r.unwrap();
    }
    let boxes: Vec<u32> = (0..city.objects).map(|p| city.object_on(p)).collect();
    let edge = longest_edge(w.prepared()[boxes[0] as usize].surface.as_deref().unwrap());
    w.set_gap_envelope(Some(GapEnvelope::new((edge >> 6) as f64 / w.map().unwrap().scale))).unwrap();
    assert_eq!(check_mode(&w, "hollow"), boxes);
    let hollow = shell_sizes(&w, &boxes);
    let walls: Vec<u32> = (0..w.objects().len() as u32).filter(|o| !boxes.contains(o)).collect();
    let bounds = |o: u32| Aabb::of(&w.prepared()[o as usize].surface.as_deref().unwrap().vertices);
    let around: Vec<u32> = walls.iter().copied().filter(|&o| bounds(o).meets(&bounds(boxes[0]))).collect();
    let far: Vec<usize> = (0..boxes.len()).filter(|&k| around.iter().all(|&o| !bounds(o).meets(&bounds(boxes[k])))).collect();
    assert!(!around.is_empty() && !far.is_empty());
    // One by one: each call builds again the shells beside its object.
    for &o in &around {
        w.set_solid(&[o], true).unwrap();
    }
    assert!(w.is_solid(around[0]) && !w.is_solid(boxes[0]));
    assert_eq!(check_mode(&w, "the tiles around box 0 solid"), boxes);
    let some = shell_sizes(&w, &boxes);
    assert!(some[0] > 0 && some[0] < hollow[0], "{some:?} {hollow:?}");
    assert!(far.iter().all(|&k| some[k] == hollow[k]), "the shells away from the solid tiles keep their inner parts");
    w.set_solid(&around, false).unwrap();
    assert_eq!(shell_sizes(&w, &boxes), hollow);
    // In one call: each shell is built again once.
    w.set_solid(&walls, true).unwrap();
    assert_eq!(w.solid(), walls);
    assert_eq!(check_mode(&w, "every tile solid"), boxes);
    let solid = shell_sizes(&w, &boxes);
    assert!(solid.iter().zip(&hollow).all(|(s, h)| s < h), "{solid:?} {hollow:?}");
    for p in [0u32, 4] {
        for k in 1..=2 {
            let what = format!("solid, box-{p} step {k}");
            w.set_poses(&[(city.object_on(p), city_pose(k))]).unwrap();
            assert_eq!(w.report().unwrap().path(), "local", "{what}");
            assert_eq!(check_mode(&w, &what), boxes, "{what}");
            assert!(w.unmeshed().is_empty(), "{what}: {:?}", w.unmeshed());
        }
    }
    let seen = check_views(&w, boxes[4], "solid");
    assert!(seen[1], "the shell of box 4 is seen from above");
    assert!(w.set_solid(&[boxes[0], 99], true).is_err() && !w.is_solid(boxes[0]));
}

#[test]
fn a_shell_inside_a_solid_wall_is_empty() {
    // T6.23c2: a box through the top of a wall by less than the envelope's width keeps only its part inside the wall.
    // With the wall solid nothing is left: the box is placed with a gap and has nothing in the mesh, and is not out of
    // it. Moved up, its part above the top is its shell; hollow again, the part inside comes back.
    let mut w = World::new(5);
    w.set_gap_mode(Some(2), Some(GapEnvelope::new(0.05))).unwrap();
    for r in w.add_objects(vec![box_input("wall", [-2.0; 3], [2.0; 3]), box_input("box", [-1.0, -1.0, 0.0], [1.0, 1.0, 2.01])]) {
        r.unwrap();
    }
    assert_eq!(check_mode(&w, "hollow"), [1]);
    let hollow = w.representation(1).triangles.len();
    assert!(hollow > 0);
    w.set_solid(&[0], true).unwrap();
    assert_eq!(check_mode(&w, "solid"), [1]);
    assert!(w.representation(1).triangles.is_empty() && w.unmeshed().is_empty() && w.mesh().open_objects.is_empty());
    let errors: Vec<String> = audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    w.set_poses(&[(1, Pose { q: [0.0, 0.0, 0.0, 1.0], t: [0.0, 0.0, 0.5] })]).unwrap();
    assert_eq!(check_mode(&w, "solid, moved up"), [1]);
    assert!(!w.representation(1).triangles.is_empty() && w.unmeshed().is_empty());
    w.set_poses(&[(1, Pose { q: [0.0, 0.0, 0.0, 1.0], t: [0.0; 3] })]).unwrap();
    assert!(w.representation(1).triangles.is_empty());
    w.set_solid(&[0], false).unwrap();
    assert_eq!(check_mode(&w, "hollow again"), [1]);
    assert_eq!(w.representation(1).triangles.len(), hollow);
    w.remove_object(0).unwrap();
    assert!(!w.is_solid(0) && w.gapped().is_empty());
}

/// A box from lo to hi (world units) turned by `turn` radians about the vertical through its centre, as input.
fn turned_box(name: &str, lo: [f64; 3], hi: [f64; 3], turn: f64) -> tetra::surface::ObjectInput {
    let mut o = box_input(name, lo, hi);
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let (cs, sn) = (turn.cos(), turn.sin());
    for p in o.positions.iter_mut() {
        let (x, y) = (p[0] - c[0], p[1] - c[1]);
        (p[0], p[1]) = (c[0] + cs * x - sn * y, c[1] + sn * x + cs * y);
    }
    o
}

/// Steps of a crowded city: eight turned boxes sunk into a floor, each box's bounding box meeting its diagonal
/// neighbours' (their surfaces apart); the first four step twice. The mesh digests, the shells each step took out, the
/// box it moved and whether that box's shell moved in place (T1.27 of this repository).
fn crowded_run() -> Vec<(u64, Vec<u32>, u32, bool)> {
    let (spacing, a) = (3.2f64, 1.5f64);
    let mut objects = vec![box_input("floor", [-spacing, -spacing, -1.0], [5.0 * spacing, 5.0 * spacing, 0.0])];
    for i in 0..4 {
        for j in 0..4 {
            if (i + j) % 2 == 0 {
                let c = [(i as f64 + 0.5) * spacing, (j as f64 + 0.5) * spacing];
                objects.push(turned_box(&format!("box-{i}-{j}"), [c[0] - a, c[1] - a, -0.5], [c[0] + a, c[1] + a, 3.0 + (i + j) as f64 * 0.25], PI / 4.0));
            }
        }
    }
    let mut w = World::new(7);
    w.set_gap_mode(Some(2), Some(GapEnvelope::new(0.2))).unwrap();
    for r in w.add_objects(objects) {
        r.unwrap();
    }
    let boxes: Vec<u32> = (1..=8).collect();
    assert_eq!(check_mode(&w, "crowded"), boxes);
    let mut rows = Vec::new();
    for o in 1..=4u32 {
        for k in 1..=2 {
            let what = format!("crowded, box {o} step {k}");
            let moved = w.in_place_counts().moved;
            w.set_poses(&[(o, city_pose(k))]).unwrap();
            assert_eq!(w.report().unwrap().path(), "local", "{what}");
            assert_eq!(check_mode(&w, &what), boxes, "{what}");
            rows.push((w.mesh().digest(), w.gap_lifted().to_vec(), o, w.in_place_counts().moved > moved));
        }
    }
    rows
}

#[test]
fn a_shell_that_does_not_change_stays_in_place() {
    // T6.23d (docs/mimari/yarik-zarfi.md "14.4"): a step takes out the shell of the box it moves, or moves it in place
    // (T1.27 of this repository); the shells beside it, whose boxes meet the moved box's, stay where their shells after
    // the step are those in the mesh. Every shell is still the gap of its surface (`check_mode`), and the same steps give
    // the same meshes.
    let rows = crowded_run();
    assert!(rows.iter().all(|(_, lifted, o, in_place)| lifted.contains(o) != *in_place), "the moved box's shell goes or moves in place: {rows:?}");
    assert!(rows.iter().any(|(_, lifted, o, _)| lifted.iter().all(|x| x == o)), "the shells beside it stay: {rows:?}");
    assert_eq!(crowded_run(), rows);
}

#[test]
fn an_object_takes_its_own_width() {
    // T6.23e (docs/mimari/yarik-zarfi.md "14.7"): in a small city with the envelope, box 0 takes a narrower width of
    // its own. Only its shell is built again and it keeps that close to its walls (`check_mode`); a step keeps the
    // width; back to the mode's width at rest, the shell is the one before. With the mode off the call waits.
    let city = City::boxes(CityLayout::SunkTiles, 9, 1);
    let mut w = World::new(city.seed);
    for r in w.add_objects(city_scene(&city)) {
        r.unwrap();
    }
    let boxes: Vec<u32> = (0..city.objects).map(|p| city.object_on(p)).collect();
    let digest = w.mesh().digest();
    w.set_gap_width(boxes[0], Some(0.05)).unwrap();
    assert_eq!((w.mesh().digest(), w.gap_width(boxes[0])), (digest, Some(0.05)), "with the mode off nothing changes");
    w.set_gap_width(boxes[0], None).unwrap();
    let edge = longest_edge(w.prepared()[boxes[0] as usize].surface.as_deref().unwrap());
    let width = (edge >> 4) as f64 / w.map().unwrap().scale;
    w.set_gap_mode(Some(2), Some(GapEnvelope::new(width))).unwrap();
    assert_eq!(check_mode(&w, "the mode's width"), boxes);
    let before: Vec<Surface> = boxes.iter().map(|&b| w.representation(b).clone()).collect();
    w.set_gap_width(boxes[0], Some(width / 4.0)).unwrap();
    assert_eq!(w.gap_lifted(), [boxes[0]]);
    assert_eq!(check_mode(&w, "box 0 narrower"), boxes);
    assert!(*w.representation(boxes[0]) != before[0]);
    assert!(boxes[1..].iter().zip(&before[1..]).all(|(&b, s)| w.representation(b) == s), "the other shells stay");
    w.set_poses(&[(boxes[0], city_pose(1))]).unwrap();
    assert_eq!(check_mode(&w, "box 0 narrower, a step"), boxes);
    w.set_poses(&[(boxes[0], Pose::REST)]).unwrap();
    w.set_gap_width(boxes[0], None).unwrap();
    assert_eq!(check_mode(&w, "the mode's width again"), boxes);
    assert_eq!(*w.representation(boxes[0]), before[0]);
    assert!(w.set_gap_width(boxes[0], Some(f64::NAN)).is_err() && w.set_gap_width(999, Some(1.0)).is_err());
    assert_eq!(w.gap_width(boxes[0]), None);
}
