//! Loading, adding and removing objects (T6.2; docs/mimari/olcek.md "4."). In the rebuild mode the bulk load
//! (`World::add_objects`, T6.2c) of a scene into an empty world gives the mesh, the representations, the overlaps and
//! the contacts that adding its objects one by one into a world framed by their box gives, with one rebuild; an input
//! that preparation rejects, or a malformed one, is refused and reported, the others are loaded. The mapping is fixed
//! by the first load or a frame (T6.2b): a later object is prepared with it alone and refused outside the cube; the
//! remapping is an explicit rebuild.
//!
//! In the local mode (T6.2d) the new objects and the neighbours whose representations change are placed in the mesh as
//! it is, among the scene points, and a removed object leaves with its neighbours placed again: every change runs in a
//! local world and in a world of the rebuild mode (the oracle, `common::compare`), and after every change the local
//! mesh's L2 is clean and the arrangement, the overlaps, the contacts, the views of two cameras and 10³ vertex pairs
//! held by stable keys are the oracle's. The objects are added one by one, in a mixed order and in bulk, then each is
//! removed and added again. Scenes: the accepted object scenes of T3.1, the crossing and touching scenes
//! (`common::crossing`), the objects of the motion scenes, small cities and the apart city of 50 boxes.

mod common;

use common::compare::{meshed, same_as_rebuild};
use common::crossing::crossing_scenes;
use tetra::audit;
use tetra::inspect::{draw_packet, header};
use tetra::mesh::{Mesh, VertexKind};
use tetra::rng::Rng;
use tetra::scenes::{City, CityLayout, MotionKind, ObjectKind, SceneKind, city_scene, motion_scene, object_scene, scene_points};
use tetra::surface::ObjectInput;
use tetra::visibility::{PartView, Visibility};
use tetra::world::{ChangeKind, LocalReport, Pose, UpdateMode, VertexKey, World};

const SEED: u64 = 17;
/// The scene points of the worlds the changes run in.
const POINTS: u32 = 200;

/// The scenes the bulk load is checked on, by name.
fn scenes() -> Vec<(String, Vec<ObjectInput>)> {
    let mut scenes: Vec<(String, Vec<ObjectInput>)> = ObjectKind::ALL
        .iter()
        .filter(|&&k| !matches!(k, ObjectKind::EdgeSharingBoxes | ObjectKind::CornerSharingBoxes | ObjectKind::MixedBox))
        .map(|&k| (k.name().to_string(), object_scene(k, 0, 1)))
        .collect();
    scenes.extend(crossing_scenes());
    scenes.extend(MotionKind::ALL.iter().map(|&k| (format!("{k:?}"), motion_scene(k, 1).objects)));
    for layout in CityLayout::ALL {
        let city = City { layout, objects: 6, spheres: 300, subdivisions: 1, seed: 2 };
        scenes.push((format!("{} city", layout.name()), city_scene(&city)));
    }
    scenes
}

/// The box of the objects' rest positions.
fn frame(objects: &[ObjectInput]) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in objects.iter().flat_map(|o| &o.positions) {
        for k in 0..3 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    (lo, hi)
}

/// The objects added one by one into a world of the rebuild mode whose frame is their box (the mapping K14 builds
/// from all of them).
fn one_by_one(objects: &[ObjectInput]) -> (World, Vec<Result<u32, String>>) {
    let mut w = World::new(SEED);
    w.set_mode(UpdateMode::Rebuild);
    let (lo, hi) = frame(objects);
    w.set_frame(lo, hi).unwrap();
    let results = objects.iter().map(|o| w.add_object(o.clone()).map_err(|e| e.to_string())).collect();
    (w, results)
}

fn same_world(a: &World, b: &World, what: &str) {
    assert_eq!(a.mesh().digest(), b.mesh().digest(), "{what}: the mesh");
    assert!(a.mesh() == b.mesh(), "{what}: the mesh records");
    assert_eq!(a.arrangement().representations.len(), b.arrangement().representations.len(), "{what}");
    for o in 0..a.objects().len() as u32 {
        assert_eq!(a.representation(o), b.representation(o), "{what}: representation {o}");
    }
    assert_eq!(a.overlaps(), b.overlaps(), "{what}: overlaps");
    assert_eq!(a.contacts(), b.contacts(), "{what}: contacts");
    assert_eq!(a.map(), b.map(), "{what}: the mapping");
}

#[test]
fn in_the_rebuild_mode_a_bulk_load_is_adding_one_by_one_with_one_rebuild() {
    let mut checked = 0;
    for (name, objects) in scenes() {
        let (single, singles) = one_by_one(&objects);
        assert!(singles.iter().all(Result::is_ok), "{name}: {singles:?}");
        let mut bulk = World::new(SEED);
        bulk.set_mode(UpdateMode::Rebuild);
        let results = bulk.add_objects(objects.clone());
        let ids: Vec<u32> = results.iter().map(|r| *r.as_ref().unwrap()).collect();
        assert_eq!(ids, (0..objects.len() as u32).collect::<Vec<_>>(), "{name}");
        assert_eq!(bulk.rebuilds(), 1, "{name}: one rebuild");
        same_world(&bulk, &single, &name);
        assert!(audit::errors(&audit::audit(bulk.mesh(), 2)).is_empty(), "{name}: L2");
        checked += 1;
    }
    assert!(checked >= 30, "{checked} scenes");
}

#[test]
fn a_bulk_load_refuses_what_preparation_rejects_and_loads_the_rest() {
    // A box with a turned triangle and an input with an index out of range among three loadable objects: both are
    // refused with their rule and name, the others get ids in order, and the mesh is that of adding the loaded ones
    // (the mapping is built from them alone).
    let mut objects = object_scene(ObjectKind::NearPair, 0, 1);
    objects.insert(1, object_scene(ObjectKind::MixedBox, 0, 1).remove(0));
    let mut broken = object_scene(ObjectKind::Box, 0, 1).remove(0);
    broken.name = "broken".into();
    broken.triangles[0][0] = 99;
    objects.push(broken);
    let mut far = object_scene(ObjectKind::Box, 0, 1).remove(0);
    far.name = "far box".into();
    far.positions.iter_mut().for_each(|p| p[0] += 6.0);
    objects.push(far);
    let mut w = World::new(SEED);
    w.set_mode(UpdateMode::Rebuild);
    let results = w.add_objects(objects.clone());
    let got: Vec<String> = results.iter().map(|r| r.as_ref().map_or_else(|e| e.to_string(), |id| id.to_string())).collect();
    assert_eq!(got[0], "0");
    assert!(got[1].starts_with("karisik-yon: mixed-box: "), "{}", got[1]);
    assert_eq!(got[2], "1");
    assert!(got[3].starts_with("girdi-indis: broken"), "{}", got[3]);
    assert_eq!(got[4], "2");
    let loaded: Vec<ObjectInput> = [0, 2, 4].iter().map(|&i| objects[i].clone()).collect();
    let (single, _) = one_by_one(&loaded);
    same_world(&w, &single, "the loaded objects");
    assert_eq!(w.objects().iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["near-a", "near-b", "far box"]);
    // Into a world with objects the new ones are prepared with its mapping.
    let more = w.add_objects(vec![object_scene(ObjectKind::Icosphere, 1, 1).remove(0)]);
    assert_eq!(more.len(), 1);
    assert_eq!(*more[0].as_ref().unwrap(), 3);
    assert_eq!(w.add_objects(Vec::new()).len(), 0);
    let mut empty = World::new(SEED);
    let all_bad = empty.add_objects(vec![object_scene(ObjectKind::MixedBox, 0, 1).remove(0)]);
    assert!(all_bad[0].is_err() && empty.objects().is_empty() && empty.rebuilds() == 0);
}

#[test]
fn the_first_load_fixes_the_mapping() {
    // T6.2b: the mapping of the first load stays; a later object is prepared with it, the others keep their
    // representations, and an object that falls outside the cube is refused (`cerceve-disi`) and changes nothing.
    let scene = object_scene(ObjectKind::NearPair, 0, 1);
    let mut w = World::new(SEED);
    assert!(w.add_objects(scene.clone()).iter().all(Result::is_ok));
    let map = *w.map().unwrap();
    let before: Vec<_> = (0..2).map(|o| w.representation(o).clone()).collect();
    let mut inside = object_scene(ObjectKind::Box, 0, 1).remove(0);
    inside.positions.iter_mut().for_each(|p| *p = [0.2 * p[0], 0.2 * p[1], 0.2 * p[2] + 1.5]);
    assert_eq!(w.add_object(inside.clone()).unwrap(), 2);
    assert_eq!(*w.map().unwrap(), map, "the mapping stays");
    assert_eq!((0..2).map(|o| w.representation(o).clone()).collect::<Vec<_>>(), before, "the others keep theirs");
    let digest = w.mesh().digest();
    let mut far = inside.clone();
    far.name = "far".into();
    far.positions.iter_mut().for_each(|p| p[0] += 40.0);
    let e = w.add_object(far.clone()).unwrap_err();
    assert!(e.to_string().starts_with("cerceve-disi: far: "), "{e}");
    assert_eq!((w.mesh().digest(), w.objects().len()), (digest, 3), "a refused object changes nothing");
    // A frame that would put an object outside the cube is refused; the remapping rebuilds with K14's mapping of all
    // the objects and is the bulk load of them.
    let small = w.set_frame([0.0; 3], [0.1; 3]).unwrap_err().to_string();
    assert!(small.starts_with("cerceve-disi: near-a: the mapping would reject it: "), "{small}");
    assert_eq!(w.mesh().digest(), digest);
    let rebuilds = w.rebuilds();
    w.set_frame([-60.0; 3], [60.0; 3]).unwrap();
    assert_eq!(w.rebuilds(), rebuilds + 1);
    assert_eq!(w.add_object(far.clone()).unwrap(), 3, "inside the larger frame");
    w.remap().unwrap();
    let mut all = scene;
    all.extend([inside, far]);
    let mut bulk = World::new(SEED);
    bulk.set_mode(UpdateMode::Rebuild);
    assert!(bulk.add_objects(all).iter().all(Result::is_ok));
    same_world(&w, &bulk, "remapped");
    let mut empty = World::new(SEED);
    empty.set_frame([0.0; 3], [1.0; 3]).unwrap();
    assert_eq!(empty.rebuilds(), 0, "an empty world only takes the frame");
    assert!(empty.set_frame([1.0; 3], [1.0; 3]).unwrap_err().to_string().starts_with("sahne-olcegi"));
}

/// A world of a mode framed by the objects' box, with `points` random scene points built.
fn framed(objects: &[ObjectInput], mode: UpdateMode, points: u32) -> World {
    let mut w = World::new(SEED);
    w.set_mode(mode);
    let (lo, hi) = frame(objects);
    w.set_frame(lo, hi).unwrap();
    w.set_scene(scene_points(SceneKind::Random, points, 0, SEED).unwrap()).unwrap();
    w.build(None).unwrap();
    w
}

/// An object change of a sequence: some of the scene's objects added (by index, in order), or an object removed (by id).
#[derive(Clone, Debug)]
enum Change {
    Add(Vec<usize>),
    Remove(u32),
}

/// What the local world did in a sequence.
#[derive(Debug, Default)]
struct Summary {
    changes: u32,
    /// Changes whose components were all placed at the first rung.
    local: u32,
    /// Changes with a component that went down the rungs, each with the lowest rung and the errors of the first ones.
    extended: Vec<(String, String)>,
    /// Removals that left an object out of the mesh (in both worlds).
    unmeshed: Vec<String>,
    sums: LocalReport,
    visible_pairs: u32,
}

/// Runs changes in a local world and a world of the rebuild mode and checks every change: the same results, no rebuild
/// in the local world, the oracle (`same_as_rebuild`) and, after a removal, nothing of the removed object in the local
/// mesh and the other objects' input vertices still at their keys.
fn run(name: &str, objects: &[ObjectInput], changes: &[Change], worlds: &mut [World; 2], summary: &mut Summary) {
    let (mut view, mut vis) = (PartView::new(SEED), [Visibility::new(SEED), Visibility::new(SEED)]);
    for (k, change) in changes.iter().enumerate() {
        let what = format!("{name}: change {} {change:?}", summary.changes + 1);
        let rebuilds = worlds[0].rebuilds();
        let held: Vec<(VertexKey, [i64; 3])> = match change {
            Change::Remove(o) => {
                let w = &worlds[0];
                meshed(w)
                    .into_iter()
                    .filter(|x| x != o)
                    .flat_map(|object| (0..w.objects()[object as usize].positions.len() as u32).map(move |vertex| VertexKey::Input { object, vertex }))
                    .filter_map(|key| w.vertex_by_key(key).map(|v| (key, *w.mesh().position(v))))
                    .collect()
            }
            Change::Add(_) => Vec::new(),
        };
        let results: Vec<Vec<Result<u32, String>>> = worlds
            .iter_mut()
            .map(|w| match change {
                Change::Add(list) => w.add_objects(list.iter().map(|&i| objects[i].clone()).collect()).into_iter().map(|r| r.map_err(|e| e.to_string())).collect(),
                Change::Remove(o) => vec![w.remove_object(*o).map(|()| *o).map_err(|e| e.to_string())],
            })
            .collect();
        assert_eq!(results[0], results[1], "{what}");
        assert!(results[0].iter().all(Result::is_ok), "{what}: {:?}", results[0]);
        let [local, rebuild] = &*worlds;
        let report = local.change().unwrap();
        assert_eq!(report.kind, if matches!(change, Change::Add(_)) { ChangeKind::Add } else { ChangeKind::Remove }, "{what}");
        let out = |w: &World| w.unmeshed().iter().map(|u| u.object).collect::<Vec<u32>>();
        assert_eq!(out(local), out(rebuild), "{what}: the objects out of the mesh");
        summary.changes += 1;
        assert_eq!(local.rebuilds(), rebuilds, "{what}: a local change does not rebuild");
        let r = report.local.as_ref().unwrap();
        for i in 0..3 {
            summary.sums.removed[i] += r.removed[i];
        }
        summary.sums.residuals += r.residuals;
        summary.sums.absorbed += r.absorbed;
        summary.sums.lifted += r.lifted;
        summary.sums.added += r.added;
        match report.path() {
            "local" => summary.local += 1,
            path => {
                let reasons: Vec<&str> = report.components.iter().filter_map(|c| c.reason.as_deref()).collect();
                summary.extended.push((what.clone(), format!("{path}: {}", reasons.join("; "))));
            }
        }
        if !local.unmeshed().is_empty() {
            summary.unmeshed.push(what.clone());
        }
        if let Change::Remove(o) = *change {
            assert!(local.is_removed(o) && local.representation(o).facets.is_empty(), "{what}");
            let mesh = local.mesh();
            let named = (0..mesh.vertices.len() as u32).filter(|&v| !mesh.vertices[v as usize].is_free() && mesh.vertex_objects(v).contains(&o)).count();
            let owned = mesh.facets.iter().filter(|f| f.owners.iter().any(|x| x.0 == o)).count();
            let sets = (0..mesh.owner_sets.len()).filter(|&s| mesh.owner_counts[s] > 0 && mesh.owner_sets[s].contains(&o)).count();
            assert_eq!((named, owned, sets), (0, 0, 0), "{what}: the removed object's vertices, facets and owner sets");
            for (key, position) in &held {
                let v = local.vertex_by_key(*key).unwrap_or_else(|| panic!("{what}: {key:?}"));
                assert_eq!(local.mesh().position(v), position, "{what}: {key:?}");
            }
        }
        let (pairs, _) = same_as_rebuild(local, rebuild, &mut view, &mut vis, 0x10ad ^ k as u64, &what);
        summary.visible_pairs += pairs;
    }
}

/// The changes of a scene: its objects added one by one in order, in a mixed order and in bulk (each in new worlds),
/// then each object removed and added again (it gets a new id).
fn sequences(n: usize) -> Vec<(&'static str, Vec<Change>)> {
    let mut mixed: Vec<usize> = (0..n).collect();
    let mut rng = Rng::new(SEED);
    for i in (1..n).rev() {
        mixed.swap(i, rng.below(i as u64 + 1) as usize);
    }
    let mut again = vec![Change::Add((0..n).collect())];
    for o in 0..n {
        again.extend([Change::Remove(o as u32), Change::Add(vec![o])]);
    }
    vec![
        ("one by one", (0..n).map(|i| Change::Add(vec![i])).collect()),
        ("mixed", mixed.into_iter().map(|i| Change::Add(vec![i])).collect()),
        ("bulk, then each removed and added again", again),
    ]
}

fn check_scene(name: &str, objects: &[ObjectInput], summary: &mut Summary) {
    for (order, changes) in sequences(objects.len()) {
        let mut worlds = [framed(objects, UpdateMode::Local, POINTS), framed(objects, UpdateMode::Rebuild, POINTS)];
        run(&format!("{name}, {order}"), objects, &changes, &mut worlds, summary);
    }
}

fn report(summary: &Summary) {
    println!(
        "{} changes, {} at the first rung; down the rungs {:#?}; out of the mesh after {:?}; removed {:?}, residuals {}, absorbed {}, lifted {}, added {}; {} visible pairs",
        summary.changes,
        summary.local,
        summary.extended,
        summary.unmeshed,
        summary.sums.removed,
        summary.sums.residuals,
        summary.sums.absorbed,
        summary.sums.lifted,
        summary.sums.added,
        summary.visible_pairs
    );
}

#[test]
fn adding_and_removing_objects_locally_is_the_rebuild() {
    let mut summary = Summary::default();
    for (name, objects) in scenes() {
        check_scene(&name, &objects, &mut summary);
    }
    report(&summary);
    // Stop rule of T6.2 (then for the fallbacks to the rebuild): at most 5 % of the changes leave the first rung.
    assert!(summary.extended.len() * 20 <= summary.changes as usize, "{} of {} changes went down the rungs", summary.extended.len(), summary.changes);
}

#[test]
fn the_apart_city_is_added_and_removed_locally() {
    // The apart city of 50 boxes (no box touches another): every change places only the boxes it adds and takes out
    // only the one it removes; none rebuilds.
    let objects = city_scene(&City::boxes(CityLayout::Apart, 50, 1));
    let mut summary = Summary::default();
    check_scene("apart city of 50 boxes", &objects, &mut summary);
    report(&summary);
    assert!(summary.extended.is_empty() && summary.unmeshed.is_empty(), "{summary:?}");
}

#[test]
fn a_starved_change_is_placed_extended() {
    // With a zero Steiner budget at the first rung (`starve_next_step`) a change among scene points whose placements
    // need a Steiner point places its component extended (T6.4b): nothing is rebuilt, the arrangement is the rebuild's
    // and the report gives the rung and its reason. One that needs none stays at the first rung. Both changes of every
    // object are starved.
    let objects = crossing_scenes().into_iter().find(|(n, _)| n == "icosphere through a box wall 2").unwrap().1;
    let mut worlds = [framed(&objects, UpdateMode::Local, 1000), framed(&objects, UpdateMode::Rebuild, 1000)];
    let mut fell = Vec::new();
    let changes: Vec<Change> = (0..objects.len()).map(|i| Change::Add(vec![i])).chain([Change::Remove(1), Change::Remove(0)]).collect();
    for change in changes {
        worlds[0].starve_next_step(true, false);
        let rebuilds = worlds[0].rebuilds();
        for w in &mut worlds {
            match &change {
                Change::Add(list) => assert!(w.add_object(objects[list[0]].clone()).is_ok()),
                Change::Remove(o) => w.remove_object(*o).unwrap(),
            }
        }
        let [local, rebuild] = &worlds;
        let report = local.change().unwrap();
        assert_eq!(local.rebuilds(), rebuilds, "{change:?}: a local change does not rebuild");
        if report.path() == "extended" {
            let reasons: Vec<&str> = report.components.iter().filter_map(|c| c.reason.as_deref()).collect();
            assert!(!reasons.is_empty() && reasons.iter().all(|r| r.starts_with("ek-nokta-butcesi")), "{change:?}: {report:?}");
            fell.push(format!("{change:?}"));
        } else {
            assert_eq!(report.path(), "local", "{change:?}: {report:?}");
        }
        assert!(local.unmeshed().is_empty() && local.arrangement().canonical() == rebuild.arrangement().canonical(), "{change:?}");
        assert!(audit::errors(&audit::audit(local.mesh(), 2)).is_empty(), "{change:?}");
    }
    println!("starved changes placed extended: {fell:?}");
    assert!(!fell.is_empty(), "a starved change was placed extended");
}

#[test]
fn a_refused_addition_takes_the_bulk_load_back_through_its_folded_journal() {
    // T6.6e (docs/mimari/ag-islemleri.md "Geri alma günlüğü", "Katlama"): a bulk load places its sharing components
    // one after another and folds the journal after each. With the last box failing at both rungs (`fail_next_step`)
    // the load is refused that box: the whole load goes back through the folded journal and is done again without
    // it. The mesh is then the one of a world that was never given the box, bit for bit: first into the cube with its
    // scene points, then into the world as it is after steps (old records, old segments and free slots under the
    // fold). Neither world rebuilds.
    let objects = city_scene(&City::boxes(CityLayout::Apart, 16, 1));
    let (first, second) = objects.split_at(9);
    let mut failing = framed(&objects, UpdateMode::Local, POINTS);
    let mut plain = framed(&objects, UpdateMode::Local, POINTS);
    let same = |failing: &World, plain: &World, what: &str| {
        assert_eq!(failing.mesh().digest(), plain.mesh().digest(), "{what}: the mesh of the world never given the box");
        assert!(failing.mesh() == plain.mesh() && failing.arrangement() == plain.arrangement(), "{what}");
        assert!(audit::errors(&audit::audit(failing.mesh(), 2)).is_empty(), "{what}");
        assert_eq!((failing.rebuilds(), plain.rebuilds()), (0, 0), "{what}");
    };
    for (batch, what) in [(first, "the first load"), (second, "the second load")] {
        let n0 = failing.objects().len();
        let last = batch.len() - 1;
        failing.fail_next_step((n0 + last) as u32, true, true);
        let results = failing.add_objects(batch.to_vec());
        assert!(results[..last].iter().all(Result::is_ok) && results[last].is_err(), "{what}: {results:?}");
        assert!(plain.add_objects(batch[..last].to_vec()).iter().all(Result::is_ok), "{what}");
        same(&failing, &plain, what);
        // Steps of a box of this load, there and back: residuals and free slots for the load after.
        for k in [1.0, 2.0, 0.0] {
            let pose = Pose { q: [0.0, 0.0, k / 400.0, 1.0], t: [0.02 * k, 0.0, 0.0] };
            for w in [&mut failing, &mut plain] {
                w.set_poses(&[(n0 as u32 + 2, pose)]).unwrap();
            }
        }
        same(&failing, &plain, &format!("{what}, after the steps"));
    }
}

/// A mesh without what its counters number (T6.6f): the tet and vertex records without their `born` words, an edge
/// Steiner point without the low word of its segment's id, the segments with their ids and ancestors counted from
/// `segments`, and the rest as it is.
#[allow(clippy::type_complexity)]
fn shape(mesh: &Mesh, segments: u64) -> (Vec<[i32; 15]>, Vec<[i32; 8]>, Vec<[i64; 3]>, Vec<String>, Vec<String>, Vec<Vec<u32>>, [Vec<u32>; 3]) {
    let tets = mesh.tets.iter().map(|t| std::array::from_fn(|i| t.0[i])).collect();
    let vertices = mesh
        .vertices
        .iter()
        .map(|r| {
            let mut fields = r.0;
            fields[4] = 0;
            if r.kind() == VertexKind::EdgeSteiner as i32 {
                fields[2] = fields[2].wrapping_sub(segments as u32 as i32);
            }
            fields
        })
        .collect();
    let named = |id: u64| id.checked_sub(segments).expect("a segment registered after the counters were set");
    let segments = mesh
        .segments
        .iter()
        .map(|(key, s)| format!("{key:?} {} {} {} {:?} {} {:?}", named(s.id), if s.parent < 0 { -1 } else { named(s.parent as u64) as i64 }, s.depth, s.wings, s.protected, s.recovery))
        .collect();
    let facets = mesh.facets.iter().map(|f| format!("{f:?}")).collect();
    (tets, vertices, mesh.positions.clone(), segments, facets, mesh.owner_sets.clone(), [mesh.free.clone(), mesh.free_vertices.clone(), mesh.free_facets.clone()])
}

#[test]
fn a_run_past_two_to_the_32_operations_keeps_the_mesh_and_the_packet() {
    // T6.6f (docs/mimari/ag-sozlesmesi.md "Sayaçlar"): the operation number, the version and the segment ids are 64
    // bits; `born` is the low word of an operation's number, read as an age modulo 2^32. A world whose counters
    // start just below 2^32 passes it while it loads a city, steps, is refused an addition (the whole journal goes
    // back) and has an object fail a step: L2 is clean, the mesh is the one of the world that counts from its own
    // start (but for what the counters number), and the draw packet gives the low words and small ages.
    const START: u64 = (1 << 32) - 150;
    const SEGMENTS: u64 = (1 << 32) - 60;
    let objects = city_scene(&City::boxes(CityLayout::Apart, 16, 1));
    let mut high = framed(&objects, UpdateMode::Local, POINTS);
    let mut plain = framed(&objects, UpdateMode::Local, POINTS);
    let ops = plain.mesh().op_seq;
    {
        let mesh = high.mesh_mut();
        (mesh.op_seq, mesh.mesh_version, mesh.next_segment) = (START + ops, START + ops, SEGMENTS);
    }
    let mut passed = [false; 2];
    let mut same = |high: &World, plain: &World, what: &str| {
        let (h, p) = (high.mesh(), plain.mesh());
        assert!(audit::errors(&audit::audit(h, 2)).is_empty(), "{what}");
        assert!(shape(h, SEGMENTS) == shape(p, 0), "{what}: the mesh but for what the counters number");
        assert_eq!((h.op_seq - START, h.mesh_version - START, h.next_segment - SEGMENTS), (p.op_seq, p.mesh_version, p.next_segment), "{what}");
        // A record made after the counters were set is born the same number of operations ago in both worlds.
        let (low, since) = (h.op_seq as u32, h.op_seq - START - ops);
        for (a, b) in h.active_tets().zip(p.active_tets()) {
            let (age, born) = (low.wrapping_sub(h.tet(a).born()), p.tet(b).born());
            assert!(a == b && (h.tet(a).born() == born || (age as u64 == p.op_seq - born as u64 && age as u64 <= since)), "{what}: tet {a}");
        }
        passed = [h.op_seq > u32::MAX as u64, h.next_segment > u32::MAX as u64];
        // The viewer's packet: the low words of the counters, and the tets of the last operation by their age 0.
        let mut packet = Vec::new();
        draw_packet(h, &mut packet);
        assert_eq!((packet[header::OP_SEQ], packet[header::MESH_VERSION]), (low, h.mesh_version as u32), "{what}");
        let info = packet[header::TET_INFO] as usize;
        let newest = (0..packet[header::TETS] as usize).filter(|t| packet[info + 2 * t + 1] == low).count();
        assert_eq!(newest, h.active_tets().filter(|&t| h.tet(t).born() == low).count(), "{what}");
    };
    same(&high, &plain, "before the load");
    for w in [&mut high, &mut plain] {
        let last = w.objects().len() as u32 + 8;
        w.fail_next_step(last, true, true);
        let results = w.add_objects(objects[..9].to_vec());
        assert!(results[..8].iter().all(Result::is_ok) && results[8].is_err(), "{results:?}");
    }
    same(&high, &plain, "after the load, refused its last box");
    for k in [1.0, 2.0, 3.0, 0.0] {
        let pose = Pose { q: [0.0, 0.0, k / 400.0, 1.0], t: [0.02 * k, 0.0, 0.0] };
        for w in [&mut high, &mut plain] {
            if k == 2.0 {
                w.fail_next_step(3, true, true);
            }
            w.set_poses(&[(3, pose)]).unwrap();
        }
        assert_eq!(high.unmeshed().len(), (k == 2.0) as usize, "step {k}: the box whose placement fails is out of the mesh for that step");
        same(&high, &plain, &format!("after the step to {k}"));
    }
    assert_eq!(passed, [true, true], "the operation number and the segment ids passed 2^32");
    assert_eq!((high.rebuilds(), plain.rebuilds()), (0, 0));
}

#[test]
fn a_removed_object_keeps_its_id_and_holds_nothing() {
    // T6.2d: the ids of the others do not change; a removed object cannot be removed again or given a pose, and it is
    // neither in the remapping nor in a later bulk load's ids.
    let objects = object_scene(ObjectKind::NearPair, 0, 1);
    let mut w = World::new(SEED);
    assert!(w.add_objects(objects.clone()).iter().all(Result::is_ok));
    w.remove_object(0).unwrap();
    assert!(w.is_removed(0) && !w.is_removed(1));
    assert_eq!(w.objects()[0].name, "near-a");
    assert_eq!(w.change().unwrap().objects, vec![0]);
    let again = w.remove_object(0).unwrap_err().to_string();
    assert!(again.starts_with("nesne-yok: near-a: object 0 is removed already"), "{again}");
    assert!(w.remove_object(7).unwrap_err().to_string().starts_with("nesne-yok: -: object 7 is not in the world"));
    let pose = w.set_poses(&[(0, Pose::REST)]).unwrap_err().to_string();
    assert!(pose.starts_with("poz-gecersiz: near-a: step 1: object 0 is removed"), "{pose}");
    assert_eq!(w.set_poses(&[(1, Pose { q: Pose::REST.q, t: [0.1, 0.0, 0.0] })]).unwrap(), 1);
    assert_eq!(w.add_objects(vec![objects[0].clone()]).into_iter().map(Result::unwrap).collect::<Vec<_>>(), [2]);
    w.remap().unwrap();
    assert!(w.is_removed(0) && w.representation(0).facets.is_empty());
    assert!(audit::errors(&audit::audit(w.mesh(), 2)).is_empty());
    w.remove_object(1).unwrap();
    w.remove_object(2).unwrap();
    assert!(meshed(&w).is_empty() && w.mesh().facets.iter().all(|f| f.owners.is_empty()));
    w.remap().unwrap();
    assert!(w.map().is_none(), "no object left to map");
}
