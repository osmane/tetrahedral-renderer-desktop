//! The units of the mesh's writing on layers (T1.22b, T1.22c of this repository; docs/mimari/ag-yazimi.md "3."): a
//! shell's removal and its placement run on a private layer over the mesh and are committed into it
//! (`World::set_unit_path`, `mesh::Layer`). Run one after the other, each over the mesh the units before it left, they
//! give the meshes the units give on the mesh itself, bit for bit: in the crossing sequences of
//! tools/test/fixtures/yarik.txt (the cells at level 2 and the envelope), in the standard scene's small size and in the
//! small clutter. So do they when every unit of a batch runs over the mesh before the batch's first, on one thread or
//! on two in reverse order (`World::set_write_work`), and the world commits them in their order and runs again those
//! whose reads a unit before them wrote. The layered meshes pass the audit. The conflicts of the standard scene's
//! units are measured (`--ignored`; docs/mimari/ag-yazimi.md "3.6").

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tetra::audit;
use tetra::scenes::{City, CityLayout, Clutter, MotionKind, SceneKind, city_scene, clutter_scene, clutter_walk, motion_scene, scene_points};
use tetra::surface::ObjectInput;
use tetra::world::{GapEnvelope, Pose, UnitPath, UnitRun, UpdateMode, World, WriteArea, WriteJob, WriteWork};

/// Every unit on the calling thread, in order.
struct OneThread;

impl WriteWork for OneThread {
    fn runs(&self, job: &WriteJob) -> Vec<UnitRun> {
        job.run_all()
    }
}

/// The units on two threads, each half from its end.
struct Reversed;

impl WriteWork for Reversed {
    fn runs(&self, job: &WriteJob) -> Vec<UnitRun> {
        let n = job.len();
        let mut runs: Vec<Option<UnitRun>> = (0..n).map(|_| None).collect();
        let (low, high) = runs.split_at_mut(n / 2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut area = WriteArea::default();
                low.iter_mut().enumerate().rev().for_each(|(i, r)| *r = Some(job.run(i, &mut area)));
            });
            scope.spawn(|| {
                let mut area = WriteArea::default();
                high.iter_mut().enumerate().rev().for_each(|(i, r)| *r = Some(job.run(n / 2 + i, &mut area)));
            });
        });
        runs.into_iter().map(|r| r.expect("every unit runs")).collect()
    }
}

/// How the units run: on the mesh or on layers one after the other (`UnitPath`), or by a write work.
#[derive(Clone, Copy, PartialEq)]
enum Path {
    Direct,
    Layered,
    One,
    Two,
}

fn set_path(w: &mut World, path: Path) {
    match path {
        Path::Direct => {}
        Path::Layered => w.set_unit_path(UnitPath::Layered),
        Path::One => w.set_write_work(Some(Arc::new(OneThread))),
        Path::Two => w.set_write_work(Some(Arc::new(Reversed))),
    }
}

/// The small clutter of tests/clutter.rs.
const SMALL: Clutter = Clutter { bodies: 24, large: 2, neighbours: 1.5, seed: 5 };

/// The mesh's digest, the objects with a gap and the shells the change took out, after the load and each step.
type Seen = Vec<(u64, Vec<u32>, Vec<u32>)>;

fn audited(world: &World, what: &str) {
    let errors: Vec<String> = audit::errors(&audit::audit(world.mesh(), 2)).iter().map(|v| v.text()).collect();
    assert!(errors.is_empty(), "{what}: {errors:#?}");
}

/// The crossing sequence `kind` in the local mode with the gap mode on (level 2, or the envelope of yarik.txt), every
/// tenth step.
fn crossing(kind: MotionKind, envelope: bool, path: Path) -> Seen {
    let scene = motion_scene(kind, 100);
    let mut w = World::new(scene.seed);
    set_path(&mut w, path);
    w.set_mode(UpdateMode::Local);
    for r in w.add_objects(scene.objects.clone()) {
        r.unwrap();
    }
    w.set_scene(scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap()).unwrap();
    w.build(None).unwrap();
    if envelope {
        w.set_gap_mode(Some(0), Some(GapEnvelope::new(1.0 / 32.0))).unwrap();
    } else {
        w.set_gap(Some(2)).unwrap();
    }
    let mut seen = vec![(w.mesh().digest(), w.gapped(), Vec::new())];
    for k in (9..100).step_by(10) {
        w.set_poses(&scene.steps[k]).unwrap();
        seen.push((w.mesh().digest(), w.gapped(), w.gap_lifted().to_vec()));
    }
    if path != Path::Direct {
        audited(&w, kind.name());
    }
    seen
}

/// Objects loaded with the envelope at w = 0.1 (the standard scene's mode), then stepped.
fn stepped(objects: &[ObjectInput], steps: &[Vec<(u32, Pose)>], path: Path) -> Seen {
    let mut world = World::new(1);
    set_path(&mut world, path);
    world.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    assert!(world.add_objects(objects.to_vec()).iter().all(|r| r.is_ok()));
    let mut seen = vec![(world.mesh().digest(), world.gapped(), Vec::new())];
    for (k, poses) in steps.iter().enumerate() {
        world.set_poses(poses).unwrap_or_else(|e| panic!("step {k}: {e}"));
        seen.push((world.mesh().digest(), world.gapped(), world.gap_lifted().to_vec()));
    }
    if path != Path::Direct {
        audited(&world, "after the steps");
    }
    if matches!(path, Path::One | Path::Two) {
        let counts = world.write_counts();
        assert!(counts.units > counts.again + counts.late, "some units are committed from their runs: {counts:?}");
    }
    seen
}

#[test]
fn the_crossing_sequences_on_layers_give_the_meshes_of_the_mesh() {
    for (kind, envelope) in MotionKind::CROSSING.into_iter().flat_map(|k| [(k, false), (k, true)]) {
        let direct = crossing(kind, envelope, Path::Direct);
        assert!(direct.iter().any(|(_, held, _)| !held.is_empty()), "{}: an object has a gap", kind.name());
        for path in [Path::Layered, Path::One, Path::Two] {
            assert!(crossing(kind, envelope, path) == direct, "{} (envelope {envelope})", kind.name());
        }
    }
}

#[test]
fn the_standard_scene_and_the_clutter_on_layers_give_the_meshes_of_the_mesh() {
    let city = {
        let mut objects = city_scene(&City::boxes(CityLayout::Sunk, 25, 1));
        for p in objects.iter_mut().flat_map(|o| &mut o.positions) {
            *p = [p[0], p[2], -p[1]];
        }
        objects
    };
    let moved = |k: u32, every: u32| {
        (1..city.len() as u32).filter(|o| o % every == 0).map(|o| (o, Pose { q: [0.0, (o % 3) as f64 * 0.01, 0.0, 1.0], t: [0.9 * k as f64, 0.0, 0.3 * (o % 2) as f64] })).collect::<Vec<_>>()
    };
    let scenes = [(city.clone(), vec![moved(1, 1), moved(2, 2), moved(3, 1)]), (clutter_scene(&SMALL), clutter_walk(&SMALL, 8, 3))];
    for (objects, steps) in &scenes {
        let direct = stepped(objects, steps, Path::Direct);
        assert!(direct.iter().skip(1).any(|(_, _, lifted)| lifted.len() >= 4), "a step has several units: {direct:?}");
        for path in [Path::Layered, Path::One, Path::Two] {
            assert!(stepped(objects, steps, path) == direct);
        }
    }
}

/// A batch's units: each unit's object, the tets it read and those it wrote.
type Batch = Vec<(u32, Vec<u32>, BTreeSet<u32>)>;

/// Every unit on the calling thread, the batches kept.
#[derive(Default)]
struct Recorded(std::sync::Mutex<Vec<Batch>>);

impl WriteWork for Recorded {
    fn runs(&self, job: &WriteJob) -> Vec<UnitRun> {
        let runs = job.run_all();
        let batch = runs.iter().enumerate().map(|(i, r)| (job.object(i), r.layer().tet_reads.clone(), r.layer().written_tets().collect())).collect();
        self.0.lock().unwrap().push(batch);
        runs
    }
}

#[test]
#[ignore]
fn the_conflicts_of_the_standard_scene() {
    // The measurement of T1.22c (docs/mimari/ag-yazimi.md "3.6"): the standard scene (200 sunk boxes, w = 0.1) takes
    // one step of every TETRA_EVERY-th box (default 1: all of them). Every unit of the step's two batches (the shells'
    // removals, their placements) runs over the mesh before its batch. Unit k meets unit j when k read a tet j wrote.
    // Per batch: the tets a unit reads and writes, how many units a unit meets (mean, most), the parcel distance of the
    // pairs, the colors of a greedy coloring of the graph in id order and the units of each round of a commit that
    // keeps, in id order, the units no unit kept before them in the round meets.
    let city = City::boxes(CityLayout::Sunk, 200, 1);
    let columns = city.columns();
    let mut objects = city_scene(&city);
    for p in objects.iter_mut().flat_map(|o| &mut o.positions) {
        *p = [p[0], p[2], -p[1]];
    }
    let every: u32 = std::env::var("TETRA_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let recorded = Arc::new(Recorded::default());
    let mut world = World::new(1);
    world.set_write_work(Some(recorded.clone()));
    world.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    assert!(world.add_objects(objects.clone()).iter().all(|r| r.is_ok()));
    recorded.0.lock().unwrap().clear();
    let moved: Vec<(u32, Pose)> = (1..objects.len() as u32)
        .filter(|o| o % every == 0)
        .map(|o| (o, Pose { q: [0.0, (o % 3) as f64 * 0.01, 0.0, 1.0], t: [0.05, 0.0, 0.03 * (o % 2) as f64] }))
        .collect();
    world.set_poses(&moved).unwrap();
    let parcel = |o: u32| {
        let p = o - city.object_on(0);
        (p % columns, p / columns)
    };
    println!("{} boxes move", moved.len());
    for (b, batch) in recorded.0.lock().unwrap().iter().enumerate() {
        let n = batch.len();
        let mut meets = vec![Vec::new(); n];
        let mut distances: BTreeMap<u32, u32> = BTreeMap::new();
        for k in 0..n {
            for j in (0..n).filter(|&j| j != k && batch[k].1.iter().any(|t| batch[j].2.contains(t))) {
                meets[k].push(j);
                let (p, q) = (parcel(batch[j].0), parcel(batch[k].0));
                *distances.entry(p.0.abs_diff(q.0).max(p.1.abs_diff(q.1))).or_insert(0) += 1;
            }
        }
        let mut neighbours = meets.clone();
        for (k, m) in meets.iter().enumerate() {
            for &j in m {
                neighbours[j].push(k);
            }
        }
        let mut color = vec![usize::MAX; n];
        for k in 0..n {
            let used: BTreeSet<usize> = neighbours[k].iter().map(|&j| color[j]).collect();
            color[k] = (0..).find(|c| !used.contains(c)).unwrap();
        }
        let mut left: Vec<usize> = (0..n).collect();
        let mut rounds = Vec::new();
        while !left.is_empty() {
            let mut written: BTreeSet<u32> = BTreeSet::new();
            let (mut kept, mut next) = (0, Vec::new());
            for &k in &left {
                if batch[k].1.iter().any(|t| written.contains(t)) {
                    next.push(k);
                } else {
                    written.extend(&batch[k].2);
                    kept += 1;
                }
            }
            rounds.push(kept);
            left = next;
        }
        let per = |x: usize| x as f64 / n as f64;
        println!(
            "batch {b}: {n} units, tets read {:.0}, written {:.0} a unit; a unit meets {:.1} (most {}); colors {}; rounds {}: {rounds:?}",
            per(batch.iter().map(|u| u.1.len()).sum()),
            per(batch.iter().map(|u| u.2.len()).sum()),
            per(meets.iter().map(Vec::len).sum()),
            meets.iter().map(Vec::len).max().unwrap_or(0),
            color.iter().max().map_or(0, |c| c + 1),
            rounds.len()
        );
        println!("  pairs by parcel distance: {distances:?}");
    }
}
