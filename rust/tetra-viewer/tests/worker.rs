//! The core thread and the draw data (docs/mimari/kabuk.md "5.", "6."): the world lives on its own thread and gives
//! the pinned meshes there too (K4); the panels' commands report back with the draw data of the layers that are on; a
//! panic of the core is caught and the world built again. A city loaded into cells steps, plays and refuses what the
//! cells do not carry; a panic on a cell's thread is caught too (T1.7a). Its camera's view is taken through the
//! membranes (T1.7c1); its audit, numbers and fallbacks are the cells' (T1.7c2). The oracle of the draw data is
//! tests/draw.rs; that of the cells is tests/sectors.rs.

mod common;

use common::{digest, gather, settle, top_corner};
use tetra::scenes::{City, CityLayout, MotionKind, SceneKind};
use tetra_viewer::camera::{Aim, CameraAsk, EyeAsk};
use tetra_viewer::draw::Fill;
use tetra_viewer::log::Tone;
use tetra_viewer::measure::setup_requests;
use tetra_viewer::objects::{ListLine, cell_list};
use tetra_viewer::session::{Cells, Eye, Request, Session, Up, city_objects, city_requests, city_requests_in, measured_step};
use tetra_viewer::motion::Gap;
use tetra_viewer::worker::{Command, Update, Worker};

const SCALE: &str = include_str!("../../../tools/test/fixtures/olcek.txt");

#[test]
fn the_core_thread_gives_the_pinned_digests() {
    // The first city of tools/test/fixtures/olcek.txt, replayed on the core thread: its objects one by one in the
    // city's frame, then the ten steps of the middle object.
    let row: Vec<&str> = SCALE.lines().find(|l| !l.starts_with('#') && !l.trim().is_empty()).unwrap().split_whitespace().collect();
    let [layout, objects, spheres, subdivisions, seed] = [0, 1, 2, 3, 4].map(|i| row[i].parse::<u32>().unwrap());
    let city = City { layout: CityLayout::from_code(layout).unwrap(), objects, spheres, subdivisions, seed: seed as u64 };
    let inputs = city_objects(&city, Up::Z);
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in inputs.iter().flat_map(|o| &o.positions) {
        for k in 0..3 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    let mut requests = vec![Request::NewWorld { seed: city.seed }, Request::SetFrame { lo, hi }];
    requests.extend(inputs.into_iter().map(Request::AddObject));
    let mut worker = Worker::spawn(Fill::ALL);
    worker.send(Command::Requests(requests));
    let built = settle(&worker);
    assert!(built.log.is_empty(), "{:?}", built.log);
    assert_eq!(digest(&mut worker), row[5]);
    let middle = format!("-{}", city.middle());
    let object = built.names.unwrap().iter().rposition(|name| name.ends_with(&middle)).unwrap() as u32;
    for k in 1..=10 {
        worker.send(Command::Poses(measured_step(object, k, Up::Z)));
    }
    assert_eq!(settle(&worker).status.steps, 10);
    assert_eq!(digest(&mut worker), row[6]);
}

#[test]
fn a_city_loaded_on_the_core_thread_is_the_one_loaded_on_this_thread() {
    // The City panel's load (in bulk, y up) has no row in a fixture: the same requests on a session of this thread
    // are its oracle. The thread a world lives on does not change its mesh (K4).
    let city = City::boxes(CityLayout::GroundedTiles, 16, 3);
    let mut session = Session::new(city.seed);
    for request in city_requests(&city, Up::Y) {
        session.handle(request).unwrap();
    }
    let mut worker = Worker::spawn(Fill::ALL);
    worker.send(Command::City(city));
    assert_eq!(digest(&mut worker), format!("{:016x}", session.world().mesh().digest()));
}

#[test]
fn the_panels_commands_report_back() {
    let city = City::boxes(CityLayout::Apart, 9, 1);
    let mut worker = Worker::spawn(Fill { surfaces: true, ..Fill::NONE });
    worker.send(Command::City(city));
    let loaded = settle(&worker);
    assert!(loaded.status.city.starts_with("9 objects: 9 accepted, 0 refused"), "{}", loaded.status.city);
    assert_eq!((loaded.status.objects, loaded.status.triangles), (9, 108));
    assert_eq!(loaded.names.unwrap().len(), 9);
    let draw = loaded.mesh.expect("the draw data of the city");
    assert_eq!((draw.triangle_count(), draw.tet_count), (108, loaded.status.tets));
    assert!(draw.mesh.is_empty(), "only the surfaces were asked for");
    // The log tells the size of the mesh with the load (T1.31).
    let size = format!("; 108 triangles, {} tets", loaded.status.tets);
    assert!(loaded.log.iter().any(|e| e.text.starts_with("City (apart, 9 boxes, seed 1) loaded: 9 objects: 9 accepted, 0 refused; placement ") && e.text.ends_with(&size)), "{:?}", loaded.log);
    let object = loaded.status.middle.expect("the middle object");

    // A layer turned on: its arrays come with the next draw data, without a change of the mesh too.
    worker.send(Command::Fill(Fill { edges: true, surfaces: true, ..Fill::NONE }));
    let with_edges = settle(&worker).mesh.expect("the draw data of the new layers");
    assert!(with_edges.edge_count() > 100 && with_edges.triangle_count() == 108);
    worker.send(Command::Poses(measured_step(object, 1, Up::Y)));
    let stepped = settle(&worker);
    assert!(stepped.status.motion.starts_with("Step 1 · local · "), "{}", stepped.status.motion);
    assert!(stepped.mesh.expect("the draw data after the step").edge_count() > 100);

    // The view of one of the measurement's cameras, asked for once. The camera's own tests are tests/camera.rs.
    worker.send(Command::Camera(CameraAsk::Measured(Eye::Corner)));
    worker.send(Command::View);
    let viewed = settle(&worker);
    assert!(viewed.status.view.starts_with("0: ") && !viewed.status.view_bad, "{}", viewed.status.view);
    let view = viewed.view.expect("the draw data of the view");
    assert!(view.cells.len() >= 3 && view.cells.len().is_multiple_of(3) && view.lines.len() >= 6 && view.frustum.len() == 16, "{} cell vertices, {} line vertices", view.cells.len(), view.lines.len());

    // Playing steps the object every frame of the core, no faster than its results are taken.
    worker.send(Command::Live(true));
    worker.send(Command::Play(Some(object)));
    let played = gather(&worker, |all| all.status.steps >= 6);
    assert_eq!(played.status.playing, Some(object));
    assert!(played.view.is_some() && played.status.views > viewed.status.views, "the view that follows is taken after the steps");
    worker.send(Command::Play(None));
    let stopped = settle(&worker);
    assert_eq!(stopped.status.playing, None);

    worker.send(Command::Scene { kind: SceneKind::Random, size: 40, extra: 0 });
    let built = settle(&worker);
    assert!(built.status.scene.starts_with("40 points"), "{}", built.status.scene);
    assert!(built.status.vertices >= 8 + 9 * 8 + 40);
}

#[test]
fn the_commands_the_core_takes_up_are_noted_for_the_record_of_a_panic() {
    // K12: the list a panic's record is written from. The other tests of this file note their commands in it too.
    let mut worker = Worker::spawn(Fill::ALL);
    worker.send(Command::Scene { kind: SceneKind::Line, size: 7, extra: 0 });
    worker.send(Command::Requests(vec![Request::NewWorld { seed: 77 }, Request::PointScene { kind: SceneKind::Grid, size: 3, extra: 0 }]));
    settle(&worker);
    let lines = tetra_viewer::record::recent_lines();
    let scene = lines.find(". Scene { kind: Line, size: 7, extra: 0 }\n").unwrap_or_else(|| panic!("{lines}"));
    let requests = lines.find(". Requests(2: NewWorld { seed: 77 }, PointScene { kind: Grid, size: 3, extra: 0 })\n").unwrap_or_else(|| panic!("{lines}"));
    assert!(scene < requests, "in the order they were taken up: {lines}");
    assert!(lines.starts_with("commands taken up: ") && lines.contains("steps played after the last command: "), "{lines}");
}

#[test]
fn a_panic_of_the_core_is_caught_and_the_world_is_built_again() {
    // The test build unwinds; whether the release build does is the profile's choice (docs/mimari/kabuk.md "7.").
    let city = City::boxes(CityLayout::Apart, 4, 1);
    let mut worker = Worker::spawn(Fill::ALL);
    worker.send(Command::City(city));
    assert_eq!(settle(&worker).status.objects, 4);
    worker.send(Command::Panic);
    let after = settle(&worker);
    assert_eq!((after.status.panics, after.status.objects), (1, 0));
    assert!(after.log.iter().any(|l| l.text.starts_with("panic: ")), "{:?}", after.log);
    assert_eq!(after.mesh.expect("the draw data of the new world").tet_count, 6);
    worker.send(Command::City(city));
    assert_eq!(settle(&worker).status.objects, 4);
    assert!(!worker.ended());
}

#[test]
fn a_city_in_cells_steps_and_plays_on_the_core_thread() {
    // T1.7a: the City panel's cells. The city is loaded into 2 x 2 cells, steps by the Motion panel's commands and
    // plays; what the cells do not carry yet is refused in the panels' lines; a sequence is a single world again.
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let mut worker = Worker::spawn(Fill::ALL);
    worker.send(Command::Cells(Cells([2, 2])));
    worker.send(Command::City(city));
    let loaded = settle(&worker);
    assert_eq!((loaded.status.cells, loaded.status.objects, loaded.status.triangles), (4, 49, 588));
    // The membranes run through the middle column and the middle row: their boxes are in two cells.
    assert!(loaded.status.city.starts_with("49 objects: 49 accepted, 0 refused; 4 cells, 12 objects in more than one cell; "), "{}", loaded.status.city);
    assert_eq!(loaded.names.unwrap().len(), 49);
    // A line of the cells and the sums of each (T1.7c2).
    let list = loaded.list.expect("the Objects panel's list").lines;
    assert!(list.len() == 5 && list[0].text == "49 objects in 4 cells; 12 objects in more than one cell", "{list:?}");
    assert!((0..4).all(|c| list[1 + c].text.starts_with(&format!("cell {c}: "))), "{list:?}");
    let object = loaded.status.middle.expect("the middle object");
    assert_eq!(object, city.middle());
    // The same requests on this thread give the same cells (K4).
    let mut session = Session::new(1);
    for request in city_requests_in(&city, Up::Y, Cells([2, 2])) {
        session.handle(request).unwrap();
    }
    assert_eq!(digest(&mut worker), format!("{:016x}", session.sectors().unwrap().digest()));

    worker.send(Command::Poses(measured_step(object, 1, Up::Y)));
    let stepped = settle(&worker);
    assert!(stepped.status.motion.starts_with("Step 1 · local · ") && stepped.status.motion.ends_with("/4 cells"), "{}", stepped.status.motion);
    assert_eq!(stepped.status.overlaps, "No overlap");
    // A box of row 1, column 1 goes over the roofs by the sliders, then across the membrane of x.
    worker.send(Command::Slide { object: 8, sliders: [0.0, 30.0, 0.0, 0.0, 0.0, 0.0] });
    worker.send(Command::Slide { object: 8, sliders: [30.0, 30.0, 0.0, 0.0, 0.0, 0.0] });
    let slid = settle(&worker);
    assert!(slid.status.motion.starts_with("Step 3 · local · ") && slid.status.motion.contains(" · transfer: "), "{}", slid.status.motion);
    assert_eq!(slid.poses.expect("the sliders")[8], [30.0, 30.0, 0.0, 0.0, 0.0, 0.0]);

    // Playing steps the object every frame of the core.
    worker.send(Command::Play(Some(object)));
    let played = gather(&worker, |all| all.status.steps >= 9);
    assert_eq!(played.status.playing, Some(object));
    worker.send(Command::Play(None));
    assert_eq!(settle(&worker).status.playing, None);

    // What the cells do not carry yet is refused in the panels' lines and changes nothing.
    let before = digest(&mut worker);
    worker.send(Command::RemoveObject(0));
    let refused = settle(&worker);
    assert!(refused.status.object_bad && refused.status.object_line.starts_with("box-0: refused: hucre-kapsam"), "{}", refused.status.object_line);
    assert_eq!(digest(&mut worker), before);

    // A sequence is a single world again; so is a city of one cell.
    worker.send(Command::Sequence(MotionKind::PassBetween));
    let sequence = settle(&worker);
    assert_eq!((sequence.status.cells, sequence.status.sequence.map(|s| s.steps)), (1, Some(100)));
    worker.send(Command::Cells(Cells::SINGLE));
    worker.send(Command::City(city));
    assert_eq!(settle(&worker).status.cells, 1);
}

#[test]
fn a_city_in_cells_takes_the_envelope_on_the_core_thread() {
    // T1.14: the Gap section's mode in a city of 2 x 1 cells. A level of the gap is refused and the refusal stays in
    // sight while the choice stays (T1.14c); the envelope is taken, the lines count the objects with a gap, and so does
    // a step's. The cells are those of the same requests on this thread (K4).
    let city = City::boxes(CityLayout::Sunk, 9, 1);
    let mut worker = Worker::spawn(Fill::ALL);
    worker.send(Command::Cells(Cells([2, 1])));
    worker.send(Command::Gap(Gap::Level(2)));
    worker.send(Command::City(city));
    let refused = settle(&worker);
    assert!(refused.status.motion_bad && refused.status.motion.ends_with("refused: hucre-kapsam"), "{}", refused.status.motion);
    assert!(refused.status.gap_refused.as_deref().is_some_and(|r| r.contains("hucre-kapsam")), "{:?}", refused.status.gap_refused);
    assert_eq!(refused.status.gap_line, "", "a refused mode gave nothing to tell");
    worker.send(Command::Poses(measured_step(5, 1, Up::Y)));
    let stepped = settle(&worker);
    assert!(stepped.status.gap_refused.is_some(), "the refusal stays after a step");
    worker.send(Command::Gap(Gap::Envelope(0.1)));
    let taken = settle(&worker);
    assert!(taken.status.gap_refused.is_none() && taken.status.motion.contains("gapped: 9 objects"), "{} {:?}", taken.status.motion, taken.status.gap_refused);
    // The Gap section's line: the mode, the objects with a gap and the time the choice took.
    let line = &taken.status.gap_line;
    assert!(line.starts_with("envelope, w = 0.1 · gapped: 9 objects · ") && line.ends_with(" ms"), "{line}");
    assert_eq!(taken.status.overlaps, "No overlap");
    worker.send(Command::Poses(measured_step(5, 2, Up::Y)));
    let enveloped = settle(&worker);
    assert!(enveloped.status.motion.starts_with("Step 2 · ") && enveloped.status.motion.contains("gapped: 9 objects"), "{}", enveloped.status.motion);
    let mut session = Session::new(1);
    for request in city_requests_in(&city, Up::Y, Cells([2, 1])) {
        session.handle(request).unwrap();
    }
    let _ = session.handle(Request::SetGap { level: Some(2), width: None });
    session.handle(Request::SetPoses(measured_step(5, 1, Up::Y))).unwrap();
    session.handle(Request::SetGap { level: Some(0), width: Some(0.1) }).unwrap();
    session.handle(Request::SetPoses(measured_step(5, 2, Up::Y))).unwrap();
    assert_eq!(digest(&mut worker), format!("{:016x}", session.sectors().unwrap().digest()));
}

#[test]
fn a_city_is_loaded_with_the_envelope_given_first() {
    // B-11 (T1.29): the Gap section's envelope goes to the new world, or the new scene of cells, before the city's
    // objects, as the measurements load it (`measure::setup_requests`): the mesh is theirs. The log tells of the mode;
    // the list is made after it, so in cells each cell's line counts the objects it holds (B-15) and not the city.
    let city = City::boxes(CityLayout::Sunk, 49, 1);
    let gap = Gap::Envelope(0.1);
    for cells in [Cells::SINGLE, Cells([2, 2])] {
        let mut worker = Worker::spawn(Fill::NONE);
        worker.send(Command::Gap(gap));
        worker.send(Command::Cells(cells));
        worker.send(Command::City(city));
        let loaded = settle(&worker);
        let what = cells.name();
        let s = &loaded.status;
        assert!(s.city.starts_with("50 objects: 50 accepted, 0 refused") && s.gap_refused.is_none(), "{what}: {} {:?}", s.city, s.gap_refused);
        assert!(loaded.log.iter().any(|e| e.tone == Tone::Notice && e.text.starts_with("Intersection gap: envelope") && e.text.contains("gapped: ")), "{what}: {:?}", loaded.log);
        // After a load the Gap section's line tells the mode and the objects with a gap, without a time.
        assert!(s.gap_line.starts_with("envelope, w = 0.1 · gapped: ") && !s.gap_line.ends_with(" ms"), "{what}: {}", s.gap_line);
        let mut session = Session::new(city.seed);
        for request in setup_requests(&city, Up::Y, cells, gap) {
            session.handle(request).unwrap();
        }
        let expected = session.sectors().map_or(session.world().mesh().digest(), |c| c.digest());
        let list = loaded.list.expect("the list of the new scene");
        assert_eq!(digest(&mut worker), format!("{expected:016x}"), "{what}");
        if let Some(c) = session.sectors() {
            let texts = |lines: &[ListLine]| lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>();
            assert_eq!(texts(&list.lines), texts(&cell_list(c, &[], Vec::new(), None)), "{what}");
            assert!(c.held().iter().all(|&h| h < 50), "{what}: every cell holds its own objects and their closures (K38): {:?}", c.held());
            for (k, held) in c.held().iter().enumerate() {
                assert!(list.lines[1 + k].text.starts_with(&format!("cell {k}: {held} objects, ")), "{what}: {list:?}");
            }
        }
    }
}

#[test]
fn a_panic_on_a_cells_thread_is_caught_on_the_core_thread() {
    // K12: the test build unwinds. A unit of a cell panics on a worker of the pool, the core thread raises it again and
    // builds a new world; the cells chosen stay for the next city.
    let city = City::boxes(CityLayout::Apart, 4, 1);
    let mut worker = Worker::spawn(Fill::ALL);
    worker.send(Command::Cells(Cells([2, 1])));
    worker.send(Command::City(city));
    assert_eq!(settle(&worker).status.cells, 2);
    worker.send(Command::Requests(vec![Request::PanicInCell(1)]));
    let after = settle(&worker);
    assert_eq!((after.status.panics, after.status.objects, after.status.cells), (1, 0, 1));
    assert!(after.log.iter().any(|l| l.text == "panic: the panic asked for in cell 1; the world was built again"), "{:?}", after.log);
    worker.send(Command::City(city));
    assert_eq!(settle(&worker).status.cells, 2);
    assert!(!worker.ended());
}

/// The words of a view's line after the eye's number that the cells' view shares with the single world's: the visible
/// parts, those seen from inside and the rings.
fn parts_words(update: &Update) -> String {
    let line = update.status.view.split_once(": ").expect("a view's line").1;
    line.split(", ").take(2).collect::<Vec<_>>().join(", ")
}

#[test]
fn a_city_in_cells_is_seen_on_the_core_thread() {
    // T1.7c: the Camera view panel in a city of 2 x 2 cells against the single world. A measurement's eye: the line, the
    // camera and the GPU oracle's surfaces; the view that follows the changes, from the top corner of a box that the
    // sliders carry over the roofs and across a membrane: its eye is followed by its key into another cell.
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let (mut split, mut single) = (Worker::spawn(Fill::ALL), Worker::spawn(Fill::ALL));
    split.send(Command::Cells(Cells([2, 2])));
    for worker in [&mut split, &mut single] {
        worker.send(Command::City(city));
        worker.send(Command::Camera(CameraAsk::Measured(Eye::Roof)));
        worker.send(Command::View);
        worker.send(Command::Compare);
    }
    let (a, b) = (settle(&split), settle(&single));
    assert!(!a.status.view_bad && a.status.view.contains("; 4 cells ("), "{}", a.status.view);
    assert_eq!(parts_words(&a), parts_words(&b), "{} against {}", a.status.view, b.status.view);
    assert_eq!(a.view.as_ref().and_then(|v| v.camera), b.view.as_ref().and_then(|v| v.camera), "the camera of the roof");
    let (p, q) = (a.oracle.expect("the cells' oracle"), b.oracle.expect("the single world's oracle"));
    assert!(bytemuck::cast_slice::<_, u8>(&p.surfaces) == bytemuck::cast_slice::<_, u8>(&q.surfaces), "the oracle's surfaces");
    assert!(!p.cells.is_empty());

    // The box of row 1, column 1, seen from its top corner while it goes over the roofs and across the membrane of x.
    let (mut cells, mut world) = (Session::new(1), Session::new(1));
    for request in city_requests_in(&city, Up::Y, Cells([2, 2])) {
        cells.handle(request).unwrap();
    }
    for request in city_requests(&city, Up::Y) {
        world.handle(request).unwrap();
    }
    let eyes = top_corner(&cells, &world, 8);
    let aim = Aim::Angles { yaw: -45.0, pitch: -10.0 };
    for (worker, eye) in [(&mut split, eyes.0), (&mut single, eyes.1)] {
        worker.send(Command::Camera(CameraAsk::Panel { eye: EyeAsk::Vertex(eye), aim, angle: 45.0, aspect: 1.78 }));
        worker.send(Command::Live(true));
    }
    let mut numbers = Vec::new();
    for sliders in [[0.0, 30.0, 0.0, 0.0, 0.0, 0.0], [30.0, 30.0, 0.0, 0.0, 0.0, 0.0], [60.0, 30.0, 0.0, 0.0, 0.0, 0.0]] {
        for worker in [&mut split, &mut single] {
            worker.send(Command::Slide { object: 8, sliders });
        }
        let (a, b) = (settle(&split), settle(&single));
        let at = format!("box 8 at {sliders:?}: {}", a.status.motion);
        assert!(!a.status.view_bad && !b.status.view_bad, "{at}: {} / {}", a.status.view, b.status.view);
        assert_eq!(parts_words(&a), parts_words(&b), "{at}: {} against {}", a.status.view, b.status.view);
        assert_eq!(a.view.as_ref().and_then(|v| v.camera), b.view.as_ref().and_then(|v| v.camera), "{at}: the eye followed by its key");
        numbers.push(a.status.camera.expect("the camera").eye);
    }
    assert!(numbers.windows(2).any(|n| n[0] != n[1]), "the eye's number follows its vertex into another cell: {numbers:?}");

    // A random eye is a vertex that is the eye of its own cell: the view that follows is taken from it.
    for draw in [1, 77, 4242, 99_999] {
        split.send(Command::Camera(CameraAsk::Panel { eye: EyeAsk::Random(draw), aim: Aim::Centre, angle: 60.0, aspect: 1.78 }));
        let seen = settle(&split);
        assert!(!seen.status.view_bad && seen.view.is_some_and(|v| v.camera.is_some()), "random eye {draw}: {}", seen.status.view);
    }
}

#[test]
fn the_panels_of_a_city_in_cells_on_the_core_thread() {
    // T1.7c2: the Audit and Statistics panels of a city in 2 x 2 cells, and the measurement's hook through the Motion
    // panel's step: the line's path and the log are the single world's words, the log names each cell that took the
    // middle object down a rung.
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let mut worker = Worker::spawn(Fill::ALL);
    worker.send(Command::Cells(Cells([2, 2])));
    worker.send(Command::City(city));
    worker.send(Command::Audit(2));
    let audited = settle(&worker);
    let line = &audited.status.audit_line;
    assert!(!audited.status.audit_bad && line.starts_with("L2: 0 ") && line.contains(" · per cell: "), "{line}");
    assert!(audited.audit.expect("the audit's list").iter().all(|l| l.text.starts_with("cell ")));

    worker.send(Command::Stats(true));
    let taken = gather(&worker, |u| u.status.stats_fresh && u.status.stats.is_some());
    let stats = taken.status.stats.unwrap();
    // Eleven objects are in two cells and the middle one in four.
    assert_eq!((stats.cells.len(), stats.held.iter().sum::<usize>(), stats.moved), (4, 49 + 11 + 3, [0, 0, 0]));
    assert_eq!(stats.tets as usize, taken.status.tets);
    worker.send(Command::Stats(false));

    // A glb file added to the cells: the list keeps the cells' sums and adds the row of the file's node and the lines of
    // the object added, its report and its placement in its home.
    worker.send(Command::AddGlb(common::glb_file("box")));
    let added = settle(&worker);
    assert!(!added.status.object_bad && added.status.object_line.starts_with("box.glb: 1 node, 1 object added · ") && added.status.object_line.contains("/4 cells"), "{}", added.status.object_line);
    let list = added.list.expect("the list made again");
    // The file's node is a group of one part: its row, then the box's lines (K102).
    assert!(!list.from_top && list.lines.len() == 1 + 4 + 3, "{list:?}");
    assert!(list.lines[5].text == "box: 1 part, 1 accepted, 0 refused" && list.lines[6].text == "box: 8 vertices (8 input), 12 triangles, 6 facets, 12 constraint edges" && list.lines[7].text.starts_with("  cell "), "{list:?}");
    assert_eq!(added.log.last().map(|e| e.text.as_str()), Some(added.status.object_line.as_str()), "the notice comes last");

    // The hook goes to the cells that hold the middle object; the step takes its component down a rung in each.
    let middle = city.middle();
    let mut single = Worker::spawn(Fill::ALL);
    single.send(Command::City(city));
    for w in [&mut worker, &mut single] {
        w.send(Command::Requests(vec![Request::FailNextStep { object: middle, first: true, second: false }]));
        w.send(Command::Poses(measured_step(middle, 1, Up::Y)));
    }
    let (a, b) = (settle(&worker), settle(&single));
    let path = |line: &str| line.split(" · ").nth(1).unwrap_or("").to_string();
    assert_eq!(path(&a.status.motion), path(&b.status.motion), "{} against {}", a.status.motion, b.status.motion);
    assert!(path(&b.status.motion) != "local", "{}", b.status.motion);
    let fallbacks = |u: &Update| u.log.iter().filter(|e| e.text.contains("with the component extended")).map(|e| e.text.clone()).collect::<Vec<_>>();
    let (ours, theirs) = (fallbacks(&a), fallbacks(&b));
    assert_eq!((ours.len(), theirs.len()), (4, 1), "{ours:?} {theirs:?}");
    for (c, entry) in ours.iter().enumerate() {
        assert!(entry.starts_with(&format!("Step 1 · cell {c} · the local placement failed; placed with the component extended (")), "{entry}");
    }
}
