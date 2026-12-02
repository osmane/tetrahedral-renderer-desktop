//! The general overlap scene with the envelope (T1.13 of this repository; docs/mimari/zarf-hizi.md "3."): a small
//! clutter steps by its random walk with the envelope and every step passes the mesh audit, the same seed gives the
//! same mesh on any thread, and the probes of the stages and of the shells' units (`World::set_probe`,
//! `World::set_unit_probe`; T1.26) change nothing of the mesh. The shells
//! built on other threads and in another order (`World::set_shell_work`; T1.17) give the same meshes, in the clutter
//! and in the standard scene's small size. The memory
//! of the standard scene and of the clutter (`--ignored`, release, alone: a counting allocator measures this test
//! binary's memory) is a row of the base measurement (docs/mimari/zarf-hizi.md "4.").

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tetra::audit;
use tetra::scenes::{City, CityLayout, Clutter, city_scene, clutter_scene, clutter_scene_with, clutter_walk};
use tetra::surface::ObjectInput;
use tetra::world::{BuiltShell, GapEnvelope, Pose, ShellJob, ShellWork, Stage, UnitPart, World};

/// The allocator of this test binary: the system's, counting the bytes live and their peak (as tests/scale.rs).
struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as the caller guarantees for `GlobalAlloc::alloc`.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // SAFETY: as the caller guarantees for `GlobalAlloc::dealloc`.
        unsafe { System.dealloc(p, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: as the caller guarantees for `GlobalAlloc::realloc`.
        let q = unsafe { System.realloc(p, layout, size) };
        if !q.is_null() {
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
            let live = LIVE.fetch_add(size, Ordering::Relaxed) + size;
            PEAK.fetch_max(live, Ordering::Relaxed);
        }
        q
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The small clutter of the debug build: 24 small bodies and 2 large ones, denser than the measured one.
const SMALL: Clutter = Clutter { bodies: 24, large: 2, neighbours: 1.5, seed: 5 };

/// A world with the envelope at width w (the gap mode on before the objects come, as the measurements load).
fn loaded(objects: Vec<ObjectInput>, w: f64) -> World {
    let mut world = World::new(1);
    world.set_gap_mode(Some(0), Some(GapEnvelope::new(w))).unwrap();
    for (k, r) in world.add_objects(objects).into_iter().enumerate() {
        r.unwrap_or_else(|e| panic!("object {k}: {e}"));
    }
    world
}

/// The small clutter loaded and walked by 3 movers for `steps` steps: the mesh digest after each step.
fn walked(steps: u32, audited: bool) -> Vec<u64> {
    let mut world = loaded(clutter_scene(&SMALL), 0.1);
    assert!(!world.gapped().is_empty() && world.unmeshed().is_empty(), "{:?}", world.unmeshed());
    let mut digests = vec![world.mesh().digest()];
    for (k, poses) in clutter_walk(&SMALL, 3, steps).iter().enumerate() {
        world.set_poses(poses).unwrap_or_else(|e| panic!("step {k}: {e}"));
        let report = world.report().unwrap();
        assert!(report.path() == "local" && world.unmeshed().is_empty(), "step {k}: {} {:?}", report.path(), world.unmeshed());
        if audited {
            let errors: Vec<String> = audit::errors(&audit::audit(world.mesh(), 2)).iter().map(|v| v.text()).collect();
            assert!(errors.is_empty(), "step {k}: {errors:#?}");
        }
        digests.push(world.mesh().digest());
    }
    digests
}

#[test]
fn a_small_clutter_steps_with_the_envelope_and_passes_the_audit() {
    let digests = walked(8, true);
    assert_eq!(digests.len(), 9);
    // The same seed gives the same meshes, on another thread too (K4).
    assert_eq!(std::thread::spawn(|| walked(8, false)).join().unwrap(), digests);
}

#[test]
fn a_clutter_with_concave_bodies_loads_with_the_envelope_and_passes_the_audit() {
    // T3.4j (K96): the general overlap scene of the training data's size (32 small bodies, a neighbour on the mean)
    // with 8 concave bodies, two of them with a hole through them, at the training data's width: every body is
    // placed, the mesh passes the audit, and the same seed gives the same mesh on another thread (K4).
    fn scene(seed: u64) -> Vec<ObjectInput> {
        clutter_scene_with(&Clutter { bodies: 32, large: 2, neighbours: 1.0, seed }, 8)
    }
    fn digest(seed: u64) -> u64 {
        let world = loaded(scene(seed), 0.01);
        assert!(world.unmeshed().is_empty(), "seed {seed}: {:?} are off the mesh", world.unmeshed());
        let errors: Vec<String> = audit::errors(&audit::audit(world.mesh(), 2)).iter().map(|v| v.text()).collect();
        assert!(errors.is_empty(), "seed {seed}: {errors:#?}");
        world.mesh().digest()
    }
    for seed in [1, 2, 3] {
        let names: Vec<String> = scene(seed).iter().map(|o| o.name.clone()).collect();
        assert!(["ell-0", "gutter-0", "stairs-0", "frame-0", "ring-0"].iter().all(|n| names.iter().any(|m| m == n)), "{names:?}");
        let d = digest(seed);
        assert_eq!(std::thread::spawn(move || digest(seed)).join().unwrap(), d, "seed {seed}");
    }
}

#[test]
fn the_probe_tells_the_stages_and_changes_nothing() {
    let without = walked(4, false);
    let told: Arc<Mutex<Vec<Stage>>> = Arc::default();
    let mut world = loaded(clutter_scene(&SMALL), 0.1);
    let sink = told.clone();
    world.set_probe(Some(Box::new(move |stage| sink.lock().unwrap().push(stage))));
    let mut digests = vec![world.mesh().digest()];
    let mut shells = 0;
    for poses in clutter_walk(&SMALL, 3, 4) {
        told.lock().unwrap().clear();
        world.set_poses(&poses).unwrap();
        digests.push(world.mesh().digest());
        let stages = told.lock().unwrap().clone();
        assert_eq!((stages.first(), stages.last()), (Some(&Stage::Prepare), Some(&Stage::End)), "{stages:?}");
        // Before the change the gap mode looks and lifts; after it, each shell is built, then placed.
        let change = stages.iter().position(|&s| s == Stage::Change).expect("the change is told");
        assert!(stages[..change].iter().all(|&s| s <= Stage::Removal), "{stages:?}");
        assert!(stages[change..].iter().all(|&s| s >= Stage::Change), "{stages:?}");
        shells += stages.iter().filter(|&&s| s == Stage::Placement).count();
        assert!(stages.iter().filter(|&&s| s == Stage::Placement).count() >= world.gap_lifted().len().min(1));
    }
    assert!(shells > 0);
    assert_eq!(digests, without);
}

#[test]
fn the_unit_probe_tells_the_shells_and_changes_nothing() {
    let without = walked(4, false);
    let told: Arc<Mutex<Vec<UnitPart>>> = Arc::default();
    let mut world = loaded(clutter_scene(&SMALL), 0.1);
    let sink = told.clone();
    world.set_unit_probe(Some(Box::new(move |part| sink.lock().unwrap().push(part))));
    let mut digests = vec![world.mesh().digest()];
    let mut beside = 0;
    for poses in clutter_walk(&SMALL, 3, 4) {
        told.lock().unwrap().clear();
        world.set_poses(&poses).unwrap();
        digests.push(world.mesh().digest());
        let parts = told.lock().unwrap().clone();
        // Each unit starts and ends before the next starts.
        assert!(parts.chunks(2).all(|u| u.len() == 2 && u[0] != UnitPart::Done && u[1] == UnitPart::Done), "{parts:?}");
        // The removals are those of the shells the step lifted, in their order; every shell in the mesh after it that
        // was lifted is placed after the removals.
        let lifts: Vec<u32> = parts.iter().filter_map(|&p| if let UnitPart::Lift(x) = p { Some(x) } else { None }).collect();
        assert_eq!(lifts, world.gap_lifted());
        let places: Vec<u32> = parts.iter().filter_map(|&p| if let UnitPart::Place(x) = p { Some(x) } else { None }).collect();
        let gapped = world.gapped();
        assert!(lifts.iter().filter(|x| gapped.contains(x)).all(|x| places.contains(x)), "{parts:?}");
        let moved: Vec<u32> = poses.iter().map(|&(o, _)| o).collect();
        beside += lifts.iter().filter(|x| !moved.contains(x) && places.contains(x)).count();
    }
    assert!(beside > 0, "the walk rewrites a shell beside it");
    assert_eq!(digests, without);
}

/// The shells of a job built on two other threads, each half from its last unit: a caller's threads in another order.
struct Reversed;

impl ShellWork for Reversed {
    fn shells(&self, job: &ShellJob) -> Vec<BuiltShell> {
        let n = job.len();
        let mut built: Vec<Option<BuiltShell>> = (0..n).map(|_| None).collect();
        let (low, high) = built.split_at_mut(n / 2);
        std::thread::scope(|scope| {
            scope.spawn(|| low.iter_mut().enumerate().rev().for_each(|(i, b)| *b = Some(job.build(i))));
            scope.spawn(|| high.iter_mut().enumerate().rev().for_each(|(i, b)| *b = Some(job.build(n / 2 + i))));
        });
        built.into_iter().map(|b| b.expect("every unit is built")).collect()
    }
}

/// Steps a world loaded with `objects` (w = 0.1) through `steps`, its shells built by `work`: after the load and every
/// step, the digest, the objects with a gap and the shells lifted.
fn stepped(objects: &[ObjectInput], steps: &[Vec<(u32, Pose)>], work: Option<Arc<dyn ShellWork>>) -> Vec<(u64, Vec<u32>, Vec<u32>)> {
    let mut world = World::new(1);
    world.set_shell_work(work);
    world.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    assert!(world.add_objects(objects.to_vec()).iter().all(|r| r.is_ok()));
    let mut seen = vec![(world.mesh().digest(), world.gapped(), Vec::new())];
    for (k, poses) in steps.iter().enumerate() {
        world.set_poses(poses).unwrap_or_else(|e| panic!("step {k}: {e}"));
        seen.push((world.mesh().digest(), world.gapped(), world.gap_lifted().to_vec()));
    }
    seen
}

#[test]
fn the_shells_built_on_other_threads_give_the_same_mesh() {
    // T1.17 (K4): the small clutter walked by 8 movers, and the sunk city of 25 boxes (y up) whose boxes all move, then
    // half of them, into their neighbours: the shells of every change built on two other threads from the last unit
    // give the meshes of the world that builds them in order on its own thread.
    let city = {
        let mut objects = city_scene(&City::boxes(CityLayout::Sunk, 25, 1));
        for p in objects.iter_mut().flat_map(|o| &mut o.positions) {
            *p = [p[0], p[2], -p[1]];
        }
        objects
    };
    let moved = |k: u32, every: u32| (1..city.len() as u32).filter(|o| o % every == 0).map(|o| (o, Pose { q: [0.0, (o % 3) as f64 * 0.01, 0.0, 1.0], t: [0.9 * k as f64, 0.0, 0.3 * (o % 2) as f64] })).collect::<Vec<_>>();
    let scenes = [(clutter_scene(&SMALL), clutter_walk(&SMALL, 8, 3)), (city.clone(), vec![moved(1, 1), moved(2, 2), moved(3, 1)])];
    for (objects, steps) in &scenes {
        let here = stepped(objects, steps, None);
        assert!(here.iter().skip(1).any(|(_, _, lifted)| lifted.len() >= 4), "a step builds several shells: {here:?}");
        assert_eq!(stepped(objects, steps, Some(Arc::new(Reversed))), here, "the shells built on other threads");
    }
}

/// The live bytes after a world is loaded with the envelope, and the peak of the load above them; the scene's
/// triangles.
fn weighed(objects: Vec<ObjectInput>, w: f64) -> (usize, usize, usize, usize) {
    let triangles = objects.iter().map(|o| o.triangles.len()).sum();
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let world = loaded(objects, w);
    let (live, peak) = (LIVE.load(Ordering::Relaxed) - before, PEAK.load(Ordering::Relaxed) - before);
    let tets = world.mesh().tet_count();
    drop(world);
    (triangles, tets, live, peak)
}

/// The memory of the standard scene (the sunk city, y up, docs/mimari/zarf-hizi.md "2.") at 200, 800 and 1,600 boxes
/// and of the measured clutter, at w = 0.03, 0.1 and 0.3: live bytes after the load and the peak of the load. Release,
/// alone, ~30 s: `cargo test --release -p tetra --test clutter the_memory_of_the_scenes -- --ignored --nocapture`.
#[test]
#[ignore]
fn the_memory_of_the_scenes() {
    let up = |mut objects: Vec<ObjectInput>| {
        for p in objects.iter_mut().flat_map(|o| &mut o.positions) {
            *p = [p[0], p[2], -p[1]];
        }
        objects
    };
    println!("scene | w | triangles | tets | live MB after the load | KB a triangle | peak of the load above live, MB");
    let mut scenes: Vec<(String, Vec<ObjectInput>)> =
        [200, 800, 1600].map(|n| (format!("sunk {n}"), up(city_scene(&City::boxes(CityLayout::Sunk, n, 1))))).into();
    scenes.push(("clutter 200".into(), clutter_scene(&Clutter::MEASURED)));
    for (name, objects) in scenes {
        for w in [0.03, 0.1, 0.3] {
            let (triangles, tets, live, peak) = weighed(objects.clone(), w);
            println!(
                "{name} | {w} | {triangles} | {tets} | {:.1} | {:.2} | {:.1}",
                live as f64 / 1e6,
                live as f64 / 1e3 / triangles as f64,
                (peak - live) as f64 / 1e6
            );
        }
    }
}
