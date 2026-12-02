//! T5.15a: the parts of T5.15's oracle (arsiv/gorevler/T5.15.md; docs/mimari/kanitli-yerlestirme.md; the
//! oracle is `common::cdt`). The perturbed insphere is never zero on five points that are not coplanar, is antisymmetric
//! and agrees with insphere where that is not zero; the cube's six tets are the perturbed Delaunay mesh of its corners;
//! Bowyer-Watson meshes of random and lattice points are regular and independent of the insertion order; the
//! separation test of a tet and a triangle; Koru's two rule orders give one point set, the lazy one within the eager one,
//! and every leaf's ball is empty; on objects and crossing scenes the oracle's mesh passes the certificate, is the same
//! for two insertion orders and covers every facet as the production mesh does.
//!
//! T5.15b, release and `--ignored` (docs/mimari/kanitli-yerlestirme-olcum.md): `measure_the_checks` (the static scenes
//! and every tenth step of seven sequences), `measure_refusals` (B-5 and B-6), `measure_fallbacks` (long): per case the
//! production rebuild, Koru lazily in two rule orders and eagerly, the oracle in two insertion orders, the stalled
//! subsegment's ball; T5.15's stop conditions fail the test.
//!
//! T5.20 (docs/gorevler/T5.20.md): Koru with the Delaunay criterion (`Criterion::Delaunay`) on the objects: two rule
//! orders give one point set, the oracle is certified, the same for two insertion orders and covers the facets as
//! production does. `measure_the_criteria` (release, `--ignored`) compares the two criteria on sample cases.

mod common;

use std::sync::Arc;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Instant;

use common::SEED;
use common::cdt::{
    Arming, Criterion, F, FacetGeom, Failure, Order, Outcome, Plc, Protection, Tets, check_regular, check_tetrahedralization, in_ball, oracle, oracle_by, protect,
    protect_by, scene_skips, tet_meets_triangle, wide,
};
use common::crossing::{STILL, crossing_scenes, cube, near_coincidence, surfaces_of, touching_pairs};
use common::wide::{P, W, insphere, insphere_sos, orient3d};
use tetra::grid::{Point, Q, S};
use tetra::intersect::intersect;
use tetra::mesh::{Mesh, face_key};
use tetra::recover::Refusal;
use tetra::rng::Rng;
use tetra::scenes::{MotionKind, MotionScene, ObjectKind, SceneKind, axis_angle, motion_scene, object_scene, scene_points};
use tetra::surface::{Surface, prepare_scene};
use tetra::world::{Pose, UpdateMode, World, place_all_diagnosed, prepare_posed, rotation_centre};

fn lattice(k: i64) -> P {
    [k; 3].map(|x| (x as i128 * (S as i128 / 8)) << F)
}

fn small(rng: &mut Rng, n: i64) -> P {
    [0; 3].map(|_| (rng.range(1, n) as i128 * (S as i128 / (n + 1) as i128)) << F)
}

#[test]
fn the_perturbed_insphere_is_never_zero_and_antisymmetric() {
    let mut rng = Rng::new(1);
    let mut cases = 0;
    let mut zero = 0;
    for round in 0..20_000 {
        // Points of a small lattice: many coplanar, cocircular and cospherical sets.
        let n = if round % 2 == 0 { 3 } else { 6 };
        let p: Vec<P> = (0..5).map(|_| small(&mut rng, n)).collect();
        if (0..5).any(|i| (0..i).any(|j| p[i] == p[j])) {
            continue;
        }
        let s = insphere_sos(&p[0], &p[1], &p[2], &p[3], &p[4]);
        let coplanar = (0..5).all(|i| {
            let o: Vec<&P> = (0..5).filter(|&j| j != i).map(|j| &p[j]).collect();
            orient3d(o[0], o[1], o[2], o[3]) == 0
        });
        if coplanar {
            assert_eq!(s, 0);
            continue;
        }
        cases += 1;
        assert_ne!(s, 0, "{p:?}");
        let plain = insphere(&p[0], &p[1], &p[2], &p[3], &p[4]);
        if plain != 0 {
            assert_eq!(s, plain);
        } else {
            zero += 1;
        }
        // A transposition of two points negates the determinant.
        for i in 0..5 {
            for j in i + 1..5 {
                let mut q = p.clone();
                q.swap(i, j);
                assert_eq!(insphere_sos(&q[0], &q[1], &q[2], &q[3], &q[4]), -s, "{p:?} swap {i} {j}");
            }
        }
    }
    println!("{cases} cases, {zero} decided by the perturbation");
    assert!(zero > 1000);
}

#[test]
fn the_cube_is_the_perturbed_delaunay_mesh_of_its_corners() {
    // docs/mimari/kanitli-yerlestirme.md "5. Küp": the perturbation pulls the corners from corner 0; the six tets around
    // the main diagonal are locally regular (T5.18 makes this the production mesh's rule).
    let m = Tets::cube(SEED);
    check_tetrahedralization(&m).unwrap();
    check_regular(&m).unwrap();
}

/// A Bowyer-Watson mesh of the points in a shuffled order, checked.
fn delaunay(points: &[P], seed: u64) -> Tets {
    let mut order = points.to_vec();
    Rng::new(seed).shuffle(&mut order);
    let mut m = Tets::cube(seed);
    for p in order {
        m.insert(p).unwrap();
    }
    check_tetrahedralization(&m).unwrap();
    check_regular(&m).unwrap();
    m
}

#[test]
fn delaunay_meshes_are_regular_and_independent_of_the_order() {
    let mut rng = Rng::new(2);
    let random: Vec<P> = (0..300).map(|_| [0; 3].map(|_| (rng.range(1, S - 1) as i128) << F)).collect();
    // The 7^3 inner points of the lattice S/8: every cube of it is cospherical, every row collinear.
    let grid: Vec<P> = (1..8).flat_map(|x| (1..8).flat_map(move |y| (1..8).map(move |z| [x, y, z]))).map(|k: [i64; 3]| [0, 1, 2].map(|i| lattice(k[i])[0])).collect();
    // Dyadic points: lattice points moved by a few units of 2^-30 grid steps (cospherical and coplanar sets at depth).
    let fine: Vec<P> = (0..300)
        .map(|_| [0; 3].map(|_| lattice(rng.range(1, 7))[0] + rng.range(0, 2) as i128 * ((1i128 << F) >> 30)))
        .collect::<BTreeSet<P>>()
        .into_iter()
        .collect();
    for (name, points) in [("random", random), ("lattice", grid), ("fine", fine)] {
        let a = delaunay(&points, 3);
        let b = delaunay(&points, 4);
        assert_eq!(a.tet_set(), b.tet_set(), "{name}: the order matters");
        println!("{name}: {} points, {} tets", points.len(), a.tet_count());
    }
}

/// Barycentric samples of the triangle strictly inside the tet (a one-sided check of the separation test).
fn sampled_meet(t: [&P; 4], x: [&P; 3], n: i64) -> bool {
    for i in 1..n {
        for j in 1..n - i {
            let k = n - i - j;
            // n times the sample, compared with the tet's faces scaled the same way.
            let q: P = [0, 1, 2].map(|m| i as i128 * x[0][m] + j as i128 * x[1][m] + k as i128 * x[2][m]);
            let s = |p: &P| p.map(|c| c * n as i128);
            let (a, b, c, d) = (s(t[0]), s(t[1]), s(t[2]), s(t[3]));
            if orient3d(&a, &b, &c, &q) > 0 && orient3d(&a, &d, &b, &q) > 0 && orient3d(&a, &c, &d, &q) > 0 && orient3d(&b, &d, &c, &q) > 0 {
                return true;
            }
        }
    }
    false
}

#[test]
fn a_tet_and_a_triangle_meet_when_no_plane_separates_them() {
    let u = (S as i128 / 8) << F;
    let p = |x: i128, y: i128, z: i128| -> P { [x * u + 4 * u, y * u + 4 * u, z * u + 4 * u] };
    let tet = [p(0, 0, 0), p(2, 0, 0), p(0, 2, 0), p(0, 0, 2)];
    assert!(orient3d(&tet[0], &tet[1], &tet[2], &tet[3]) > 0);
    let t = [&tet[0], &tet[1], &tet[2], &tet[3]];
    let cases: [([P; 3], bool, &str); 8] = [
        ([p(-1, -1, 2), p(3, -1, 2), p(-1, 3, 2)], false, "plane z = 2 through the tip"),
        ([p(-1, -1, 0), p(3, 0, 0), p(0, 3, 0)], false, "on the base's plane"),
        ([p(0, 0, 0), p(2, 0, 0), p(0, 2, 0)], false, "the base"),
        ([p(0, 0, 0), p(2, 0, 0), p(1, -3, 1)], false, "on an edge, outside"),
        ([p(0, 0, 0), p(2, 0, 0), p(0, 1, 1)], true, "on an edge, inside"),
        ([p(5, 5, 5), p(6, 5, 5), p(5, 6, 5)], false, "far"),
        ([p(1, 1, -1), p(1, 1, 3), p(-3, -3, 1)], true, "an edge piercing the tet"),
        ([p(0, 0, 0), p(-1, 1, 2), p(1, -1, 2)], false, "in a plane through the edge 0-3, outside"),
    ];
    for (x, expected, what) in &cases {
        assert_eq!(tet_meets_triangle(t, [&x[0], &x[1], &x[2]]), *expected, "{what}");
    }
    // Random small cases: a sample strictly inside the tet means they meet; and no sample when they do not.
    let mut rng = Rng::new(7);
    let (mut met, mut sampled) = (0, 0);
    for _ in 0..if cfg!(debug_assertions) { 3_000 } else { 20_000 } {
        let mut v: Vec<P> = (0..4).map(|_| small(&mut rng, 4)).collect();
        if orient3d(&v[0], &v[1], &v[2], &v[3]) == 0 {
            continue;
        }
        if orient3d(&v[0], &v[1], &v[2], &v[3]) < 0 {
            v.swap(2, 3);
        }
        let x: Vec<P> = (0..3).map(|_| small(&mut rng, 4)).collect();
        let d = |a: &P, b: &P| [0, 1, 2].map(|k| (b[k] - a[k]) >> F);
        let (a, b) = (d(&x[0], &x[1]), d(&x[0], &x[2]));
        if [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] == [0; 3] {
            continue;
        }
        let t = [&v[0], &v[1], &v[2], &v[3]];
        let meets = tet_meets_triangle(t, [&x[0], &x[1], &x[2]]);
        // A coarse sample strictly inside the tet means they meet; a meeting the coarse samples miss is thin, and a
        // finer sampling finds it.
        let sample = sampled_meet(t, [&x[0], &x[1], &x[2]], 12) || (meets && sampled_meet(t, [&x[0], &x[1], &x[2]], 240));
        assert!(!sample || meets, "{v:?} {x:?}");
        met += meets as u32;
        sampled += sample as u32;
    }
    println!("{met} meetings, {sampled} found by sampling");
    assert!(met > 500 && sampled == met, "{met} {sampled}");
}

/// The objects of the debug tests.
fn objects() -> Vec<(&'static str, Vec<Surface>)> {
    let mut out: Vec<(&'static str, Vec<Surface>)> = Vec::new();
    for (name, kind, param) in [
        ("box", ObjectKind::Box, 0),
        ("schonhardt", ObjectKind::Schonhardt, 0),
        ("icosphere 1", ObjectKind::Icosphere, 1),
        ("cylinder fan 12", ObjectKind::CylinderFanCap, 12),
        ("needle", ObjectKind::Needle, 0),
    ] {
        out.push((name, surfaces_of(&object_scene(kind, param, SEED))));
    }
    out.push(("step", surfaces_of(&[common::step()])));
    out
}

fn positions(p: &Protection) -> BTreeSet<P> {
    p.points.iter().copied().collect()
}

/// Every leaf's closed ball holds no point of P* but its ends (I3 on the points, by brute force).
fn leaves_are_protected(p: &Protection, what: &str) {
    for &[a, b] in &p.leaves {
        let (x, y) = (&p.points[a as usize], &p.points[b as usize]);
        for (i, q) in p.points.iter().enumerate() {
            assert!(i as u32 == a || i as u32 == b || !in_ball(x, y, q), "{what}: leaf [{a}, {b}] holds point {i}");
        }
    }
}

#[test]
fn koru_reaches_one_fixed_point_and_protects_every_leaf() {
    for (name, surfaces) in objects() {
        let plc = Plc::of_surfaces(&surfaces.iter().collect::<Vec<_>>());
        let lazy = protect(&plc, Arming::Lazy, Order::Batch).unwrap();
        let other = protect(&plc, Arming::Lazy, Order::SplitsFirst).unwrap();
        let eager = protect(&plc, Arming::Eager, Order::Batch).unwrap();
        assert_eq!(positions(&lazy), positions(&other), "{name}: the rule orders differ");
        assert!(positions(&lazy).is_subset(&positions(&eager)), "{name}: the lazy fixed point is not within the eager one");
        leaves_are_protected(&lazy, name);
        leaves_are_protected(&eager, name);
        println!(
            "{name}: {} vertices, {} root edges; acute {}, armed {} (eager {}); Steiner {} (eager {}); depth {:?}, shell bits {}, fraction bits {}; min angle {:.2} deg, min lfs {:.3e}; {} rounds",
            plc.vertices.len(),
            plc.edges.len(),
            lazy.acute,
            lazy.armed,
            eager.armed,
            lazy.steiner(),
            eager.steiner(),
            lazy.depth,
            lazy.shell_bits,
            lazy.fraction_bits,
            lazy.min_angle,
            lazy.min_lfs,
            lazy.rounds
        );
    }
}

/// The production mesh's marked faces cover each facet of the oracle as the oracle's do: every marked face lies in one
/// oracle facet (its plane and its centroid), one production facet maps to one oracle facet and back, and every
/// facet's covered area is its area (exact).
pub fn same_regions(o: &Outcome, mesh: &Mesh, what: &str) {
    let mut seen = HashSet::new();
    let mut area: Vec<W<4>> = vec![W::<4>::zero(); o.facets.len()];
    let mut map: HashMap<i32, usize> = HashMap::new();
    for t in mesh.active_tets() {
        let rec = mesh.tet(t);
        for i in 0..4 {
            let m = rec.mark(i);
            if m < 0 || !seen.insert(face_key(rec.face(i))) {
                continue;
            }
            let p = rec.face(i).map(|v| wide(mesh.position(v)));
            let hits: Vec<usize> = (0..o.facets.len())
                .filter(|&f| {
                    let g = &o.facets[f];
                    p.iter().all(|q| (0..3).all(|k| g.lo[k] <= q[k] && q[k] <= g.hi[k]) && g.on_plane(q)) && g.holds_face([&p[0], &p[1], &p[2]])
                })
                .collect();
            assert_eq!(hits.len(), 1, "{what}: a marked face of production facet {m} lies in oracle facets {hits:?}");
            let f = hits[0];
            assert_eq!(*map.entry(m).or_insert(f), f, "{what}: production facet {m} spans two oracle facets");
            area[f] = area[f].add(o.facets[f].area2([&p[0], &p[1], &p[2]]));
        }
    }
    let images: HashSet<usize> = map.values().copied().collect();
    assert_eq!((map.len(), images.len()), (o.facets.len(), o.facets.len()), "{what}: the facets do not correspond");
    for (f, g) in o.facets.iter().enumerate() {
        assert!(area[f].cmp(&g.area()).is_eq(), "{what}: production covers facet {f} differently");
    }
}

/// The oracle on a PLC with two insertion orders: certified (by `oracle`), one tet set; the measures printed.
fn run(plc: &Plc, scene: &[Point], what: &str) -> Outcome {
    let start = Instant::now();
    let o = oracle(plc, scene, Arming::Lazy, 5).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    let ms = start.elapsed().as_secs_f64() * 1e3;
    let again = oracle(plc, scene, Arming::Lazy, 6).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert_eq!(o.mesh.tet_set(), again.mesh.tet_set(), "{what}: the insertion order matters");
    let largest = o.cavities.iter().max_by_key(|c| c.faces).copied().unwrap_or_default();
    println!(
        "{what}: {} points ({} Steiner, depth {}, fraction bits {}), {} tets; {} facets, {} present, {} cavities, largest {} tets {} faces {} vertices ({} rejected); scene {} / {}; {:.0} ms ({:?})",
        o.protection.points.len(),
        o.protection.steiner(),
        o.protection.max_depth(),
        o.protection.fraction_bits,
        o.mesh.tet_count(),
        o.facets.len(),
        o.present,
        o.cavities.len(),
        largest.tets,
        largest.faces,
        largest.vertices,
        largest.rejected,
        o.scene_accepted,
        o.scene_accepted + o.scene_skipped,
        ms,
        o.ms.map(|x| x.round())
    );
    o
}

#[test]
fn a_square_facet_is_filled_from_both_sides_alike() {
    // A cube's faces are squares: their four corners are cocircular. A point just inside and one just outside each
    // face's centre lie outside every edge's ball and inside the spheres of the face's triangles, so no face is in the
    // Delaunay mesh; each is inserted by a cavity on both of its sides, and both sides triangulate it alike.
    let surfaces = surfaces_of(&[cube("cube", [1.0; 3], STILL, [0.0; 3])]);
    let s = &surfaces[0];
    let mut scene = Vec::new();
    for f in &s.facets {
        let corners: BTreeSet<u32> = f.triangles.iter().flat_map(|&t| s.triangles[t as usize]).collect();
        let centre: Point = [0, 1, 2].map(|k| corners.iter().map(|&v| s.vertices[v as usize][k]).sum::<i64>() / corners.len() as i64);
        let axis = (0..3).find(|&k| f.normal[k] != 0).unwrap();
        for side in [-1, 1] {
            let mut p = centre;
            p[axis] += side * 8 * Q;
            scene.push(p);
        }
    }
    let o = run(&Plc::of_surfaces(&[s]), &scene, "cube with points at its faces");
    assert_eq!((o.present, o.cavities.len(), o.scene_accepted), (0, 6, 12));
}

#[test]
fn the_oracle_certifies_objects_and_covers_their_facets_as_production() {
    for (name, surfaces) in objects() {
        let refs: Vec<&Surface> = surfaces.iter().collect();
        let plc = Plc::of_surfaces(&refs);
        // Scene points on both sides of the facets: the square faces of the box (four cocircular corners) are filled
        // from both sides with one triangulation.
        let o = run(&plc, &common::random_points(300, SEED), name);
        let arr = intersect(&refs).unwrap();
        let (mesh, _) = tetra::world::place_all(SEED, &arr).unwrap();
        same_regions(&o, &mesh, name);
    }
}

#[test]
fn the_oracle_certifies_crossing_scenes() {
    for (name, surfaces) in static_scenes().iter().take(3) {
        let arr = intersect(&surfaces.iter().collect::<Vec<_>>()).unwrap();
        let plc = Plc::of_arrangement(&arr);
        let o = run(&plc, &common::random_points(100, SEED), name);
        let (mesh, _) = tetra::world::place_all(SEED, &arr).unwrap();
        same_regions(&o, &mesh, name);
    }
}

/// The 94 static scenes of B-5 (T5.2a's crossing scenes, the touching pairs, the near coincidence): the scene and its
/// arrangement.
fn static_scenes() -> Vec<(String, Vec<Surface>)> {
    let mut out: Vec<(String, Vec<Surface>)> = crossing_scenes().into_iter().chain(touching_pairs()).map(|(name, objects)| (name, surfaces_of(&objects))).collect();
    out.push(("near coincidence (k = 4)".into(), near_coincidence().to_vec()));
    out
}

#[test]
#[ignore]
fn the_oracle_certifies_the_static_scenes() {
    // Release: every static scene with 500 scene points is certified, the same for two insertion orders and covered as
    // the production mesh covers it (T5.15b measures them).
    let scenes = static_scenes();
    assert_eq!(scenes.len(), 94);
    for (name, surfaces) in &scenes {
        let arr = intersect(&surfaces.iter().collect::<Vec<_>>()).unwrap();
        let plc = Plc::of_arrangement(&arr);
        let o = run(&plc, &common::random_points(500, SEED), name);
        let (mesh, _) = tetra::world::place_all(SEED, &arr).unwrap();
        same_regions(&o, &mesh, name);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// T5.15b: the cases and their measures (arsiv/gorevler/T5.15.md; docs/mimari/kanitli-yerlestirme-olcum.md "2."). Release,
// `--ignored`.

/// The steps of the cylinder sequence the local update falls back at (tests/local.rs `cylinder_two_boxes`, K36).
const CYLINDER_FALLBACKS: [usize; 21] = [1, 10, 25, 26, 29, 34, 35, 36, 37, 49, 57, 65, 68, 69, 71, 73, 80, 94, 95, 97, 98];
/// The refused steps of the walk with the finer ball and its fallbacks as T5.15 measured them (tests/local.rs
/// `a_random_walk_with_a_finer_ball`, 2026-11-10; docs/bulgular/B-5.md), before the full step (T5.16): a refused step
/// was not applied then, and `step_case` leaves the earlier refused steps out to get the same poses.
const FINER_REFUSED: [usize; 9] = [46, 195, 332, 341, 357, 525, 658, 825, 834];
const FINER_FALLBACKS: [usize; 35] = [
    94, 98, 105, 106, 169, 219, 275, 277, 280, 281, 295, 316, 353, 379, 396, 397, 407, 439, 477, 524, 538, 546, 561, 563, 588, 608, 731, 776, 805, 823, 858, 885,
    898, 925, 963,
];
/// The steps of the random walk that fell back to the rebuild when T5.15 measured them (the `local-then-rebuild` rows of
/// tools/test/fixtures/yerel.txt then; since T6.4 a local world does not rebuild and the fixture has other rows).
const WALK_FALLBACKS: [usize; 19] = [58, 119, 123, 168, 181, 182, 183, 295, 314, 399, 407, 502, 543, 727, 730, 763, 818, 829, 955];

/// A case: a scene's surfaces at the poses of a step, its scene points and its seed.
struct Case {
    group: &'static str,
    name: String,
    surfaces: Vec<Surface>,
    scene: Vec<Point>,
    seed: u64,
}

/// The surfaces of a motion scene at poses (as `World::posed_surfaces`: the mapping of the rest geometry, K14, and each
/// object prepared at its pose, K30).
fn posed(scene: &MotionScene, poses: &[Pose]) -> Vec<Surface> {
    let (map, rest) = prepare_scene(&scene.objects).unwrap();
    scene
        .objects
        .iter()
        .enumerate()
        .map(|(k, o)| Arc::unwrap_or_clone(prepare_posed(&map, o, &rest[k], &poses[k], rotation_centre(&o.positions)).0.surface.unwrap_or_else(|| panic!("{}", o.name))))
        .collect()
}

/// The case of step `step` (from 1) of a motion scene: the poses the world tries at that step, the earlier steps in
/// `refused` not applied.
fn step_case(group: &'static str, scene: &MotionScene, step: usize, refused: &[usize]) -> Case {
    let mut poses = vec![Pose::REST; scene.objects.len()];
    for k in 1..=step {
        if k == step || !refused.contains(&k) {
            scene.steps[k - 1].iter().for_each(|&(o, p)| poses[o as usize] = p);
        }
    }
    Case {
        group,
        name: format!("{} step {step}", scene.kind.name()),
        surfaces: posed(scene, &poses),
        scene: scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap(),
        seed: scene.seed,
    }
}

/// The walk with the finer ball (tests/local.rs `a_random_walk_with_a_finer_ball`).
fn finer_walk() -> MotionScene {
    let mut scene = motion_scene(MotionKind::RandomWalk, 1000);
    let mut ball = object_scene(ObjectKind::Icosphere, 2, 1).remove(0);
    ball.positions.iter_mut().for_each(|p| (0..3).for_each(|k| p[k] = p[k] * 0.9 + [2.4, 0.0, 0.0][k]));
    scene.objects[1] = ball;
    scene
}

/// The touching pairs turned together about their common centre (tests/contact.rs `survey_turned_touching_pairs`).
fn turned_pairs() -> Vec<Case> {
    let turns: [(&str, [f64; 3], f64); 3] = [("z 0.25", [0.0, 0.0, 1.0], 0.25), ("x 0.3", [1.0, 0.0, 0.0], 0.3), ("(1, 2, 3) 0.4", [1.0, 2.0, 3.0], 0.4)];
    let mut out = Vec::new();
    for (turn, axis, angle) in turns {
        for (name, objects) in touching_pairs() {
            let all: Vec<[f64; 3]> = objects.iter().flat_map(|o| o.positions.iter().copied()).collect();
            let c = rotation_centre(&all);
            let q = axis_angle(axis, angle);
            let r = Pose { q, t: [0.0; 3] }.rotation();
            let poses: Vec<Pose> = objects
                .iter()
                .map(|o| {
                    let ck = rotation_centre(&o.positions);
                    let d = [0, 1, 2].map(|i| ck[i] - c[i]);
                    Pose { q, t: [0, 1, 2].map(|i| (0..3).map(|j| r[i][j] * d[j]).sum::<f64>() + c[i] - ck[i]) }
                })
                .collect();
            let scene = MotionScene { kind: MotionKind::PassBetween, seed: SEED, points: 0, objects: objects.clone(), steps: Vec::new() };
            out.push(Case { group: "B-6", name: format!("{turn} {name}"), surfaces: posed(&scene, &poses), scene: Vec::new(), seed: SEED });
        }
    }
    out
}

/// What a case measured.
#[derive(Debug, Default)]
struct Row {
    group: &'static str,
    name: String,
    /// The production rebuild: placed (with its Steiner points) or the rule that refused it, and B-5's class.
    production: String,
    production_steiner: Option<u32>,
    placed: bool,
    /// The oracle: certified, or where it stopped.
    oracle: Option<Result<(), String>>,
    depth: u32,
    histogram: Vec<u32>,
    fraction: u32,
    shell: u32,
    lazy: usize,
    eager: usize,
    /// Lazy Steiner points on root edges with more than two wings (facets): the edges that weak protection
    /// (Shewchuk 2008) may exempt, if every angle between consecutive wings is below 180 degrees.
    winged: usize,
    armed: u32,
    acute: u32,
    faces: Vec<u32>,
    vertices: Vec<u32>,
    angle: f64,
    lfs: f64,
    ms: f64,
    /// (d): the stalled subsegment's closed ball: the kinds of the mesh vertices in it (empty: the ball is empty).
    stall: Option<Vec<&'static str>>,
}

fn kind_name(mesh: &Mesh, v: u32) -> &'static str {
    let r = &mesh.vertices[v as usize];
    if r.is_cube_corner() {
        return "cube corner";
    }
    match r.kind() {
        0 => "input",
        1 => "edge Steiner",
        2 => "facet Steiner",
        3 => "volume",
        _ => "intersection",
    }
}

/// The prediction's test (d): the closed diametral ball of the stalled subsegment against every vertex of the mesh the
/// refusal left, by brute force.
fn stalled_ball(r: &Refusal) -> Option<Vec<&'static str>> {
    let s = r.stall.as_ref()?;
    let m = r.mesh.as_ref().expect("place_all_diagnosed keeps the refused mesh");
    let [a, b] = s.edge.map(|v| wide(m.position(v)));
    let mut kinds: Vec<&'static str> = (0..m.vertices.len() as u32)
        .filter(|&v| !m.vertices[v as usize].is_free() && !s.edge.contains(&v) && in_ball(&a, &b, &wide(m.position(v))))
        .map(|v| kind_name(m, v))
        .collect();
    kinds.sort_unstable();
    Some(kinds)
}

/// The number of facets around each root edge (its wings).
fn wings(plc: &Plc) -> Vec<u32> {
    let index: HashMap<[u32; 2], usize> = plc.edges.iter().enumerate().map(|(i, &e)| (e, i)).collect();
    let mut out = vec![0; plc.edges.len()];
    for f in &plc.facets {
        let mut uses: HashMap<[u32; 2], u32> = HashMap::new();
        for t in &f.triangles {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *uses.entry([a.min(b), a.max(b)]).or_default() += 1;
            }
        }
        for (e, n) in uses {
            // A boundary edge is used once; a slit inside the facet twice but it is a root edge.
            if let Some(&i) = index.get(&e) {
                out[i] += n;
            }
        }
    }
    out
}

fn median(v: &[u32]) -> u32 {
    let mut s = v.to_vec();
    s.sort_unstable();
    s.get(s.len() / 2).copied().unwrap_or(0)
}

/// Runs a case: the production rebuild (`world::place_all_diagnosed`), Koru lazily with both rule orders and eagerly,
/// the oracle with two insertion orders; (e) is asserted, a placed case is compared facet by facet.
fn measure(case: &Case) -> Row {
    let mut row = Row { group: case.group, name: case.name.clone(), ..Default::default() };
    let refs: Vec<&Surface> = case.surfaces.iter().collect();
    let arr = match intersect(&refs) {
        Ok(a) => a,
        Err(e) => {
            row.production = format!("refused {}", e.rule);
            return row;
        }
    };
    let production = place_all_diagnosed(case.seed, &arr);
    match &production {
        Ok((_, ps)) => {
            row.placed = true;
            row.production_steiner = Some(ps.iter().map(|p| p.stats.steiner_points()).sum());
            row.production = "placed".into();
        }
        Err((k, r)) => {
            // B-5's diagnosis reads arrangements without contacts; B-6's refusals are not classed (docs/bulgular/B-6.md).
            let class = if case.group != "B-6" {
                format!("{:?}", common::stall::diagnose(&arr, &case.surfaces, *k, r).map_or(common::stall::Class::Other, |d| d.class()))
            } else {
                "contact, not classed".into()
            };
            row.production = format!("refused {} ({class})", r.error.rule);
            row.stall = stalled_ball(r);
        }
    }
    let plc = Plc::of_arrangement(&arr);
    let start = Instant::now();
    let lazy = protect(&plc, Arming::Lazy, Order::Batch);
    if let Ok(p) = &lazy {
        let other = protect(&plc, Arming::Lazy, Order::SplitsFirst).unwrap();
        assert_eq!(positions(p), positions(&other), "{}: the rule orders differ", case.name);
        row.depth = p.max_depth();
        row.histogram = p.depth.clone();
        row.fraction = p.fraction_bits;
        row.shell = p.shell_bits;
        row.lazy = p.steiner();
        let wings = wings(&plc);
        row.winged = p.carrier.iter().filter(|c| matches!(c, common::cdt::Carrier::Edge(e) if wings[*e as usize] > 2)).count();
        row.armed = p.armed;
        row.acute = p.acute;
        row.angle = p.min_angle;
        row.lfs = p.min_lfs;
    }
    if let Ok(e) = protect(&plc, Arming::Eager, Order::Batch) {
        row.eager = e.steiner();
    }
    let first = oracle(&plc, &case.scene, Arming::Lazy, 5);
    row.ms = start.elapsed().as_secs_f64() * 1e3;
    row.oracle = Some(match &first {
        Ok(o) => {
            let again = oracle(&plc, &case.scene, Arming::Lazy, 6).unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
            assert_eq!(o.mesh.tet_set(), again.mesh.tet_set(), "{}: the insertion order matters", case.name);
            if let Ok((mesh, _)) = &production {
                same_regions(o, mesh, &case.name);
            }
            row.faces = o.cavities.iter().map(|c| c.faces).collect();
            row.vertices = o.cavities.iter().map(|c| c.vertices).collect();
            Ok(())
        }
        Err(Failure::Koru(why)) => Err(format!("Koru: {why}")),
        Err(e) => Err(format!("{e:?}")),
    });
    row
}

fn print_row(r: &Row) {
    let oracle = match &r.oracle {
        None => "no representation".to_string(),
        Some(Ok(())) => "certified".into(),
        Some(Err(e)) => format!("STOP {e}"),
    };
    println!(
        "{} | {}: production {}{}; oracle {oracle}; depth {} {:?}, fraction bits {}, shell bits {}; Steiner lazy {} ({} on edges with more than two wings) eager {}; armed {} / {} acute; {} cavities, faces median {} max {}, vertices median {} max {}; min angle {:.3} deg, min lfs {:.3e}; {:.0} ms{}",
        r.group,
        r.name,
        r.production,
        r.production_steiner.map_or(String::new(), |s| format!(" ({s} Steiner)")),
        r.depth,
        r.histogram,
        r.fraction,
        r.shell,
        r.lazy,
        r.winged,
        r.eager,
        r.armed,
        r.acute,
        r.faces.len(),
        median(&r.faces),
        r.faces.iter().max().unwrap_or(&0),
        median(&r.vertices),
        r.vertices.iter().max().unwrap_or(&0),
        r.angle,
        r.lfs,
        r.ms,
        r.stall.as_ref().map_or(String::new(), |k| if k.is_empty() { "; stalled ball empty".into() } else { format!("; stalled ball holds {k:?}") }),
    );
}

/// The summary of a group and the stop conditions of T5.15 that the rows can break.
fn summary(group: &str, rows: &[Row]) {
    let rows: Vec<&Row> = rows.iter().filter(|r| r.group == group).collect();
    let certified = rows.iter().filter(|r| matches!(r.oracle, Some(Ok(())))).count();
    let koru = rows.iter().filter(|r| matches!(&r.oracle, Some(Err(e)) if e.starts_with("Koru") && !e.starts_with("Koru: cost"))).count();
    let cost = rows.iter().filter(|r| matches!(&r.oracle, Some(Err(e)) if e.starts_with("Koru: cost"))).count();
    let faces: Vec<u32> = rows.iter().flat_map(|r| r.faces.iter().copied()).collect();
    let vertices: Vec<u32> = rows.iter().flat_map(|r| r.vertices.iter().copied()).collect();
    let sum = |f: &dyn Fn(&Row) -> usize| rows.iter().map(|r| f(r)).sum::<usize>();
    let placed: Vec<&&Row> = rows.iter().filter(|r| r.placed).collect();
    println!(
        "SUMMARY {group}: {} cases, {certified} certified, {koru} past F in Koru, {cost} past Koru's point limit, {} without a representation; depth max {}, fraction bits max {}, shell bits max {}; Steiner of the placed {} production / {} lazy / {} eager, of all {} lazy ({} on edges with more than two wings) / {} eager; armed {} of {} acute; {} cavities, faces median {} max {}, vertices median {} max {}; min angle {:.3} deg, min lfs {:.3e}; oracle {:.0} ms median, {:.0} ms max",
        rows.len(),
        rows.iter().filter(|r| r.oracle.is_none()).count(),
        rows.iter().map(|r| r.depth).max().unwrap_or(0),
        rows.iter().map(|r| r.fraction).max().unwrap_or(0),
        rows.iter().map(|r| r.shell).max().unwrap_or(0),
        placed.iter().map(|r| r.production_steiner.unwrap_or(0) as usize).sum::<usize>(),
        placed.iter().map(|r| r.lazy).sum::<usize>(),
        placed.iter().map(|r| r.eager).sum::<usize>(),
        sum(&|r| r.lazy),
        sum(&|r| r.winged),
        sum(&|r| r.eager),
        sum(&|r| r.armed as usize),
        sum(&|r| r.acute as usize),
        faces.len(),
        median(&faces),
        faces.iter().max().unwrap_or(&0),
        median(&vertices),
        vertices.iter().max().unwrap_or(&0),
        rows.iter().map(|r| r.angle).fold(180.0, f64::min),
        rows.iter().map(|r| r.lfs).fold(f64::INFINITY, f64::min),
        median(&rows.iter().map(|r| r.ms as u32).collect::<Vec<_>>()),
        rows.iter().map(|r| r.ms).fold(0.0, f64::max),
    );
}

/// Measures the cases and stops where T5.15 stops: a facet insertion or a certificate failing on a representation Koru
/// protects (a contradiction with the theory unless the oracle errs).
fn survey(cases: Vec<Case>, groups: &[&str]) -> Vec<Row> {
    let rows: Vec<Row> = cases.iter().map(measure).inspect(print_row).collect();
    for g in groups {
        summary(g, &rows);
    }
    let stops: Vec<String> = rows.iter().filter_map(|r| match &r.oracle {
        Some(Err(e)) if !e.starts_with("Koru") => Some(format!("{}: {e}", r.name)),
        _ => None,
    }).collect();
    assert!(stops.is_empty(), "T5.15's stop condition: {stops:#?}");
    rows
}

#[test]
#[ignore]
fn measure_refusals() {
    // Release, about a minute (T5.15b): the cylinder's 60, 67 and 96, the finer ball's 9 steps and
    // B-6's refused turned touching pairs.
    let cylinder = motion_scene(MotionKind::CylinderTwoBoxes, 100);
    let finer = finer_walk();
    let mut cases = Vec::new();
    for step in [60, 67, 96] {
        cases.push(step_case("refused", &cylinder, step, &[60, 67, 96]));
    }
    for step in FINER_REFUSED {
        cases.push(step_case("refused", &finer, step, &FINER_REFUSED));
    }
    // The turned pairs that intersect and place are not cases; the refused ones are.
    for case in turned_pairs() {
        let refs: Vec<&Surface> = case.surfaces.iter().collect();
        let refused = intersect(&refs).map_or(true, |arr| place_all_diagnosed(SEED, &arr).is_err());
        if refused {
            cases.push(case);
        }
    }
    let rows = survey(cases, &["refused", "B-6"]);
    assert_eq!(rows.len(), 3 + 9 + 7, "the refusals of B-5 and B-6");
    assert!(rows.iter().all(|r| !r.placed), "every refusal is refused by the production rebuild");
}

#[test]
#[ignore]
fn measure_fallbacks() {
    // Release and long (an hour and more: Koru puts up to 2.7 * 10^5 points on a step; T5.15b, K43): the
    // cylinder's 21 fallbacks, the random walk's 19, every fifth of the finer ball's 35. T5.15 measured the cylinder's
    // first eight and stopped (S27).
    let cylinder = motion_scene(MotionKind::CylinderTwoBoxes, 100);
    let walk = motion_scene(MotionKind::RandomWalk, 1000);
    let finer = finer_walk();
    let mut cases = Vec::new();
    for step in CYLINDER_FALLBACKS {
        cases.push(step_case("fallback", &cylinder, step, &[67, 96]));
    }
    for step in WALK_FALLBACKS {
        cases.push(step_case("fallback", &walk, step, &[]));
    }
    for step in FINER_FALLBACKS.iter().skip(4).step_by(5) {
        cases.push(step_case("fallback", &finer, *step, &FINER_REFUSED));
    }
    let rows = survey(cases, &["fallback"]);
    assert!(rows.iter().all(|r| r.placed), "the production rebuild places every fallback");
}

#[test]
#[ignore]
fn measure_the_checks() {
    // Release, about six minutes (T5.15b, the checks): the 94 static scenes and every tenth step of
    // the seven sequences.
    let mut cases: Vec<Case> = static_scenes()
        .into_iter()
        .map(|(name, surfaces)| Case { group: "static", name, surfaces, scene: common::random_points(500, SEED), seed: SEED })
        .collect();
    for kind in [MotionKind::PassBetween, MotionKind::Spin, MotionKind::Swarm, MotionKind::WallCrossing, MotionKind::BallsThrough, MotionKind::CylinderTwoBoxes, MotionKind::BoxInBox] {
        let scene = motion_scene(kind, 100);
        let refused: &[usize] = if kind == MotionKind::CylinderTwoBoxes { &[60, 67, 96] } else { &[] };
        for step in (10..=100).step_by(10).filter(|s| !refused.contains(s)) {
            cases.push(step_case("sequence", &scene, step, refused));
        }
    }
    let rows = survey(cases, &["static", "sequence"]);
    assert!(rows.iter().all(|r| r.placed && matches!(r.oracle, Some(Ok(())))), "every check is placed and certified");
}

// ---------------------------------------------------------------------------------------------------------------------
// T5.20: the cost of edge protection on sample cases (docs/gorevler/T5.20.md; docs/mimari/kanitli-yerlestirme-olcum.md
// "9."): Koru with the diametral ball criterion against the Delaunay criterion, the scene points each rule skips,
// today's rebuild and today's local step.

#[test]
fn the_delaunay_criterion_reaches_one_fixed_point_and_is_certified() {
    for (name, surfaces) in objects() {
        let refs: Vec<&Surface> = surfaces.iter().collect();
        let plc = Plc::of_surfaces(&refs);
        let ball = protect(&plc, Arming::Lazy, Order::Batch).unwrap();
        let lazy = protect_by(&plc, Arming::Lazy, Order::Batch, Criterion::Delaunay).unwrap();
        let other = protect_by(&plc, Arming::Lazy, Order::SplitsFirst, Criterion::Delaunay).unwrap();
        assert_eq!(positions(&lazy), positions(&other), "{name}: the rule orders differ");
        // The ball criterion's fixed point is closed under the Delaunay rules (a leaf with an empty ball is an edge of
        // the mesh), so the Delaunay one lies within it.
        assert!(positions(&lazy).is_subset(&positions(&ball)), "{name}: the Delaunay fixed point is not within the ball one");
        let scene = common::random_points(300, SEED);
        let o = oracle_by(&plc, &scene, Arming::Lazy, Criterion::Delaunay, 5).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let again = oracle_by(&plc, &scene, Arming::Lazy, Criterion::Delaunay, 6).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(o.mesh.tet_set(), again.mesh.tet_set(), "{name}: the insertion order matters");
        let arr = intersect(&refs).unwrap();
        let (mesh, _) = tetra::world::place_all(SEED, &arr).unwrap();
        same_regions(&o, &mesh, name);
        let facets: Vec<FacetGeom> = plc.facets.iter().map(|f| FacetGeom::new(&plc, f)).collect();
        let scene_w: Vec<P> = scene.iter().map(wide).collect();
        let by_ball = scene_skips(&ball, &facets, &scene_w, true).iter().filter(|s| **s).count();
        println!(
            "{name}: Steiner {} with the ball, {} with the Delaunay criterion (armed {} and {} of {} acute); scene points skipped {by_ball} and {} of {}",
            ball.steiner(),
            lazy.steiner(),
            ball.armed,
            lazy.armed,
            lazy.acute,
            o.scene_skipped,
            scene.len()
        );
    }
}

/// The hull of tests/local.rs `local_step_time` among 16,000 scene points (docs/mimari/yerel-guncelleme.md "10."): the
/// scene, and for each step the path today's local update took and the edge and facet Steiner points it put.
fn hull_among_points(steps: usize) -> (MotionScene, Vec<(&'static str, u32, u32)>) {
    let pose = |k: usize| vec![(0u32, Pose { q: axis_angle([0.3, 0.5, 1.0], 0.01 * k as f64), t: [0.02 * k as f64, 0.0, 0.0] })];
    let scene = MotionScene {
        kind: MotionKind::PassBetween,
        seed: 31,
        points: 16_000,
        objects: vec![object_scene(ObjectKind::RandomConvex, 5000, 1).remove(0)],
        steps: (1..=steps).map(pose).collect(),
    };
    let mut w = World::new(scene.seed);
    w.set_mode(UpdateMode::Local);
    w.add_object(scene.objects[0].clone()).unwrap();
    w.set_scene(scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap()).unwrap();
    w.build(None).unwrap();
    let mut local = Vec::new();
    for step in &scene.steps {
        w.set_poses(step).unwrap();
        let stats = &w.placements()[0].stats;
        local.push((w.report().unwrap().mode.name(), stats.edge_steiner, stats.facet_steiner));
    }
    (scene, local)
}

fn koru_line(p: &Protection) -> String {
    format!("{} Steiner, depth {}, fraction bits {}, armed {} / {}", p.steiner(), p.max_depth(), p.fraction_bits, p.armed, p.acute)
}

/// Runs a sample case of T5.20 and prints its row: the production rebuild; Koru with the ball criterion and the scene
/// points its rule skips (without the mesh: T5.15 certified that flow), unless `ball` is false; the oracle with the
/// Delaunay criterion, compared with production facet by facet when that placed. Returns the Steiner points of the
/// three (None where one did not finish) and the Delaunay oracle's failure outside Koru, if any.
fn compare(case: &Case, ball: bool, note: &str) -> ([Option<usize>; 3], Option<String>) {
    let refs: Vec<&Surface> = case.surfaces.iter().collect();
    let arr = match intersect(&refs) {
        Ok(a) => a,
        Err(e) => {
            println!("{} | {}: no representation ({})", case.group, case.name, e.rule);
            return ([None; 3], None);
        }
    };
    let production = place_all_diagnosed(case.seed, &arr);
    let (production_line, production_steiner) = match &production {
        Ok((_, ps)) => {
            let s: u32 = ps.iter().map(|p| p.stats.steiner_points()).sum();
            (format!("placed, {s} Steiner"), Some(s as usize))
        }
        Err((_, r)) => (format!("refused {}", r.error.rule), None),
    };
    let plc = Plc::of_arrangement(&arr);
    let facets: Vec<FacetGeom> = plc.facets.iter().map(|f| FacetGeom::new(&plc, f)).collect();
    let scene_w: Vec<P> = case.scene.iter().map(wide).collect();
    let mut ball_steiner = None;
    let ball_line = if ball {
        let start = Instant::now();
        match protect(&plc, Arming::Lazy, Order::Batch) {
            Ok(p) => {
                ball_steiner = Some(p.steiner());
                let skipped = scene_skips(&p, &facets, &scene_w, true).iter().filter(|s| **s).count();
                format!("{}, scene skipped {skipped} / {}, {:.0} ms", koru_line(&p), case.scene.len(), start.elapsed().as_secs_f64() * 1e3)
            }
            Err(e) => format!("STOP {e}"),
        }
    } else {
        "not run".into()
    };
    let start = Instant::now();
    let o = oracle_by(&plc, &case.scene, Arming::Lazy, Criterion::Delaunay, 5);
    let ms = start.elapsed().as_secs_f64() * 1e3;
    let mut delaunay_steiner = None;
    let mut stop = None;
    let delaunay_line = match &o {
        Ok(o) => {
            if let Ok((mesh, _)) = &production {
                same_regions(o, mesh, &case.name);
            }
            delaunay_steiner = Some(o.protection.steiner());
            let faces: Vec<u32> = o.cavities.iter().map(|c| c.faces).collect();
            format!(
                "certified; {}, scene skipped {} / {}; {} cavities, faces median {} max {}; {ms:.0} ms ({:?})",
                koru_line(&o.protection),
                o.scene_skipped,
                case.scene.len(),
                faces.len(),
                median(&faces),
                faces.iter().max().unwrap_or(&0),
                o.ms.map(|x| x.round())
            )
        }
        Err(Failure::Koru(why)) => format!("STOP Koru: {why} ({ms:.0} ms)"),
        Err(e) => {
            stop = Some(format!("{}: {e:?}", case.name));
            format!("STOP {e:?}")
        }
    };
    // A third rule for the scene points: they are input to Koru as isolated vertices of X (those at a vertex or on a
    // facet left out). None is skipped; the leaves they spoil are split instead.
    let input_line = if case.scene.is_empty() {
        String::new()
    } else {
        let mut x = plc.clone();
        let at: HashSet<Point> = x.vertices.iter().copied().collect();
        let on_facet = |w: &P| facets.iter().any(|g| (0..3).all(|k| g.lo[k] <= w[k] && w[k] <= g.hi[k]) && g.on_plane(w) && g.holds(w));
        x.vertices.extend(case.scene.iter().zip(&scene_w).filter(|(p, w)| !at.contains(*p) && !on_facet(w)).map(|(p, _)| *p));
        let by_ball = if ball { protect(&x, Arming::Lazy, Order::Batch).map_or_else(|e| format!("STOP {e}"), |p| koru_line(&p)) } else { "not run".into() };
        let start = Instant::now();
        let by_delaunay = match oracle_by(&x, &[], Arming::Lazy, Criterion::Delaunay, 5) {
            Ok(o) => format!("certified; {}; {:.0} ms", koru_line(&o.protection), start.elapsed().as_secs_f64() * 1e3),
            Err(Failure::Koru(why)) => format!("STOP Koru: {why}"),
            Err(e) => {
                stop.get_or_insert(format!("{} with the scene points as input: {e:?}", case.name));
                format!("STOP {e:?}")
            }
        };
        format!("; scene points as input: ball: {by_ball}; Delaunay: {by_delaunay}")
    };
    println!(
        "{} | {}: {} vertices, {} root edges, {} facets{note}; production {production_line}; ball: {ball_line}; Delaunay: {delaunay_line}{input_line}",
        case.group,
        case.name,
        plc.vertices.len(),
        plc.edges.len(),
        plc.facets.len()
    );
    ([production_steiner, ball_steiner, delaunay_steiner], stop)
}

#[test]
#[ignore]
fn measure_the_criteria() {
    // Release, a few minutes (docs/gorevler/T5.20.md "c.", "d."): sample cases only (K43).
    let mut cases: Vec<(Case, bool, String)> = Vec::new();
    for (name, surfaces) in objects() {
        cases.push((Case { group: "object", name: name.into(), surfaces, scene: common::random_points(300, SEED), seed: SEED }, true, String::new()));
    }
    let chosen = [
        "corner into a box",
        "turned boxes",
        "icosphere through a box wall 2",
        "icospheres overlapping by 0.5",
        "cylinder through a box",
        "three icospheres",
        "box through Schönhardt",
        "near coincidence (k = 4)",
    ];
    let statics = static_scenes();
    for name in chosen {
        let (name, surfaces) = statics.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no static scene {name}")).clone();
        cases.push((Case { group: "static", name, surfaces, scene: common::random_points(500, SEED), seed: SEED }, true, String::new()));
    }
    // Two touching pairs: the first and one of the middle.
    for k in [16, 60] {
        let (name, surfaces) = statics[k].clone();
        cases.push((Case { group: "static", name, surfaces, scene: common::random_points(500, SEED), seed: SEED }, true, String::new()));
    }
    for kind in [MotionKind::PassBetween, MotionKind::Swarm, MotionKind::BallsThrough, MotionKind::CylinderTwoBoxes, MotionKind::BoxInBox] {
        cases.push((step_case("sequence", &motion_scene(kind, 100), 50, &[]), true, String::new()));
    }
    let cylinder = motion_scene(MotionKind::CylinderTwoBoxes, 100);
    for step in [60, 67, 96] {
        cases.push((step_case("refused", &cylinder, step, &[60, 67, 96]), true, String::new()));
    }
    let finer = finer_walk();
    for step in [46, 195] {
        cases.push((step_case("refused", &finer, step, &FINER_REFUSED), true, String::new()));
    }
    // The cylinder's fallback T5.15 stopped at (270,724 points with the ball criterion): the Delaunay criterion only.
    cases.push((step_case("fallback", &cylinder, 37, &[67, 96]), false, String::new()));
    // B-6's budget refusals: the ball criterion stops in all six (T5.15); the Delaunay criterion only.
    for case in turned_pairs() {
        let refs: Vec<&Surface> = case.surfaces.iter().collect();
        if intersect(&refs).is_ok_and(|arr| place_all_diagnosed(SEED, &arr).is_err()) {
            cases.push((case, false, String::new()));
        }
    }
    // The hull among the scene points, with today's local step.
    let (hull, local) = hull_among_points(20);
    for step in [1, 10, 20] {
        let (path, edge, facet) = local[step - 1];
        cases.push((step_case("hull", &hull, step, &[]), true, format!("; today's local step ({path}) {edge} edge + {facet} facet Steiner")));
    }
    let mut stops = Vec::new();
    let mut totals: HashMap<&'static str, [usize; 4]> = HashMap::new();
    for (case, ball, note) in &cases {
        let ([production, by_ball, by_delaunay], stop) = compare(case, *ball, note);
        stops.extend(stop);
        // The totals of the cases all three finished.
        if let (Some(p), Some(b), Some(d)) = (production, by_ball, by_delaunay) {
            let t = totals.entry(case.group).or_default();
            *t = [t[0] + 1, t[1] + p, t[2] + b, t[3] + d];
        }
    }
    for group in ["object", "static", "sequence", "hull"] {
        let t = totals.get(group).copied().unwrap_or_default();
        println!("SUMMARY {group}: {} cases all three finished; Steiner production {} / ball {} / Delaunay {}", t[0], t[1], t[2], t[3]);
    }
    assert!(stops.is_empty(), "T5.20's stop condition: {stops:#?}");
}
