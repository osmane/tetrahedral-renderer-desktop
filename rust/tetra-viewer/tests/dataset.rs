//! The training data of the model (T3.4a; docs/mimari/model.md "1."): the same plan gives the same records and the
//! same arrays on any number of view threads (K4); every visible face is a face of its view's scene, its area on the
//! screen is positive, and the areas of a view add up to the screen at most (its parts do not overlap there). A small
//! plan: a city of 16 boxes on a floor, the general overlap scene of 8 small bodies and a big city of 36 boxes (K85),
//! a training and a test scene of each, 12 poses a path, the envelope at w = 0.01 (K63). The roam and the streets keep
//! their eyes out of the objects; the streets' targets are on the streets inside the city.
//!
//! The data of the session training (T3.4j; docs/mimari/oturumlu-egitim.md): no two sets, cells or scenes share a
//! seed; a small session (a city of 16 boxes, the general overlap scene of 8 small bodies, 2 of them concave) gives the
//! same records and arrays on any number of view threads, sees each scene along the mix of K87 with its eyes out of
//! the objects, and tells of each face whether its object is open as the core does.

mod common;

use tetra_viewer::dataset::{self, Cell, Kind, Plan, SessionPlan, Set};
use tetra_viewer::draw::Fill;
use tetra_viewer::labels::{self, Record, SceneSource};
use tetra_viewer::worker::{Command, Worker};

fn plan(threads: usize) -> Plan {
    Plan { kinds: Kind::ALL.to_vec(), boxes: 16, bodies: 8, big_boxes: 36, train: [1, 1, 1], test: 1, poses: 12, threads }
}

#[test]
fn the_training_scenes_are_counted_by_kind() {
    let names = |plan: &Plan, split| plan.scenes(split).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    let plan = Plan { train: [2, 3, 2], ..plan(1) };
    assert_eq!(names(&plan, "train"), ["city-1", "city-2", "clutter-1", "clutter-2", "clutter-3", "bigcity-101", "bigcity-102"]);
    assert_eq!(names(&plan, "test"), ["city-1001", "clutter-1001", "bigcity-1101"]);
    let default = Plan::default();
    assert_eq!((default.train, default.test), ([8, 32, 8], 2), "K77, K85: 8 training cities, 32 training clutters, 8 big cities, 2 test scenes of each");
    assert_eq!((default.kinds, default.big_boxes), (vec![Kind::City, Kind::Clutter], 1600), "the face model's kinds by default; the big city has 1,600 boxes");
    // A scene's kind: by its size; the big city's is seen along its streets.
    for (name, source) in plan.scenes("train").into_iter().chain(plan.scenes("test")) {
        let kind = plan.kind_of(&source).expect("a kind of the plan");
        assert!(name.starts_with(&format!("{}-", kind.name())), "{name}");
        let streets = matches!(plan.path_of(&source), labels::CameraPath::Streets { poses: 12 });
        assert_eq!(streets, kind == Kind::BigCity, "{name}");
    }
}

/// The records of every split of a plan, by split: their names, bytes and the records read back.
fn records(plan: &Plan) -> Vec<Vec<(String, Vec<u8>, Record)>> {
    dataset::SPLITS
        .iter()
        .map(|split| {
            plan.scenes(split)
                .into_iter()
                .map(|(name, source)| {
                    let (bytes, timing) = plan.record(source).expect("the record");
                    assert_eq!((timing.failed, timing.refused_objects), (0, 0), "{name}: no view fails, no object is refused");
                    let record = labels::read(std::str::from_utf8(&bytes).expect("utf-8")).expect("the record reads back");
                    (name, bytes, record)
                })
                .collect()
        })
        .collect()
}

/// The files of a split's arrays.
fn files(split: &[(String, Vec<u8>, Record)]) -> (Vec<(&'static str, Vec<u8>)>, String) {
    let named: Vec<(String, Record)> = split.iter().map(|(n, _, r)| (n.clone(), r.clone())).collect();
    let data = dataset::arrays(&named).expect("the arrays");
    (data.files.iter().map(|(name, a)| (*name, dataset::npy(a))).collect(), data.scenes)
}

fn values<T>(bytes: &[u8], n: usize, read: impl Fn(&[u8]) -> T) -> Vec<T> {
    bytes.chunks_exact(n).map(read).collect()
}

#[test]
fn the_training_data_is_the_same_on_any_number_of_threads() {
    let (one, three) = (records(&plan(1)), records(&plan(3)));
    for (a, b) in one.iter().zip(&three) {
        for ((name, x, _), (_, y, _)) in a.iter().zip(b) {
            assert!(x == y, "{name}: the record on 1 and 3 view threads");
        }
        assert_eq!(files(a), files(b), "the arrays on 1 and 3 view threads");
    }
    let names: Vec<Vec<&str>> = one.iter().map(|s| s.iter().map(|(n, _, _)| n.as_str()).collect()).collect();
    assert_eq!(names, [vec!["city-1", "clutter-1", "bigcity-101"], vec!["city-1001", "clutter-1001", "bigcity-1101"]], "the scenes of the splits");
}

#[test]
fn every_visible_face_is_in_its_scene_and_the_areas_of_a_view_fill_the_screen_at_most() {
    for split in records(&plan(2)) {
        let named: Vec<(String, Record)> = split.iter().map(|(n, _, r)| (n.clone(), r.clone())).collect();
        let data = dataset::arrays(&named).expect("the arrays");
        let counts = data.counts;
        let get = |name: &str| &data.files.iter().find(|(n, _)| *n == name).expect(name).1;
        let i64s = |name: &str| values(&get(name).bytes, 8, |b| i64::from_le_bytes(b.try_into().unwrap()));
        let i32s = |name: &str| values(&get(name).bytes, 4, |b| i32::from_le_bytes(b.try_into().unwrap()));
        let (scene_faces, view_visible, view_scene) = (i64s("scene_faces.npy"), i64s("view_visible.npy"), i32s("view_scene.npy"));
        let faces = i32s("visible_face.npy");
        let areas = values(&get("visible_area.npy").bytes, 4, |b| f32::from_le_bytes(b.try_into().unwrap()));
        assert_eq!((scene_faces.len(), view_visible.len()), (counts.scenes + 1, counts.views + 1));
        assert_eq!(*scene_faces.last().unwrap() as usize, counts.faces);
        assert!(counts.visible > 0 && counts.failed == 0);
        for v in 0..counts.views {
            let scene = view_scene[v] as usize;
            let (lo, hi) = (scene_faces[scene], scene_faces[scene + 1]);
            let seen = view_visible[v] as usize..view_visible[v + 1] as usize;
            assert!(faces[seen.clone()].windows(2).all(|w| w[0] < w[1]), "view {v}: the faces ascend");
            for n in seen.clone() {
                assert!((lo..hi).contains(&(faces[n] as i64)), "view {v}: face {} in its scene's {lo}..{hi}", faces[n]);
                assert!(areas[n].is_finite() && areas[n] > 0.0, "view {v}: face {} has the area {}", faces[n], areas[n]);
            }
            let sum: f64 = areas[seen].iter().map(|&a| a as f64).sum();
            assert!(sum <= 1.0 + 1e-5, "view {v}: the areas add up to {sum}");
        }
        // A whole box seen from outside covers a share of the screen; a view of the streets sees the floor too.
        let (header, total) = (dataset::npy(get("visible_area.npy")), areas.iter().map(|&a| a as f64).sum::<f64>());
        assert!(header.len() > 64 && total > 0.0);
    }
}

#[test]
fn the_eyes_of_a_roam_stay_out_of_the_objects() {
    let plan = Plan { poses: 40, ..plan(2) };
    for (name, source) in plan.scenes("train") {
        let (bytes, timing) = plan.record(source).expect("the record");
        let record = labels::read(std::str::from_utf8(&bytes).expect("utf-8")).expect("the record reads back");
        let (session, _, _) = source.load(dataset::GAP);
        for (n, frame) in record.frames.iter().enumerate() {
            assert!(!labels::inside_an_object(session.world(), &frame.eye), "{name}: the eye of frame {n} is inside an object");
        }
        assert_eq!(record.frames.len(), 40, "{name}: {} steps refused", timing.inside_steps);
    }
}

#[test]
fn the_streets_walk_inside_the_city_at_street_level() {
    // T3.4f6: every target of the streets is on a parcel border inside the city (not on its edge), at most
    // STREET_SIDE to a side of it, at a height between STREET_HEIGHTS; the walk goes along more than one street and
    // looks every way the plan says. The same seed gives the same walk.
    use tetra::scenes::{City, CityLayout, PARCEL};
    use tetra_viewer::session::Up;
    let city = City::boxes(CityLayout::ApartFloor, 36, 101);
    let (session, _, _) = SceneSource::City(city).load(dataset::GAP);
    let walk = labels::street_poses(&session, &city, city.seed, 300).expect("the walk");
    assert_eq!(walk, labels::street_poses(&session, &city, city.seed, 300).expect("the walk"));
    let map = session.world().map().expect("a mapping");
    let size = 6.0 * PARCEL;
    // A grid step of the display's positions, in the generator's units, and a margin of float error.
    let slack = 1e-3;
    let mut streets = std::collections::BTreeSet::new();
    for (n, pose) in walk.iter().enumerate() {
        let w = map.to_world(&tetra::grid::from_display(pose.at));
        let g = [w[0], -w[2], w[1]];
        assert_eq!(Up::Y.turn(g).map(|c| (c * 1e6).round()), w.map(|c| (c * 1e6).round()));
        let off = |c: f64| (c / PARCEL - (c / PARCEL).round()).abs() * PARCEL;
        let on = [0, 1].map(|k| off(g[k]) <= labels::STREET_SIDE + slack);
        assert!(on[0] || on[1], "pose {n} at {g:?} is on no street");
        assert!((0..2).all(|k| g[k] > PARCEL - labels::STREET_SIDE - slack && g[k] < size - PARCEL + labels::STREET_SIDE + slack), "pose {n} at {g:?} is on the city's edge");
        assert!(g[2] >= labels::STREET_HEIGHTS[0] - slack && g[2] <= labels::STREET_HEIGHTS[1] + slack, "pose {n} at the height {}", g[2]);
        assert!(pose.pitch.abs() <= labels::STREET_PITCH && pose.yaw.abs() <= 180.0);
        for k in 0..2 {
            if on[k] && !on[1 - k] {
                streets.insert((k, (g[k] / PARCEL).round() as i64));
            }
        }
    }
    assert!(streets.len() > 2, "the walk keeps to {streets:?}");
    for look in ["ahead", "side", "around"] {
        assert!(walk.iter().any(|p| p.segment == look), "no pose looks {look}");
    }
}

#[test]
fn the_window_measures_against_the_faces_of_the_training_data() {
    // T3.4e2: the faces a view sees and their shares of the screen, as the core thread gives them to the AI view
    // (`dataset::view_faces`), are the training data's for every frame of a record, bit for bit.
    let plan = plan(2);
    for split in dataset::SPLITS {
        for (name, source) in plan.scenes(split) {
            let (bytes, _) = plan.record(source).expect("the record");
            let record = labels::read(std::str::from_utf8(&bytes).expect("utf-8")).expect("the record reads back");
            let data = dataset::arrays(&[(name.clone(), record.clone())]).expect("the arrays");
            let get = |file: &str| &data.files.iter().find(|(n, _)| *n == file).expect(file).1;
            let offsets = values(&get("view_visible.npy").bytes, 8, |b| i64::from_le_bytes(b.try_into().unwrap()) as usize);
            let faces = values(&get("visible_face.npy").bytes, 4, |b| i32::from_le_bytes(b.try_into().unwrap()) as u32);
            let areas = values(&get("visible_area.npy").bytes, 4, |b| f32::from_le_bytes(b.try_into().unwrap()));
            let (mut session, _, _) = source.load(dataset::GAP);
            let scene = labels::Scene::of(session.world());
            for (n, frame) in record.frames.iter().enumerate() {
                let spec = tetra_viewer::session::ViewSpec { eye: tetra::visibility::Eye::Point(frame.eye), look: frame.look, up: frame.up, angle: frame.angle, aspect: frame.aspect };
                session.handle(tetra_viewer::session::Request::View(spec)).expect("the view");
                let seen = dataset::view_faces(&session, &spec, &scene).expect("the frame");
                let trained: Vec<(u32, f32)> = (offsets[n]..offsets[n + 1]).map(|k| (faces[k], areas[k])).collect();
                assert!(seen.iter().map(|(f, a)| (*f, a.to_bits())).eq(trained.iter().map(|(f, a)| (*f, a.to_bits()))), "{name}: frame {n}: the window's faces are the training data's");
            }
        }
    }
}

#[test]
fn the_scene_panel_builds_the_general_overlap_scene_of_the_training_data() {
    // T3.4e3: the general overlap scene the Scene panel loads on the core thread, after the training's gap mode is
    // chosen in the Motion panel, gives the model the faces of the training data's record of the same seed, bit for
    // bit; the AI view's line names it as the training data does.
    let plan = plan(2);
    for split in dataset::SPLITS {
        for (name, source) in plan.scenes(split) {
            let SceneSource::Clutter { bodies, seed, .. } = source else { continue };
            let (bytes, _) = plan.record(source).expect("the record");
            let record = labels::read(std::str::from_utf8(&bytes).expect("utf-8")).expect("the record reads back");
            let data = dataset::arrays(&[(name.clone(), record)]).expect("the arrays");
            let get = |file: &str| &data.files.iter().find(|(n, _)| *n == file).expect(file).1;
            let floats = |file: &str| values(&get(file).bytes, 4, |b| f32::from_le_bytes(b.try_into().unwrap()));
            let firsts = values(&get("face_triangles.npy").bytes, 8, |b| i64::from_le_bytes(b.try_into().unwrap()) as u32);
            let trained = tetra_viewer::infer::SceneFaces::new(&floats("triangles.npy"), &firsts, &floats("face_normal.npy"), &get("face_open.npy").bytes);
            let mut worker = Worker::spawn(Fill { model: true, ..Fill::NONE });
            worker.send(Command::Gap(dataset::GAP));
            worker.send(Command::Clutter { bodies, concave: 0, seed });
            let update = common::gather(&worker, |all| all.status.done == worker.sent && all.status.busy.is_none() && all.mesh.as_ref().is_some_and(|m| m.model.is_some()));
            let window = update.mesh.and_then(|m| m.model).expect("the model's faces");
            assert!(trained.faces() > 0 && window == trained, "{name}: the Scene panel's faces are the training data's");
            assert_eq!(update.status.source, Some((source, false)), "{name}: the scene as the training data names it");
        }
    }
}

#[test]
fn the_window_gives_the_model_the_faces_of_the_training_data() {
    // T3.4c2: the faces the core thread fills for the model layer (`infer::scene_faces_of`) are those the training
    // tool read for the same scene from its record's arrays, bit for bit.
    let plan = plan(2);
    for (name, source) in plan.scenes("train") {
        let (bytes, _) = plan.record(source).expect("the record");
        let record = labels::read(std::str::from_utf8(&bytes).expect("utf-8")).expect("the record reads back");
        let data = dataset::arrays(&[(name.clone(), record)]).expect("the arrays");
        let get = |file: &str| &data.files.iter().find(|(n, _)| *n == file).expect(file).1;
        let floats = |file: &str| values(&get(file).bytes, 4, |b| f32::from_le_bytes(b.try_into().unwrap()));
        let firsts = values(&get("face_triangles.npy").bytes, 8, |b| i64::from_le_bytes(b.try_into().unwrap()) as u32);
        let trained = tetra_viewer::infer::SceneFaces::new(&floats("triangles.npy"), &firsts, &floats("face_normal.npy"), &get("face_open.npy").bytes);
        let (session, _, _) = source.load(dataset::GAP);
        let window = tetra_viewer::infer::scene_faces_of(session.world());
        assert!(trained.faces() > 0 && window == trained, "{name}: the window's faces are the training data's");
    }
}

/// A small set of the session training: a city of 16 boxes and the general overlap scene of 8 small bodies, 2 of them
/// concave; 2 scenes of each (in a session one trains and one is fresh), 20 poses a scene.
fn session(set: Set, threads: usize) -> SessionPlan {
    SessionPlan { set, cells: vec![Cell::City(16), Cell::Clutter { bodies: 8, concave: 2 }], scenes: Some(2), poses: Some(20), threads }
}

#[test]
fn the_sets_of_the_session_training_share_no_seed() {
    // K87: a session has 8 cities of each of four sizes and 32 general overlap scenes, a quarter of them fresh; the
    // test 2 of each cell; the scoring a city of 6,400 and of 25,600 boxes and two general overlap scenes of 200
    // bodies. No scene of a session, of another session, of the test or of the scoring has another's seed.
    let names = |plan: &SessionPlan, split| plan.scenes(split).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    let first = SessionPlan::new(Set::Session(1));
    let (train, fresh) = (names(&first, "train"), names(&first, "fresh"));
    assert_eq!((train.len(), fresh.len()), (4 * 6 + 24, 4 * 2 + 8));
    assert_eq!(train[..7], ["city100-1000101", "city100-1000102", "city100-1000103", "city100-1000104", "city100-1000105", "city100-1000106", "city300-1000201"]);
    assert_eq!(fresh[..3], ["city100-1000107", "city100-1000108", "city300-1000207"]);
    assert_eq!((train[24].as_str(), train[47].as_str(), fresh[8].as_str(), fresh[15].as_str()), ("clutter-1000501", "clutter-1000524", "clutter-1000525", "clutter-1000532"));
    assert_eq!(names(&SessionPlan::new(Set::Test), "test"), ["city100-900000101", "city100-900000102", "city300-900000201", "city300-900000202", "city500-900000301", "city500-900000302", "city1600-900000401", "city1600-900000402", "clutter-900000501", "clutter-900000502"]);
    assert_eq!(names(&SessionPlan::new(Set::Score), "score"), ["city6400-901000601", "city25600-901000701", "clutter200-901000801", "clutter200-901000802"]);
    assert!(names(&first, "test").is_empty() && names(&SessionPlan::new(Set::Test), "train").is_empty(), "a set has its own splits");
    let mut seeds = std::collections::BTreeSet::new();
    let mut scenes = 0;
    for set in [Set::Session(1), Set::Session(2), Set::Session(899), Set::Test, Set::Score] {
        let plan = SessionPlan::new(set);
        assert_eq!((plan.poses_of(), plan.splits().len()), if matches!(set, Set::Session(_)) { (600, 2) } else { (300, 1) });
        for split in plan.splits() {
            for (name, source) in plan.scenes(split) {
                assert!(name.ends_with(&format!("-{}", source.seed())), "{name}");
                // The streets of a city that only scores; the mix elsewhere.
                let streets = matches!(plan.path_of(&source), labels::CameraPath::Streets { poses: 300 });
                assert_eq!(streets, set == Set::Score && matches!(source, SceneSource::City(_)), "{name}");
                seeds.insert(source.seed());
                scenes += 1;
            }
        }
    }
    assert_eq!((seeds.len(), scenes), (3 * 64 + 10 + 4, 3 * 64 + 10 + 4), "every scene has its own seed");
    assert!(seeds.iter().all(|&s| s > 2000), "none is a seed of T3.4a's data (1 to 32, 101 to 108, 1001, 1002, 1101, 1102)");
    // The general overlap scenes of a session have 8 concave bodies of 32 (K96); a cell reads back from its name.
    assert!(matches!(first.scenes("train")[24].1, SceneSource::Clutter { bodies: 32, concave: 8, .. }));
    for cell in Cell::SESSION.into_iter().chain(Cell::SCORE) {
        assert_eq!(Cell::of(&cell.name()), Some(cell));
    }
    assert_eq!((Cell::of("city"), Cell::of("clutter0"), Cell::of("town100")), (None, None, None));
}

/// The records of every split of a set, by split: their names, bytes and the records read back.
fn session_records(plan: &SessionPlan) -> Vec<Vec<(String, Vec<u8>, Record)>> {
    plan.splits()
        .iter()
        .map(|split| {
            plan.scenes(split)
                .into_iter()
                .map(|(name, source)| {
                    let (bytes, timing) = plan.record(source).expect("the record");
                    assert_eq!((timing.failed, timing.refused_objects, timing.refused_steps), (0, 0, 0), "{name}: no view fails, no object or step is refused");
                    let record = labels::read(std::str::from_utf8(&bytes).expect("utf-8")).expect("the record reads back");
                    (name, bytes, record)
                })
                .collect()
        })
        .collect()
}

#[test]
fn a_session_is_the_same_on_any_number_of_threads_and_sees_its_scenes_along_the_mix() {
    let (one, three) = (session_records(&session(Set::Session(1), 1)), session_records(&session(Set::Session(1), 3)));
    for (a, b) in one.iter().zip(&three) {
        for ((name, x, _), (_, y, _)) in a.iter().zip(b) {
            assert!(x == y, "{name}: the record on 1 and 3 view threads");
        }
        assert_eq!(files(a), files(b), "the arrays on 1 and 3 view threads");
    }
    let names: Vec<Vec<&str>> = one.iter().map(|s| s.iter().map(|(n, _, _)| n.as_str()).collect()).collect();
    assert_eq!(names, [vec!["city16-1101601", "clutter8-1500801"], vec!["city16-1101602", "clutter8-1500802"]], "a scene trains, a scene is fresh");
    // Another session has other scenes.
    let second = session(Set::Session(2), 2);
    assert_eq!(second.scenes("train").iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["city16-2101601", "clutter8-2500801"]);
    for split in &one {
        let named: Vec<(String, Record)> = split.iter().map(|(n, _, r)| (n.clone(), r.clone())).collect();
        let data = dataset::arrays(&named).expect("the arrays");
        let get = |name: &str| &data.files.iter().find(|(n, _)| *n == name).expect(name).1.bytes;
        let (kinds, scenes) = (get("view_kind.npy"), values(get("view_scene.npy"), 4, |b| i32::from_le_bytes(b.try_into().unwrap())));
        for (index, (name, _, record)) in split.iter().enumerate() {
            // K87's mix: of a city's 20 poses 8 walk its streets, 6 fly low, 3 are from afar, the rest roam; the
            // general overlap scene is seen from afar and along its roam.
            let count = |kind: u8| kinds.iter().zip(&scenes).filter(|&(&k, &s)| k == kind && s as usize == index).count();
            let city = name.starts_with("city");
            assert_eq!([1, 2, 3, 4, 5, 0].map(count), if city { [8, 6, 3, 1, 2, 0] } else { [0, 0, 3, 8, 9, 0] }, "{name}");
            assert_eq!((record.path.as_str(), record.frames.len(), record.concave), ("mix", 20, if city { 0 } else { 2 }), "{name}");
            let segments: Vec<&str> = record.frames.iter().map(|f| f.segment.as_str()).collect();
            assert!(segments.iter().all(|s| dataset::pose_kind(s) > 0), "{name}: {segments:?}");
        }
    }
}

#[test]
fn the_eyes_of_the_mix_stay_out_of_the_objects_and_where_their_kind_says() {
    use tetra::scenes::{City, CityLayout};
    use tetra_viewer::session::Up;
    let plan = SessionPlan { poses: Some(60), ..session(Set::Test, 2) };
    for (name, source) in plan.scenes("test") {
        let (bytes, timing) = plan.record(source).expect("the record");
        let record = labels::read(std::str::from_utf8(&bytes).expect("utf-8")).expect("the record reads back");
        let (session, _, _) = source.load(dataset::GAP);
        let world = session.world();
        let (lo, hi) = labels::display_box(world).expect("the scene's box");
        let side = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
        assert_eq!((record.frames.len(), timing.failed), (60, 0), "{name}");
        // The mix again: the same poses, and which of them are placed.
        let (poses, placed) = labels::mix_poses(&session, &source, 60).expect("the mix");
        assert_eq!(labels::mix_poses(&session, &source, 60).expect("the mix"), (poses.clone(), placed.clone()));
        for (n, frame) in record.frames.iter().enumerate() {
            assert!(!labels::inside_an_object(world, &frame.eye), "{name}: the eye of frame {n} ({}) is inside an object", frame.segment);
            let eye = tetra_viewer::camera::display_of(&frame.eye);
            assert_eq!(frame.segment, poses[n].segment);
            match frame.segment.as_str() {
                "far" => {
                    assert!(placed[n] && (0..3).all(|k| eye[k].abs() <= 0.5 - labels::FAR_INSIDE + 1e-6), "{name}: frame {n} at {eye:?} is in the cube");
                    assert!((0..3).any(|k| eye[k] <= lo[k] - labels::FAR_GAP * side + 1e-6 || eye[k] >= hi[k] + labels::FAR_GAP * side - 1e-6), "{name}: frame {n} at {eye:?} is away from the box {lo:?} {hi:?}");
                }
                "flight" => {
                    // Over every roof: the height over the plane the objects stand on, in the generator's units.
                    let map = world.map().expect("a mapping");
                    let w = map.to_world(&frame.eye);
                    let height = [w[0], -w[2], w[1]][2];
                    assert_eq!(Up::Y.turn([w[0], -w[2], w[1]]).map(|c| (c * 1e6).round()), w.map(|c| (c * 1e6).round()));
                    assert!(placed[n] && (labels::FLIGHT_HEIGHTS[0] - 1e-3..=labels::FLIGHT_HEIGHTS[1] + 1e-3).contains(&height), "{name}: frame {n} flies at {height}");
                    assert!(eye[1] > hi[1] && frame.look[1] < 0.0, "{name}: frame {n} looks down from over the roofs");
                }
                _ => {}
            }
        }
        assert!(placed[0] && placed.iter().filter(|&&p| p).count() >= 9, "{name}: the placed poses");
    }
    // A city's poses from afar are not below the plane its objects stand on.
    let city = City::boxes(CityLayout::ApartFloor, 16, 7);
    let (session, _, _) = SceneSource::City(city).load(dataset::GAP);
    let floor = tetra_viewer::camera::display_of(&session.world().map().expect("a mapping").to_grid(Up::Y.turn([0.0, 0.0, 0.0])).expect("in the cube"))[1];
    let (poses, _) = labels::mix_poses(&session, &SceneSource::City(city), 400).expect("the mix");
    let far: Vec<_> = poses.iter().filter(|p| p.segment == "far").collect();
    assert!(far.len() == 60 && far.iter().all(|p| p.at[1] >= floor), "the far eyes are over the floor");
}

#[test]
fn the_scene_panel_builds_a_session_scene_with_its_concave_bodies() {
    // T3.4j: the general overlap scene of a session has concave bodies; the Scene panel's scene with as many gives the
    // model the faces of the session's record of the same seed, bit for bit, and is named as the session names it.
    let plan = session(Set::Session(4), 2);
    let (mut scenes, mut differs) = (0, 0);
    for split in plan.splits() {
        for (name, source) in plan.scenes(split) {
            let SceneSource::Clutter { bodies, concave, seed } = source else { continue };
            let (bytes, _) = plan.record(source).expect("the record");
            let record = labels::read(std::str::from_utf8(&bytes).expect("utf-8")).expect("the record reads back");
            let data = dataset::arrays(&[(name.clone(), record)]).expect("the arrays");
            let get = |file: &str| &data.files.iter().find(|(n, _)| *n == file).expect(file).1;
            let floats = |file: &str| values(&get(file).bytes, 4, |b| f32::from_le_bytes(b.try_into().unwrap()));
            let firsts = values(&get("face_triangles.npy").bytes, 8, |b| i64::from_le_bytes(b.try_into().unwrap()) as u32);
            let trained = tetra_viewer::infer::SceneFaces::new(&floats("triangles.npy"), &firsts, &floats("face_normal.npy"), &get("face_open.npy").bytes);
            let built = |concave: u32| {
                let mut worker = Worker::spawn(Fill { model: true, ..Fill::NONE });
                worker.send(Command::Gap(dataset::GAP));
                worker.send(Command::Clutter { bodies, concave, seed });
                let update = common::gather(&worker, |all| all.status.done == worker.sent && all.status.busy.is_none() && all.mesh.as_ref().is_some_and(|m| m.model.is_some()));
                (update.mesh.and_then(|m| m.model).expect("the model's faces"), update.status.source)
            };
            let (window, named) = built(concave);
            assert!(concave > 0 && trained.faces() > 0 && window == trained, "{name}: the Scene panel's faces are the session's");
            assert_eq!(named, Some((source, false)), "{name}: the scene as the session names it");
            // Without its concave bodies it is another scene of the same seed; more of them than bodies are all of them.
            differs += (built(0).0 != trained) as usize;
            assert_eq!(built(bodies + 5).1, Some((SceneSource::Clutter { bodies, concave: bodies, seed }, false)), "{name}");
            scenes += 1;
        }
    }
    assert_eq!((scenes, differs), (2, 2), "a training and a fresh scene, each another scene without its concave bodies");
}

#[test]
fn a_face_is_open_as_the_core_says_of_its_object() {
    // T3.4j (K96): `face_open` is the core's word on the object's representation; the record carries it, and a record
    // without it (version 2) gives the same from its kept triangles. No object of the city is open; in the general
    // overlap scene the bodies that cross others are shells with a gap.
    let plan = session(Set::Session(3), 2);
    let (mut open_faces, mut closed_faces) = (0, 0);
    for split in plan.splits() {
        for (name, source) in plan.scenes(split) {
            let (bytes, _) = plan.record(source).expect("the record");
            let text = std::str::from_utf8(&bytes).expect("utf-8");
            assert!(text.starts_with("tetra-labels 3\n"), "{name}");
            let record = labels::read(text).expect("the record reads back");
            let (session, _, _) = source.load(dataset::GAP);
            let world = session.world();
            assert_eq!(record.objects.len(), world.objects().len(), "{name}");
            let data = dataset::arrays(&[(name.clone(), record.clone())]).expect("the arrays");
            let get = |file: &str| &data.files.iter().find(|(n, _)| *n == file).expect(file).1.bytes;
            let (open, objects) = (get("face_open.npy"), values(get("face_object.npy"), 4, |b| i32::from_le_bytes(b.try_into().unwrap())));
            assert_eq!(open.len(), objects.len());
            for (f, &o) in objects.iter().enumerate() {
                assert_eq!(open[f] == 1, world.representation(o as u32).is_open(), "{name}: face {f} of object {o}");
            }
            for (o, object) in record.objects.iter().enumerate() {
                let core = world.representation(o as u32).is_open();
                let old = labels::ObjectRecord { open: None, ..object.clone() };
                assert_eq!((object.open, old.is_open()), (Some(core), core), "{name}: object {o} ({})", object.name);
            }
            let faces = open.iter().filter(|&&x| x == 1).count();
            if name.starts_with("city") {
                assert_eq!(faces, 0, "{name}: a city at rest has no open object");
            }
            open_faces += faces;
            closed_faces += open.len() - faces;
        }
    }
    assert!(open_faces > 0 && closed_faces > 0, "{open_faces} open and {closed_faces} closed faces");
}
