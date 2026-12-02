//! The same input gives the same mesh (K4, K10; docs/test-ve-dogrulama.md "Aynı ağ denetimi"): the call sequences
//! that produced the rows of tools/test/fixtures/ are replayed as the viewer's requests (`tetra_viewer::session`), the
//! way the viewer calls the core, and every row must come out as it is pinned. The fixtures were written through the C
//! interface of the source project; each of its calls is one request (world_new: `NewWorld` or a new session,
//! world_scene and world_build: `PointScene`, world_set_mode: `SetMode`, world_set_frame: `SetFrame`, world_add_object:
//! `AddObject`, world_add_objects: `AddObjects`, world_remove_object: `RemoveObject`, world_set_poses: `SetPoses`).
//!
//! The core's own tests check the same rows with their oracles (rust/tetra/tests/digests.rs, motion.rs, scale.rs); this
//! file is the light replay that runs with every change of the viewer's use of the core. The Motion panel's sequences
//! are replayed on the core thread too, as the panel loads and steps them (T0.6b), and the glb fixtures as the Scene
//! panel opens them (T0.7b) and the Objects panel adds, marks and removes objects (T0.7c): the oracle of a file is the
//! same calls given to a `World` directly. The point scenes are built by the Scene and Build panels too (T0.8a). A
//! scene opened without its tet mesh and built by its button (T1.38) gives the mesh of the same scene loaded with it.

mod common;

use common::{digest as thread_digest, glb_dir, settle};
use tetra::scenes::{City, CityLayout, MotionKind, SceneKind, motion_scene};
use tetra::world::{GapEnvelope, UpdateMode, World};
use tetra_viewer::draw::Fill;
use tetra_viewer::glb;
use tetra_viewer::motion::Gap;
use tetra_viewer::session::{Done, Request, Session, Up, city_objects, measured_step, middle_object};
use tetra_viewer::session::Cells;
use tetra_viewer::worker::{Build, Command, Worker};

const DIGESTS: &str = include_str!("../../../tools/test/fixtures/ag-ozetleri.txt");
const MOTION: &str = include_str!("../../../tools/test/fixtures/hareket.txt");
const SCALE: &str = include_str!("../../../tools/test/fixtures/olcek.txt");
const GAP: &str = include_str!("../../../tools/test/fixtures/yarik.txt");

/// The rows of a fixture as their fields; comment and empty lines are skipped.
fn rows(fixture: &str) -> impl Iterator<Item = Vec<&str>> {
    fixture.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(|l| l.split_whitespace().collect())
}

fn digest(session: &Session) -> String {
    format!("{:016x}", session.world().mesh().digest())
}

/// world_new(seed), world_scene(kind, [size, extra]) and world_build(-1): the mesh digest of a point scene.
fn scene_digest(kind: u32, size: u32, extra: u32, seed: u64) -> String {
    let mut session = Session::new(seed);
    let kind = SceneKind::from_code(kind).unwrap_or_else(|| panic!("unknown scene kind {kind}"));
    session.handle(Request::PointScene { kind, size, extra }).unwrap();
    digest(&session)
}

/// The rows of a motion scene's 100 steps: a world with the scene's seed in the rebuild mode, its objects and its
/// random scene points, then every step. A row is the digest after the step and `object:rule` for each object the step
/// left out of the mesh.
fn motion_rows(kind: MotionKind) -> Vec<String> {
    let scene = motion_scene(kind, 100);
    let mut session = Session::new(scene.seed);
    session.handle(Request::SetMode(UpdateMode::Rebuild)).unwrap();
    match session.handle(Request::AddObjects(scene.objects.clone())).unwrap() {
        Done::Objects { refused, .. } => assert!(refused.is_empty(), "{}: {refused:?}", kind.name()),
        other => panic!("{}: {other:?}", kind.name()),
    }
    session.handle(Request::PointScene { kind: SceneKind::Random, size: scene.points, extra: 0 }).unwrap();
    let mut rows = Vec::with_capacity(scene.steps.len());
    for (k, step) in scene.steps.iter().enumerate() {
        let done = session.handle(Request::SetPoses(step.clone())).unwrap_or_else(|e| panic!("{} step {}: {e}", kind.name(), k + 1));
        assert_eq!(done, Done::Step(k as u32 + 1), "{}: every step is applied", kind.name());
        let mut row = vec![digest(&session)];
        row.extend(session.world().unmeshed().iter().map(|u| format!("{}:{}", u.object, u.error.rule)));
        rows.push(row.join(" "));
    }
    rows
}

/// Replays a motion scene and compares every step with the fixture's row of the same kind and step.
fn check_motion(kind: MotionKind) {
    let actual = motion_rows(kind);
    let expected: Vec<(usize, String)> =
        rows(MOTION).filter(|f| f[0].parse::<u32>().unwrap() == kind as u32).map(|f| (f[1].parse().unwrap(), f[2..].join(" "))).collect();
    assert_eq!(expected.len(), actual.len(), "{}: the fixture has a row for every step", kind.name());
    let mismatches: Vec<String> =
        expected.iter().filter(|(step, row)| actual[step - 1] != *row).map(|(step, row)| format!("step {step}: {row} -> {}", actual[step - 1])).collect();
    assert!(mismatches.is_empty(), "{}: rows differ from tools/test/fixtures/hareket.txt: {mismatches:#?}", kind.name());
}

/// The rows of a motion scene's 100 steps as the Motion panel gives them on the core thread: the update mode set to
/// the rebuild, the sequence loaded (its objects in the rebuild mode, its scene points in the panel's), then a step
/// forward at a time (▶). Every row of the fixture holds the digest alone (no step leaves an object out).
fn check_sequence_on_the_core_thread(kind: MotionKind) {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Mode(UpdateMode::Rebuild));
    worker.send(Command::Sequence(kind));
    let loaded = settle(&worker);
    assert!(!loaded.status.sequence_bad, "{}", loaded.status.sequence_line);
    let expected: Vec<Vec<&str>> = rows(MOTION).filter(|f| f[0].parse::<u32>().unwrap() == kind as u32).collect();
    assert_eq!(expected.len(), 100, "{}", kind.name());
    let mut mismatches = Vec::new();
    for row in expected {
        assert_eq!(row.len(), 3, "a row with an object out of the mesh: {row:?}");
        worker.send(Command::SequenceBy(1));
        let actual = thread_digest(&mut worker);
        if actual != row[2] {
            mismatches.push(format!("step {}: {} -> {actual}", row[1], row[2]));
        }
    }
    let after = settle(&worker);
    assert_eq!(after.status.sequence.map(|s| s.at), Some(100));
    assert!(mismatches.is_empty(), "{}: rows differ from tools/test/fixtures/hareket.txt on the core thread: {mismatches:#?}", kind.name());
}

/// The rows of tools/test/fixtures/yarik.txt of a crossing sequence through the Motion panel on the core thread: the
/// sequence loaded in the local mode, the gap mode chosen (level 2, or the envelope of the fixture's width), then every
/// tenth step reached at once with the slider. A row is the digest and the objects with a gap.
fn check_gap_on_the_core_thread(kind: MotionKind, envelope: bool) {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Sequence(kind));
    worker.send(Command::Gap(if envelope { Gap::Envelope(1.0 / 32.0) } else { Gap::Level(2) }));
    let label = format!("{}{}", kind as u32, if envelope { "e" } else { "" });
    let mut mismatches = Vec::new();
    let mut count = 0;
    for row in rows(GAP).filter(|f| f[0] == label) {
        worker.send(Command::SequenceTo(row[1].parse().unwrap()));
        let actual = thread_digest(&mut worker);
        let gapped = settle(&worker).status.digest_gapped;
        let gapped = if gapped.is_empty() { "-".to_string() } else { gapped.iter().map(u32::to_string).collect::<Vec<_>>().join(",") };
        if [actual.as_str(), gapped.as_str()] != row[2..4] {
            mismatches.push(format!("{} -> {actual} {gapped}", row.join(" ")));
        }
        count += 1;
    }
    assert_eq!(count, 10, "{label}: a row every tenth step");
    assert!(mismatches.is_empty(), "rows differ from tools/test/fixtures/yarik.txt on the core thread: {mismatches:#?}");
}

/// The three digests of a city's row (tools/test/fixtures/olcek.txt): its objects added one by one to a world of its
/// seed with the city's box as the frame, then the ten steps of the middle object, then that object removed and added
/// again.
fn city_digests(city: &City) -> [String; 3] {
    let objects = city_objects(city, Up::Z);
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in objects.iter().flat_map(|o| &o.positions) {
        for k in 0..3 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    let mut session = Session::new(city.seed);
    session.handle(Request::SetFrame { lo, hi }).unwrap();
    for o in &objects {
        session.handle(Request::AddObject(o.clone())).unwrap_or_else(|e| panic!("{city:?}: {e}"));
    }
    let built = digest(&session);
    let object = middle_object(session.world(), city).expect("the middle object is in the world");
    for k in 1..=10 {
        session.handle(Request::SetPoses(measured_step(object, k, Up::Z))).unwrap_or_else(|e| panic!("{city:?} step {k}: {e}"));
    }
    let stepped = digest(&session);
    let name = session.world().objects()[object as usize].name.clone();
    let input = objects.into_iter().find(|o| o.name == name).expect("the middle object of the scene");
    session.handle(Request::RemoveObject(object)).unwrap();
    session.handle(Request::AddObject(input)).unwrap();
    [built, stepped, digest(&session)]
}

/// Replays the cities of the fixture with at most `largest` objects; the number checked.
fn check_cities(largest: u32) -> usize {
    let mut mismatches = Vec::new();
    let mut count = 0;
    for f in rows(SCALE) {
        let [layout, objects, spheres, subdivisions, seed] = [0, 1, 2, 3, 4].map(|i| f[i].parse::<u32>().unwrap());
        if objects > largest {
            continue;
        }
        let city = City { layout: CityLayout::from_code(layout).unwrap(), objects, spheres, subdivisions, seed: seed as u64 };
        let actual = city_digests(&city);
        if actual[..] != f[5..8] {
            mismatches.push(format!("{} -> {}", f.join(" "), actual.join(" ")));
        }
        count += 1;
    }
    assert!(mismatches.is_empty(), "digests differ from tools/test/fixtures/olcek.txt: {mismatches:#?}");
    count
}

/// The point scenes of ag-ozetleri.txt through the Scene and Build panels on the core thread (T0.8a): "Kur" builds every
/// point; half of them built again from the base and the rest stepped forward without rebuilding give the same row.
#[test]
fn point_scenes_built_by_the_panels_give_the_pinned_digests() {
    let mut worker = Worker::spawn(Fill::NONE);
    for f in rows(DIGESTS) {
        let [kind, size, extra, seed] = [0, 1, 2, 3].map(|i| f[i].parse::<u64>().unwrap());
        let kind = SceneKind::from_code(kind as u32).unwrap();
        worker.send(Command::Requests(vec![Request::NewWorld { seed }]));
        worker.send(Command::Scene { kind, size: size as u32, extra: extra as u32 });
        assert_eq!(thread_digest(&mut worker), f[4], "{}: Kur", f.join(" "));
        let total = settle(&worker).status.total;
        worker.send(Command::Build(Build::To(total / 2)));
        worker.send(Command::Build(Build::Forward(total - total / 2)));
        assert_eq!(thread_digest(&mut worker), f[4], "{}: half built again, the rest forward", f.join(" "));
    }
}

#[test]
fn point_scenes_give_the_pinned_digests() {
    let mut mismatches = Vec::new();
    let mut count = 0;
    for f in rows(DIGESTS) {
        let [kind, size, extra, seed] = [0, 1, 2, 3].map(|i| f[i].parse::<u64>().unwrap());
        let actual = scene_digest(kind as u32, size as u32, extra as u32, seed);
        if f[4] != actual {
            mismatches.push(format!("{} -> {actual}", f.join(" ")));
        }
        count += 1;
    }
    assert!(count >= 3, "{count} rows");
    assert!(mismatches.is_empty(), "digests differ from tools/test/fixtures/ag-ozetleri.txt: {mismatches:#?}");
}

#[test]
fn a_motion_sequence_gives_the_pinned_rows() {
    check_motion(MotionKind::PassBetween);
}

#[test]
fn a_sequence_of_the_motion_panel_gives_the_pinned_rows() {
    check_sequence_on_the_core_thread(MotionKind::PassBetween);
}

#[test]
fn the_gap_mode_of_the_motion_panel_gives_the_pinned_rows() {
    check_gap_on_the_core_thread(MotionKind::WallCrossing, false);
    check_gap_on_the_core_thread(MotionKind::WallCrossing, true);
}

/// Every row of tools/test/fixtures/yarik.txt through the Motion panel on the core thread.
#[test]
#[ignore]
fn every_gap_row_of_the_motion_panel_gives_the_pinned_rows() {
    for kind in MotionKind::CROSSING {
        for envelope in [false, true] {
            check_gap_on_the_core_thread(kind, envelope);
        }
    }
}

/// Every sequence of the fixture through the Motion panel on the core thread.
#[test]
#[ignore]
fn every_sequence_of_the_motion_panel_gives_the_pinned_rows() {
    let kinds: Vec<u32> = rows(MOTION).map(|f| f[0].parse().unwrap()).collect();
    for kind in MotionKind::ALL.into_iter().filter(|&k| kinds.contains(&(k as u32))) {
        check_sequence_on_the_core_thread(kind);
    }
}

/// The small cities of every layout, and the apart city of 50 boxes.
#[test]
fn cities_give_the_pinned_digests() {
    let count = check_cities(50);
    assert!(count >= 6, "{count} rows");
}

/// Every sequence of the fixture; for a round that changes the core or how the viewer steps the world.
#[test]
#[ignore]
fn every_motion_sequence_gives_the_pinned_rows() {
    let kinds: Vec<u32> = rows(MOTION).map(|f| f[0].parse().unwrap()).collect();
    for kind in MotionKind::ALL.into_iter().filter(|&k| kinds.contains(&(k as u32))) {
        check_motion(kind);
    }
}

/// Every city of the fixture (up to 400 objects added one by one).
#[test]
#[ignore]
fn every_city_gives_the_pinned_digests() {
    let count = check_cities(u32::MAX);
    assert_eq!(count, rows(SCALE).count());
}

/// Every glb fixture opened by the Scene panel on the core thread, one after the other in one world, gives the mesh of
/// the source project's viewer's calls on a `World` (world_clear_objects, world_set_mode(0) and world_add_objects of
/// the file's objects, world_set_mode back to the panel's): a file the reader refuses leaves the cube. The objects are
/// the parts of the file's nodes (K102), the leaves of B-19's tree too. A fresh world gives the same mesh for each
/// file: the scene does not keep what was opened before it.
#[test]
fn the_glb_files_the_scene_panel_opens_give_the_mesh_of_their_objects() {
    let samples = glb::samples(&std::fs::read_to_string(glb_dir().join("index.json")).unwrap()).unwrap();
    let mut worker = Worker::spawn(Fill::NONE);
    let mut world = World::new(1);
    let leaves = glb_dir().join("../parcalar/yapraklar.glb");
    for path in samples.iter().map(|s| glb_dir().join(&s.file)).chain([leaves]) {
        worker.send(Command::OpenGlb(path.clone()));
        let opened = thread_digest(&mut worker);
        let open = |world: &mut World| {
            world.clear_objects();
            if let Ok(read) = glb::read(&std::fs::read(&path).unwrap()) {
                world.set_mode(UpdateMode::Rebuild);
                let _ = world.add_objects(read.parts().inputs);
                world.set_mode(UpdateMode::Local);
            }
            format!("{:016x}", world.mesh().digest())
        };
        assert_eq!(opened, open(&mut world), "{}", path.display());
        assert_eq!(opened, open(&mut World::new(1)), "{}: a fresh world", path.display());
    }
}

/// The changes of the Objects panel on the core thread, in the envelope's gap mode: a file opened, a file's objects
/// added, an object marked solid, given its own width, and removed. After each the mesh is that of the same calls on a
/// `World` (world_add_objects, world_set_solid, world_set_gap_width, world_remove_object).
#[test]
fn the_changes_of_the_objects_panel_give_the_mesh_of_the_same_calls() {
    let read = |name: &str| glb::read(&std::fs::read(glb_dir().join(format!("{name}.glb"))).unwrap()).unwrap().parts().inputs;
    let mut worker = Worker::spawn(Fill::NONE);
    let gap = Gap::Envelope(0.03);
    worker.send(Command::Gap(gap));
    let mut world = World::new(1);
    let (level, width) = gap.mode();
    world.set_gap_mode(level, width.map(GapEnvelope::new)).unwrap();
    let check = |worker: &mut Worker, world: &World, what: &str| {
        let digest = format!("{:016x}", world.mesh().digest());
        assert_eq!(thread_digest(worker), digest, "{what}");
    };
    worker.send(Command::OpenGlb(glb_dir().join("ball-through-wall.glb")));
    world.clear_objects();
    world.set_mode(UpdateMode::Rebuild);
    assert!(world.add_objects(read("ball-through-wall")).iter().all(Result::is_ok));
    world.set_mode(UpdateMode::Local);
    check(&mut worker, &world, "opened");
    worker.send(Command::AddGlb(glb_dir().join("needle.glb")));
    assert!(world.add_objects(read("needle")).iter().all(Result::is_ok));
    check(&mut worker, &world, "the needle added");
    worker.send(Command::Solid { object: 0, solid: true });
    world.set_solid(&[0], true).unwrap();
    check(&mut worker, &world, "the wall solid");
    worker.send(Command::GapWidth { object: 1, width: Some(0.05) });
    world.set_gap_width(1, Some(0.05)).unwrap();
    check(&mut worker, &world, "the ball's width");
    worker.send(Command::RemoveObject(0));
    world.remove_object(0).unwrap();
    check(&mut worker, &world, "the wall removed");
}

/// The chains of a scene opened without its tet mesh (T1.38; docs/mimari/agsiz-sahne.md "4.", "9."): opened, files added
/// to it, then "Tet ağını kur". The mesh is that of the same commands given to a core thread that builds the mesh at once
/// (today's loads, whose own oracles are above): a glb file and one added to it, the leaves of B-19's tree, a city in one
/// and in two cells, the general overlap scene, each in the envelope a person's window opens with (K101). A file added
/// after the mesh is built goes in by today's path. The fixtures do not change.
#[test]
fn a_scene_opened_without_its_mesh_is_built_by_the_calls_of_its_load() {
    let leaves = glb_dir().join("../parcalar/yapraklar.glb");
    let chains: Vec<(&str, Cells, Vec<Command>)> = vec![
        ("ball and needle", Cells::SINGLE, vec![Command::OpenGlb(glb_dir().join("ball-through-wall.glb")), Command::AddGlb(glb_dir().join("needle.glb"))]),
        ("leaves", Cells::SINGLE, vec![Command::OpenGlb(leaves)]),
        ("city", Cells::SINGLE, vec![Command::City(City::boxes(CityLayout::ApartFloor, 100, 1))]),
        ("city in cells", Cells([2, 1]), vec![Command::City(City::boxes(CityLayout::Apart, 40, 2))]),
        ("clutter", Cells::SINGLE, vec![Command::Clutter { bodies: 32, concave: 8, seed: 3 }]),
    ];
    let gap = Gap::Envelope(0.1);
    for (what, cells, commands) in chains {
        let start = |meshless: bool| {
            let mut worker = Worker::spawn(Fill::NONE);
            worker.send(Command::Meshless(meshless));
            worker.send(Command::Gap(gap));
            worker.send(Command::Cells(cells));
            worker
        };
        let mut now = start(false);
        for command in &commands {
            now.send(command.clone());
        }
        let mut later = start(true);
        for command in commands {
            later.send(command);
        }
        let opened = settle(&later);
        assert!(opened.status.bare.is_some() && opened.status.tets == 0, "{what}: opened without the mesh");
        later.send(Command::BuildMesh);
        let built = settle(&later);
        assert!(built.status.bare.is_none() && built.status.tets > 0, "{what}: built");
        assert_eq!(built.status.objects, settle(&now).status.objects, "{what}");
        assert_eq!(thread_digest(&mut later), thread_digest(&mut now), "{what}");
        // Once built, the mesh is live: a file added goes in by today's path.
        if what == "ball and needle" {
            for worker in [&mut now, &mut later] {
                worker.send(Command::AddGlb(glb_dir().join("box.glb")));
            }
            assert_eq!(thread_digest(&mut later), thread_digest(&mut now), "{what}: a file added after");
        }
    }
}
