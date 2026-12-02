//! Placement of crossing and nested objects and their owner sets (T5.2b; docs/mimari/ic-ice-gecme.md "6.", "7.",
//! "10. Doğrulama"; arsiv/gorevler/T5.2.md). The scenes of T5.2a with 500 scene points: L2 has no error, every
//! facet is marked and every subsegment protected, the wings around a shared subsegment alternate A, B, A, B, and
//! every tet's owner set equals the objects whose representation holds its centroid (exact ray parity, independent of
//! the mesh's marks), and the overlaps are the brute force's on the surfaces (`common::placed::oracle_overlaps`).
//! Nested objects place in either order; a ball through a wall reports its overlap events. The
//! survey pins what places: every scene at rest (the touching pairs with exact contacts since T5.10c, their tests in
//! `contact.rs`). The crossing motion sequences of T5.2b2 are in `motion.rs`.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use common::crossing::{crossing_scenes, near_coincidence, surfaces_of, touching_pairs};
use common::placed::{check_owners, check_placed, oracle_overlaps};
use common::stall::{self, Class};
use tetra::intersect::intersect;
use tetra::mesh::VertexKind;
use tetra::scenes::{ObjectKind, SceneKind, object_scene, scene_points};
use tetra::surface::{ObjectInput, Surface};
use tetra::world::{Overlap, OverlapChange, Pose, Relation, UpdateMode, World, place_all, place_all_diagnosed};

const SEED: u64 = 23;

/// A world with the objects at rest and `points` random scene points.
fn world_of(objects: &[ObjectInput], points: u32, what: &str) -> World {
    let mut w = World::new(SEED);
    w.set_mode(UpdateMode::Rebuild);
    for r in w.add_objects(objects.to_vec()) {
        r.unwrap_or_else(|e| panic!("{what}: {e}"));
    }
    w.set_scene(scene_points(SceneKind::Random, points, 0, SEED).unwrap()).unwrap();
    w.build(None).unwrap_or_else(|e| panic!("{what}: {e}"));
    w
}

/// A world with the objects at rest, or the error of the first object refused.
fn try_world(objects: &[ObjectInput], points: u32) -> Result<World, tetra::error::MeshError> {
    let mut w = World::new(SEED);
    w.set_mode(UpdateMode::Rebuild);
    for r in w.add_objects(objects.to_vec()) {
        r?;
    }
    w.set_scene(scene_points(SceneKind::Random, points, 0, SEED).unwrap()).unwrap();
    w.build(None)?;
    Ok(w)
}

#[test]
fn crossing_scenes_place_with_their_owner_sets() {
    for (name, objects) in crossing_scenes() {
        let start = Instant::now();
        let w = world_of(&objects, 500, &name);
        let ms = start.elapsed().as_secs_f64() * 1e3;
        let mesh = w.mesh();
        let shared = check_placed(mesh, &name, false);
        let surfaces: Vec<&Surface> = (0..objects.len() as u32).map(|o| w.representation(o)).collect();
        let tets = check_owners(mesh, &surfaces, &name);
        let arr = w.arrangement();
        let points = mesh.vertices.iter().filter(|v| v.kind() == VertexKind::Intersection as i32).count();
        assert_eq!(points, arr.points.len(), "{name}: every intersection point is a vertex once");
        let curve_pieces: usize = arr.curves.iter().map(|c| c.points.len()).sum();
        assert!(shared as usize >= curve_pieces, "{name}: every piece of a curve is a shared subsegment");
        // The draw packet's crossing bit (T5.2c2) marks exactly the subsegments whose four wings alternate.
        let crossing = mesh.segments.iter().filter(|&(&(a, b), s)| tetra::inspect::crosses(mesh, a, b, s)).count();
        assert_eq!(crossing, shared as usize, "{name}: crossing subsegments");
        let overlaps = w.overlaps();
        let posed: Vec<&Surface> = w.prepared().iter().map(|p| p.surface.as_deref().unwrap()).collect();
        assert_eq!(Some(overlaps.to_vec()), oracle_overlaps(&posed), "{name}: the brute force's overlaps");
        if name == "nested boxes" {
            assert_eq!(overlaps, [Overlap { objects: [0, 1], relation: Relation::Containing }], "{name}");
            let both = mesh.active_tets().filter(|&t| mesh.owner_sets[mesh.tet(t).owner() as usize] == [0, 1]).count();
            assert!(both > 0, "{name}: the inner box's inside holds both objects");
        } else {
            let pairs: BTreeSet<[u32; 2]> = arr.curves.iter().map(|c| c.objects).collect();
            let expected: Vec<Overlap> = pairs.into_iter().map(|objects| Overlap { objects, relation: Relation::Crossing }).collect();
            assert_eq!(overlaps, expected, "{name}");
        }
        let stats: Vec<String> = w
            .placements()
            .iter()
            .map(|p| {
                let s = &p.stats;
                format!("{}+{} points, {} shared, {} Steiner, depth {}", s.intersection_points, s.shared_points, s.shared_segments, s.steiner_points(), s.max_depth)
            })
            .collect();
        println!("{name}: {tets} tets, {} curve points, {shared} shared subsegments ({}); {ms:.0} ms", arr.points.len(), stats.join("; "));
    }
}

#[test]
fn nested_objects_place_in_either_order() {
    // The rule of K5 that refused nesting is lifted (K16): the filling crosses the other object's walls.
    let objects = crossing_scenes().into_iter().find(|(n, _)| n == "nested boxes").unwrap().1;
    for (order, outer) in [([0, 1], 0), ([1, 0], 1)] {
        let objects: Vec<ObjectInput> = order.iter().map(|&k| objects[k].clone()).collect();
        let w = world_of(&objects, 0, "nested boxes");
        check_placed(w.mesh(), "nested boxes", false);
        assert_eq!(w.overlaps(), [Overlap { objects: [outer, 1 - outer], relation: Relation::Containing }]);
        let later = &w.placements()[1];
        let (crossed, outside): (&[u32], &[u32]) = if outer == 0 { (&[], &[0]) } else { (&[0], &[]) };
        assert_eq!((later.crossed.as_slice(), later.outside.as_slice()), (crossed, outside), "outer object {outer}");
    }
}

#[test]
fn a_refined_arrangement_places() {
    // k = 4 leaves four midpoint levels to the subsegments at intersection points; the representation of T5.9 needs no
    // more (B-5).
    let owned = near_coincidence();
    let surfaces: Vec<&Surface> = owned.iter().collect();
    let arr = intersect(&surfaces).unwrap();
    assert_eq!(arr.k, 4);
    let (mesh, _) = place_all(SEED, &arr).unwrap_or_else(|(k, e)| panic!("object {k}: {e}"));
    check_placed(&mesh, "near coincidence", false);
    let reps: Vec<&Surface> = arr.representations.iter().map(|r| &*r.surface).collect();
    check_owners(&mesh, &reps, "near coincidence");
}

#[test]
fn a_ball_through_a_wall_reports_its_overlap_events() {
    // A ball crossing a box's wall moves out of the box, into its middle and back to the wall: the crossing ends, a
    // containment starts, and back at the wall the pair still overlaps (no event; the relation is crossing again).
    let objects = crossing_scenes().into_iter().find(|(n, _)| n == "icosphere through a box wall 2").unwrap().1;
    let mut w = world_of(&objects, 200, "ball");
    let crossing = Overlap { objects: [0, 1], relation: Relation::Crossing };
    let inside = Overlap { objects: [0, 1], relation: Relation::Containing };
    assert_eq!(w.overlaps(), [crossing]);
    let moved = |t: [f64; 3]| [(1, Pose { q: Pose::REST.q, t })];
    let ended = [(OverlapChange::Ended, crossing)];
    let started = [(OverlapChange::Started, inside)];
    let (only_crossing, only_inside) = ([crossing], [inside]);
    // A step's translation of the ball, the overlaps after it and its events.
    type Expected<'a> = ([f64; 3], &'a [Overlap], &'a [(OverlapChange, Overlap)]);
    let steps: [Expected; 3] =
        [([1.0, 0.0, 0.0], &[], &ended), ([-1.5, 0.0, 0.0], &only_inside, &started), ([0.0; 3], &only_crossing, &[])];
    for (k, (t, overlaps, events)) in steps.into_iter().enumerate() {
        w.set_poses(&moved(t)).unwrap_or_else(|e| panic!("step {}: {e}", k + 1));
        check_placed(w.mesh(), "ball", false);
        let report = w.report().unwrap();
        let got: Vec<(OverlapChange, Overlap)> = report.events.iter().map(|e| (e.change, e.overlap)).collect();
        assert_eq!((w.overlaps().as_slice(), got.as_slice()), (overlaps, events), "step {}", k + 1);
        assert_eq!((report.points as usize, report.curves as usize), (w.components().points(w.arrangement()), w.arrangement().curves.len()));
    }
    // Back at rest the mesh is the rest mesh: no history is carried.
    assert_eq!(w.mesh().digest(), world_of(&objects, 200, "ball").mesh().digest());
}

/// The measurement of B-5 (release, `--ignored`; T5.6, docs/bulgular/B-5.md): every crossing scene, the near
/// coincidence and every touching pair at rest, placed as the world places them (the same refusals). A placed scene
/// reports k, its points, Steiner points and deepest split, and its needles with the Steiner points on them; a
/// refusal reports its class and measures (`common::stall`). The counts are pinned. The representation before T5.9
/// and its counts are in B-5 "Öntip (a)".
#[test]
#[ignore]
fn survey_placement() {
    let mut scenes: Vec<(String, Vec<Surface>, Option<Vec<ObjectInput>>)> = Vec::new();
    for (name, objects) in crossing_scenes().into_iter().chain(touching_pairs()) {
        scenes.push((name, surfaces_of(&objects), Some(objects)));
    }
    scenes.push(("near coincidence (k = 4)".into(), near_coincidence().to_vec(), None));
    let (mut placed, mut needles) = (0, [0u32; 3]);
    let mut classes: BTreeMap<Class, u32> = BTreeMap::new();
    let e = |x: f64| format!("{x:.1e}");
    for (name, surfaces, objects) in &scenes {
        let refs: Vec<&Surface> = surfaces.iter().collect();
        let arr = intersect(&refs).unwrap();
        // The scene's worst bent triangle and the best triangulation of its sub-polygon.
        let worst = (0..surfaces.len())
            .flat_map(|k| stall::sub_polygons(&arr, k).into_iter().map(move |sp| (k, sp)))
            .map(|(k, sp)| stall::needle(&arr, surfaces, k, &sp))
            .fold(None, |m: Option<(f64, Option<f64>)>, x| if m.is_none_or(|m| x.0 < m.0) { Some(x) } else { m });
        let worst = worst.map_or("no bent triangle".into(), |(w, b)| format!("worst needle {} (best {})", e(w), b.map_or("-".into(), e)));
        let result = place_all_diagnosed(SEED, &arr);
        if let Some(objects) = objects {
            assert_eq!(try_world(objects, 0).is_ok(), result.is_ok(), "{name}: the world places as place_all_diagnosed");
        }
        match result {
            Ok((mesh, ps)) => {
                placed += 1;
                let steiner: u32 = ps.iter().map(|p| p.stats.steiner_points()).sum();
                let depth = ps.iter().map(|p| p.stats.max_depth).max().unwrap();
                let (n, on, all) = stall::steiner_on_needles(&arr, &mesh, &ps);
                needles = [needles[0] + n, needles[1] + on, needles[2] + all];
                println!("ok   {name}: k {}, {} points, {steiner} Steiner, depth {depth}; {worst}; {n} needles with {on} Steiner points", arr.k, arr.points.len());
            }
            Err((k, r)) => {
                let d = stall::diagnose(&arr, surfaces, k, &r).unwrap_or_else(|| panic!("{name}: {} has no stall", r.error));
                let class = d.class();
                *classes.entry(class).or_default() += 1;
                let near = d.near.map_or("-".into(), |(x, a)| format!("{} at {}", e(x), a.map_or("-".into(), |a| format!("{a:.1e} deg"))));
                let obstacle = d.obstacle.map_or(String::new(), |(h, rho, nearest, edge)| {
                    format!(", obstacle at {} / {}, sqrt(hd he) {}, X: nearest vertex {}, boundary {}", e(h[0]), e(h[1]), e(rho), e(nearest), e(edge))
                });
                let needle = d.needle.map_or("-".into(), |(w, b)| format!("{} (best {})", e(w), b.map_or("-".into(), e)));
                println!(
                    "FAIL {name}: {class:?}: object {k}, {:?} {:?} depth {} length {}{}; near {near}{obstacle}; needle at the stall {needle}; {worst}",
                    d.step,
                    d.kind,
                    d.depth,
                    e(d.length),
                    if d.coplanar { " (coplanar facets)" } else { "" },
                );
            }
        }
    }
    println!("{placed} placed; their needles {} with {} of their {} Steiner points", needles[0], needles[1], needles[2]);
    println!("refusals per class: {classes:?}");
    // T5.10c: without the shift the thin structures of the touching pairs are exact contacts and place.
    assert_eq!(placed, 94);
    assert_eq!(classes.into_iter().collect::<Vec<_>>(), []);
}

#[test]
fn the_viewer_scene_is_a_crossing_scene() {
    // T5.2c2: the object scene of the viewer, the Wasm fixtures and the smoke test (`ObjectKind::BallThroughWall`) is
    // "icosphere through a box wall 2" of the crossing tests, so that every check made here holds for it.
    let scene = object_scene(ObjectKind::BallThroughWall, 0, 1);
    let crossing = crossing_scenes().into_iter().find(|(n, _)| n == "icosphere through a box wall 2").unwrap().1;
    assert_eq!(scene.len(), crossing.len());
    for (a, b) in scene.iter().zip(&crossing) {
        assert_eq!((&a.positions, &a.triangles), (&b.positions, &b.triangles), "{}", a.name);
    }
}
