//! Segment walk against an exact brute-force oracle (T2.1; docs/test-ve-dogrulama.md "Yürüyüş").
//!
//! The oracle knows nothing of the walk: for every tet it writes the closed segment as x(t) = a + t (b - a), t in
//! [0, 1], takes the four face functions g_j(t) (positive inside, linear in t, exact i128 values at t = 0 and t = 1)
//! and computes exactly, with rational bounds compared in 256 bits, the parameter piece that lies in each open element
//! of the tet: the interior (all g_j > 0), a face (its g_j = 0, the others > 0), an edge, a vertex. The walk must give
//! exactly the elements met, in parameter order, with `along` set for the pieces of positive length.
//!
//! `cargo test` walks 10^4 vertex pairs and 10^4 point pairs in a random mesh and in a grid mesh (with every event
//! kind of the degenerate cases counted) and 3,000 of each in a mesh after a flip storm; `cargo test --release --
//! --ignored` walks 10^4 of each in larger meshes.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use tetra::grid::{Point, Q, S};
use tetra::mesh::{FACE_VERTICES, Mesh, VertexId};
use tetra::ops::{Inserter, brio_order};
use tetra::predicates::{I256, dot_sign, orient3d_det};
use tetra::rng::Rng;
use tetra::scenes::{SceneKind, scene_points};
use tetra::walk::{Endpoint, Visit, WalkEnd, WalkEvent, Walker};

/// t = num / den with den > 0.
#[derive(Clone, Copy, Debug)]
struct Param {
    num: i128,
    den: i128,
}

impl Param {
    fn new(num: i128, den: i128) -> Self {
        if den < 0 { Self { num: -num, den: -den } } else { Self { num, den } }
    }

    /// Exact comparison; the f64 quotients decide only when they are far apart (each is within 2^-50 relative of the
    /// true value), otherwise the 256-bit cross products do.
    fn cmp(&self, other: &Param) -> Ordering {
        let (x, y) = (self.num as f64 / self.den as f64, other.num as f64 / other.den as f64);
        if (x - y).abs() > 1e-12 * x.abs().max(y.abs()).max(1.0) {
            return if x < y { Ordering::Less } else { Ordering::Greater };
        }
        (I256::mul_i128(self.num, other.den) - I256::mul_i128(other.num, self.den)).signum().cmp(&0)
    }
}

/// A bound of a parameter piece; `open` excludes the value.
#[derive(Clone, Copy, Debug)]
struct Bound {
    at: Param,
    open: bool,
}

impl Bound {
    fn same(&self, other: &Bound) -> bool {
        self.at.cmp(&other.at) == Ordering::Equal && self.open == other.open
    }
}

/// The part of [0, 1] whose points lie in one open element.
#[derive(Clone, Copy, Debug)]
struct Piece {
    lo: Bound,
    hi: Bound,
}

impl Piece {
    fn is_point(&self) -> bool {
        self.lo.at.cmp(&self.hi.at) == Ordering::Equal
    }
}

fn raise(lo: &mut Bound, b: Bound) {
    match b.at.cmp(&lo.at) {
        Ordering::Greater => *lo = b,
        Ordering::Equal => lo.open |= b.open,
        Ordering::Less => {}
    }
}

fn lower(hi: &mut Bound, b: Bound) {
    match b.at.cmp(&hi.at) {
        Ordering::Less => *hi = b,
        Ordering::Equal => hi.open |= b.open,
        Ordering::Greater => {}
    }
}

/// The piece of the segment in the open element of a tet whose face planes are the set bits of `zero`; `g[j]` holds
/// g_j(0) and g_j(1).
fn piece(g: &[(i128, i128); 4], zero: u8) -> Option<Piece> {
    // Signs first: the segment must reach the element's planes and enter the other sides.
    for (j, &(g0, g1)) in g.iter().enumerate() {
        let empty = if zero >> j & 1 == 1 { g0.signum() * g1.signum() > 0 } else { g0 <= 0 && g1 <= 0 };
        if empty {
            return None;
        }
    }
    let mut lo = Bound { at: Param::new(0, 1), open: false };
    let mut hi = Bound { at: Param::new(1, 1), open: false };
    for (j, &(g0, g1)) in g.iter().enumerate() {
        if zero >> j & 1 == 1 {
            // g_j(t) = 0.
            if g0 == 0 && g1 == 0 {
                continue;
            }
            if g0 == g1 {
                return None;
            }
            let at = Param::new(g0, g0 - g1);
            raise(&mut lo, Bound { at, open: false });
            lower(&mut hi, Bound { at, open: false });
        } else {
            // g_j(t) > 0.
            match (g0 > 0, g1 > 0) {
                (true, true) => {}
                (false, false) => return None,
                (true, false) => lower(&mut hi, Bound { at: Param::new(g0, g0 - g1), open: true }),
                (false, true) => raise(&mut lo, Bound { at: Param::new(g0, g0 - g1), open: true }),
            }
        }
    }
    match lo.at.cmp(&hi.at) {
        Ordering::Less => Some(Piece { lo, hi }),
        Ordering::Equal if !lo.open && !hi.open => Some(Piece { lo, hi }),
        _ => None,
    }
}

/// Culling only (f64 slab test on the box grown by a margin): false when the segment clearly misses the box, so no
/// element the exact test would find is dropped.
fn may_meet_box(pa: &Point, pb: &Point, lo: &Point, hi: &Point) -> bool {
    let margin = 1.0 + 1e-9 * S as f64;
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for k in 0..3 {
        let (a, d) = (pa[k] as f64, (pb[k] - pa[k]) as f64);
        let (l, h) = (lo[k] as f64 - margin, hi[k] as f64 + margin);
        if d == 0.0 {
            if a < l || a > h {
                return false;
            }
            continue;
        }
        let (u, v) = ((l - a) / d, (h - a) / d);
        t0 = t0.max(u.min(v));
        t1 = t1.min(u.max(v));
        if t0 > t1 + 1e-9 {
            return false;
        }
    }
    true
}

/// Culling only: `meets_closed` in f64 with an absolute slack far above the f64 error of the face functions (each
/// term is below S^3 = 2^120, the error below 2^-48 S^3), so it is false only when the exact test is false.
fn may_meet_tet(pa: &Point, pb: &Point, p: &[Point; 4]) -> bool {
    let slack = 1e-12 * (S as f64).powi(3);
    let g = |f: &[usize; 3], x: &Point| {
        let d = |q: &Point| [0, 1, 2].map(|k| (q[k] - x[k]) as f64);
        let (u, v, w) = (d(&p[f[0]]), d(&p[f[1]]), d(&p[f[2]]));
        // -orient3d(f0, f1, f2, x) = det(f0 - x, f1 - x, f2 - x).
        u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0]) + u[2] * (v[0] * w[1] - v[1] * w[0])
    };
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for f in &FACE_VERTICES {
        let (g0, g1) = (g(f, pa), g(f, pb));
        match (g0 >= -slack, g1 >= -slack) {
            (true, true) => {}
            (false, false) => return false,
            // The crossing of -slack bounds the parameter where g >= -slack; beyond it the exact g is negative.
            (true, false) => hi = hi.min((g0 + slack) / (g0 - g1)),
            (false, true) => lo = lo.max((g0 + slack) / (g0 - g1)),
        }
    }
    lo <= hi + 1e-9
}

/// True if the closed segment meets the closed tet: some t in [0, 1] has every g_j(t) >= 0.
fn meets_closed(g: &[(i128, i128); 4]) -> bool {
    let mut lo = Param::new(0, 1);
    let mut hi = Param::new(1, 1);
    for &(g0, g1) in g {
        match (g0 >= 0, g1 >= 0) {
            (true, true) => {}
            (false, false) => return false,
            (true, false) => {
                let at = Param::new(g0, g0 - g1);
                if at.cmp(&hi) == Ordering::Less {
                    hi = at;
                }
            }
            (false, true) => {
                let at = Param::new(g0, g0 - g1);
                if at.cmp(&lo) == Ordering::Greater {
                    lo = at;
                }
            }
        }
    }
    lo.cmp(&hi) != Ordering::Greater
}

/// An element by its sorted vertices (one: vertex, two: edge, three: face, four: tet), unused slots u32::MAX.
type Key = [VertexId; 4];

fn key(vertices: &[VertexId]) -> Key {
    let mut k = [VertexId::MAX; 4];
    k[..vertices.len()].copy_from_slice(vertices);
    k.sort_unstable();
    k
}

/// The active tets with their corner positions and bounding boxes, collected once per mesh.
struct Tets {
    vertices: Vec<[VertexId; 4]>,
    corners: Vec<[Point; 4]>,
    boxes: Vec<(Point, Point)>,
}

impl Tets {
    fn of(mesh: &Mesh) -> Self {
        let mut tets = Tets { vertices: Vec::new(), corners: Vec::new(), boxes: Vec::new() };
        for t in mesh.active_tets() {
            let v = mesh.tet(t).vertices();
            let p = v.map(|x| *mesh.position(x));
            let lo = [0, 1, 2].map(|k| p.iter().map(|q| q[k]).min().unwrap());
            let hi = [0, 1, 2].map(|k| p.iter().map(|q| q[k]).max().unwrap());
            tets.vertices.push(v);
            tets.corners.push(p);
            tets.boxes.push((lo, hi));
        }
        tets
    }

    /// Every element whose interior meets the closed segment, with its piece, in parameter order.
    fn oracle(&self, pa: &Point, pb: &Point) -> Vec<(Key, Piece)> {
        let lo = [0, 1, 2].map(|k| pa[k].min(pb[k]));
        let hi = [0, 1, 2].map(|k| pa[k].max(pb[k]));
        let mut found: BTreeMap<Key, Piece> = BTreeMap::new();
        for (t, (blo, bhi)) in self.boxes.iter().enumerate() {
            if bhi[0] < lo[0] || blo[0] > hi[0] || bhi[1] < lo[1] || blo[1] > hi[1] || bhi[2] < lo[2] || blo[2] > hi[2] {
                continue;
            }
            let p = &self.corners[t];
            if !may_meet_box(pa, pb, blo, bhi) || !may_meet_tet(pa, pb, p) {
                continue;
            }
            let g = [0, 1, 2, 3].map(|j| {
                let f = FACE_VERTICES[j].map(|k| p[k]);
                (-orient3d_det(&f[0], &f[1], &f[2], pa), -orient3d_det(&f[0], &f[1], &f[2], pb))
            });
            if !meets_closed(&g) {
                continue;
            }
            // Zero sets 0..=14: up to three face planes (15 would be all four).
            for zero in 0u8..15 {
                let Some(pc) = piece(&g, zero) else { continue };
                let mut k = self.vertices[t];
                for (i, v) in k.iter_mut().enumerate() {
                    if zero >> i & 1 == 1 {
                        *v = VertexId::MAX;
                    }
                }
                k.sort_unstable();
                match found.get(&k) {
                    Some(old) => assert!(old.lo.same(&pc.lo) && old.hi.same(&pc.hi), "element {k:?}: pieces differ between tets"),
                    None => {
                        found.insert(k, pc);
                    }
                }
            }
        }
        let mut cells: Vec<(Key, Piece)> = found.into_iter().collect();
        cells.sort_by(|x, y| x.1.lo.at.cmp(&y.1.lo.at).then(x.1.lo.open.cmp(&y.1.lo.open)));
        cells
    }
}

/// Event counts of the degenerate cases (the walk's ends excluded for vertices).
#[derive(Debug, Default)]
struct Counts {
    walks: u64,
    events: u64,
    max_events: u64,
    tets: u64,
    face_cross: u64,
    face_along: u64,
    edge_cross: u64,
    edge_along: u64,
    vertex_pass: u64,
}

/// Walks a -> b and compares with the oracle.
fn check(mesh: &Mesh, tets: &Tets, walker: &mut Walker, a: Endpoint, b: Endpoint, counts: &mut Counts) {
    let position = |e: Endpoint| match e {
        Endpoint::Vertex(v) => *mesh.position(v),
        Endpoint::Point(p) => p,
    };
    let (pa, pb) = (position(a), position(b));
    let mut events = Vec::new();
    let result = walker
        .walk_segment(mesh, a, b, |e| {
            events.push(*e);
            Visit::Continue
        })
        .unwrap_or_else(|e| panic!("walk {a:?} -> {b:?}: {e}"));
    assert_eq!(result.end, WalkEnd::Reached);
    assert_eq!(result.events as usize, events.len());

    let expected = tets.oracle(&pa, &pb);
    let walked: Vec<(Key, bool)> = events
        .iter()
        .map(|e| match *e {
            WalkEvent::Tet { tet } => (key(&mesh.tet(tet).vertices()), true),
            WalkEvent::Face { tet, face, along, .. } => (key(&mesh.tet(tet).face(face)), along),
            WalkEvent::Edge { edge, along, .. } => (key(&edge), along),
            WalkEvent::Vertex { v, .. } => (key(&[v]), false),
        })
        .collect();
    let oracle: Vec<(Key, bool)> = expected.iter().map(|(k, pc)| (*k, !pc.is_point())).collect();
    assert_eq!(walked, oracle, "walk {a:?} -> {b:?} ({pa:?} -> {pb:?})");

    let n = events.len();
    for (k, e) in events.iter().enumerate() {
        // The event's tet holds the element; marks and edge directions agree with the mesh and the segment.
        match *e {
            WalkEvent::Tet { .. } => counts.tets += 1,
            WalkEvent::Face { tet, face, mark, along } => {
                assert_eq!(mark, mesh.tet(tet).mark(face));
                if along { counts.face_along += 1 } else { counts.face_cross += 1 }
            }
            WalkEvent::Edge { tet, edge, along } => {
                assert!(edge.iter().all(|&v| mesh.tet(tet).index_of(v).is_some()));
                if along {
                    assert_eq!(dot_sign(&pa, &pb, mesh.position(edge[0]), mesh.position(edge[1])), 1, "edge {edge:?} runs backwards");
                    counts.edge_along += 1;
                } else {
                    counts.edge_cross += 1;
                }
            }
            WalkEvent::Vertex { tet, v } => {
                assert!(mesh.tet(tet).index_of(v).is_some());
                if k > 0 && k + 1 < n {
                    counts.vertex_pass += 1;
                }
            }
        }
    }
    counts.walks += 1;
    counts.events += n as u64;
    counts.max_events = counts.max_events.max(n as u64);
}

fn build(kind: SceneKind, n: u32, seed: u64) -> Mesh {
    let points = brio_order(&scene_points(kind, n, 0, seed).unwrap(), seed);
    let mut mesh = Mesh::new_cube(seed);
    mesh.check_level = 0;
    Inserter::new(seed).insert_points(&mut mesh, &points, 0).unwrap();
    mesh
}

fn vertex_pairs(mesh: &Mesh, tets: &Tets, rng: &mut Rng, pairs: u32) -> Counts {
    let mut walker = Walker::new(mesh.seed);
    let mut counts = Counts::default();
    let n = mesh.vertices.len() as u64;
    for _ in 0..pairs {
        let a = rng.below(n) as VertexId;
        let mut b = rng.below(n) as VertexId;
        if b == a {
            b = (b + 1) % n as VertexId;
        }
        check(mesh, tets, &mut walker, Endpoint::Vertex(a), Endpoint::Vertex(b), &mut counts);
    }
    counts
}

fn point_pairs(mesh: &Mesh, tets: &Tets, rng: &mut Rng, pairs: u32, coordinate: &dyn Fn(&mut Rng) -> i64) -> Counts {
    let mut walker = Walker::new(mesh.seed);
    let mut counts = Counts::default();
    for _ in 0..pairs {
        let a = [0; 3].map(|_| coordinate(rng));
        let mut b = [0; 3].map(|_| coordinate(rng));
        if b == a {
            b[0] = if a[0] > 0 { a[0] - 1 } else { 1 };
        }
        check(mesh, tets, &mut walker, Endpoint::Point(a), Endpoint::Point(b), &mut counts);
    }
    counts
}

/// A random mesh: generic vertex pairs and points anywhere in the closed cube (a few on its sides).
fn random_mesh_walks(points: u32, pairs: u32, seed: u64) {
    let mesh = build(SceneKind::Random, points, seed);
    let tets = Tets::of(&mesh);
    let mut rng = Rng::new(seed + 100);
    let vertices = vertex_pairs(&mesh, &tets, &mut rng, pairs);
    let coordinate = |rng: &mut Rng| match rng.below(20) {
        0 => 0,
        1 => S,
        _ => rng.range(0, S),
    };
    let generic = point_pairs(&mesh, &tets, &mut rng, pairs, &coordinate);
    println!("random mesh, {} tets: vertex pairs {vertices:?}\npoint pairs {generic:?}", mesh.tet_count());
    assert!(vertices.max_events < mesh.tet_count() as u64 && generic.max_events < mesh.tet_count() as u64);
}

/// A k^3 grid mesh: vertex pairs and points on the half-step lattice of the grid (and the cube's sides) pass along
/// edges and faces, through vertices and across edges.
fn grid_mesh_walks(k: u32, pairs: u32, seed: u64) {
    let mesh = build(SceneKind::Grid, k, seed);
    let tets = Tets::of(&mesh);
    let mut rng = Rng::new(seed + 200);
    let vertices = vertex_pairs(&mesh, &tets, &mut rng, pairs);
    // The grid scene: S/4 + i * step, i in 0..k (rust/tetra/src/scenes.rs).
    let step = (S / 2) / (k as i64 - 1) / Q * Q;
    let half = step / 2;
    let coordinate = move |rng: &mut Rng| match rng.below(12) {
        0 => 0,
        1 => S,
        _ => (S / 4 + half * rng.range(-2, 2 * k as i64)).clamp(0, S),
    };
    let lattice = point_pairs(&mesh, &tets, &mut rng, pairs, &coordinate);
    println!("grid mesh {k}^3, {} tets: vertex pairs {vertices:?}\npoint pairs {lattice:?}", mesh.tet_count());
    for (what, c) in [("vertex pairs", &vertices), ("point pairs", &lattice)] {
        assert!(c.vertex_pass > 0 && c.edge_along > 0 && c.edge_cross > 0 && c.face_along > 0 && c.face_cross > 0, "{what}: {c:?}");
        assert!(c.max_events < mesh.tet_count() as u64, "{what}: {c:?}");
    }
}

#[test]
fn ten_thousand_pairs_in_a_random_mesh() {
    random_mesh_walks(300, 10_000, 21);
}

#[test]
fn ten_thousand_pairs_in_a_grid_mesh() {
    grid_mesh_walks(6, 10_000, 22);
}

/// The walk needs a valid tetrahedralization, not a Delaunay one: a random mesh after a flip storm.
#[test]
fn pairs_in_a_flipped_mesh() {
    let mut mesh = build(SceneKind::Random, 200, 23);
    let done = tetra::scenes::random_flips(&mut mesh, &mut Rng::new(23), 3_000).unwrap();
    assert_eq!(done, 3_000);
    let tets = Tets::of(&mesh);
    let mut rng = Rng::new(123);
    let vertices = vertex_pairs(&mesh, &tets, &mut rng, 3_000);
    let points = point_pairs(&mesh, &tets, &mut rng, 3_000, &|rng: &mut Rng| rng.range(0, S));
    println!("flipped mesh, {} tets: vertex pairs {vertices:?}
point pairs {points:?}", mesh.tet_count());
}

#[test]
fn the_walk_is_deterministic() {
    let mesh = build(SceneKind::Random, 200, 5);
    let run = |seed: u64| {
        let mut walker = Walker::new(seed);
        let mut all = Vec::new();
        for (a, b) in [(Endpoint::Vertex(3), Endpoint::Vertex(150)), (Endpoint::Point([S / 3, S / 5, S / 7]), Endpoint::Vertex(9))] {
            walker
                .walk_segment(&mesh, a, b, |e| {
                    all.push(*e);
                    Visit::Continue
                })
                .unwrap();
        }
        all
    };
    let first = run(1);
    assert_eq!(first, run(1));
    // The locate stream only chooses the start tet among those holding a point; the elements are the same.
    assert_eq!(first.len(), run(2).len());
}

#[test]
#[ignore = "long: cargo test --release -- --ignored"]
fn ten_thousand_pairs_in_large_meshes_in_release() {
    random_mesh_walks(5_000, 10_000, 31);
    grid_mesh_walks(12, 10_000, 32);
}
