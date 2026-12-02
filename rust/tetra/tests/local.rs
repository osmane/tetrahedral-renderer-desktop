//! The local update (T5.3b2, T6.4; docs/mimari/yerel-guncelleme.md "6.", "7.", "8.", "11.", docs/mimari/olcek.md "6.").
//! Every motion sequence runs in two worlds, one updating its mesh locally and one rebuilding it with the objects the
//! local step left out of its mesh (the oracle). At every step: the local world does not rebuild and its mesh's L2 is
//! clean; the arrangement (the representations), the overlaps, their events and the contacts are the rebuild's; the
//! views of two cameras (the visible rings of each facet, the facet named by its owners' representation facets and the
//! corners by their mesh-independent keys) and 10³ vertex pairs held by stable keys are the rebuild's. Every step is
//! applied (T5.16, the full step). A component that cannot be placed locally is placed extended, then with Steiner
//! points below the grid (T6.16c, the deep rung), and then without the object its failure names (T6.4, the rungs);
//! these steps are counted. Where the rebuild cannot place the objects the local step placed there is no oracle: the
//! representations are those of the posed surfaces and the mesh is sound.
//!
//! Besides: a base whose top a box slides on and whose bottom touches a box that never moves (the neighbour keeps its
//! records while the base leaves and comes back); an axis-parallel translation whose box passes over scene points on
//! the lines of its edges and in the plane of its face (absorbed); steps whose placements have a zero Steiner budget
//! (the components are placed extended; starved there too, they leave the objects they cannot place out of the mesh);
//! a failure forced in one of two components (the other is placed as without it); a scene given after local steps;
//! and the same sequence twice (the same meshes).

mod common;

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::time::Instant;

use tetra::audit;
use tetra::mesh::{LOG_KEEP, Mesh, VertexId};
use common::compare::{centroid, same_as_oracle, same_as_rebuild};
use common::crossing::{HEX, STILL, TURNS, cube, touching_pairs, turned_together};
use common::stall::{self, Class};
use tetra::scenes::{MotionKind, MotionScene, ObjectKind, SceneKind, motion_scene, object_scene, scene_points};
use tetra::surface::{ObjectInput, Surface};
use tetra::visibility::{Camera, Eye, Frustum, PartView, Visibility};
use tetra::intersect::intersect_parts as intersect;
use tetra::world::{AbsentRetry, LocalRefusal, LocalReport, Pose, RESIDUAL_MAX, Rung, UpdateMode, VertexKey, World, place_all_diagnosed};

const STEPS: u32 = 100;

/// The world of a motion scene at rest with its scene points and `extra` ones (world units), in a mode.
fn world_of(scene: &MotionScene, mode: UpdateMode, extra: &[[f64; 3]]) -> World {
    let mut w = World::new(scene.seed);
    w.set_mode(mode);
    for r in w.add_objects(scene.objects.clone()) {
        r.unwrap_or_else(|e| panic!("{e}"));
    }
    let map = *w.map().unwrap();
    let mut points = scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap();
    points.extend(extra.iter().map(|&p| map.to_grid(p).unwrap()));
    w.set_scene(points).unwrap();
    w.build(None).unwrap();
    w
}

/// What a sequence did in the local world.
#[derive(Debug, Default)]
struct Summary {
    /// Steps whose components were all placed at the first rung.
    local: u32,
    /// Steps with a component placed extended (none left out), each with the errors of the first rungs.
    extended: Vec<(usize, String)>,
    /// Steps with a component placed at the deep rung (none left out).
    deep: Vec<usize>,
    /// Steps that leave an object out of the mesh, with the objects.
    unmeshed: Vec<(usize, Vec<u32>)>,
    /// Steps the rebuild leaves more objects out of than the local step: no oracle.
    only_local: Vec<usize>,
    sums: LocalReport,
    visible_pairs: u32,
    rings: u32,
}

fn add(sums: &mut LocalReport, r: &LocalReport) {
    for k in 0..3 {
        sums.removed[k] += r.removed[k];
    }
    sums.kept += r.kept;
    sums.added += r.added;
    sums.absorbed += r.absorbed;
    sums.absorbed_on_segments += r.absorbed_on_segments;
    sums.absorbed_in_facets += r.absorbed_in_facets;
    sums.lifted += r.lifted;
    sums.scene_absent = sums.scene_absent.max(r.scene_absent);
    sums.residuals += r.residuals;
    sums.cleaned += r.cleaned;
    sums.residual_total = sums.residual_total.max(r.residual_total);
    sums.records += r.records;
    sums.components += r.components;
}

/// A motion sequence of 100 steps (`run`).
fn sequence(kind: MotionKind) -> Summary {
    run(kind.name(), &motion_scene(kind, STEPS), &[], &mut |_, _, _| {})
}

/// Runs a scene's steps in both worlds (with `extra` scene points) and checks every step; `check` sees the step and
/// the two worlds after every step whose meshes hold the same objects.
fn run(name: &str, scene: &MotionScene, extra: &[[f64; 3]], check: &mut dyn FnMut(usize, &World, &World)) -> Summary {
    let (mut local, mut rebuild) = (world_of(scene, UpdateMode::Local, extra), world_of(scene, UpdateMode::Rebuild, extra));
    let (mut view, mut vis) = (PartView::new(scene.seed), [Visibility::new(scene.seed), Visibility::new(scene.seed)]);
    let mut summary = Summary::default();
    let start = Instant::now();
    // The rebuild left more out than the local step: the pairs they observed differ until the next step.
    let mut diverged = false;
    for (k, step) in scene.steps.iter().enumerate() {
        let what = format!("{name} step {}", k + 1);
        // Every step is applied (docs/mimari/kanitli-yerlestirme.md "9. Tam adım"), locally without a rebuild.
        let rebuilds = local.rebuilds();
        local.set_poses(step).unwrap_or_else(|e| panic!("{what}: the local update: {e}"));
        assert_eq!(local.rebuilds(), rebuilds, "{what}: a local step does not rebuild");
        // The oracle: the rebuild with the objects the local step left out.
        rebuild.set_poses_without(step, local.unmeshed()).unwrap_or_else(|e| panic!("{what}: the rebuild: {e}"));
        let out = |w: &World| w.unmeshed().iter().map(|u| u.object).collect::<Vec<u32>>();
        let report = local.report().unwrap();
        assert_eq!(report.attempts as usize, 1 + local.unmeshed().len(), "{what}");
        add(&mut summary.sums, report.local.as_ref().unwrap());
        match report.path() {
            "local" => summary.local += 1,
            "extended" => {
                let reasons: Vec<&str> = report.components.iter().filter_map(|c| c.reason.as_deref()).collect();
                summary.extended.push((k + 1, reasons.join("; ")));
            }
            "deep" => summary.deep.push(k + 1),
            path => {
                assert_eq!(path, "unmeshed", "{what}");
                println!("{what}: out of the mesh {:?}; {:?}", local.unmeshed(), report.components);
                summary.unmeshed.push((k + 1, out(&local)));
            }
        }
        assert_eq!(report.path() == "unmeshed", !local.unmeshed().is_empty(), "{what}: {:?}", report.components);
        if out(&rebuild) != out(&local) {
            // No oracle: the representation is that of the posed surfaces, the mesh is sound.
            same_as_oracle(&local, &what);
            let errors: Vec<String> = audit::errors(&audit::audit(local.mesh(), 2)).iter().map(|v| v.text()).collect();
            assert!(errors.is_empty(), "{what}: {errors:#?}");
            println!("{what}: the rebuild leaves {:?} out, the local update {:?}: {:?}", out(&rebuild), out(&local), report.local);
            summary.only_local.push(k + 1);
            diverged = true;
            continue;
        }
        if !std::mem::take(&mut diverged) {
            assert_eq!(report.events, rebuild.report().unwrap().events, "{what}");
        }
        let (pairs, rings) = same_as_rebuild(&local, &rebuild, &mut view, &mut vis, 0x10ca1 ^ k as u64, &what);
        summary.visible_pairs += pairs;
        summary.rings += rings;
        check(k, &local, &rebuild);
    }
    println!(
        "{name}: {} local steps, extended {:?}, deep {:?}, an object out of the mesh at {:?}, no oracle at {:?}; {:?}; {} visible pairs, {} rings; {:.0} ms per step; {} residuals at the end",
        summary.local,
        summary.extended,
        summary.deep,
        summary.unmeshed,
        summary.only_local,
        summary.sums,
        summary.visible_pairs,
        summary.rings,
        start.elapsed().as_secs_f64() * 1e3 / scene.steps.len() as f64,
        local.residuals().len()
    );
    summary
}

#[test]
fn pass_between() {
    let s = sequence(MotionKind::PassBetween);
    assert!(s.extended.is_empty() && s.unmeshed.is_empty(), "{s:?}");
}

#[test]
fn spin() {
    let s = sequence(MotionKind::Spin);
    assert!(s.extended.is_empty() && s.unmeshed.is_empty(), "{s:?}");
}

#[test]
fn swarm() {
    let s = sequence(MotionKind::Swarm);
    assert!(s.extended.is_empty() && s.unmeshed.is_empty(), "{s:?}");
}

#[test]
fn wall_crossing() {
    let s = sequence(MotionKind::WallCrossing);
    assert!(s.extended.is_empty() && s.unmeshed.is_empty(), "{s:?}");
}

#[test]
fn balls_through() {
    let s = sequence(MotionKind::BallsThrough);
    assert!(s.extended.is_empty() && s.unmeshed.is_empty(), "{s:?}");
}

#[test]
fn cylinder_two_boxes() {
    // Measured and pinned, bound to B-5 (docs/bulgular/B-5.md, K36; T6.4b, T6.8b, T6.16c, T6.25a): no step rebuilds. At
    // 24 steps the local placement runs out of the Steiner budget next to the other constraints' deep subsegments (the
    // depth class of B-5) and the component is placed extended; at 67, 95, 96 and 98 the sub-scene's placement stalls
    // too and goes on at the deep rung, with Steiner points below the grid. No step leaves an object out of the mesh,
    // and every step has its oracle. The steps follow the mesh's history: before the perturbation (T6.25a) 23 steps
    // were placed extended and 67 and 96 deep; before the deep rung 25 steps were placed extended and the cylinder
    // stayed out at 67, 96 and 98.
    let s = sequence(MotionKind::CylinderTwoBoxes);
    assert!(s.extended.iter().all(|(_, why)| why.starts_with("ek-nokta-butcesi")), "{:?}", s.extended);
    let extended: Vec<usize> = s.extended.iter().map(|&(k, _)| k).collect();
    let expected = vec![26, 30, 31, 34, 35, 36, 39, 44, 50, 51, 63, 64, 65, 68, 69, 70, 73, 77, 78, 79, 82, 94, 97, 100];
    assert_eq!((extended, s.deep, s.unmeshed, s.only_local), (expected, vec![67, 95, 96, 98], vec![], vec![]));
}

#[test]
fn box_in_box() {
    let s = sequence(MotionKind::BoxInBox);
    assert!(s.extended.is_empty() && s.unmeshed.is_empty(), "{s:?}");
}

#[test]
fn sliding_box() {
    let s = sequence(MotionKind::SlidingBox);
    assert!(s.extended.is_empty() && s.unmeshed.is_empty(), "{s:?}");
}

#[test]
fn a_touching_neighbour_keeps_its_records() {
    // The base (0) spans z from -1 to 1; the box (1) slides on its top; the neighbour (2) touches the middle of its
    // bottom from below and never moves, nor does anything that touches it.
    let mut scene = motion_scene(MotionKind::SlidingBox, STEPS);
    scene.objects.push(cube("neighbour", [1.0, 0.5, 0.5], STILL, [0.0, 0.0, -1.5]));
    let (mut first, mut base_affected) = (None, 0);
    let s = run("a box sliding over a base with a neighbour", &scene, &[], &mut |k, local, _| {
        let what = format!("step {}", k + 1);
        let report = local.report().unwrap();
        assert!(!report.affected.contains(&2), "{what}: the neighbour is not affected: {:?}", report.affected);
        if report.affected.contains(&1) && local.contacts().iter().any(|c| c.objects == [0, 1]) {
            assert!(report.affected.contains(&0), "{what}: the base is affected");
            base_affected += 1;
        }
        // The neighbour's vertices and facets stay where its placement put them.
        let p = &local.placements()[2];
        let records = (p.vertices.clone(), p.facets.clone());
        assert_eq!(first.get_or_insert_with(|| records.clone()), &records, "{what}: the neighbour's records");
        // The facet it shares with the base is owned by both, and the corners of its top hold both.
        let mesh = local.mesh();
        let shared: Vec<u32> = local.arrangement().shared_facets.iter().filter_map(|f| {
            let objects: Vec<u32> = f.owners.iter().map(|o| o.0).collect();
            (objects == [0, 2]).then(|| p.facets[f.owners[1].1 as usize])
        }).collect();
        assert_eq!(shared.len(), 1, "{what}");
        assert_eq!(mesh.facets[shared[0] as usize].owners.iter().map(|o| o.0).collect::<Vec<_>>(), [0, 2], "{what}");
        assert_eq!(p.vertices.iter().filter(|&&v| mesh.vertex_objects(v) == [0, 2]).count(), 4, "{what}");
    });
    println!("the base was affected at {base_affected} steps");
    assert!(base_affected >= 90 && s.extended.is_empty() && s.unmeshed.is_empty() && s.only_local.is_empty(), "{s:?}");
}

/// Two pairs of crossing boxes far from each other, their ids interleaved: 0 crosses 2 and 1 crosses 3. `steps` steps
/// move the first box of each pair along x by 0.01 per step.
fn two_pairs(steps: u32) -> MotionScene {
    let objects = vec![
        cube("a", [0.5; 3], STILL, [-3.0, 0.0, 0.0]),
        cube("b", [0.5; 3], STILL, [3.0, 0.0, 0.0]),
        cube("a2", [0.4; 3], ([1.0, 2.0, 3.0], 0.4), [-2.4, 0.3, 0.2]),
        cube("b2", [0.4; 3], ([3.0, 1.0, 2.0], 0.5), [3.6, -0.3, 0.2]),
    ];
    let steps = (1..=steps).map(|k| [0, 1].map(|o| (o, Pose { q: Pose::REST.q, t: [0.01 * k as f64, 0.0, 0.0] })).to_vec()).collect();
    MotionScene { kind: MotionKind::PassBetween, seed: 21, points: 100, objects, steps }
}

/// The objects in the order the mesh's log registered their constraints (`recover::register`: "object 2: 6 facets,
/// 12 segments (0 shared)").
fn registered(mesh: &Mesh) -> Vec<u32> {
    let object = |text: String| {
        let (_, rest) = text.split_once("(object ")?;
        let (id, rest) = rest.split_once(':')?;
        (rest.contains(" facets") && !rest.contains(" facets out")).then(|| id.parse().unwrap())
    };
    mesh.log.iter().filter_map(|e| object(e.text())).collect()
}

#[test]
fn the_affected_objects_are_placed_component_by_component() {
    // T6.4a (docs/mimari/olcek.md "6."): a step that moves a box of each pair affects all four; they are placed pair by
    // pair, the pairs by their smallest object and each pair in id order, and the world is the rebuild's.
    let s = run("two pairs", &two_pairs(8), &[], &mut |k, local, _| {
        let report = local.report().unwrap();
        assert_eq!((report.affected.as_slice(), report.local.as_ref().unwrap().components), (&[0, 1, 2, 3][..], 2), "step {}", k + 1);
        assert_eq!(local.components().len(), 2, "step {}", k + 1);
        let order = registered(local.mesh());
        assert_eq!(order[order.len() - 4..], [0, 2, 1, 3], "step {}: {order:?}", k + 1);
    });
    assert!(s.local == 8 && s.extended.is_empty() && s.unmeshed.is_empty(), "{s:?}");
}

#[test]
fn an_axis_parallel_translation_absorbs_scene_points() {
    // A box of width 1 moves along x by 1/4 per step, far from a box that stays. Scene points lie on the lines of its
    // edges where its corners will be (x = -1 at steps 2 and 6, x = 0 at steps 6 and 10) and between (x = -0.4), and
    // in the plane of its upper face (x = -0.7).
    let objects = vec![cube("mover", [0.5; 3], STILL, [-2.0, 0.0, 0.0]), cube("still", [0.5; 3], STILL, [2.0, 0.0, 0.0])];
    let steps = (1..=11).map(|k| vec![(0, Pose { q: Pose::REST.q, t: [0.25 * k as f64, 0.0, 0.0] })]).collect();
    let scene = MotionScene { kind: MotionKind::PassBetween, seed: 13, points: 200, objects, steps };
    let extra = [[-1.0, 0.5, 0.5], [-0.4, 0.5, 0.5], [0.0, 0.5, 0.5], [-0.4, -0.5, -0.5], [0.0, -0.5, 0.5], [-0.7, 0.5, 0.1]];
    let s = run("an axis-parallel translation", &scene, &extra, &mut |_, _, _| {});
    assert!(s.sums.absorbed >= 4 && s.sums.absorbed_on_segments >= 8, "{:?}", s.sums);
    assert!(s.extended.is_empty() && s.unmeshed.is_empty() && s.only_local.is_empty(), "{s:?}");
}

#[test]
fn a_step_tries_only_the_absent_scene_points_it_may_free() {
    // T6.8a (docs/mimari/yerel-guncelleme.md "5."): scene points in the upper faces of two boxes have no vertex (they
    // lie on a constraint). A box moves along x by 1/4 per step; the other stays, far from it. A step tries again only
    // the absent points in the mover's boxes before and after it: those of the box that stays are not read. The oracle
    // is the same world trying every absent point at every step (`AbsentRetry::Every`, the scan the index replaced):
    // after every step the two meshes are the same bit for bit, and so are their absent points. A point the face
    // leaves behind gets its vertex.
    let objects = vec![cube("mover", [0.5; 3], STILL, [-2.0, 0.0, 0.0]), cube("still", [0.5; 3], STILL, [4.0, 0.0, 0.0])];
    let steps: Vec<Vec<(u32, Pose)>> = (1..=6).map(|k| vec![(0, Pose { q: Pose::REST.q, t: [0.25 * k as f64, 0.0, 0.0] })]).collect();
    let scene = MotionScene { kind: MotionKind::PassBetween, seed: 29, points: 60, objects, steps };
    // On the mover's face (two that it leaves behind, one that stays under it), ahead of it, and a grid of 25 on the
    // face of the box that stays.
    let mut extra = vec![[-2.45, 0.1, 0.5], [-2.3, -0.2, 0.5], [-1.6, 0.3, 0.5], [-1.2, 0.0, 0.5], [-0.3, -0.1, 0.5]];
    let far = scene.points as usize + extra.len();
    extra.extend((0..25).map(|k| [3.6 + 0.2 * (k % 5) as f64, -0.4 + 0.2 * (k / 5) as f64, 0.5]));
    let (mut indexed, mut scanning) = (world_of(&scene, UpdateMode::Local, &extra), world_of(&scene, UpdateMode::Local, &extra));
    scanning.set_absent_retry(AbsentRetry::Every);
    let at_mover = |w: &World| w.absent_points().filter(|&i| (i as usize) < far).count();
    assert_eq!((indexed.skipped(), at_mover(&indexed)), (28, 3), "the points in the two faces have no vertex");
    let (mut tried, mut all) = (0, 0);
    for (k, step) in scene.steps.iter().enumerate() {
        for w in [&mut indexed, &mut scanning] {
            w.set_poses(step).unwrap_or_else(|e| panic!("step {}: {e}", k + 1));
        }
        assert_eq!(indexed.mesh().digest(), scanning.mesh().digest(), "step {}: the mesh of the world that tries every absent point", k + 1);
        assert!(indexed.absent_points().eq(scanning.absent_points()), "step {}", k + 1);
        assert!(audit::errors(&audit::audit(indexed.mesh(), 2)).is_empty(), "step {}", k + 1);
        let report = |w: &World| w.report().unwrap().local.clone().unwrap();
        let (some, every) = (report(&indexed), report(&scanning));
        assert_eq!(some.scene_absent as usize, indexed.skipped(), "step {}: the report counts every absent point", k + 1);
        assert!(some.scene_tried <= 3 && every.scene_tried >= 25, "step {}: {} and {} absent points tried", k + 1, some.scene_tried, every.scene_tried);
        assert_eq!(indexed.absent_points().filter(|&i| i as usize >= far).count(), 25, "step {}: the box that stays keeps its points out", k + 1);
        tried += some.scene_tried;
        all += every.scene_tried;
    }
    assert!(at_mover(&indexed) < 3, "the face left points behind: {} of 3 still have no vertex", at_mover(&indexed));
    assert!(tried >= 3 && tried * 10 < all, "{tried} absent points tried by the index, {all} by the scan");
}

/// The local world against its oracle after a step: the rebuild with the same objects out; where the rebuild leaves
/// more out, the local mesh is sound and its arrangement the oracle's. Returns whether the oracle held the same objects.
fn against_rebuild(local: &World, rebuild: &mut World, step: &[(u32, Pose)], view: &mut PartView, vis: &mut [Visibility; 2], seed: u64, what: &str) -> bool {
    rebuild.set_poses_without(step, local.unmeshed()).unwrap_or_else(|e| panic!("{what}: the rebuild: {e}"));
    let out = |w: &World| w.unmeshed().iter().map(|u| u.object).collect::<Vec<u32>>();
    if out(local) == out(rebuild) {
        same_as_rebuild(local, rebuild, view, vis, seed, what);
        return true;
    }
    same_as_oracle(local, what);
    let errors: Vec<String> = audit::errors(&audit::audit(local.mesh(), 2)).iter().map(|v| v.text()).collect();
    assert!(errors.is_empty(), "{what}: {errors:#?}");
    false
}

#[test]
fn a_starved_component_is_placed_extended_and_a_doubly_starved_one_leaves_objects_out() {
    // T6.4b (docs/mimari/olcek.md "6."): with a zero Steiner budget at the first rung a component whose placements
    // need a Steiner point is placed extended; starved there too, the objects that need one are out of the mesh and
    // the rest is placed. Nothing is rebuilt, and the world is the rebuild's with the same objects out.
    let scene = motion_scene(MotionKind::WallCrossing, 40);
    let (mut local, mut rebuild) = (world_of(&scene, UpdateMode::Local, &[]), world_of(&scene, UpdateMode::Rebuild, &[]));
    let (mut view, mut vis) = (PartView::new(scene.seed), [Visibility::new(scene.seed), Visibility::new(scene.seed)]);
    let rebuilds = local.rebuilds();
    let (mut extended, mut left_out) = (0, 0);
    for (k, step) in scene.steps.iter().enumerate() {
        let what = format!("wall-crossing step {}", k + 1);
        let both = k % 2 == 1;
        local.starve_next_step(true, both);
        assert_eq!(local.set_poses(step).unwrap(), k as u32 + 1, "{what}: every step is applied");
        let report = local.report().unwrap();
        assert_eq!(report.attempts as usize, 1 + local.unmeshed().len(), "{what}");
        let reasons: Vec<&str> = report.components.iter().filter_map(|c| c.reason.as_deref()).collect();
        assert!(reasons.iter().all(|r| r.starts_with("ek-nokta-butcesi")), "{what}: {reasons:?}");
        match report.path() {
            "unmeshed" => {
                // Both rungs starved: the objects that need a Steiner point are out.
                assert!(both && local.unmeshed().iter().all(|u| u.error.rule == "ek-nokta-butcesi"), "{what}: {:?}", local.unmeshed());
                let left: Vec<u32> = report.components.iter().flat_map(|c| c.left.iter().copied()).collect();
                assert_eq!(left.len(), local.unmeshed().len(), "{what}: {:?}", report.components);
                left_out += 1;
            }
            "extended" => {
                assert!(local.unmeshed().is_empty() && !reasons.is_empty(), "{what}");
                extended += 1;
            }
            path => assert!(path == "local" && reasons.is_empty() && local.unmeshed().is_empty(), "{what}: {path}"),
        }
        against_rebuild(&local, &mut rebuild, step, &mut view, &mut vis, 0x57a ^ k as u64, &what);
    }
    println!("starved steps: {extended} placed extended, {left_out} left objects out of the mesh");
    assert_eq!(local.rebuilds(), rebuilds, "no step rebuilds");
    assert!(extended > 0 && left_out > 0, "{extended} extended, {left_out} steps with objects out");
}

#[test]
fn a_failure_in_one_component_leaves_the_other_as_it_was_placed() {
    // T6.4 "Yalıtım" (docs/mimari/olcek.md "6."): a step moves a box of each of two crossing pairs far apart. With the
    // second pair's box forced to fail at both rungs, the first pair is placed as in the step without the failure:
    // the same mesh records (vertices, facets, their triangles and segments). With the first pair's box forced to
    // fail, the second pair holds the same geometry (the slots differ: the first pair left others free).
    let scene = two_pairs(1);
    let world = || world_of(&scene, UpdateMode::Local, &[]);
    // The records of an object: its placement, its facets' triangles and its vertices' positions.
    let records = |w: &World, o: u32| {
        let p = &w.placements()[o as usize];
        let facets: Vec<_> = p.facets.iter().map(|&f| w.mesh().facets[f as usize].clone()).collect();
        (p.clone(), facets)
    };
    // The geometry of an object in the mesh, free of slots: the triangles of its facets by their positions.
    let geometry = |w: &World, o: u32| {
        let mesh = w.mesh();
        let mut triangles: Vec<[[i64; 3]; 3]> = w.placements()[o as usize]
            .facets
            .iter()
            .flat_map(|&f| mesh.facets[f as usize].triangles.iter().map(|t| {
                let mut corners = t.map(|v| *mesh.position(v));
                corners.sort_unstable();
                corners
            }))
            .collect();
        triangles.sort_unstable();
        (triangles, w.placements()[o as usize].stats.clone())
    };
    let mut plain = world();
    plain.set_poses(&scene.steps[0]).unwrap();
    assert_eq!(plain.report().unwrap().path(), "local");
    for (failing, kept) in [(1, [0, 2]), (0, [1, 3])] {
        let what = format!("object {failing} fails");
        let mut w = world();
        let rebuilds = w.rebuilds();
        w.fail_next_step(failing, true, true);
        w.set_poses(&scene.steps[0]).unwrap();
        let report = w.report().unwrap();
        // The failing pair went down the rungs and lost the object; the other pair was placed at the first.
        let rungs: Vec<(Vec<u32>, &str, Vec<u32>)> = report.components.iter().map(|c| (c.objects.clone(), c.rung.name(), c.left.clone())).collect();
        let lost = (vec![failing + 2], "unmeshed", vec![failing]);
        let expected = if failing == 1 { vec![(vec![0, 2], "local", vec![]), lost] } else { vec![lost, (vec![1, 3], "local", vec![])] };
        assert_eq!(rungs, expected, "{what}");
        assert_eq!(w.unmeshed().iter().map(|u| u.object).collect::<Vec<_>>(), [failing], "{what}");
        assert_eq!((w.rebuilds(), report.attempts), (rebuilds, 2), "{what}");
        let errors: Vec<String> = audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect();
        assert!(errors.is_empty(), "{what}: {errors:#?}");
        for o in kept {
            assert_eq!(geometry(&w, o), geometry(&plain, o), "{what}: the geometry of object {o}");
            if failing == 1 {
                // Placed before the failure: bit for bit as without it.
                assert!(records(&w, o) == records(&plain, o), "{what}: the records of object {o}");
            }
        }
        // The next step has the object back.
        w.set_poses(&[(failing, Pose { q: Pose::REST.q, t: [0.02, 0.0, 0.0] })]).unwrap();
        assert!(w.unmeshed().is_empty(), "{what}: {:?}", w.unmeshed());
    }
}

#[test]
fn a_scene_after_local_steps_places_the_base_again() {
    // Giving the scene's points after local steps places the base again on the cube (an explicit rebuild): the
    // cylinder, whose placement stalls within the grid's depth at the poses of step 60 (B-5), is placed with Steiner
    // points below it (K56). Without the deep rung it leaves the mesh as in a step (T5.16 "c."), nothing fails, and
    // the next step tries it again.
    let scene = motion_scene(MotionKind::CylinderTwoBoxes, STEPS);
    for deep in [true, false] {
        let mut w = world_of(&scene, UpdateMode::Local, &[]);
        w.set_deep_rung(deep);
        for step in &scene.steps[..60] {
            w.set_poses(step).unwrap();
        }
        let rebuilds = w.rebuilds();
        let points = scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap();
        assert_eq!(w.set_scene(points).unwrap(), scene.points as usize);
        w.build(None).unwrap();
        assert!(w.rebuilds() > rebuilds, "the stale base is placed again");
        let out: Vec<(u32, &str)> = w.unmeshed().iter().map(|u| (u.object, u.error.rule)).collect();
        if deep {
            assert!(out.is_empty() && !w.mesh().deep.is_empty(), "the cylinder is placed below the grid: {out:?}");
        } else {
            assert_eq!(out, [(2, "ek-nokta-butcesi")]);
            assert!(w.overlaps().iter().all(|o| !o.objects.contains(&2)) && w.representation(2).triangles.is_empty());
        }
        let errors: Vec<String> = audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect();
        assert!(errors.is_empty(), "{errors:#?}");
        // The world is the rebuild's at the same poses, and without intersection points (the cylinder out) so is the
        // mesh: a local world keeps the ids of its points (K52), and the base is placed in their order.
        let mut rebuild = world_of(&scene, UpdateMode::Rebuild, &[]);
        rebuild.set_deep_rung(deep);
        rebuild.set_poses(&w.poses().iter().enumerate().map(|(k, &p)| (k as u32, p)).collect::<Vec<_>>()).unwrap();
        let rebuilt: Vec<(u32, &str)> = rebuild.unmeshed().iter().map(|u| (u.object, u.error.rule)).collect();
        assert_eq!(out, rebuilt);
        if deep {
            let (mut view, mut vis) = (PartView::new(scene.seed), [Visibility::new(scene.seed), Visibility::new(scene.seed)]);
            let (pairs, rings) = same_as_rebuild(&w, &rebuild, &mut view, &mut vis, 0x5ce, "the base placed again below the grid");
            assert!(pairs > 0 && rings > 0);
        } else {
            assert_eq!(w.mesh().digest(), rebuild.mesh().digest());
        }
        let rebuilds = w.rebuilds();
        w.set_poses(&scene.steps[60]).unwrap();
        let report = w.report().unwrap();
        assert!(report.affected.contains(&2) && w.rebuilds() == rebuilds, "the next step places the cylinder again, locally: {report:?}");
    }
}

/// A hexahedron of the eight corners origin + {0, u} + {0, v} + {0, w} (the triangles of `common::crossing::HEX`).
fn slab(name: &str, origin: [f64; 3], u: [f64; 3], v: [f64; 3], w: [f64; 3]) -> ObjectInput {
    let positions = (0..8u32).map(|k| [0, 1, 2].map(|i| origin[i] + (k & 1) as f64 * u[i] + (k >> 1 & 1) as f64 * v[i] + (k >> 2 & 1) as f64 * w[i])).collect();
    ObjectInput { name: name.into(), positions, triangles: HEX.to_vec() }
}

#[test]
fn a_refined_component_steps_locally() {
    // T6.4c (K46, K48; docs/mimari/yerel-guncelleme.md "2."): the grid of the intersections is each component's own and
    // a refined component is placed locally like any other. A near coincidence on the Q lattice (docs/mimari/
    // ic-ice-gecme.md "5. İnceltme"; `common::crossing::near_coincidence` stands off the lattice): in a frame whose
    // unit is Q grid units, the base plane of the slab B, x - 511 z / 1024 = c, crosses the edge (y, z) = (-8, -8) of the
    // box A = [-8, 8]³ at 1/1024 of a unit, 64 grid units, from A's corner x = 8. On the grid 2^8 that point rounds onto
    // the corner, so the component of A and B is on the grid 2^4; a crossing pair far away stays on 2^8. B slides along
    // y by whole units (the coincidence stays) and a box of the far pair moves: every step is placed at the first
    // rung, nothing is rebuilt, and the world is the rebuild's.
    let a = slab("a", [-8.0; 3], [16.0, 0.0, 0.0], [0.0, 16.0, 0.0], [0.0, 0.0, 16.0]);
    let b = slab("b", [-248.0, -12.0, -521.0], [511.0, 0.0, 1024.0], [0.0, 24.0, 0.0], [8.0, 0.0, 0.0]);
    // The far pair stands 10⁶ units away: a vertex near the thin wedge of A and B can keep it from being placed (B-5).
    let far = [cube("c", [4.0; 3], STILL, [1.0e6, 0.0, 0.0]), cube("d", [3.0; 3], ([1.0, 2.0, 3.0], 0.4), [1.0e6 + 5.0, 2.0, 1.0])];
    let objects: Vec<ObjectInput> = [a, b].into_iter().chain(far).collect();
    // The frame's longest side is 2^23 units: a unit is 2^39 / 2^23 = Q grid units, and whole positions are on the lattice.
    let half = (1u64 << 22) as f64;
    let world = |mode: UpdateMode| {
        let mut w = World::new(5);
        w.set_mode(mode);
        w.set_frame([-half; 3], [half; 3]).unwrap();
        for r in w.add_objects(objects.clone()) {
            r.unwrap_or_else(|e| panic!("{e}"));
        }
        w
    };
    let (mut local, mut rebuild) = (world(UpdateMode::Local), world(UpdateMode::Rebuild));
    let (mut view, mut vis) = (PartView::new(5), [Visibility::new(5), Visibility::new(5)]);
    let grids = |w: &World| [0, 2].map(|o| w.components().part(o).unwrap().k);
    assert_eq!((grids(&local), local.arrangement().k, local.unmeshed().len()), ([4, 8], 4, 0), "the near coincidence refines its component alone");
    let rebuilds = local.rebuilds();
    for k in 1..=4u32 {
        let what = format!("refined component, step {k}");
        let moved = |t: [f64; 3]| Pose { q: Pose::REST.q, t };
        let step = vec![(1, moved([0.0, k as f64, 0.0])), (2, moved([k as f64, 0.0, 0.0]))];
        local.set_poses(&step).unwrap_or_else(|e| panic!("{what}: {e}"));
        let report = local.report().unwrap();
        assert_eq!((report.path(), report.k, grids(&local), local.rebuilds()), ("local", 4, [4, 8], rebuilds), "{what}: {:?}", report.components);
        assert_eq!(report.affected, [0, 1, 2, 3], "{what}");
        assert!(against_rebuild(&local, &mut rebuild, &step, &mut view, &mut vis, 0x6c ^ k as u64, &what), "{what}: the oracle holds every object");
    }
}

#[test]
fn turned_touching_pairs_step_locally() {
    // T6.4e (docs/bulgular/B-6.md, arsiv/gorevler/T6.4.md "Kabul"): the touching box pairs turned together about their
    // common centre, each one step of a local world with the pair at rest (tests/motion.rs runs them in the rebuild
    // mode, where 7 of the 231 leave a box out of the mesh). No step rebuilds; the world is the rebuild's with the same
    // box out. The steps that go down the rungs are counted and pinned.
    let (mut view, mut vis) = (PartView::new(common::SEED), [Visibility::new(common::SEED), Visibility::new(common::SEED)]);
    let (mut steps, mut extended, mut deep, mut out, mut no_oracle) = (0, Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (turn, axis, angle) in TURNS {
        for (name, objects) in touching_pairs() {
            let what = format!("{turn} {name}");
            let world = |mode: UpdateMode| {
                let mut w = World::new(common::SEED);
                w.set_mode(mode);
                for r in w.add_objects(objects.clone()) {
                    r.unwrap_or_else(|e| panic!("{what}: {e}"));
                }
                w
            };
            let (mut local, mut rebuild) = (world(UpdateMode::Local), world(UpdateMode::Rebuild));
            let step = turned_together(&objects, axis, angle);
            assert_eq!(local.set_poses(&step).unwrap_or_else(|e| panic!("{what}: {e}")), 1, "{what}");
            assert_eq!(local.rebuilds(), 0, "{what}: a local world does not rebuild");
            steps += 1;
            let report = local.report().unwrap();
            assert_eq!(report.attempts as usize, 1 + local.unmeshed().len(), "{what}");
            match (report.path(), local.unmeshed()) {
                ("local", []) => {}
                ("extended", []) => extended.push(what.clone()),
                ("deep", []) => deep.push(what.clone()),
                ("unmeshed", [u]) => out.push(format!("{what}: {} {}", u.object, u.error.rule)),
                // The intersections fail at the box before anything is placed: no component went down a rung.
                ("local", [u]) if u.error.rule == "kesisim-yuvarlama" => out.push(format!("{what}: {} {}", u.object, u.error.rule)),
                (path, unmeshed) => panic!("{what}: {path}, {unmeshed:?}"),
            }
            if !against_rebuild(&local, &mut rebuild, &step, &mut view, &mut vis, 0xb6 ^ steps as u64, &what) {
                no_oracle.push(what);
            }
        }
    }
    println!("{steps} steps; placed extended {extended:#?}; placed at the deep rung {deep:#?}; a box out of the mesh in {out:#?}; no oracle {no_oracle:#?}");
    // Measured and pinned (T6.16c): the five cases that ran out of the Steiner budget at both rungs are placed at the
    // deep rung, and the rebuild's placements go below the grid too, so that every case has its oracle. The case
    // whose intersections fail leaves its box out (`kesisim-yuvarlama`, T5.17c). No case is placed extended.
    let below = [
        "(1, 2, 3) 0.4 face to face 1 [-1.0, 0.0, 0.0]",
        "(1, 2, 3) 0.4 face to face 1 [0.0, -1.0, 0.0]",
        "(1, 2, 3) 0.4 face to face 2 [1.0, 0.0, 0.0]",
        "(1, 2, 3) 0.4 face to face 2 [0.0, -1.0, 0.0]",
        "(1, 2, 3) 0.4 turned 2 x3 [1.0, 0.0, 0.0]",
    ];
    assert_eq!(steps, 231);
    assert_eq!(deep, below.map(String::from).to_vec());
    assert_eq!((out, no_oracle, extended), (vec!["(1, 2, 3) 0.4 edge to edge 1 [-1.0, 1.0, 0.0]: 1 kesisim-yuvarlama".to_string()], Vec::<String>::new(), Vec::<String>::new()));
}

#[test]
fn the_same_sequence_gives_the_same_meshes() {
    let scene = motion_scene(MotionKind::Swarm, 30);
    let digests = || {
        let mut w = world_of(&scene, UpdateMode::Local, &[]);
        scene.steps.iter().map(|s| w.set_poses(s).map(|_| w.mesh().digest()).unwrap()).collect::<Vec<u64>>()
    };
    assert_eq!(digests(), digests());
}

/// The random walk's steps (T5.3b3) and its rows in tools/test/fixtures/yerel.txt, which tools/test/yerel.test.js
/// checks in Wasm.
const WALK: u32 = 1000;
const WALK_FIXTURE: &str = include_str!("../../../tools/test/fixtures/yerel.txt");

/// The lengths of a mesh's record arrays: tet, vertex, facet and owner set slots with their free ones, the segments,
/// the vertices with owners past their records and the log lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Records {
    tets: [usize; 2],
    vertices: [usize; 2],
    facets: [usize; 2],
    owner_sets: [usize; 2],
    segments: usize,
    vertex_owners: usize,
    log: usize,
}

impl Records {
    fn of(m: &Mesh) -> Self {
        Self {
            tets: [m.tets.len(), m.free.len()],
            vertices: [m.vertices.len(), m.free_vertices.len()],
            facets: [m.facets.len(), m.free_facets.len()],
            owner_sets: [m.owner_sets.len(), m.free_owner_sets.len()],
            segments: m.segments.len(),
            vertex_owners: m.vertex_owners.len(),
            log: m.log.len(),
        }
    }

    /// The largest of each length.
    fn max(self, o: Self) -> Self {
        let m2 = |a: [usize; 2], b: [usize; 2]| [a[0].max(b[0]), a[1].max(b[1])];
        Self {
            tets: m2(self.tets, o.tets),
            vertices: m2(self.vertices, o.vertices),
            facets: m2(self.facets, o.facets),
            owner_sets: m2(self.owner_sets, o.owner_sets),
            segments: self.segments.max(o.segments),
            vertex_owners: self.vertex_owners.max(o.vertex_owners),
            log: self.log.max(o.log),
        }
    }

    /// The tet, vertex and facet slots in use.
    fn used(&self) -> [usize; 3] {
        [self.tets, self.vertices, self.facets].map(|[len, free]| len - free)
    }

    /// Bounded: the tet, vertex and facet slots are no more than the most ever in use at the end of a step (`peak`)
    /// and a few; the owner set table is no larger than the sets of `objects` objects; the log is under 2 LOG_KEEP
    /// lines. Returns the slots past the peak.
    fn check(&self, peak: [usize; 3], objects: usize, what: &str) -> [usize; 3] {
        let lens = [self.tets[0], self.vertices[0], self.facets[0]];
        for (k, name) in ["tets", "vertices", "facets"].into_iter().enumerate() {
            assert!(lens[k] <= peak[k] + peak[k] / 8 + 16, "{what}: {} {name} slots, at most {} in use at a step's end", lens[k], peak[k]);
        }
        assert!(self.owner_sets[0] <= 1 << objects, "{what}: {:?}", self.owner_sets);
        assert!(self.log < 2 * LOG_KEEP, "{what}: {} log lines", self.log);
        [0, 1, 2].map(|k| lens[k].saturating_sub(peak[k]))
    }
}

/// The fixture's rows: step, path, digest, residuals, and `object:rule` for an object out of the mesh.
fn walk_fixture() -> Vec<&'static str> {
    WALK_FIXTURE.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(str::trim).collect()
}

/// What a run of the random walk did.
#[derive(Debug, Default)]
struct Walk {
    rows: Vec<String>,
    paths: BTreeMap<String, u32>,
    /// The steps with a component placed extended and no object left out, and those placed at the deep rung.
    extended: Vec<usize>,
    deep: Vec<usize>,
    /// The steps that leave an object out of the mesh, with the object and what the rebuild of every object does at
    /// the step's poses: the class of B-5 it stalls in at this object (docs/bulgular/B-5.md "Sınıflar"), or None when
    /// it places every object or stalls at another.
    unmeshed: Vec<(usize, u32, Option<Class>)>,
    residuals: usize,
    /// The largest record arrays, the most tet, vertex and facet slots in use at a step's end and the most slots past
    /// that.
    records: Records,
    peak: [usize; 3],
    past_peak: [usize; 3],
    oracle: u32,
}

/// The first `steps` steps of a random walk in a local world. Every step is applied without a rebuild: its row is the
/// path (the lowest rung of its components), the digest and the number of residuals, then `object:rule` for an object
/// out of the mesh, which is classed; a component leaves the first rung out of the Steiner budget (B-5); the local
/// mesh's L2 is clean; the record arrays are bounded (`Records::check`). Every `oracle`-th step (0: none) is the
/// rebuild's with the same objects out (`same_as_rebuild`, against a world built straight at the step's poses).
fn walk(scene: &MotionScene, steps: usize, oracle: usize) -> Walk {
    let mut w = world_of(scene, UpdateMode::Local, &[]);
    let (mut view, mut vis) = (PartView::new(scene.seed), [Visibility::new(scene.seed), Visibility::new(scene.seed)]);
    let mut out = Walk::default();
    let rebuilds = w.rebuilds();
    for (k, step) in scene.steps[..steps].iter().enumerate() {
        let what = format!("{} step {}", scene.kind.name(), k + 1);
        w.set_poses(step).unwrap_or_else(|e| panic!("{what}: {e}"));
        let report = w.report().unwrap();
        assert_eq!(w.rebuilds(), rebuilds, "{what}: a local step does not rebuild");
        let path = report.path().to_string();
        let mut row = format!("{} {path} {:016x} {}", k + 1, w.mesh().digest(), w.residuals().len());
        let reasons: Vec<&str> = report.components.iter().filter_map(|c| c.reason.as_deref()).collect();
        assert!(reasons.iter().all(|r| r.starts_with("ek-nokta-butcesi")), "{what}: {reasons:?}");
        assert_eq!(path == "unmeshed", !w.unmeshed().is_empty(), "{what}: {:?}", report.components);
        for u in w.unmeshed() {
            // What the rebuild of every object does at these poses: refused at this object (its class), or not.
            let surfaces: Vec<Surface> = w.prepared().iter().map(|p| p.surface.as_deref().unwrap().clone()).collect();
            let arrangement = intersect(&surfaces.iter().collect::<Vec<_>>()).unwrap();
            let class = match place_all_diagnosed(scene.seed, &arrangement) {
                Err((o, r)) if o as u32 == u.object => Some(stall::diagnose(&arrangement, &surfaces, o, &r).map_or(Class::Other, |d| d.class())),
                _ => None,
            };
            out.unmeshed.push((k + 1, u.object, class));
            row += &format!(" {}:{}", u.object, u.error.rule);
        }
        if path == "extended" {
            out.extended.push(k + 1);
        }
        if path == "deep" {
            out.deep.push(k + 1);
        }
        *out.paths.entry(path).or_default() += 1;
        out.rows.push(row);
        let errors: Vec<String> = audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect();
        assert!(errors.is_empty(), "{what}: {errors:#?}");
        same_as_oracle(&w, &what);
        let records = Records::of(w.mesh());
        let used = records.used();
        out.peak = [0, 1, 2].map(|j| out.peak[j].max(used[j]));
        let past = records.check(out.peak, scene.objects.len(), &what);
        out.past_peak = [0, 1, 2].map(|j| out.past_peak[j].max(past[j]));
        out.records = out.records.max(records);
        out.residuals = out.residuals.max(w.residuals().len());
        // The residuals do not pile up (docs/mimari/yerel-guncelleme.md "5.", "9.").
        assert!(w.residuals().len() <= RESIDUAL_MAX && report.local.as_ref().unwrap().residual_total as usize == w.residuals().len(), "{what}: {} residuals", w.residuals().len());
        if oracle > 0 && (k + 1) % oracle == 0 {
            let mut rebuild = world_of(scene, UpdateMode::Rebuild, &[]);
            out.oracle += against_rebuild(&w, &mut rebuild, step, &mut view, &mut vis, 0x3b3 ^ k as u64, &what) as u32;
        }
    }
    out
}

/// The rows of a walk equal the fixture's first ones.
fn same_rows(rows: &[String], what: &str) {
    let fixture = walk_fixture();
    let mismatches: Vec<String> = rows.iter().zip(&fixture).filter(|(r, f)| r != *f).map(|(r, f)| format!("{f} -> {r}")).collect();
    assert!(mismatches.is_empty(), "{what}: rows differ from tools/test/fixtures/yerel.txt: {mismatches:#?}");
}

#[test]
fn the_random_walk_begins_as_pinned() {
    // Debug: the first steps of the long walk, checked as the release test checks all of them.
    let scene = motion_scene(MotionKind::RandomWalk, 20);
    let s = walk(&scene, 20, 10);
    assert_eq!(walk_fixture().len(), WALK as usize, "the fixture has a row for every step");
    same_rows(&s.rows, "the first 20 steps");
    assert_eq!(s.oracle, 2);
}

#[test]
#[ignore]
fn a_long_random_walk() {
    // Release (arsiv/gorevler/T5.3.md "Kabul", T5.3b3; arsiv/gorevler/T6.4.md "Kabul"): 10³ steps of three objects
    // wandering through one another, with 500 scene points; every hundredth step against the rebuild; twice the same
    // rows; the fixture's rows.
    let scene = motion_scene(MotionKind::RandomWalk, WALK);
    let start = Instant::now();
    let first = walk(&scene, WALK as usize, 100);
    let ms = start.elapsed().as_secs_f64() * 1e3 / WALK as f64;
    for row in &first.rows {
        println!("yerel.txt: {row}");
    }
    println!(
        "random walk: {:?}; extended at {:?}, an object out of the mesh at {:?}; at most {} residuals; largest records {:?}, most in use {:?}, most past that {:?}; {} oracle steps; {ms:.1} ms per step with the checks",
        first.paths, first.extended, first.unmeshed, first.residuals, first.records, first.peak, first.past_peak, first.oracle
    );
    // Measured (T6.4b, T6.8b, T6.25a): 15 steps have a component placed extended (17 before the perturbation, 12 while
    // the walks started at the mesh's newest vertex; 19 fell back to the rebuild before T6.4), none leaves an object
    // out of the mesh.
    assert_eq!(first.oracle, 10);
    assert!(first.unmeshed.is_empty(), "no step of the walk leaves an object out of the mesh: {:?}", first.unmeshed);
    let second = walk(&scene, WALK as usize, 0);
    assert_eq!(first.rows, second.rows, "the same sequence gives the same rows");
    same_rows(&first.rows, "the random walk");
}

#[test]
#[ignore]
fn a_random_walk_with_a_finer_ball() {
    // Release, a measurement of B-5 (docs/bulgular/B-5.md): the same walk with the icosphere subdivided once more (320
    // triangles); its components leave the first rung, and its objects the mesh, all out of the Steiner budget.
    let mut scene = motion_scene(MotionKind::RandomWalk, WALK);
    let mut ball = object_scene(ObjectKind::Icosphere, 2, 1).remove(0);
    ball.positions.iter_mut().for_each(|p| (0..3).for_each(|k| p[k] = p[k] * 0.9 + [2.4, 0.0, 0.0][k]));
    scene.objects[1] = ball;
    let start = Instant::now();
    let s = walk(&scene, WALK as usize, 0);
    println!(
        "random walk with a finer ball: {:?}; extended at {:?}, deep at {:?}, an object out of the mesh at {:?}; at most {} residuals; largest records {:?}, most in use {:?}, most past that {:?}; {:.1} ms per step",
        s.paths,
        s.extended,
        s.deep,
        s.unmeshed,
        s.residuals,
        s.records,
        s.peak,
        s.past_peak,
        start.elapsed().as_secs_f64() * 1e3 / WALK as f64
    );
    // Measured and pinned (T6.4b, T6.8b, T6.16c, T6.25a): no step rebuilds and none leaves an object out of the mesh;
    // 54 steps have a component placed extended and 10 at the deep rung (52 and 12 before the perturbation). Without the deep rung 49 steps were placed
    // extended and 11 left an object out (195, 229, 282, 341, 494, 525, 539, 544, 558, 714 and 741; at nine of them
    // the rebuild of every object stalled at the same object within the grid's depth, at a shallow kink). The counts
    // follow the mesh's history: over four random streams of the inserter the steps with an object out were 11, 7, 7
    // and 5 (arsiv/gorevler/T6.8.md). Before T6.4 (T5.16b) 38 steps fell back to the rebuild and 15 left an object out.
    assert_eq!((s.unmeshed, s.extended.len(), s.deep), (vec![], 54, vec![195, 229, 282, 339, 525, 558, 565, 714, 741, 825]));
}

/// A world holding one object (`kind`, `param`) and `points` random scene points, in a mode. The scene points fill the
/// middle half of the cube, which the scene's box maps to (K14): alone, the object stands among them; with `anchor`, a
/// small box far away makes the scene's box larger and the object stands in a small part of it, among few points.
fn timing_world(kind: ObjectKind, param: u32, points: u32, mode: UpdateMode, anchor: bool) -> World {
    let mut w = World::new(31);
    w.set_mode(mode);
    let mut objects = vec![object_scene(kind, param, 1).remove(0)];
    if anchor {
        objects.push(cube("anchor", [0.3; 3], STILL, [6.0, 4.0, 4.0]));
    }
    for r in w.add_objects(objects) {
        r.unwrap();
    }
    w.set_scene(scene_points(SceneKind::Random, points, 0, 31).unwrap()).unwrap();
    w.build(None).unwrap();
    w
}

/// The poses of the timing steps of object 0: a translation of 0.02 per step along x and a turn of 0.01 rad per step
/// about a tilted axis.
fn timing_pose(k: u32) -> Vec<(u32, Pose)> {
    vec![(0, Pose { q: tetra::scenes::axis_angle([0.3, 0.5, 1.0], 0.01 * k as f64), t: [0.02 * k as f64, 0.0, 0.0] })]
}

/// The mean milliseconds of steps (each from `poses`), and the paths they took.
fn timed(w: &mut World, steps: &[Vec<(u32, Pose)>]) -> (f64, BTreeMap<&'static str, u32>) {
    let mut paths = BTreeMap::new();
    let start = Instant::now();
    for step in steps {
        let path = match w.set_poses(step) {
            Ok(_) => w.report().unwrap().mode.name(),
            Err(_) => "refused",
        };
        *paths.entry(path).or_insert(0) += 1;
    }
    (start.elapsed().as_secs_f64() * 1e3 / steps.len() as f64, paths)
}

/// The mean milliseconds of a camera view at the scene point nearest the cube's centre, looking at object 0 (60°).
fn view_time(w: &World) -> f64 {
    let mesh = w.mesh();
    let centre = [tetra::grid::S / 2; 3];
    let distance = |v: VertexId| (0..3).map(|k| (mesh.position(v)[k] - centre[k]) as f64).map(|d| d * d).sum::<f64>();
    let eye = (0..w.scene_len() as u32).filter_map(|i| w.vertex_by_key(VertexKey::ScenePoint(i))).min_by(|&a, &b| distance(a).total_cmp(&distance(b))).unwrap();
    let target = centroid(w, 0);
    let e = mesh.position(eye);
    let look = [0, 1, 2].map(|k| target[k] - e[k] as f64);
    let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, [0.0, 0.0, 1.0], PI / 3.0, 1.5).unwrap() };
    let mut view = PartView::new(31);
    let start = Instant::now();
    for _ in 0..5 {
        view.view(mesh, &camera).unwrap();
    }
    start.elapsed().as_secs_f64() * 1e3 / 5.0
}

#[test]
#[ignore]
fn local_step_time() {
    // Release (arsiv/gorevler/T5.3.md "Kabul", T5.3c; docs/mimari/yerel-guncelleme.md "10. Maliyet"): 20 steps of a
    // 468-vertex convex hull (random convex, 5,000 points) and of a 2,562-vertex icosphere at 10⁴ and 10⁵ tets, locally
    // and rebuilt, the object among the scene points and in a larger scene; 50 steps of the random walk (three objects
    // passing through one another) at 10⁵ tets; a camera view after the steps at 10⁵ tets (the condition of T5.4,
    // docs/mimari/hareket.md "6."). Reported; the thresholds wait for S24.
    let steps: Vec<Vec<(u32, Pose)>> = (1..=20).map(timing_pose).collect();
    for (name, kind, param) in [("hull", ObjectKind::RandomConvex, 5000), ("icosphere", ObjectKind::Icosphere, 4)] {
        for anchor in [false, true] {
            let place = if anchor { "in a larger scene" } else { "among the points" };
            let mut ms = BTreeMap::new();
            for (points, mode) in [(1_600, UpdateMode::Local), (16_000, UpdateMode::Local), (16_000, UpdateMode::Rebuild)] {
                let mut w = timing_world(kind, param, points, mode, anchor);
                let (tets, vertices) = (w.mesh().tet_count(), w.representation(0).vertices.len());
                let (mean, paths) = timed(&mut w, &steps);
                ms.insert((points, mode.name()), mean);
                let stats = &w.placements()[0].stats;
                println!(
                    "{name} ({vertices} vertices) {place}, {tets} tets, {}: {mean:.1} ms per step {paths:?}; Steiner points {} + {}, inside tets {}",
                    mode.name(),
                    stats.edge_steiner,
                    stats.facet_steiner,
                    stats.inside_tets
                );
                if points == 16_000 && mode == UpdateMode::Local {
                    let v = view_time(&w);
                    println!("  T5.4: the step and a camera view {:.1} ms, the view {v:.1} ms ({:.0} %)", mean + v, 100.0 * v / (mean + v));
                }
            }
            let (small, large, rebuild) = (ms[&(1_600, "local")], ms[&(16_000, "local")], ms[&(16_000, "rebuild")]);
            println!("  {name} {place}: 10⁵ / 10⁴ tets {:.2}, rebuild / local at 10⁵ tets {:.1}", large / small, rebuild / large);
        }
    }
    let mut scene = motion_scene(MotionKind::RandomWalk, 50);
    scene.points = 16_000;
    let mut w = world_of(&scene, UpdateMode::Local, &[]);
    let tets = w.mesh().tet_count();
    let (mean, paths) = timed(&mut w, &scene.steps);
    println!("random walk, {tets} tets, local: {mean:.1} ms per step {paths:?}");
}

#[test]
fn city_steps_are_local_and_the_rebuild_s() {
    // T6.3c2 (K48), T6.4e: the middle object of small apart, grounded and sunk cities (built as
    // rust/tetra/tests/scale.rs builds them: the city's frame, then the objects one by one) goes 50 steps there and
    // back, as scale.rs steps it. No step rebuilds or leaves the first rung; after every step the world's arrangement
    // and components are the oracle's (every sharing component intersected alone) and the world is the rebuild's
    // (`against_rebuild`). In the grounded and the sunk city the floor is placed again at every step; the floor of the
    // apart city on a floor (K55) touches nothing and is a component of its own, which no step changes.
    use tetra::scenes::{City, CityLayout, city_scene};
    for layout in CityLayout::ALL.into_iter().chain([CityLayout::ApartFloor]) {
        let city = City::boxes(layout, 9, 3);
        let objects = city_scene(&city);
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in objects.iter().flat_map(|o| &o.positions) {
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
            }
        }
        let world = |mode: UpdateMode| {
            let mut w = World::new(city.seed);
            w.set_mode(mode);
            w.set_frame(lo, hi).unwrap();
            for o in &objects {
                w.add_object(o.clone()).unwrap();
            }
            w
        };
        let (mut w, mut rebuild) = (world(UpdateMode::Local), world(UpdateMode::Rebuild));
        let (mut view, mut vis) = (PartView::new(city.seed), [Visibility::new(city.seed), Visibility::new(city.seed)]);
        assert_eq!(w.rebuilds(), 0, "{layout:?}: local additions do not rebuild");
        let object = city.object_on(city.middle());
        for i in 0..50u32 {
            // 1..=10, then back to 1, and so on: the object stays in its parcel.
            let k = 1 + if (i / 10) % 2 == 0 { i % 10 } else { 9 - i % 10 };
            let what = format!("{layout:?} city, step {}", i + 1);
            let step = [(object, Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] })];
            w.set_poses(&step).unwrap_or_else(|e| panic!("{what}: {e}"));
            let report = w.report().unwrap();
            assert_eq!((report.path(), w.rebuilds(), w.unmeshed().len()), ("local", 0, 0), "{what}: {:?}", report.components);
            // The box alone, or the box and the floor; nothing at the turning points, where the pose is the last one.
            let expected = if i > 0 && i % 10 == 0 { 0 } else if layout.objects_like() == CityLayout::Apart { 1 } else { 2 };
            assert_eq!(report.affected.len(), expected, "{what}: {:?}", report.affected);
            assert!(against_rebuild(&w, &mut rebuild, &step, &mut view, &mut vis, 0xc17 ^ i as u64, &what), "{what}");
        }
        let components = match layout {
            CityLayout::Apart => 9,
            CityLayout::ApartFloor => 10,
            _ => 1,
        };
        assert_eq!(w.components().len(), components, "{layout:?}");
    }
}

#[test]
fn a_tiled_city_is_patched_and_the_oracle_s() {
    // T6.5b (docs/mimari/parca-guncelleme.md "6.2"-"6.6"; K51, K52): in a city whose floor comes as a tile per parcel
    // (grounded: exact contacts; sunk: crossings and contacts), a change intersects only the changed objects, what
    // they share something with and the objects near these again; the rest of the one sharing component keeps its
    // records and the ids of its points. After every change the world's arrangement and components are the oracle's
    // (every component intersected alone; `same_as_oracle` through `same_as_rebuild`) and the world is the rebuild's.
    // The changes: a box on its tile, across the border of its tile and back, lifted off the floor (it leaves the
    // component) and down again turned, two boxes at once, a box and a tile removed and added again.
    use tetra::scenes::{City, CityLayout, city_scene};
    for layout in CityLayout::TILED {
        let city = City::boxes(layout, 9, 3);
        let objects = city_scene(&city);
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in objects.iter().flat_map(|o| &o.positions) {
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
            }
        }
        let world = |mode: UpdateMode| {
            let mut w = World::new(city.seed);
            w.set_mode(mode);
            w.set_frame(lo, hi).unwrap();
            for o in &objects {
                w.add_object(o.clone()).unwrap();
            }
            w
        };
        let (mut w, mut rebuild) = (world(UpdateMode::Local), world(UpdateMode::Rebuild));
        let (mut view, mut vis) = (PartView::new(city.seed), [Visibility::new(city.seed), Visibility::new(city.seed)]);
        // The tiles are one component from the second on, and every box joins it. The second tile brings the first
        // contact, which changes the path: the two are intersected whole; every later object comes by a patch.
        assert_eq!((w.rebuilds(), w.components().len(), w.patches()), (0, 1, 16), "{layout:?}: the city is loaded by patches");
        same_as_rebuild(&w, &rebuild, &mut view, &mut vis, 0x711e, &format!("{layout:?} city, loaded"));
        let (middle, corner) = (city.object_on(4), city.object_on(0));
        let pose = |x: f64, z: f64, turn: f64| Pose { q: [0.0, 0.0, turn, 1.0], t: [x, 0.0, z] };
        let mut steps: Vec<Vec<(u32, Pose)>> = Vec::new();
        steps.extend((1..=6).map(|k| vec![(middle, pose(0.02 * k as f64, 0.0, k as f64 / 400.0))]));
        steps.extend((1..=6).map(|k| vec![(middle, pose(1.5 * k as f64, 0.0, 0.0))]));
        steps.extend((0..=5).rev().map(|k| vec![(middle, pose(1.5 * k as f64, 0.0, 0.0))]));
        steps.extend([vec![(middle, pose(0.0, 2.0, 0.1))], vec![(middle, pose(0.0, 0.0, 0.1))]]);
        steps.extend((1..=3).map(|k| vec![(middle, pose(0.1 * k as f64, 0.0, 0.1)), (corner, pose(0.1 * k as f64, 0.0, 0.02 * k as f64))]));
        let (mut patched, mut left) = (0, 0);
        for (i, step) in steps.iter().enumerate() {
            let what = format!("{layout:?} city, step {}", i + 1);
            let before = w.patches();
            w.set_poses(step).unwrap_or_else(|e| panic!("{what}: {e}"));
            let report = w.report().unwrap();
            assert_eq!((report.path(), w.rebuilds(), w.unmeshed().len()), ("local", 0, 0), "{what}: {:?}", report.components);
            patched += w.patches() - before;
            // Where the rebuild cannot place an object that the local update placed, the two worlds are not compared.
            left += !against_rebuild(&w, &mut rebuild, step, &mut view, &mut vis, 0x711e ^ i as u64, &what) as u32;
            // Lifted, the box is a component of its own and holds nothing with the others.
            assert_eq!(w.components().len(), if i == 18 { 2 } else { 1 }, "{what}");
        }
        // Objects go and come: the corner box, then the tile of the last parcel (its box stands on nothing then), then
        // both again, with new ids.
        let same = |w: &World, rebuild: &World, view: &mut PartView, vis: &mut [Visibility; 2], what: &str| {
            assert_eq!(w.rebuilds(), 0, "{what}");
            let out = |w: &World| w.unmeshed().iter().map(|u| u.object).collect::<Vec<u32>>();
            if out(w) == out(rebuild) {
                same_as_rebuild(w, rebuild, view, vis, 0x711e, what);
            } else {
                same_as_oracle(w, what);
            }
        };
        let before = w.patches();
        for o in [corner, 8] {
            let what = format!("{layout:?} city, object {o} removed");
            for x in [&mut w, &mut rebuild] {
                x.remove_object(o).unwrap_or_else(|e| panic!("{what}: {e}"));
            }
            same(&w, &rebuild, &mut view, &mut vis, &what);
        }
        assert_eq!(w.components().len(), 2, "{layout:?}: the box of the last parcel is alone");
        for o in [8, corner] {
            let what = format!("{layout:?} city, object {o} added again");
            let ids = [&mut w, &mut rebuild].map(|x| x.add_object(objects[o as usize].clone()).unwrap_or_else(|e| panic!("{what}: {e}")));
            assert_eq!(ids[0], ids[1], "{what}");
            same(&w, &rebuild, &mut view, &mut vis, &what);
        }
        assert_eq!(w.components().len(), 1, "{layout:?}");
        println!("{layout:?} city: {} steps, {patched} of them patched, {left} where the rebuild leaves an object out; {} patches of 4 object changes", steps.len(), w.patches() - before);
        // The tile's removal parts its box from the component and its return joins two components: both are intersected
        // whole. The box goes and comes by patches.
        assert!(patched as usize >= steps.len() - 2 && w.patches() - before == 2, "{layout:?}: the changes patch the component");
    }
}

#[test]
fn a_failure_in_a_tiled_city_places_only_the_objects_around_again() {
    // T6.14 (K53; docs/mimari/yerel-guncelleme.md "7.", docs/mimari/olcek.md "6."): a city of 25 tiles is one sharing
    // component. The box of parcel 6 steps and its placement is forced to fail. At the first rung only: the component
    // is placed extended, which is the sub-scene (the box, its tile and the eight tiles that touch it) and not the
    // city. At both rungs: the box stays out of the mesh for the step and its tile is placed without it. The next step
    // has the box back. No step takes an object farther than a parcel away out of the mesh, and the objects three
    // parcels away, which share nothing with the sub-scene, keep their mesh records bit for bit. After every step the
    // mesh's L2 is clean and the arrangement is the oracle's; the last world is the rebuild's.
    use tetra::scenes::{City, CityLayout, city_scene};
    for layout in CityLayout::TILED {
        let city = City::boxes(layout, 25, 3);
        let objects = city_scene(&city);
        let world = |mode: UpdateMode| {
            let mut w = World::new(city.seed);
            w.set_mode(mode);
            for r in w.add_objects(objects.clone()) {
                r.unwrap_or_else(|e| panic!("{layout:?}: {e}"));
            }
            w
        };
        let (mut w, mut rebuild) = (world(UpdateMode::Local), world(UpdateMode::Rebuild));
        let (mut view, mut vis) = (PartView::new(city.seed), [Visibility::new(city.seed), Visibility::new(city.seed)]);
        assert_eq!((city.columns(), w.components().len(), w.unmeshed().len()), (5, 1, 0), "{layout:?}");
        let (parcel, columns) = (6, city.columns());
        let (moved, tile) = (city.object_on(parcel), city.floor_under(parcel).unwrap());
        // How many parcels (on the farther axis) an object's parcel is from the box's.
        let away = |o: u32| {
            let p = if o < city.floor_objects() { o } else { o - city.floor_objects() };
            (p % columns).abs_diff(parcel % columns).max((p / columns).abs_diff(parcel / columns))
        };
        let all = 0..objects.len() as u32;
        let around: Vec<u32> = all.clone().filter(|&o| o == moved || (o < city.floor_objects() && away(o) <= 1)).collect();
        let far: Vec<u32> = all.clone().filter(|&o| away(o) >= 3).collect();
        assert_eq!((around.len(), far.len()), (10, 18), "{layout:?}");
        // The records of an object: its placement and its facets.
        let records = |w: &World, o: u32| {
            let p = &w.placements()[o as usize];
            (p.clone(), p.facets.iter().map(|&f| w.mesh().facets[f as usize].clone()).collect::<Vec<_>>())
        };
        let pose = |k: u32| vec![(moved, Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] })];
        // The step, the rungs its forced failure is at, the path, the objects placed again or left out, and those out.
        let steps = [
            (1, Some([true, false]), "extended", around.clone(), vec![]),
            (2, Some([true, true]), "unmeshed", vec![tile, moved], vec![moved]),
            (3, None, "local", vec![tile, moved], vec![]),
        ];
        for (k, fail, path, affected, out) in steps {
            let what = format!("{layout:?} city, step {k}");
            let before: Vec<_> = far.iter().map(|&o| records(&w, o)).collect();
            if let Some([first, second]) = fail {
                w.fail_next_step(moved, first, second);
            }
            w.set_poses(&pose(k)).unwrap_or_else(|e| panic!("{what}: {e}"));
            let report = w.report().unwrap();
            let rungs: Vec<(Vec<u32>, &str, Vec<u32>)> = report.components.iter().map(|c| (c.objects.clone(), c.rung.name(), c.left.clone())).collect();
            // The component's report names the objects placed in the end: the sub-scene, or the tile alone.
            let placed: Vec<u32> = affected.iter().copied().filter(|o| !out.contains(o)).collect();
            assert_eq!(rungs, vec![(placed, path, out.clone())], "{what}");
            assert_eq!((report.path(), report.affected.clone(), w.rebuilds()), (path, affected, 0), "{what}");
            assert_eq!(w.unmeshed().iter().map(|u| u.object).collect::<Vec<_>>(), out, "{what}");
            assert!(far.iter().zip(&before).all(|(&o, b)| records(&w, o) == *b), "{what}: the objects far away keep their records");
            let errors: Vec<String> = audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect();
            assert!(errors.is_empty(), "{what}: {errors:#?}");
            same_as_oracle(&w, &what);
        }
        assert!(against_rebuild(&w, &mut rebuild, &pose(3), &mut view, &mut vis, 0x614, &format!("{layout:?} city, the last step")), "{layout:?}");
    }
}

#[test]
fn an_object_inside_another_is_named_by_no_record_once_it_is_gone() {
    // T6.5b: a box that lies inside another shares nothing with it, but the placement record of the one placed later
    // names the other (`Placement::crossed`, `outside`; docs/mimari/yerel-guncelleme.md "6." "Örtüşmeler"). The objects
    // a patch touches are therefore also those near where a changed object was. The outer box moves first, so that it
    // is placed after the inner one and its record names that one; then the inner box leaves (a step far away, a
    // removal): the outer one's record drops it and the overlap ends. After every change the overlaps the world keeps
    // are those read from the whole arrangement (`same_as_oracle`) and the rebuild's.
    let cuboid = |name: &str, lo: [f64; 3], hi: [f64; 3]| {
        let mut o = object_scene(ObjectKind::Box, 0, 0).remove(0);
        o.positions = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] })).collect();
        o.name = name.into();
        o
    };
    let (outer, inner) = (cuboid("outer", [0.0; 3], [10.0; 3]), cuboid("inner", [4.0; 3], [6.0; 3]));
    let world = |mode: UpdateMode| {
        let mut w = World::new(5);
        w.set_mode(mode);
        w.set_frame([-20.0; 3], [30.0; 3]).unwrap();
        w.add_object(outer.clone()).unwrap();
        w.add_object(inner.clone()).unwrap();
        w
    };
    let (mut w, mut rebuild) = (world(UpdateMode::Local), world(UpdateMode::Rebuild));
    let (mut view, mut vis) = (PartView::new(5), [Visibility::new(5), Visibility::new(5)]);
    let holds = |w: &World| w.overlaps().iter().any(|o| o.objects == [0, 1]);
    assert!(holds(&w) && w.contacts().is_empty() && w.components().len() == 1, "{:?}", w.overlaps());
    same_as_rebuild(&w, &rebuild, &mut view, &mut vis, 7, "nested boxes");
    let at = |object: u32, x: f64| [(object, Pose { q: [0.0, 0.0, 0.0, 1.0], t: [x, 0.0, 0.0] })];
    let steps = [(0, 0.25, true), (1, 15.0, false), (1, 0.5, true), (0, 0.5, true), (1, -12.0, false), (1, 0.0, true), (0, 0.0, true)];
    let patches = w.patches();
    for (k, (object, x, inside)) in steps.into_iter().enumerate() {
        let what = format!("nested boxes, step {}", k + 1);
        w.set_poses(&at(object, x)).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!((w.report().unwrap().path(), w.rebuilds(), holds(&w)), ("local", 0, inside), "{what}: {:?}", w.overlaps());
        assert_eq!(w.components().len(), if inside { 1 } else { 2 }, "{what}");
        assert!(against_rebuild(&w, &mut rebuild, &at(object, x), &mut view, &mut vis, 7 ^ k as u64, &what), "{what}");
    }
    // The inner box leaves and stays by patches of the outer one's component; coming back it joins a component of one
    // object, whose path does not change.
    assert!(w.patches() - patches >= 5, "{} patches", w.patches() - patches);
    for x in [&mut w, &mut rebuild] {
        x.remove_object(1).unwrap();
    }
    assert!(w.overlaps().is_empty() && w.rebuilds() == 0, "{:?}", w.overlaps());
    same_as_rebuild(&w, &rebuild, &mut view, &mut vis, 7, "nested boxes, the inner one removed");
}

/// The two grid points of an error text ("the midpoint of [..] and [..] is not on the grid"), if it has them.
fn points_in(text: &str) -> Option<[[i64; 3]; 2]> {
    let mut found = Vec::new();
    for part in text.split('[').skip(1) {
        let inner = part.split(']').next()?;
        let c: Vec<i64> = inner.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        found.push(<[i64; 3]>::try_from(c).ok()?);
    }
    <[[i64; 3]; 2]>::try_from(found).ok()
}

/// The class of a rebuild's refusal (`common::stall`) and its measures as a line.
fn stall_text(d: Option<stall::Diagnosis>, r: &tetra::recover::Refusal) -> (String, String) {
    let class = d.as_ref().map_or(format!("no stall ({})", r.error.rule), |d| format!("{:?}", d.class()));
    let detail = d.map_or(r.error.to_string(), |d| {
        let near = d.near.map_or("-".into(), |(x, a)| format!("{x:.3e} at {}", a.map_or("-".into(), |a| format!("{a:.3e} deg"))));
        let obstacle = d.obstacle.map_or(String::new(), |(h, s, v, e)| format!("; obstacle heights {:.3e} and {:.3e}, sqrt {s:.3e}, facet vertex {v:.3e} and boundary {e:.3e} from X", h[0], h[1]));
        format!("{:?} {:?} depth {} length {:.3e}, coplanar {}; near {near}{obstacle}", d.step, d.kind, d.depth, d.length, d.coplanar)
    });
    (class, detail)
}

/// The class of a placement that failed in a local change and its measures (`stall_text`), read on the mesh the
/// failure left (T6.16a). A stall the diagnosis cannot read is "not classed", with the reason.
fn local_stall_text(r: &LocalRefusal) -> (String, String) {
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| stall::diagnose(&r.arrangement, &r.surfaces, r.object as usize, &r.refusal)));
    match read {
        Ok(d) => stall_text(d, &r.refusal),
        Err(panic) => {
            let why = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            ("not classed".into(), format!("{}; the diagnosis stopped: {why}", r.refusal.error))
        }
    }
}

#[test]
fn a_failed_local_placement_is_kept_with_its_stall_when_asked() {
    // T6.16a: a local change keeps its failed placements only when the test asks, and is the same change either way.
    // Two worlds take the steps of the cylinder through two boxes (B-5); one asks at every step. The meshes agree at
    // every step. A step that leaves the first rung has a refusal of that rung first, with the mesh it left and, for
    // `ek-nokta-butcesi`, a stall that the diagnosis reads; a step that stays on it has none.
    let scene = motion_scene(MotionKind::CylinderTwoBoxes, STEPS);
    let mut asked = world_of(&scene, UpdateMode::Local, &[]);
    let mut plain = world_of(&scene, UpdateMode::Local, &[]);
    let (mut fell, mut read) = (0, 0);
    for (k, step) in scene.steps.iter().enumerate() {
        asked.diagnose_next_step();
        asked.set_poses(step).unwrap_or_else(|e| panic!("step {}: {e}", k + 1));
        plain.set_poses(step).unwrap_or_else(|e| panic!("step {}: {e}", k + 1));
        assert_eq!(asked.mesh().digest(), plain.mesh().digest(), "step {}: asking changes the mesh", k + 1);
        assert!(plain.refusals().is_empty(), "step {}: refusals kept without being asked", k + 1);
        let report = asked.report().unwrap();
        let refusals = asked.refusals();
        if report.path() == "local" {
            assert!(refusals.is_empty(), "step {}: a refusal on the first rung of a step that stayed on it", k + 1);
            continue;
        }
        fell += 1;
        let first = refusals.first().unwrap_or_else(|| panic!("step {}: off the first rung without a refusal", k + 1));
        assert_eq!(first.rung, Rung::Local, "step {}", k + 1);
        assert_eq!(Some(first.refusal.error.to_string()), report.components.iter().find_map(|c| c.reason.clone()), "step {}", k + 1);
        assert!(first.refusal.mesh.is_some(), "step {}: the mesh the failure left", k + 1);
        let out = asked.unmeshed().len();
        assert!(refusals.iter().filter(|r| r.rung == Rung::Extended).count() >= out, "step {}: an object out without a refusal of the second rung", k + 1);
        for r in refusals {
            assert_eq!(r.refusal.stall.is_some(), r.refusal.error.rule == "ek-nokta-butcesi", "step {}: {}", k + 1, r.refusal.error);
            let (class, detail) = local_stall_text(r);
            assert_ne!(class, "not classed", "step {}: {detail}", k + 1);
            read += 1;
        }
    }
    assert!(fell > 0 && read >= fell, "{fell} steps off the first rung, {read} stalls read");
}

#[test]
#[ignore]
fn the_stalls_of_a_sunk_tiled_city_are_classed() {
    // Release, B-5 (docs/bulgular/B-5.md "Karolu şehirde"): what the steps of the sunk tiled city that leave the first
    // rung stall at. Every box of the city takes the first three steps of the scale measurement, the boxes of
    // `tiled_step_measurement` (rust/tetra/tests/scale.rs) first and in its order; a box whose step leaves the first
    // rung is removed if it is out of the mesh, and takes no further step, as there. The steps run twice: as measured
    // (a turn about the vertical and a shift), and with the shift alone, where the box's sides stay parallel to the
    // axes and no rounded intersection point leaves its triangle's plane (docs/mimari/ic-ice-gecme.md "4."): the
    // second has no bent triangles.
    //
    // The local placement gives no stall to read, only the text of its error. A fall's line has what the text says:
    // the edge that has no midpoint on the grid (its length, the depths of its ends, and whether it lies in a side
    // plane of the turned box). The stall of every failed local placement is classed too (T6.16a): the world keeps it
    // with the mesh it left (`World::diagnose_next_step`), by rung. The stall is also classed (`common::stall`) where a
    // rebuild meets it. At every step
    // the box's sub-scene (the box, its tile and the tiles that touch it: what the second rung places, K53) is rebuilt
    // alone at the step's poses, in a new cube. After the steps the whole city is rebuilt at the poses the boxes were
    // left in; an object it stalls at is classed and taken out, and the rest is rebuilt, up to 20 times. A row per
    // city has the steps, those off the first rung (of them with an object out, and with the failing edge in a side
    // plane of the box), the sub-scene rebuilds that stall with their classes, and the classes of the city's rebuild.
    //
    // The world has the deep rung (T6.16c): a row has the steps it placed, their time (the median and the slowest) and
    // how far below the grid the mesh went; the rebuilds within the grid's depth, which the deep rung does not change,
    // are left out. With TETRA_DEEP_RUNG=0 the world is without it, as before T6.16c, and the rebuilds are classed.
    use tetra::scenes::{City, CityLayout, city_scene};
    let deep_rung = std::env::var("TETRA_DEEP_RUNG").map_or(true, |v| v != "0");
    const COMMON: [u32; 10] = [33, 34, 35, 36, 37, 38, 41, 42, 43, 46];
    for (motion, turn) in [("turn and shift", true), ("shift only", false)] {
        for n in [50u32, 200, 800] {
            let city = City::boxes(CityLayout::SunkTiles, n, 1);
            let started = Instant::now();
            let mut w = World::new(city.seed);
            w.set_deep_rung(deep_rung);
            let refused = w.add_objects(city_scene(&city)).into_iter().filter(|r| r.is_err()).count();
            let loaded = started.elapsed().as_secs_f64();
            let name = |w: &World, o: u32| w.objects()[o as usize].name.clone();
            let (columns, tiles) = (city.columns(), city.parcels());
            // The times of the steps the deep rung placed (ms), the slowest step off the first rung and the deepest
            // exponent seen.
            let (mut by_deep, mut slowest, mut bits) = (Vec::new(), 0f64, 0u32);
            let mut parcels: Vec<u32> = COMMON.to_vec();
            parcels.extend((0..40).map(|i| i * n / 40));
            parcels.extend(0..n);
            let mut seen = std::collections::BTreeSet::new();
            parcels.retain(|p| seen.insert(*p));
            let (mut steps, mut fell, mut out, mut on_side, mut deep, mut stalled) = (0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
            let mut classes: BTreeMap<String, u32> = BTreeMap::new();
            // The classes of the local placements that failed, at the first rung, at the second and at the deep one.
            let mut rungs: [BTreeMap<String, u32>; 3] = Default::default();
            'boxes: for &p in &parcels {
                let Some(object) = (0..w.objects().len() as u32).find(|&o| !w.is_removed(o) && name(&w, o) == format!("box-{p}")) else { continue };
                for k in 1..=3u32 {
                    let q = if turn { [0.0, 0.0, k as f64 / 400.0, 1.0] } else { [0.0, 0.0, 0.0, 1.0] };
                    w.diagnose_next_step();
                    let stepped = Instant::now();
                    w.set_poses(&[(object, Pose { q, t: [0.02 * k as f64, 0.0, 0.0] })]).unwrap();
                    let took = stepped.elapsed().as_secs_f64() * 1e3;
                    steps += 1;
                    let report = w.report().unwrap();
                    let path = report.path().to_string();
                    let reasons: Vec<String> = report.components.iter().filter_map(|c| c.reason.clone()).collect();
                    let left: Vec<u32> = w.unmeshed().iter().map(|u| u.object).collect();
                    // The sub-scene at the step's poses: the tiles within a parcel of the box's, then the box.
                    let near = |t: u32| (t % columns).abs_diff(p % columns) <= 1 && (t / columns).abs_diff(p / columns) <= 1;
                    let around: Vec<u32> = (0..tiles).filter(|&t| near(t) && !w.is_removed(t)).chain([object]).collect();
                    assert!(around.iter().all(|&o| o == object || name(&w, o).starts_with("tile-")), "{city:?}: the tiles come first");
                    let surfaces: Vec<Surface> = around.iter().map(|&o| w.prepared()[o as usize].surface.as_deref().expect("a posed surface").clone()).collect();
                    let arrangement = intersect(&surfaces.iter().collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{city:?}, box-{p} step {k}: {e}"));
                    if deep_rung {
                        // The rebuild of the sub-scene is as without the deep rung.
                    } else if let Err((i, r)) = place_all_diagnosed(city.seed, &arrangement) {
                        stalled += 1;
                        let (class, detail) = stall_text(stall::diagnose(&arrangement, &surfaces, i, &r), &r);
                        println!("  {motion}, {n}: box-{p} step {k} ({path}): the sub-scene stalls at {}: {class}: {detail}", name(&w, around[i]));
                        *classes.entry(class).or_default() += 1;
                    }
                    if path == "local" {
                        continue;
                    }
                    fell += 1;
                    out += !left.is_empty() as u32;
                    if path == "deep" {
                        by_deep.push(took);
                    }
                    slowest = slowest.max(took);
                    bits = bits.max(w.mesh().deep.values().map(|d| d.exponent()).max().unwrap_or(0));
                    let left: Vec<String> = left.iter().map(|&o| name(&w, o)).collect();
                    println!("  {motion}, {n}: box-{p} step {k} is {path} in {took:.1} ms, out of the mesh {left:?}; {} deep vertices", w.mesh().deep.len());
                    for r in w.refusals() {
                        let (class, detail) = local_stall_text(r);
                        println!("    {} rung, {}: {class}: {detail}", r.rung.name(), name(&w, r.object));
                        let at = match r.rung {
                            Rung::Local => 0,
                            Rung::Extended => 1,
                            _ => 2,
                        };
                        *rungs[at].entry(class).or_default() += 1;
                    }
                    // The turn of the step: the quaternion (0, 0, k / 400, 1) turns by twice the angle of its half.
                    let theta = if turn { 2.0 * (k as f64 / 400.0).atan() } else { 0.0 };
                    for (j, reason) in reasons.iter().enumerate() {
                        let Some([a, b]) = points_in(reason) else {
                            println!("    first failure: {reason}");
                            continue;
                        };
                        let d = [0, 1, 2].map(|i| (b[i] - a[i]) as f64);
                        let across = (d[0] * d[0] + d[1] * d[1]).sqrt();
                        // The edge lies in a side plane of the box if its horizontal part runs along a side.
                        let off = |u: [f64; 2]| (d[0] * u[1] - d[1] * u[0]).abs();
                        let side = d[2] != 0.0 && off([theta.cos(), theta.sin()]).min(off([-theta.sin(), theta.cos()])) <= 1e-3 * across;
                        let depths = [tetra::grid::depth(&a), tetra::grid::depth(&b)];
                        on_side += (j == 0 && side) as u32;
                        deep += (j == 0 && depths.contains(&16)) as u32;
                        println!("    first failure: no midpoint on the grid; length {:.3e}, depths {depths:?}, rise over run {:.3}, in a side plane of the box: {side}", (across * across + d[2] * d[2]).sqrt(), d[2].abs() / across.max(1.0));
                    }
                    for o in w.unmeshed().iter().map(|u| u.object).collect::<Vec<_>>() {
                        w.remove_object(o).unwrap();
                    }
                    continue 'boxes;
                }
            }
            let stepping = started.elapsed().as_secs_f64();
            // The city's rebuild at the poses the boxes were left in: each stall is classed and its object taken out.
            let mut surfaces: Vec<Surface> = w.prepared().iter().map(|p| p.surface.as_deref().cloned().unwrap_or_else(Surface::empty)).collect();
            let mut whole: BTreeMap<String, u32> = BTreeMap::new();
            let mut placed = false;
            for _ in 0..if deep_rung { 0 } else { 20 } {
                let arrangement = match intersect(&surfaces.iter().collect::<Vec<_>>()) {
                    Ok(arrangement) => arrangement,
                    Err(e) => {
                        println!("  {motion}, {n}: the city's intersections fail: {e}");
                        break;
                    }
                };
                let Err((i, r)) = place_all_diagnosed(city.seed, &arrangement) else {
                    placed = true;
                    break;
                };
                let (class, detail) = stall_text(stall::diagnose(&arrangement, &surfaces, i, &r), &r);
                println!("  {motion}, {n}: the city's rebuild stalls at {}: {class}: {detail}", name(&w, i as u32));
                *whole.entry(class).or_default() += 1;
                surfaces[i] = Surface::empty();
            }
            by_deep.sort_by(f64::total_cmp);
            let (deep_median, deep_slowest) = (by_deep.get(by_deep.len() / 2).copied().unwrap_or(0.0), by_deep.last().copied().unwrap_or(0.0));
            println!(
                "{motion} | sunk-tiles {n} | {refused} refused by the load ({loaded:.1} s) | {steps} steps | {fell} off the first rung: {out} with an object out, {} placed by the deep rung (median {deep_median:.0} ms, slowest {deep_slowest:.0} ms; the slowest step off the first rung {slowest:.0} ms; {bits} bits below the grid), {on_side} in a side plane of the box, {deep} at an end of depth 16 | local stalls, first rung {:?}, second rung {:?}, deep rung {:?} | {stalled} sub-scene rebuilds stall {classes:?} | the city's rebuild: {whole:?}, {} | {stepping:.0} s and {:.0} s",
                by_deep.len(),
                rungs[0],
                rungs[1],
                rungs[2],
                if placed { "then placed" } else { "not placed in 20" },
                started.elapsed().as_secs_f64() - stepping
            );
        }
    }
}

#[test]
#[ignore]
fn the_deep_rung_on_the_sequences_of_b5_and_b6() {
    // Release, a measurement (T6.16d; docs/bulgular/B-5.md, B-6.md): the sequences whose steps leave an object out of
    // the mesh, in a local world without and with the deep rung (`World::set_deep_rung`): the cylinder through two
    // boxes, the random walk, the walk with the finer ball, and the touching pairs turned together. A row has the
    // steps by the lowest rung they went down to, the steps with an object out, the slowest step that left the first
    // rung and the deepest exponent the mesh reached. With the deep rung on, L2 is checked after every step that
    // left the first rung and at the end. No oracle is compared: the readers of a mesh with vertices below the grid
    // (the camera's view among them) come with T6.16c.
    let clean = |w: &World, what: &str| {
        let failures: Vec<String> = audit::errors(&audit::audit_global(w.mesh())).iter().map(|v| v.text()).collect();
        assert!(failures.is_empty(), "{what}: {failures:#?}");
    };
    let mut finer = motion_scene(MotionKind::RandomWalk, WALK);
    let mut ball = object_scene(ObjectKind::Icosphere, 2, 1).remove(0);
    ball.positions.iter_mut().for_each(|p| (0..3).for_each(|k| p[k] = p[k] * 0.9 + [2.4, 0.0, 0.0][k]));
    finer.objects[1] = ball;
    let sequences = [("cylinder", motion_scene(MotionKind::CylinderTwoBoxes, STEPS)), ("random walk", motion_scene(MotionKind::RandomWalk, WALK)), ("finer ball", finer)];
    for (name, scene) in &sequences {
        for deep in [false, true] {
            let mut w = world_of(scene, UpdateMode::Local, &[]);
            w.set_deep_rung(deep);
            let mut paths: BTreeMap<String, u32> = BTreeMap::new();
            let (mut out, mut slowest, mut bits, mut most) = (Vec::new(), 0f64, 0u32, 0usize);
            let started = Instant::now();
            for (k, step) in scene.steps.iter().enumerate() {
                let stepped = Instant::now();
                w.set_poses(step).unwrap_or_else(|e| panic!("{name} step {}: {e}", k + 1));
                let took = stepped.elapsed().as_secs_f64() * 1e3;
                let path = w.report().unwrap().path().to_string();
                if path != "local" {
                    slowest = slowest.max(took);
                    if deep {
                        clean(&w, &format!("{name} step {}, {path}", k + 1));
                    }
                    let placed: Vec<usize> = w.report().unwrap().components.iter().map(|c| c.objects.len()).collect();
                    println!("  {name}, deep rung {deep}: step {} is {path} in {took:.1} ms; components of {placed:?} objects; {} deep vertices", k + 1, w.mesh().deep.len());
                }
                if !w.unmeshed().is_empty() {
                    out.push(k + 1);
                }
                *paths.entry(path).or_default() += 1;
                bits = bits.max(w.mesh().deep.values().map(|d| d.exponent()).max().unwrap_or(0));
                most = most.max(w.mesh().deep.len());
            }
            clean(&w, name);
            println!(
                "{name} | deep rung {deep} | {} steps {paths:?} | an object out at {out:?} | the slowest step off the first rung {slowest:.1} ms | {bits} bits below the grid, at most {most} deep vertices | {:.1} s",
                scene.steps.len(),
                started.elapsed().as_secs_f64()
            );
        }
    }
    for deep in [false, true] {
        let mut paths: BTreeMap<String, u32> = BTreeMap::new();
        let (mut out, mut slowest, mut bits) = (Vec::new(), 0f64, 0u32);
        for (turn, axis, angle) in TURNS {
            for (name, objects) in touching_pairs() {
                let what = format!("{turn} {name}");
                let mut w = World::new(common::SEED);
                for r in w.add_objects(objects.clone()) {
                    r.unwrap_or_else(|e| panic!("{what}: {e}"));
                }
                w.set_deep_rung(deep);
                let stepped = Instant::now();
                w.set_poses(&turned_together(&objects, axis, angle)).unwrap_or_else(|e| panic!("{what}: {e}"));
                let took = stepped.elapsed().as_secs_f64() * 1e3;
                let path = w.report().unwrap().path().to_string();
                if path != "local" {
                    slowest = slowest.max(took);
                }
                if let [u, ..] = w.unmeshed() {
                    out.push(format!("{what}: {} {}", u.object, u.error.rule));
                }
                if deep {
                    clean(&w, &what);
                }
                bits = bits.max(w.mesh().deep.values().map(|d| d.exponent()).max().unwrap_or(0));
                *paths.entry(path).or_default() += 1;
            }
        }
        println!("turned touching pairs | deep rung {deep} | {paths:?} | a box out in {out:#?} | the slowest step off the first rung {slowest:.1} ms | {bits} bits below the grid");
    }
}
