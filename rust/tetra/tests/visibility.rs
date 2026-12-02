//! Vertex-to-vertex visibility (T4.1a, T4.3a; docs/mimari/gorunurluk.md "5. Doğrulama", K26). The oracle does not know
//! the mesh: for convex objects it clips the segment against the facet planes exactly (fractions compared in 256 bits).
//! Every scene also checks symmetry, and two meshes of the same scene (another seed, another insertion order) must
//! agree on every pair of positions they share. Hand-built degenerate cases at a box and at a concave step cover
//! grazing, going along faces and edges from outside and inside, crossing at edges and vertices, sight through an
//! object's inside and between the insides of two objects. Crossing and nested objects (T5.2c1) are checked against the
//! oracle on their representations (`common::sight`).

mod common;

use std::collections::BTreeMap;
use std::time::Instant;

use common::crossing::overlap_worlds;
use common::oracle::{Convex, oracle, pairs};
use common::sight::SurfaceSight;
use common::{SEED, grid, random_points, scene, step};
use tetra::grid::Point;
use tetra::mesh::{Mesh, VertexId, VertexKind};
use tetra::rng::Rng;
use tetra::scenes::{ObjectKind, object_scene};
use tetra::surface::{ObjectInput, Surface};
use tetra::visibility::{Blocker, FromStats, Visibility};
use tetra::walk::{Endpoint, Visit, WalkEvent, edge_ring, vertex_star, walk_segment};

/// The kind of a walk event: "tet", "face", "edge" or "vertex".
fn event_kind(e: &WalkEvent) -> &'static str {
    match e {
        WalkEvent::Tet { .. } => "tet",
        WalkEvent::Face { .. } => "face",
        WalkEvent::Edge { .. } => "edge",
        WalkEvent::Vertex { .. } => "vertex",
    }
}

#[test]
fn convex_scenes_agree_with_the_oracle() {
    let scenes = [
        (ObjectKind::Box, 0),
        (ObjectKind::Icosphere, 0),
        (ObjectKind::NearPair, 5),
        (ObjectKind::RandomConvex, 0),
        (ObjectKind::Slab, 0),
        (ObjectKind::Needle, 0),
        (ObjectKind::CylinderCentredCap, 0),
    ];
    for (kind, param) in scenes {
        let objects = object_scene(kind, param, SEED);
        let (mesh, surfaces, placements) = scene(&objects, &random_points(1500, SEED), SEED);
        let convex: Vec<Convex> = placements.iter().zip(&surfaces).map(|(p, s)| Convex::of(&mesh, p, s)).collect();
        let digest = mesh.digest();
        let mut vis = Visibility::new(SEED);
        let (mut visible, mut through, mut events) = (0, 0, 0u64);
        let mut crossings: BTreeMap<&str, u32> = BTreeMap::new();
        let tested = pairs(&mesh, &convex, 10_000, SEED);
        for &(a, b) in &tested {
            let (pa, pb) = (mesh.position(a), mesh.position(b));
            let sight = vis.visible(&mesh, a, b).unwrap();
            let expected = oracle(&convex, pa, pb);
            assert_eq!(sight.visible(), expected, "{}: {a} -> {b} {pa:?} -> {pb:?}: {sight:?}", kind.name());
            assert_eq!(vis.visible(&mesh, b, a).unwrap().visible(), expected, "{}: {b} -> {a} (symmetry)", kind.name());
            match sight.blocker {
                None => {
                    visible += 1;
                    through += convex.iter().any(|c| c.interior(pa, pb).is_some()) as u32;
                }
                Some(Blocker::Surface { at, .. }) => *crossings.entry(event_kind(&at)).or_default() += 1,
            }
            events += sight.events as u64;
        }
        assert_eq!(mesh.digest(), digest, "queries do not change the mesh");
        println!(
            "{:>22}: {} tets, {} pairs: {visible} visible ({through} through an inside), crossings {crossings:?}; {:.1} events per query",
            kind.name(),
            mesh.tet_count(),
            tested.len(),
            events as f64 / tested.len() as f64
        );
        assert!(visible > 0 && through > 0 && crossings.contains_key("face"), "{}: every answer occurs", kind.name());
    }
}

#[test]
fn two_meshes_of_a_scene_agree_on_every_shared_pair() {
    // Visibility is geometric: the same objects and points meshed with another seed (another insertion order, other
    // Steiner points) give the same answer for the same positions. Covers the concave Schönhardt prism.
    for (kind, param) in [(ObjectKind::Schonhardt, 0), (ObjectKind::CylinderFanCap, 0), (ObjectKind::NearPair, 20), (ObjectKind::Box, 0)] {
        let objects = object_scene(kind, param, SEED);
        let points = random_points(800, SEED);
        let (m1, _, _) = scene(&objects, &points, 1);
        let (m2, _, _) = scene(&objects, &points, 2);
        let at: BTreeMap<Point, VertexId> = (0..m2.vertices.len() as VertexId).map(|v| (*m2.position(v), v)).collect();
        let (mut v1, mut v2) = (Visibility::new(1), Visibility::new(2));
        let mut rng = Rng::new(SEED);
        let n = m1.vertices.len() as u64;
        let (mut compared, mut visible) = (0, 0);
        for _ in 0..4000 {
            let (a, b) = (rng.below(n) as VertexId, rng.below(n) as VertexId);
            let (Some(&a2), Some(&b2)) = (at.get(m1.position(a)), at.get(m1.position(b))) else { continue };
            if a == b {
                continue;
            }
            let s1 = v1.visible(&m1, a, b).unwrap().visible();
            assert_eq!(s1, v1.visible(&m1, b, a).unwrap().visible(), "{}: symmetry", kind.name());
            assert_eq!(s1, v2.visible(&m2, a2, b2).unwrap().visible(), "{}: {:?} -> {:?}", kind.name(), m1.position(a), m1.position(b));
            compared += 1;
            visible += s1 as u32;
        }
        println!("{}: {compared} pairs compared across two meshes, {visible} visible", kind.name());
        assert!(compared > 3000);
    }
}

/// The scene's box scaled to [-1, 1]^3, then to the half sizes `half` around `centre` (world units).
fn cuboid(half: [f64; 3], centre: [f64; 3]) -> ObjectInput {
    let mut o = object_scene(ObjectKind::Box, 0, SEED).pop().unwrap();
    let base = [1.5, 1.0, 2.0];
    o.positions.iter_mut().for_each(|p| *p = [0, 1, 2].map(|i| centre[i] + half[i] * p[i] / base[i]));
    o
}

/// (from, to, expected, objects, what): `expected` is None for a visible pair or the kind of the crossing that cuts
/// it, the same from both ends; `objects` are the crossed objects seen from `from` and from `to`.
type Case = ([i64; 3], [i64; 3], Option<&'static str>, [u32; 2], &'static str);

/// The vertex at a point given in eighths (`grid`).
fn vertex_at(mesh: &Mesh, k: [i64; 3]) -> VertexId {
    let p = grid(k);
    (0..mesh.vertices.len() as VertexId).find(|&v| *mesh.position(v) == p).unwrap_or_else(|| panic!("no vertex at {k:?}"))
}

/// Does the walk between two vertices given in eighths go along a marked face, and along an edge between two regions?
fn along_surface(mesh: &Mesh, from: [i64; 3], to: [i64; 3]) -> (bool, bool) {
    let (mut face, mut edge) = (false, false);
    let [a, b] = [from, to].map(|k| Endpoint::Vertex(vertex_at(mesh, k)));
    walk_segment(mesh, a, b, |e| {
        match *e {
            WalkEvent::Face { mark, along: true, .. } => face |= mark >= 0,
            WalkEvent::Edge { tet, edge: [x, y], along: true } => {
                let ring = edge_ring(mesh, tet, x, y);
                edge |= ring.iter().any(|&t| mesh.tet(t).owner() != mesh.tet(ring[0]).owner());
            }
            _ => {}
        }
        Visit::Continue
    })
    .unwrap();
    (face, edge)
}

/// Checks the cases on a mesh in both directions.
fn check(mesh: &Mesh, cases: &[Case]) {
    let mut vis = Visibility::new(SEED);
    for &(from, to, expected, objects, what) in cases {
        let (a, b) = (vertex_at(mesh, from), vertex_at(mesh, to));
        for ((x, y), object) in [(a, b), (b, a)].into_iter().zip(objects) {
            let sight = vis.visible(mesh, x, y).unwrap();
            let got = sight.blocker.map(|Blocker::Surface { at, .. }| event_kind(&at));
            assert_eq!(got, expected, "{what} ({:?} -> {:?}): {sight:?}", mesh.position(x), mesh.position(y));
            if let Some(Blocker::Surface { object: o, .. }) = sight.blocker {
                assert_eq!(o, object, "{what}: the crossed object");
            }
        }
    }
}

#[test]
fn grazing_and_crossing_at_a_box() {
    // Points in eighths of a world unit; the box is [-8, 8]^3 in these units.
    let outside = [
        [0, 12, 4], // their segment grazes the box edge y = z = 8 at (0, 8, 8)
        [0, 4, 12],
        [10, 10, 10], // their line runs through the corners (8, 8, 8) and (-8, -8, -8)
        [-10, -10, -10],
        [-2, 10, 10], // from (4, 4, 4) exactly through the edge point (0, 8, 8)
        [-12, 8, 8],  // along the line of the edge y = z = 8
        [12, 8, 8],
        [-12, 0, 8], // in the plane z = 8, across the top facet
        [12, 0, 8],
        [4, 2, 12],  // above the top facet, off its diagonals
        [-12, 0, 0], // to (12, 0, 8) through the inside
    ];
    let inside = [[4, 4, 4], [-4, -2, 2]];
    let points: Vec<Point> = outside.iter().chain(&inside).map(|&k| grid(k)).collect();
    let (mesh, _, _) = scene(&[cuboid([1.0; 3], [0.0; 3])], &points, SEED);
    let cases: [Case; 17] = [
        ([0, 12, 4], [0, 4, 12], None, [0, 0], "grazing an edge from outside"),
        ([-12, 8, 8], [12, 8, 8], None, [0, 0], "along an edge and beyond both ends"),
        ([-12, 0, 8], [12, 0, 8], None, [0, 0], "in the plane of a facet, across it"),
        ([-8, -8, 8], [8, 8, 8], None, [0, 0], "two corners of one facet"),
        ([-8, 8, 8], [8, 8, 8], None, [0, 0], "the two ends of an edge"),
        ([10, 10, 10], [8, 8, 8], None, [0, 0], "touching a corner from outside"),
        ([-8, -8, -8], [8, 8, 8], None, [0, 0], "opposite corners through the inside"),
        ([-8, 8, -8], [8, -8, 8], None, [0, 0], "two other opposite corners"),
        ([4, 4, 4], [-4, -2, 2], None, [0, 0], "two points inside"),
        ([4, 4, 4], [8, 8, 8], None, [0, 0], "inside to a corner"),
        ([10, 10, 10], [-10, -10, -10], Some("vertex"), [0, 0], "in through a corner, out through the opposite one"),
        ([-12, 0, 0], [12, 0, 8], Some("face"), [0, 0], "outside to outside through the inside"),
        ([4, 4, 4], [4, 2, 12], Some("face"), [0, 0], "inside to outside through a facet"),
        ([4, 4, 4], [-2, 10, 10], Some("edge"), [0, 0], "inside to outside exactly through an edge"),
        ([10, 10, 10], [4, 4, 4], Some("vertex"), [0, 0], "outside to inside exactly through a corner"),
        ([10, 10, 10], [-8, -8, -8], Some("vertex"), [0, 0], "through a corner to the opposite corner"),
        ([-2, 10, 10], [-8, -8, -8], Some("edge"), [0, 0], "through an edge to a corner"),
    ];
    check(&mesh, &cases);
}

#[test]
fn the_inside_of_a_concave_step_and_of_two_objects() {
    // Points in eighths; object 0 is `step`, object 1 the box [3, 8] x [3, 8] x [-4, 4] in the free quadrant.
    let points: Vec<Point> = [
        [4, -4, -2], // inside the low block
        [-4, 4, -2], // inside the tall block
        [4, -4, 0],
        [-4, 4, 4],
        [-4, 0, -2], // inside, in the plane y = 0 of the low block's back
        [-4, 0, 2],  // inside, on the line of the low block's edge y = 0, z = 2
        [12, 0, 2],  // outside on that line
        [12, 0, -2], // outside in that plane
        [6, -2, 0],  // inside the low block, near its back
        [-2, 6, 0],  // inside the tall block, near its side x = 0
        [5, 5, 0],   // inside the box
        [6, 4, -1],
    ]
    .iter()
    .map(|&k| grid(k))
    .collect();
    let (mesh, _, _) = scene(&[step(), cuboid([0.3125, 0.3125, 0.5], [0.6875, 0.6875, 0.0])], &points, SEED);
    let cases: [Case; 13] = [
        ([4, -4, -2], [-4, 4, -2], None, [0, 0], "grazing the reflex edge from inside"),
        ([4, -4, 0], [-4, 4, 4], None, [0, 0], "grazing the reflex corner from inside"),
        ([-4, 0, -2], [8, 0, -6], None, [0, 0], "from inside along a facet"),
        ([12, 0, -2], [0, 0, -6], None, [0, 0], "from outside along a facet"),
        ([-4, 0, 2], [8, 0, 2], None, [0, 0], "from inside along an edge"),
        ([12, 0, 2], [0, 0, 2], None, [0, 0], "from outside along an edge"),
        ([12, 0, -2], [-4, 0, -2], Some("edge"), [0, 0], "along a facet to the other side"),
        ([12, 0, 2], [-4, 0, 2], Some("vertex"), [0, 0], "along an edge to the other side"),
        ([-8, -8, 6], [0, 8, -6], None, [0, 0], "surface to surface through the inside"),
        ([8, -8, -6], [-8, 8, 6], None, [0, 0], "surface to surface through the inside, grazing the reflex edge"),
        ([6, -2, 0], [-2, 6, 0], Some("face"), [0, 0], "inside to inside across the outside"),
        ([6, 4, -1], [5, 5, 0], None, [0, 0], "two points inside the box"),
        ([4, -4, -2], [5, 5, 0], Some("face"), [0, 1], "the insides of two objects"),
    ];
    check(&mesh, &cases);
    // The cases along the surface do run along a facet and along an edge of the step.
    for (from, to) in [([-4, 0, -2], [8, 0, -6]), ([12, 0, -2], [0, 0, -6]), ([12, 0, -2], [-4, 0, -2])] {
        assert!(along_surface(&mesh, from, to).0, "{from:?} -> {to:?} runs along a facet");
    }
    for (from, to) in [([-4, 0, 2], [8, 0, 2]), ([12, 0, 2], [0, 0, 2]), ([12, 0, 2], [-4, 0, 2])] {
        assert!(along_surface(&mesh, from, to).1, "{from:?} -> {to:?} runs along an edge of the surface");
    }
}

/// Observers of a scene: object vertices, Steiner points and skeleton points outside and inside objects, every k-th.
fn observers(mesh: &Mesh, count: usize) -> Vec<VertexId> {
    let n = mesh.vertices.len();
    (0..count).map(|k| (8 + (k * (n - 8)) / count) as VertexId).collect()
}

#[test]
fn visible_from_finds_exactly_the_visible_vertices() {
    // The flood's candidates must hold every visible vertex: the result equals a walk to every vertex.
    let mut total = FromStats::default();
    for (kind, param) in [
        (ObjectKind::Box, 0),
        (ObjectKind::Icosphere, 1),
        (ObjectKind::NearPair, 5),
        (ObjectKind::Schonhardt, 0),
        (ObjectKind::CylinderFanCap, 0),
        (ObjectKind::RandomConvex, 60),
    ] {
        let objects = object_scene(kind, param, SEED);
        let (mesh, _, _) = scene(&objects, &random_points(500, SEED), SEED);
        let mut vis = Visibility::new(SEED);
        let mut out = Vec::new();
        for o in observers(&mesh, 8) {
            let stats = vis.visible_from(&mesh, o, &mut out).unwrap();
            let mut brute: Vec<VertexId> =
                (0..mesh.vertices.len() as VertexId).filter(|&b| b != o && vis.visible(&mesh, o, b).unwrap().visible()).collect();
            let mut got = out.clone();
            got.sort_unstable();
            brute.sort_unstable();
            assert_eq!(got, brute, "{}: observer {o} at {:?}", kind.name(), mesh.position(o));
            assert_eq!(stats.visible as usize, out.len());
            total.reached += stats.reached;
            total.candidates += stats.candidates;
            total.visible += stats.visible;
        }
    }
    println!(
        "visible_from: {} tets reached, {} candidates, {} visible: {:.2} candidates per visible vertex",
        total.reached,
        total.candidates,
        total.visible,
        total.candidates as f64 / total.visible as f64
    );
}

#[test]
#[ignore = "10^5 tets; run in release with --ignored --nocapture"]
fn pair_queries_in_a_large_scene() {
    let mut objects = object_scene(ObjectKind::NearPair, 5, SEED);
    objects.extend(object_scene(ObjectKind::RandomConvex, 300, SEED).into_iter().map(|mut o| {
        o.positions.iter_mut().for_each(|p| p[1] += 3.0);
        o
    }));
    let (mesh, surfaces, placements) = scene(&objects, &random_points(16_000, SEED), SEED);
    let convex: Vec<Convex> = placements.iter().zip(&surfaces).map(|(p, s)| Convex::of(&mesh, p, s)).collect();
    let tested = pairs(&mesh, &convex, 10_000, SEED);
    let mut vis = Visibility::new(SEED);
    let start = Instant::now();
    let (mut events, mut visible) = (0u64, 0);
    for &(a, b) in &tested {
        let sight = vis.visible(&mesh, a, b).unwrap();
        events += sight.events as u64;
        visible += sight.visible() as u32;
    }
    let mean = start.elapsed().as_secs_f64() * 1e6 / tested.len() as f64;
    println!(
        "{} tets: {} pairs, {visible} visible, {mean:.1} µs and {:.1} walk events per query",
        mesh.tet_count(),
        tested.len(),
        events as f64 / tested.len() as f64
    );
    for &(a, b) in tested.iter().step_by(10) {
        assert_eq!(vis.visible(&mesh, a, b).unwrap().visible(), oracle(&convex, mesh.position(a), mesh.position(b)));
    }
    assert!(mesh.tet_count() >= 100_000);
    assert!(mean <= 50.0, "mean pair query {mean:.1} µs");

    // One observer's whole view (T4.1b).
    let mut out = Vec::new();
    let mut total = FromStats::default();
    let start = Instant::now();
    let seen = observers(&mesh, 20);
    for &o in &seen {
        let stats = vis.visible_from(&mesh, o, &mut out).unwrap();
        total.reached += stats.reached;
        total.candidates += stats.candidates;
        total.visible += stats.visible;
    }
    let per = start.elapsed().as_secs_f64() * 1e3 / seen.len() as f64;
    println!(
        "visible_from over {} observers: {per:.1} ms, {} tets reached, {} candidates, {} visible per observer ({:.2} candidates per visible vertex)",
        seen.len(),
        total.reached / seen.len() as u32,
        total.candidates / seen.len() as u32,
        total.visible / seen.len() as u32,
        total.candidates as f64 / total.visible as f64
    );
}

/// The vertices in or on two objects or more (T5.2c): the intersection points, the vertices in a common inside and the
/// surface vertices inside another object; their stars meet the regions of two objects.
fn overlap_vertices(mesh: &Mesh) -> Vec<VertexId> {
    (8..mesh.vertices.len() as VertexId)
        .filter(|&v| {
            let mut objects: Vec<u32> = vertex_star(mesh, v).iter().flat_map(|&t| mesh.owner_sets[mesh.tet(t).owner() as usize].iter().copied()).collect();
            objects.sort_unstable();
            objects.dedup();
            objects.len() >= 2
        })
        .collect()
}

/// What the pair checks of the overlapping states found.
#[derive(Clone, Copy, Debug, Default)]
struct OverlapTally {
    states: u32,
    pairs: u32,
    visible: u32,
    /// Pairs with an end in or on two objects, and those at an intersection point.
    overlap_ends: u32,
    intersection_ends: u32,
    /// Pairs the oracle decided by its exact path.
    exact: u32,
    /// Pairs with an end below the grid.
    deep_ends: u32,
}

/// Vertex pairs in overlapping objects against the oracle on the representations (T5.2c; docs/mimari/ic-ice-gecme.md
/// "8."): in every state of `common::crossing::overlap_worlds` (with 300 scene points in the crossing scenes) `count`
/// pairs, half over all vertices, half over the vertices in or on two objects (`overlap_vertices`), in both directions.
fn overlap_pairs(count: usize) -> OverlapTally {
    let mut tally = OverlapTally::default();
    for (name, w) in overlap_worlds(300, SEED) {
        let mesh = w.mesh();
        assert!(w.contacts().is_empty(), "{name}: a contact (the convex oracle decides those, T5.10d)");
        let reps: Vec<&Surface> = (0..w.objects().len() as u32).map(|o| w.representation(o)).collect();
        let mut sight = SurfaceSight::new(&reps);
        let near = overlap_vertices(mesh);
        let all: Vec<VertexId> = (0..mesh.vertices.len() as VertexId).collect();
        let pool = |k: usize| if k % 2 == 1 && !near.is_empty() { &near } else { &all };
        let mut rng = Rng::new(SEED ^ mesh.digest());
        let mut vis = Visibility::new(SEED);
        let digest = mesh.digest();
        let (mut pairs, mut visible) = (0, 0);
        for k in 0..count {
            let p = pool(k);
            let (a, b) = (p[rng.below(p.len() as u64) as usize], p[rng.below(p.len() as u64) as usize]);
            if a == b {
                continue;
            }
            // An end below the grid (a Steiner point of the deep rung) is decided by the oracle's fast path or not at all.
            let (pa, pb) = (mesh.pos(a), mesh.pos(b));
            let Some(expected) = sight.visible_at(pa, pb) else { continue };
            let got = vis.visible(mesh, a, b).unwrap();
            assert_eq!(got.visible(), expected, "{name}: {a} -> {b} {pa} -> {pb}: {got:?}");
            assert_eq!(vis.visible(mesh, b, a).unwrap().visible(), expected, "{name}: {b} -> {a} (symmetry)");
            pairs += 1;
            visible += expected as u32;
            tally.overlap_ends += (near.binary_search(&a).is_ok() || near.binary_search(&b).is_ok()) as u32;
            let crossing = |v: VertexId| mesh.vertices[v as usize].kind() == VertexKind::Intersection as i32;
            tally.intersection_ends += (crossing(a) || crossing(b)) as u32;
        }
        // The vertices below the grid (a state the rebuild placed with them): each against 20 other vertices.
        for d in (0..mesh.vertices.len() as VertexId).filter(|&v| mesh.is_deep(v)) {
            for _ in 0..20 {
                let b = all[rng.below(all.len() as u64) as usize];
                let Some(expected) = sight.visible_at(mesh.pos(d), mesh.pos(b)).filter(|_| b != d) else { continue };
                assert_eq!(vis.visible(mesh, d, b).unwrap().visible(), expected, "{name}: deep {d} -> {b}");
                assert_eq!(vis.visible(mesh, b, d).unwrap().visible(), expected, "{name}: {b} -> deep {d}");
                tally.deep_ends += 1;
            }
        }
        assert_eq!(mesh.digest(), digest, "{name}: queries do not change the mesh");
        assert!(visible > 0 && visible < pairs, "{name}: {visible} of {pairs} visible");
        tally.states += 1;
        tally.pairs += pairs;
        tally.visible += visible;
        tally.exact += sight.slow;
        println!("{name:>40}: {} tets, {} overlap vertices, {pairs} pairs, {visible} visible, {} exact", mesh.tet_count(), near.len(), sight.slow);
    }
    println!("{tally:?}");
    tally
}

#[test]
fn overlapping_objects_agree_with_the_representation_oracle() {
    let tally = overlap_pairs(200);
    assert!(tally.states >= 50 && tally.overlap_ends > tally.pairs / 3 && tally.intersection_ends > 0 && tally.deep_ends > 0, "{tally:?}");
}

/// The acceptance counts of T5.2c (release, `--ignored`): 10^4 pairs per state.
#[test]
#[ignore]
fn overlapping_objects_at_full_counts() {
    overlap_pairs(10_000);
}
