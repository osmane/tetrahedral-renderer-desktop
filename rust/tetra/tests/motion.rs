//! Motion and rebuilding (T5.1a; docs/mimari/hareket.md "8. Doğrulama", docs/gorevler/T5.1.md "Kabul"). Three motion
//! sequences of 100 steps (`scenes::motion_scene`): every step is applied by rebuilding the mesh; L2 has no error; the
//! mesh digest equals that of an independent world built straight at the same poses (no history is carried) and the
//! same sequence gives the same digests twice. Rejected steps leave the poses, the mesh and the step count. Keys:
//! an input vertex resolves to its posed position, a scene point stays, a Steiner point is gone after a step. Every
//! tenth step of (i) and (ii): a camera's visible parts equal exact ray casting (10⁴ directions), and 10³ vertex pairs
//! equal the convex oracle (i) or the mesh of another seed at the same poses (ii, the Schönhardt prism).
//!
//! The four crossing sequences of T5.2b2 (arsiv/gorevler/T5.2.md; `crossing_sequence`): at every step L2 is clean,
//! the digest is that of the mesh built from the core's parts, and the overlaps and their events are the brute force's
//! on the posed surfaces (`common::placed::oracle_overlaps`). Every step is applied (T5.16, the full step): the steps
//! of the cylinder that leave an object out of the mesh are pinned with the object and the class of the refusal
//! (docs/bulgular/B-5.md, K35); a starved step and the turned touching pairs of B-6 are applied the same way.
//!
//! The digests of every step (with the object out of the mesh and its rule, if any) are pinned in
//! tools/test/fixtures/hareket.txt, which tools/test/hareket.test.js checks against the Wasm build (run the sequence
//! tests with --nocapture to print them after a deliberate change).

mod common;

use std::sync::Arc;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::time::Instant;

use common::crossing::{TURNS, touching_pairs, turned_together};
use common::oracle::{Convex, Ray, RayCaster, directions, oracle, pairs, seen_in};
use common::placed::{check_owners, check_placed, expected_events, oracle_overlaps};
use common::stall::{self, Class};
use tetra::audit;
use tetra::error::MeshError;
use tetra::grid::Point;
use tetra::intersect::intersect_parts as intersect;
use tetra::mesh::{Mesh, VertexId};
use tetra::ops::{Inserter, brio_order};
use tetra::recover::place_object;
use tetra::rng::Rng;
use tetra::scenes::{MotionKind, MotionScene, ObjectKind, SceneKind, axis_angle, motion_scene, object_scene, scene_points};
use tetra::surface::ObjectInput;
use tetra::surface::{Surface, prepare_scene};
use tetra::visibility::{Camera, Eye, Frustum, PartView, Visibility};
use tetra::world::{HeldVertex, Overlap, OverlapChange, Pose, Relation, UpdateMode, VertexKey, World, place_all_diagnosed, prepare_posed, rotation_centre};

const STEPS: u32 = 100;
const FIXTURE: &str = include_str!("../../../tools/test/fixtures/hareket.txt");

/// The world of a motion scene at rest with its scene points, meshed with `seed` (the scene's own seed normally). It
/// rebuilds every step: these sequences pin the rebuild, the oracle of the local update (tests/local.rs).
fn world_of(scene: &MotionScene, seed: u64) -> World {
    let mut w = World::new(seed);
    w.set_mode(UpdateMode::Rebuild);
    for r in w.add_objects(scene.objects.clone()) {
        r.unwrap_or_else(|e| panic!("{e}"));
    }
    w.set_scene(scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap()).unwrap();
    w.build(None).unwrap();
    w
}

/// Every pose of a world as one step.
fn all_poses(w: &World) -> Vec<(u32, Pose)> {
    w.poses().iter().enumerate().map(|(k, &p)| (k as u32, p)).collect()
}

/// A world built straight at the poses of `w` (one step from rest).
fn direct(scene: &MotionScene, w: &World, seed: u64) -> World {
    let mut d = world_of(scene, seed);
    d.set_poses(&all_poses(w)).unwrap_or_else(|e| panic!("{e}"));
    d
}

/// The mesh of a scene at given poses built without a world, from the core's parts: the mapping of the rest geometry
/// (K14), each object's representation at its pose (`world::prepare_posed`, K30) placed in id order, then the scene
/// points in BRIO order (those on a vertex or a constraint skipped).
fn direct_mesh(scene: &MotionScene, poses: &[Pose], seed: u64) -> Mesh {
    let mut mesh = Mesh::new_cube(seed);
    let mut ins = Inserter::new(seed);
    for (k, surface) in posed_surfaces(scene, poses).iter().enumerate() {
        place_object(&mut mesh, &mut ins, k as u32, surface).unwrap_or_else(|e| panic!("{e}"));
    }
    add_points(&mut mesh, scene, seed);
    mesh
}

/// The mesh of a crossing scene at given poses built without a world (T5.2b2): the posed surfaces as in `direct_mesh`
/// (an empty one in the place of each object in `out`, which the mesh does not hold), their intersections
/// (`intersect`), the representations placed in id order (`world::place_all`), then the scene points in BRIO order. A
/// refused step gives the placement's error.
fn direct_crossing_mesh(scene: &MotionScene, poses: &[Pose], out: &[u32], seed: u64) -> Result<Mesh, MeshError> {
    let mut surfaces = posed_surfaces(scene, poses);
    out.iter().for_each(|&o| surfaces[o as usize] = Surface::empty());
    let refs: Vec<&Surface> = surfaces.iter().collect();
    let (mut mesh, _) = tetra::world::place_all(seed, &intersect(&refs)?).map_err(|(_, e)| e)?;
    add_points(&mut mesh, scene, seed);
    Ok(mesh)
}

/// The mapping of the rest geometry (K14) and each object's prepared surface at its pose (`world::prepare_posed`;
/// broken polygons as stars, K30).
fn posed_surfaces(scene: &MotionScene, poses: &[Pose]) -> Vec<Surface> {
    let (map, rest) = prepare_scene(&scene.objects).unwrap();
    let posed = |(k, o): (usize, &ObjectInput)| {
        let (posed, _) = prepare_posed(&map, o, &rest[k], &poses[k], rotation_centre(&o.positions));
        Arc::unwrap_or_clone(posed.surface.unwrap_or_else(|| panic!("{}", o.name)))
    };
    scene.objects.iter().enumerate().map(posed).collect()
}

/// The scene points in BRIO order; those on a vertex or a constraint are skipped.
fn add_points(mesh: &mut Mesh, scene: &MotionScene, seed: u64) {
    let mut ins = Inserter::new(seed);
    for p in brio_order(&scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap(), seed) {
        match ins.insert_point(mesh, p, None, 0, -1, -1) {
            Ok(_) | Err(MeshError { rule: "ayni-konum" | "kisit-ustu", .. }) => {}
            Err(e) => panic!("{e}"),
        }
    }
}

fn surfaces(w: &World) -> Vec<Surface> {
    w.prepared().iter().map(|p| p.surface.as_deref().unwrap().clone()).collect()
}

/// The posed surfaces of the objects the mesh holds, an empty one in the place of each object out of the mesh: what
/// the oracles of a step see (T5.16).
fn surfaces_in_mesh(w: &World) -> Vec<Surface> {
    let mut all = surfaces(w);
    w.unmeshed().iter().for_each(|u| all[u.object as usize] = Surface::empty());
    all
}

/// The grid point of input vertex i of object o at its pose.
fn posed(w: &World, o: u32, i: u32) -> Point {
    let input = &w.objects()[o as usize];
    let p = w.poses()[o as usize].apply(&input.positions[i as usize..=i as usize], w.centre(o))[0];
    w.map().unwrap().to_grid(p).unwrap()
}

/// L2 has no error-level violation (constraints make `kisitli-delaunay` a warning).
fn assert_l2(mesh: &Mesh, what: &str) {
    let violations = audit::audit(mesh, 2);
    let errors = audit::errors(&violations);
    assert!(errors.is_empty(), "{what}: {errors:#?}");
}

/// The vertex keys of a step: each object's input vertex 0 at its posed position, a scene point at its point, and a
/// held Steiner point gone. Returns the Steiner point held for the next step, if there is one.
fn check_keys(w: &World, held_steiner: Option<HeldVertex>, what: &str) -> (Option<HeldVertex>, bool) {
    for o in 0..w.objects().len() as u32 {
        let v = w.vertex_by_key(VertexKey::Input { object: o, vertex: 0 }).unwrap();
        assert_eq!(*w.mesh().position(v), posed(w, o, 0), "{what}: object {o}");
        // The key names the first input vertex welded into that vertex.
        let s = w.prepared()[o as usize].surface.as_ref().unwrap();
        assert_eq!(w.vertex_key(v), Some(VertexKey::Input { object: o, vertex: s.source[s.vertex_of[0] as usize] }), "{what}");
    }
    for i in [0, 17, 101] {
        if let Some(v) = w.vertex_by_key(VertexKey::ScenePoint(i)) {
            assert_eq!(w.mesh().position(v), w.scene_point(i).unwrap(), "{what}: scene point {i}");
            assert_eq!(w.vertex_key(v), Some(VertexKey::ScenePoint(i)));
        }
    }
    let gone = held_steiner.map(|h| {
        let e = w.resolve(&h).unwrap_err();
        assert_eq!(e.rule, "kose-yok", "{what}: {e}");
    });
    let steiner = (8..w.mesh().vertices.len() as VertexId).find(|&v| w.vertex_key(v).is_none()).map(|v| w.hold(v));
    if let Some(h) = steiner {
        assert_eq!(w.resolve(&h), Ok(h.vertex), "{what}: a held vertex stays until the objects move");
    }
    (steiner, gone.is_some())
}

/// The centres of star representations (K30): vertices of an object's surface past its input positions. They have
/// no key. Returns their number.
fn star_centres(w: &World, what: &str) -> u32 {
    let mut count = 0;
    for (o, (p, placement)) in w.prepared().iter().zip(w.placements()).enumerate() {
        let s = p.surface.as_ref().unwrap();
        let inputs = w.objects()[o].positions.len() as u32;
        for (k, &source) in s.source.iter().enumerate() {
            if source >= inputs {
                assert_eq!(w.vertex_key(placement.vertices[k]), None, "{what}: a star centre has no key");
                count += 1;
            }
        }
    }
    count
}

/// The camera of a checked step: its eye is input vertex 0 of `object`, held by its key; it looks along `look`.
fn camera_check(w: &World, object: u32, look: [f64; 3], view: &mut PartView, what: &str) -> (u32, u32) {
    let held = w.hold(w.vertex_by_key(VertexKey::Input { object, vertex: 0 }).unwrap());
    let eye = w.resolve(&held).unwrap();
    assert_eq!(*w.mesh().position(eye), posed(w, object, 0), "{what}: the eye is where the vertex is posed");
    let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, [0.0, 0.0, 1.0], PI / 3.0, 1.5).unwrap() };
    let stats = view.view(w.mesh(), &camera).unwrap();
    assert_eq!((stats.conflicts, stats.unresolved), (0, 0), "{what}: {stats:?}");
    let caster = RayCaster::new(w.mesh().position(eye), &surfaces_in_mesh(w), w.placements());
    let mut rng = Rng::new(0x5eed ^ eye as u64);
    let (mut counted, mut hits) = (0, 0);
    for d in directions(&camera.frustum, 10_000, &mut rng) {
        let expected = match caster.cast(&d) {
            Ray::Boundary => continue,
            Ray::Hit(f) => std::collections::BTreeSet::from([f]),
            Ray::Nothing => std::collections::BTreeSet::new(),
        };
        let Some(seen) = seen_in(view, &d) else { continue };
        assert_eq!(seen, expected, "{what}: direction {d:?}");
        counted += 1;
        hits += !expected.is_empty() as u32;
    }
    (counted, hits)
}

/// 10³ vertex pairs against the convex oracle; every object in the mesh must be exactly convex (no vertex beyond a
/// facet plane). Returns the number of pairs.
fn convex_pairs(w: &World, vis: &mut Visibility, what: &str) -> u32 {
    let mesh = w.mesh();
    let meshed: Vec<(usize, Surface)> = surfaces_in_mesh(w).into_iter().enumerate().filter(|(_, s)| !s.triangles.is_empty()).collect();
    let convex: Vec<Convex> = meshed.iter().map(|(k, s)| Convex::of(mesh, &w.placements()[*k], s)).collect();
    for (c, (k, s)) in convex.iter().zip(&meshed) {
        assert!(s.vertices.iter().all(|p| c.values(p).all(|v| v <= 0)), "{what}: object {k} is not convex");
    }
    let tested = pairs(mesh, &convex, 1000, 0x9a1 ^ mesh.digest());
    for &(a, b) in &tested {
        let sight = vis.visible(mesh, a, b).unwrap().visible();
        assert_eq!(sight, oracle(&convex, mesh.position(a), mesh.position(b)), "{what}: {a} -> {b}");
    }
    tested.len() as u32
}

/// 10³ vertex pairs against the mesh of another seed at the same poses, on the positions both meshes share.
fn two_mesh_pairs(scene: &MotionScene, w: &World, vis: &mut Visibility, what: &str) -> u32 {
    let other = direct_mesh(scene, w.poses(), scene.seed + 1000);
    let (m1, m2) = (w.mesh(), &other);
    let at: BTreeMap<Point, VertexId> = (0..m2.vertices.len() as VertexId).map(|v| (*m2.position(v), v)).collect();
    let mut vis2 = Visibility::new(scene.seed + 1000);
    let mut rng = Rng::new(0x2e5 ^ m1.digest());
    let n = m1.vertices.len() as u64;
    let mut compared = 0;
    while compared < 1000 {
        let (a, b) = (rng.below(n) as VertexId, rng.below(n) as VertexId);
        let (Some(&a2), Some(&b2)) = (at.get(m1.position(a)), at.get(m1.position(b))) else { continue };
        if a == b {
            continue;
        }
        let sight = vis.visible(m1, a, b).unwrap().visible();
        assert_eq!(sight, vis2.visible(m2, a2, b2).unwrap().visible(), "{what}: {:?} -> {:?}", m1.position(a), m1.position(b));
        compared += 1;
    }
    compared
}

/// Runs a sequence; with `checks` every step is audited and compared with a direct world, keys are followed and every
/// tenth step's visibility is compared with the oracles. Returns the digest after every step.
fn run(kind: MotionKind, checks: bool) -> Vec<u64> {
    let scene = motion_scene(kind, STEPS);
    let mut w = world_of(&scene, scene.seed);
    let (mut view, mut vis) = (PartView::new(scene.seed), Visibility::new(scene.seed));
    let mut digests = Vec::with_capacity(scene.steps.len());
    let (mut held, mut gone, mut rays, mut hits, mut pairs_checked, mut stars) = (None, 0, 0, 0, 0, 0);
    let start = Instant::now();
    for (k, step) in scene.steps.iter().enumerate() {
        let what = format!("{} step {}", kind.name(), k + 1);
        assert_eq!(w.set_poses(step).unwrap_or_else(|e| panic!("{what}: {e}")), k as u32 + 1);
        common::compare::same_as_oracle(&w, &what);
        digests.push(w.mesh().digest());
        if !checks {
            continue;
        }
        assert_l2(w.mesh(), &what);
        assert_eq!(direct_mesh(&scene, w.poses(), scene.seed).digest(), w.mesh().digest(), "{what}: no history is carried");
        let (next, was_gone) = check_keys(&w, held, &what);
        (held, gone) = (next, gone + was_gone as u32);
        stars += star_centres(&w, &what);
        if k % 10 == 9 {
            let (eye_object, look) = match kind {
                MotionKind::PassBetween => (2, [1.0, 0.3, 0.2]),
                MotionKind::Spin => (0, [1.0, 0.1, 0.05]),
                // The cylinder's vertex looks down at the box and the icosphere.
                MotionKind::Swarm => (2, [0.1, -1.0, 0.2]),
                other => unreachable!("{} is not a sequence of T5.1", other.name()),
            };
            let (counted, seen) = camera_check(&w, eye_object, look, &mut view, &what);
            (rays, hits) = (rays + counted, hits + seen);
            pairs_checked += match kind {
                MotionKind::PassBetween => convex_pairs(&w, &mut vis, &what),
                _ => two_mesh_pairs(&scene, &w, &mut vis, &what),
            };
        }
    }
    if checks {
        assert_eq!(direct(&scene, &w, scene.seed).mesh().digest(), w.mesh().digest(), "{}: a world built at the last poses", kind.name());
        println!(
            "{}: {} steps, {} tets at the end, {:.0} ms per checked step; {rays} rays ({hits} hits) and {pairs_checked} pairs agree; {gone} keyless vertices gone after a step; {stars} star centres",
            kind.name(),
            scene.steps.len(),
            w.mesh().tet_count(),
            start.elapsed().as_secs_f64() * 1e3 / scene.steps.len() as f64
        );
        assert!(gone > 0 || kind == MotionKind::PassBetween, "{}: a Steiner point was held across a step", kind.name());
        assert!(rays > 50_000 && hits > 0, "{}: {rays} rays, {hits} hits", kind.name());
        assert!(kind != MotionKind::Swarm || stars > 0, "swarm: the turned fan caps are stars (K30)");
    }
    digests
}

/// A sequence checked step by step, run twice, and compared with the digests of tools/test/fixtures/hareket.txt (which
/// tools/test/hareket.test.js checks in Wasm; --nocapture prints the rows after a deliberate change).
fn sequence(kind: MotionKind) {
    let first = run(kind, true);
    assert_eq!(first.len(), STEPS as usize);
    assert_eq!(run(kind, false), first, "{}: the same sequence gives the same digests", kind.name());
    let mut mismatches = Vec::new();
    for (k, d) in first.iter().enumerate() {
        println!("{} {} {d:016x}", kind as u32, k + 1);
    }
    for line in FIXTURE.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [row_kind, step] = [0, 1].map(|i| f[i].parse::<usize>().unwrap());
        if row_kind == kind as usize && f[2] != format!("{:016x}", first[step - 1]) {
            mismatches.push(format!("{line} -> {:016x}", first[step - 1]));
        }
    }
    assert!(mismatches.is_empty(), "{}: digests differ from the fixture: {mismatches:#?}", kind.name());
}

/// The fixture's row for a step of a kind: the digest after it, then `object:rule` for an object out of the mesh.
fn fixture_rows(kind: MotionKind) -> BTreeMap<usize, String> {
    FIXTURE
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .filter(|f| f[0].parse::<u32>().unwrap() == kind as u32)
        .map(|f| (f[1].parse().unwrap(), f[2..].join(" ")))
        .collect()
}

/// Overlap events with their steps.
type Events = Vec<(usize, OverlapChange, Overlap)>;

/// The steps of a crossing sequence that leave an object out of the mesh (T5.16) in a world without the deep rung,
/// each with the object and the class of the refusal that the step with every object meets within the grid's depth
/// (docs/bulgular/B-5.md; reported and pinned, K35). With the deep rung no step leaves an object out (T6.16c).
fn unmeshed_steps(kind: MotionKind, deep: bool) -> Vec<(usize, u32, Class)> {
    match kind {
        MotionKind::CylinderTwoBoxes if !deep => vec![(60, 2, Class::Recovery), (67, 2, Class::ShallowKink), (96, 2, Class::ShallowKink)],
        _ => Vec::new(),
    }
}

/// The overlaps of the objects in the mesh by brute force on their posed surfaces (`oracle_overlaps`), with the
/// objects' own ids.
fn overlaps_of_meshed(w: &World, what: &str) -> Vec<Overlap> {
    let posed = surfaces(w);
    let meshed: Vec<u32> = (0..posed.len() as u32).filter(|&o| w.unmeshed().iter().all(|u| u.object != o)).collect();
    let refs: Vec<&Surface> = meshed.iter().map(|&o| &posed[o as usize]).collect();
    let found = oracle_overlaps(&refs).unwrap_or_else(|| panic!("{what}: a contact"));
    found.into_iter().map(|o| Overlap { objects: o.objects.map(|x| meshed[x as usize]), relation: o.relation }).collect()
}

/// A crossing sequence of T5.2b2 (arsiv/gorevler/T5.2.md), checked at every step. Every step is applied (T5.16, the
/// full step). L2 is clean, every facet is marked and every segment protected with its wings; the digest is that of
/// the mesh built from the core's parts at the same poses without the objects out of the mesh (no history is carried);
/// the overlaps (the world's and the step report's) are the brute force's on the posed surfaces of the objects in the
/// mesh and the step's events are the oracle's, each pair against its last observed state; every tenth step the owner
/// sets are the ray parity of the representations. With the deep rung (`deep`, a world's default) every object is
/// placed at every step; without it a step that leaves an object out took two attempts and names one
/// object with `ek-nokta-butcesi`: the step with every object is refused at that object by the same rule and classed
/// (`common::stall`); no key of the object resolves; the next step has it back. These steps, their objects and classes
/// are pinned, the row of every step without an object out equals tools/test/fixtures/hareket.txt (the digest;
/// tools/test/hareket.test.js checks Wasm) and a world built straight at the last poses has the last digest.
/// At such a step the objects left are seen as if the object were not there: a camera at a vertex of the first and of
/// the last of them sees what exact ray casting at their surfaces sees (10⁴ directions each), and 10³ vertex pairs see
/// each other as the convex oracle of these objects says. Returns the events with their steps and the overlaps of the
/// steps by relation.
fn crossing_sequence(kind: MotionKind, deep: bool) -> (Events, BTreeMap<Relation, u32>) {
    let scene = motion_scene(kind, STEPS);
    let mut w = world_of(&scene, scene.seed);
    w.set_deep_rung(deep);
    // The last observed overlap of each pair.
    let mut known = overlaps_of_meshed(&w, "at rest");
    assert_eq!(w.overlaps(), known, "{}: at rest", kind.name());
    let (mut rows, mut unmeshed, mut changes) = (BTreeMap::new(), Vec::new(), Vec::new());
    let mut relations: BTreeMap<Relation, u32> = BTreeMap::new();
    let (mut view, mut vis) = (PartView::new(scene.seed), Visibility::new(scene.seed));
    let start = Instant::now();
    for (k, step) in scene.steps.iter().enumerate() {
        let what = format!("{} step {}", kind.name(), k + 1);
        assert_eq!(w.set_poses(step).unwrap_or_else(|e| panic!("{what}: {e}")), k as u32 + 1, "{what}: every step is applied");
        common::compare::same_as_oracle(&w, &what);
        let digest = w.mesh().digest();
        let report = w.report().unwrap().clone();
        let out: Vec<u32> = w.unmeshed().iter().map(|u| u.object).collect();
        assert_eq!((report.unmeshed.as_slice(), report.rejected.as_ref()), (w.unmeshed(), None), "{what}");
        check_placed(w.mesh(), &what, !w.contacts().is_empty());
        let direct = direct_crossing_mesh(&scene, w.poses(), &out, scene.seed).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(direct.digest(), digest, "{what}: no history is carried");
        let after = overlaps_of_meshed(&w, &what);
        let events: Vec<(OverlapChange, Overlap)> = report.events.iter().map(|e| (e.change, e.overlap)).collect();
        assert_eq!(w.overlaps(), after, "{what}");
        // A pair with an object out of the mesh is not observed: its last state is kept for the step that brings it back.
        let (carried, seen): (Vec<Overlap>, Vec<Overlap>) = known.iter().copied().partition(|o| o.objects.iter().any(|x| out.contains(x)));
        assert_eq!(events, expected_events(&seen, &after), "{what}");
        if k % 10 == 9 {
            let reps: Vec<&Surface> = (0..scene.objects.len() as u32).map(|o| w.representation(o)).collect();
            check_owners(w.mesh(), &reps, &what);
        }
        after.iter().for_each(|o| *relations.entry(o.relation).or_default() += 1);
        changes.extend(events.into_iter().map(|(change, o)| (k + 1, change, o)));
        known = after.into_iter().chain(carried).collect();
        if out.is_empty() {
            assert_eq!(report.attempts, 1, "{what}");
            rows.insert(k + 1, format!("{digest:016x}"));
            continue;
        }
        let [u] = w.unmeshed() else { panic!("{what}: {:?} are out of the mesh", w.unmeshed()) };
        assert_eq!((u.error.rule, report.attempts), ("ek-nokta-butcesi", 2), "{what}: {}", u.error);
        assert!(u.error.to_string().starts_with(&format!("ek-nokta-butcesi: {}: step {}: ", scene.objects[u.object as usize].name, k + 1)), "{what}: {}", u.error);
        assert!(w.representation(u.object).triangles.is_empty() && !report.affected.contains(&u.object), "{what}");
        assert_eq!(w.vertex_by_key(VertexKey::Input { object: u.object, vertex: 0 }), None, "{what}: no key of the object resolves");
        // The step with every object is refused within the grid's depth, at this object.
        let owned = surfaces(&w);
        let arr = intersect(&owned.iter().collect::<Vec<_>>()).unwrap();
        let (o, r) = place_all_diagnosed(scene.seed, &arr).expect_err("the step with every object is refused");
        assert!(o as u32 == u.object && r.error.rule == u.error.rule && u.error.message.ends_with(&r.error.message), "{what}: {} is not object {o}'s {}", u.error, r.error);
        let class = stall::diagnose(&arr, &owned, o, &r).map_or(Class::Other, |d| d.class());
        // The objects left are seen as if the object were not in the scene.
        let meshed: Vec<u32> = (0..scene.objects.len() as u32).filter(|&x| x != u.object).collect();
        let (first, last) = (meshed[0], *meshed.last().unwrap());
        let (up, down) = camera_check(&w, first, [0.2, 0.1, 1.0], &mut view, &what);
        let (back, _) = camera_check(&w, last, [0.2, 0.1, -1.0], &mut view, &what);
        let pairs = convex_pairs(&w, &mut vis, &what);
        println!("{what}: without object {}: {up} and {back} directions of two cameras ({down} hits from the first), {pairs} pairs", u.object);
        assert!(up > 9000 && back > 9000 && pairs > 900, "{what}");
        unmeshed.push((k + 1, u.object, class));
    }
    assert_eq!(direct(&scene, &w, scene.seed).mesh().digest(), w.mesh().digest(), "{}: a world built at the last poses", kind.name());
    println!(
        "{}: {} steps applied, {:.0} ms per checked step; an object out of the mesh at {unmeshed:?}; overlaps per step {relations:?}; events {changes:?}",
        kind.name(),
        w.steps(),
        start.elapsed().as_secs_f64() * 1e3 / scene.steps.len() as f64
    );
    for (step, row) in &rows {
        println!("{} {step} {row}", kind as u32);
    }
    assert_eq!(unmeshed, unmeshed_steps(kind, deep), "{}: the steps with an object out of the mesh, the objects and the classes", kind.name());
    let fixture = fixture_rows(kind);
    let mismatches: Vec<String> = rows.iter().filter(|(s, r)| fixture.get(s) != Some(r)).map(|(s, r)| format!("step {s}: {:?} -> {r}", fixture.get(s))).collect();
    assert!(mismatches.is_empty(), "{}: rows differ from the fixture: {mismatches:#?}", kind.name());
    (changes, relations)
}

#[test]
fn pass_between() {
    sequence(MotionKind::PassBetween);
}

#[test]
fn spin() {
    sequence(MotionKind::Spin);
}

#[test]
fn swarm() {
    sequence(MotionKind::Swarm);
}

/// A crossing sequence (`crossing_sequence`) with its events pinned (step, change, pair; each pair starts and ends
/// crossing a wall, so every event's relation is crossing) and the overlaps of its placed steps that are crossing and
/// containing.
fn crossing(kind: MotionKind, deep: bool, events: &[(usize, OverlapChange, [u32; 2])], [crossing, containing]: [u32; 2]) {
    let (changes, relations) = crossing_sequence(kind, deep);
    let expected: Events =
        events.iter().map(|&(step, change, objects)| (step, change, Overlap { objects, relation: Relation::Crossing })).collect();
    assert_eq!(changes, expected, "{}: the events", kind.name());
    let counts = [Relation::Crossing, Relation::Containing].map(|r| relations.get(&r).copied().unwrap_or(0));
    assert_eq!(counts, [crossing, containing], "{}: the overlaps per relation", kind.name());
}

#[test]
fn wall_crossing() {
    // The ball enters the box's wall at step 12, is wholly inside for 44 steps and has left at step 90.
    crossing(MotionKind::WallCrossing, true, &[(12, OverlapChange::Started, [0, 1]), (90, OverlapChange::Ended, [0, 1])], [34, 44]);
}

#[test]
fn balls_through() {
    // The balls meet at step 30 and part at step 72; neither ever holds the other whole.
    crossing(MotionKind::BallsThrough, true, &[(30, OverlapChange::Started, [0, 1]), (72, OverlapChange::Ended, [0, 1])], [42, 0]);
}

#[test]
fn cylinder_two_boxes() {
    // The tilted cylinder enters the upper box at step 4 and the lower one at 5, goes through and leaves them at 36 and
    // 45, comes back into the lower one at 53 and the upper one at 68 and leaves the lower one at 96; turned, it still
    // crosses the upper one at the last step. At steps 60, 67 and 96 the cylinder's placement stalls within the grid's
    // depth (B-5) and goes on with Steiner points below it (the deep rung of a rebuild, T6.16c).
    use OverlapChange::{Ended, Started};
    let events = [(4, Started, [1, 2]), (5, Started, [0, 2]), (36, Ended, [1, 2]), (45, Ended, [0, 2]), (53, Started, [0, 2]), (68, Started, [1, 2]), (96, Ended, [0, 2])];
    crossing(MotionKind::CylinderTwoBoxes, true, &events, [148, 0]);
}

#[test]
fn cylinder_two_boxes_within_the_grid() {
    // Without the deep rung steps 60, 67 and 96 leave the cylinder out of the mesh (`unmeshed_steps`): the rung that
    // leaves an object out stays in the code until no step goes down to it (K55), and this is its sequence. A pair
    // with the cylinder is not
    // observed at these steps: the end of its crossing of the lower box at step 96 is seen at 97.
    use OverlapChange::{Ended, Started};
    let events = [(4, Started, [1, 2]), (5, Started, [0, 2]), (36, Ended, [1, 2]), (45, Ended, [0, 2]), (53, Started, [0, 2]), (68, Started, [1, 2]), (97, Ended, [0, 2])];
    crossing(MotionKind::CylinderTwoBoxes, false, &events, [145, 0]);
}

#[test]
fn box_in_box() {
    // The small box enters the large one's wall at step 5, is wholly inside for 55 steps and has left at step 99.
    crossing(MotionKind::BoxInBox, true, &[(5, OverlapChange::Started, [0, 1]), (99, OverlapChange::Ended, [0, 1])], [39, 55]);
}

#[test]
fn rest_poses_keep_the_rest_mesh() {
    for kind in MotionKind::ALL {
        let scene = motion_scene(kind, 2);
        let mut w = world_of(&scene, scene.seed);
        let rest = w.mesh().digest();
        assert_eq!(w.report(), None);
        let rest_poses: Vec<(u32, Pose)> = (0..scene.objects.len() as u32).map(|o| (o, Pose::REST)).collect();
        assert_eq!(w.set_poses(&rest_poses).unwrap(), 1);
        assert_eq!(w.mesh().digest(), rest, "{}: the identity pose is the rest geometry", kind.name());
        // After a step away, the rest poses give the rest mesh again.
        w.set_poses(&scene.steps[1]).unwrap();
        w.set_poses(&rest_poses).unwrap();
        assert_eq!((w.mesh().digest(), w.steps()), (rest, 3));
    }
}

#[test]
fn a_starved_step_is_applied_without_the_objects_it_cannot_place() {
    // T5.16 (docs/mimari/kanitli-yerlestirme.md "9. Tam adım"): the rebuild of step 50 of the cylinder sequence needs
    // Steiner points; with a zero budget (`starve_next_step`) the step is applied all the same, without the objects it
    // cannot place then, and the next step has every object back.
    let scene = motion_scene(MotionKind::CylinderTwoBoxes, STEPS);
    let mut w = world_of(&scene, scene.seed);
    for step in &scene.steps[..49] {
        w.set_poses(step).unwrap();
    }
    assert!(w.unmeshed().is_empty());
    let needed: u32 = w.placements().iter().map(|p| p.stats.steiner_points()).sum();
    w.starve_next_step(false, true);
    assert_eq!(w.set_poses(&scene.steps[49]).unwrap(), 50);
    let report = w.report().unwrap().clone();
    let out: Vec<u32> = w.unmeshed().iter().map(|u| u.object).collect();
    println!("starved step 50 ({needed} Steiner points at step 49): out of the mesh {:?}, {} attempts", w.unmeshed(), report.attempts);
    assert!(!out.is_empty() && report.attempts as usize == out.len() + 1 && report.rejected.is_none(), "{report:?}");
    assert!(w.unmeshed().iter().all(|u| u.error.rule == "ek-nokta-butcesi" && w.placements()[u.object as usize].vertices.is_empty()));
    assert_eq!((report.unmeshed.as_slice(), w.steps()), (w.unmeshed(), 50));
    assert_l2(w.mesh(), "the starved step");
    // The mesh is that of the objects left, built from the core's parts; the overlaps are theirs.
    assert_eq!(direct_crossing_mesh(&scene, w.poses(), &out, scene.seed).unwrap().digest(), w.mesh().digest());
    assert_eq!(w.overlaps(), overlaps_of_meshed(&w, "the starved step"));
    assert_eq!(w.set_poses(&scene.steps[50]).unwrap(), 51);
    assert!(w.unmeshed().is_empty() && w.report().unwrap().attempts == 1, "the next step tries every object again");
    assert_eq!(direct_crossing_mesh(&scene, w.poses(), &[], scene.seed).unwrap().digest(), w.mesh().digest());
}

#[test]
fn turned_touching_pairs_are_steps_with_a_box_out() {
    // T5.16 (K44; docs/bulgular/B-6.md): the touching box pairs turned together about their common centre, where the
    // rounding breaks coplanar contacts into thin structures. Each is one step of a world with the pair at rest. Every
    // step is applied. Of the seven cases refused before T5.16, the six that ran out of the Steiner budget within the
    // grid's depth are placed with Steiner points below it (T6.16c); in the one whose intersections fail a box is out
    // of the mesh (T5.17c).
    let mut out = Vec::new();
    let (mut steps, mut below) = (0, 0);
    for (turn, axis, angle) in TURNS {
        for (name, objects) in touching_pairs() {
            let what = format!("{turn} {name}");
            let mut w = World::new(common::SEED);
            w.set_mode(UpdateMode::Rebuild);
            for r in w.add_objects(objects.clone()) {
                r.unwrap_or_else(|e| panic!("{what}: {e}"));
            }
            let step = turned_together(&objects, axis, angle);
            assert_eq!(w.set_poses(&step).unwrap_or_else(|e| panic!("{what}: {e}")), 1, "{what}");
            common::compare::same_as_oracle(&w, &what);
            steps += 1;
            assert_l2(w.mesh(), &what);
            let report = w.report().unwrap();
            assert_eq!(report.attempts as usize, 1 + w.unmeshed().len(), "{what}");
            if let [u] = w.unmeshed() {
                assert!(w.representation(u.object).triangles.is_empty() && !w.representation(1 - u.object).triangles.is_empty(), "{what}");
                out.push(format!("{what}: {} {}", u.object, u.error.rule));
            } else {
                assert!(w.unmeshed().is_empty(), "{what}: both boxes are out of the mesh");
            }
            below += !w.mesh().deep.is_empty() as u32;
        }
    }
    println!("{steps} steps applied; a box out of the mesh in {out:#?}");
    // The case, the box out of the mesh and the rule that put it out.
    let expected = ["(1, 2, 3) 0.4 edge to edge 1 [-1.0, 1.0, 0.0]: 1 kesisim-yuvarlama"];
    assert_eq!(steps, 231);
    assert_eq!(out, expected, "the cases with a box out of the mesh");
    assert_eq!(below, 6, "the cases placed with Steiner points below the grid");
}

#[test]
fn rejected_steps_change_nothing() {
    let scene = motion_scene(MotionKind::PassBetween, 2);
    let mut w = world_of(&scene, scene.seed);
    w.set_poses(&scene.steps[0]).unwrap();
    let (digest, poses) = (w.mesh().digest(), w.poses().to_vec());
    let moved = |t: [f64; 3]| Pose { q: Pose::REST.q, t };
    // A step, the rules it may be rejected by and the object the message names.
    type Case = (Vec<(u32, Pose)>, &'static [&'static str], &'static str);
    let cases: [Case; 4] = [
        (vec![(0, moved([100.0, 0.0, 0.0]))], &["cerceve-disi"], "box"),
        (vec![(1, Pose { q: [0.0; 4], t: [0.0; 3] })], &["poz-gecersiz"], "icosphere"),
        (vec![(2, Pose { q: [f64::NAN, 0.0, 0.0, 1.0], t: [0.0; 3] })], &["poz-gecersiz"], "random-convex"),
        (vec![(0, Pose::REST), (0, Pose::REST)], &["poz-gecersiz"], "box"),
    ];
    for (step, rules, name) in cases {
        let e = w.set_poses(&step).unwrap_err();
        assert!(rules.contains(&e.rule), "{e}");
        let text = e.to_string();
        assert!(text.starts_with(&format!("{}: {name}: step 2: ", e.rule)), "{text}");
        assert_eq!((w.mesh().digest(), w.poses(), w.steps()), (digest, &poses[..], 1), "{text}");
        let report = w.report().unwrap();
        assert_eq!((report.step, report.rejected.as_ref(), report.affected.len()), (2, Some(&e), 0));
        assert_l2(w.mesh(), &text);
    }
    assert_eq!(w.set_poses(&[]).unwrap_err().rule, "poz-gecersiz");
    // Crossing and nesting are steps like any other since T5.2b (K16): the body moved into the box's wall, then into its
    // middle, then back between the objects. The overlap starts, changes its relation, and ends.
    let crossing = Overlap { objects: [0, 2], relation: Relation::Crossing };
    let inside = Overlap { objects: [0, 2], relation: Relation::Containing };
    // A step, the overlaps after it and its events.
    type Expected = (Vec<(u32, Pose)>, Vec<Overlap>, Vec<(OverlapChange, Overlap)>);
    let expected: [Expected; 3] = [
        (vec![(2, moved([-2.0, 0.0, 0.0]))], vec![crossing], vec![(OverlapChange::Started, crossing)]),
        (vec![(2, moved([-3.5, 0.0, 0.0]))], vec![inside], vec![]),
        (scene.steps[1].clone(), vec![], vec![(OverlapChange::Ended, inside)]),
    ];
    for (k, (step, overlaps, events)) in expected.into_iter().enumerate() {
        assert_eq!(w.set_poses(&step).unwrap(), k as u32 + 2, "the world goes on after rejected steps");
        assert_l2(w.mesh(), "random-convex in the box");
        let report = w.report().unwrap();
        let got: Vec<(OverlapChange, Overlap)> = report.events.iter().map(|e| (e.change, e.overlap)).collect();
        assert_eq!((&w.overlaps(), &got), (&overlaps, &events), "step {}", k + 2);
    }
}

#[test]
fn the_fixture_has_every_step() {
    let mut rows: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for line in FIXTURE.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let f: Vec<&str> = line.split_whitespace().collect();
        rows.entry(f[0].parse().unwrap()).or_default().push(f[1].parse().unwrap());
    }
    for kind in MotionKind::DISJOINT.into_iter().chain(MotionKind::CROSSING) {
        assert_eq!(rows.get(&(kind as u32)), Some(&(1..=STEPS).collect::<Vec<u32>>()), "{}", kind.name());
    }
}

#[test]
#[ignore]
fn rebuild_time_in_a_large_scene() {
    // Release: the swarm's objects with 16,000 scene points (~10⁵ tets); the time of a step's rebuild is the base line
    // the local update of T5.3 is measured against (no threshold).
    let mut scene = motion_scene(MotionKind::Swarm, 20);
    scene.points = 16_000;
    let mut w = world_of(&scene, scene.seed);
    assert!(w.mesh().tet_count() >= 100_000, "{} tets", w.mesh().tet_count());
    let mut times = Vec::new();
    for step in &scene.steps {
        let start = Instant::now();
        w.set_poses(step).unwrap();
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "rebuild per step: {} tets, {} scene points; mean {:.1} ms, median {:.1} ms, worst {:.1} ms over {} steps",
        w.mesh().tet_count(),
        w.built(),
        times.iter().sum::<f64>() / times.len() as f64,
        times[times.len() / 2],
        times[times.len() - 1],
        times.len()
    );
}

#[test]
#[ignore]
fn rotated_objects_in_an_empty_cube() {
    // Release (B-4, T5.5): each accepted object scene alone in the cube at 200 random turns; rejections by rule, Steiner
    // points and E_UYARI. Rounding a turned object breaks the coplanarity of its sides (K8 applies to the rounded
    // geometry); a broken polygon of five or more corners is represented as a star (K30). No turn is rejected and no
    // object exceeds E_UYARI; the concave step (L-shaped sides keep their glb triangles) is reported.
    let mut objects: Vec<(ObjectInput, u32)> = [
        (ObjectKind::Box, 0),
        (ObjectKind::Icosphere, 2),
        (ObjectKind::RandomConvex, 200),
        (ObjectKind::CylinderCentredCap, 16),
        (ObjectKind::CylinderFanCap, 16),
        (ObjectKind::CylinderFanCap, 8),
        (ObjectKind::Schonhardt, 0),
        (ObjectKind::Slab, 0),
        (ObjectKind::Needle, 0),
    ]
    .into_iter()
    .map(|(kind, param)| (object_scene(kind, param, 1).remove(0), param))
    .collect();
    objects.push((common::step(), 0));
    for (o, param) in objects {
        let mut rng = Rng::new(42);
        let (mut rules, mut warnings, mut steiner, mut facets, mut depth, mut placed) = (BTreeMap::new(), 0, 0u64, 0u64, 0, 0u32);
        let turns = 200;
        for _ in 0..turns {
            let mut w = World::new(1);
            w.set_mode(UpdateMode::Rebuild);
            w.add_object(o.clone()).unwrap();
            let q = axis_angle([0; 3].map(|_| 2.0 * rng.unit_f64() - 1.0), std::f64::consts::TAU * rng.unit_f64());
            // Every turn is applied (T5.16); one that cannot be placed leaves the object out of the mesh by a rule.
            w.set_poses(&[(0, Pose { q, t: [0.0; 3] })]).unwrap();
            match w.unmeshed().first() {
                None => {
                    let stats = &w.placements()[0].stats;
                    placed += 1;
                    facets += stats.facets as u64;
                    steiner += stats.steiner_points() as u64;
                    warnings += stats.steiner_warning() as u32;
                    depth = depth.max(stats.max_depth);
                }
                Some(u) => *rules.entry(u.error.rule).or_insert(0) += 1,
            }
        }
        println!(
            "{:>22} {param:>3}: {turns} turns, out of the mesh {rules:?}; E_UYARI exceeded {warnings}; mean {:.1} facets, {:.2} Steiner points, deepest split {depth}",
            o.name,
            facets as f64 / placed.max(1) as f64,
            steiner as f64 / placed.max(1) as f64
        );
        if o.name != "step" {
            assert!(rules.is_empty() && warnings == 0, "{}: {rules:?}, {warnings} over E_UYARI", o.name);
        }
    }
}
