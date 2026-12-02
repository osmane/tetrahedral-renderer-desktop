//! The scene of cells of the session (T1.7a; docs/mimari/hucreli-oturum.md): a city loaded into cells by the requests
//! of the session, the cells taking turns on the threads of its pool (T1.8a), takes the steps the single world takes
//! and shows what it shows (docs/mimari/sahne-hucreleri.md "8."); the cells' meshes are those of a run on one thread
//! (K4); the requests the cells do not carry are refused and change nothing; a panic of a cell's unit comes back to the
//! caller. The core
//! thread's side is tests/worker.rs.
//!
//! The view of a scene of cells (T1.7c) is taken through the membranes; its oracle is the single world's view from the
//! same grid point (docs/mimari/sahne-hucreleri.md "6.9"), in the words of the draw data. The panels' words of the cells
//! (T1.7c2): the objects' reports are the single world's, their placements, audits and numbers each cell's own; a
//! component that goes down from the first rung does so in every cell that places it, and the step's path is the
//! single world's.
//!
//! The shells built on the pool's threads (T1.17): the meshes of the single world and of the cells on 1, 2, 4 and 10
//! threads are those of one thread.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use common::top_corner;

use tetra::visibility;
use tetra::error::MeshError;
use tetra::grid::to_display;
use tetra::scenes::{City, CityLayout, Clutter, SceneKind, clutter_scene, clutter_walk};
use tetra::sectors::{Balance, GONE, GridSplit, Ledger, Plan, carry_out, rearrange};
use tetra::world::{Pose, UpdateMode, Unmeshed, World};
use tetra_viewer::draw::{
    ColorVertex, EDGE_WORDS, Fill, KeptPieces, MARKED_WORDS, MEMBRANE_COLOR, MeshDraw, RING_COLOR, SEGMENT_WORDS, SILHOUETTE_COLOR, TRACE_COLOR,
    ViewDraw, cell_glass_color, mesh_draw, sectors_draw, sectors_draw_on, view_draw,
};
use tetra_viewer::objects::{Look, cell_list, list, placement_text, report_text, sum_text};
use tetra_viewer::motion::{cells_path, step_entries};
use tetra_viewer::oracle::oracle_draw;
use tetra_viewer::stats::{MeshStats, cells_audit_words};
use tetra_viewer::pool::SHELLS_APART;
use tetra_viewer::sectors::Sectors;
use tetra_viewer::session::{
    CELL_ENTRY, CELL_EXIT, Cells, Done, Eye, Request, Session, Up, ViewSpec, cells_eye_view, city_objects, city_requests, city_requests_in, eye_view, frame_of,
    measured_step,
};
use tetra_viewer::measure::{boxes_of, passing, passing_step, setup_requests, spread};
use tetra_viewer::motion::Gap;

/// A session that has carried out the requests.
fn session_of(requests: Vec<Request>) -> Session {
    session_on(requests, 1)
}

/// A session with `threads` threads in its pool that has carried out the requests: the cells carry out their orders on
/// them (T1.8a).
fn session_on(requests: Vec<Request>, threads: usize) -> Session {
    let mut session = Session::with_view_threads(1, threads);
    for request in requests {
        session.handle(request).unwrap();
    }
    session
}

/// Every copy of every object in the cells is the single world's representation; the joined overlaps, contacts and
/// objects out of the mesh are the single world's.
fn check(split: &Session, single: &Session, what: &str) {
    let cells = split.sectors().expect("a scene of cells");
    let (ledger, world) = (cells.ledger(), single.world());
    // Every object a cell owns (in the envelope's closure its own objects, otherwise all it holds; T1.21).
    for (c, w) in cells.worlds().iter().enumerate() {
        for (l, &o) in ledger.ids(c as u32).iter().enumerate() {
            if o != GONE && ledger.owns(c as u32, o) {
                assert!(w.representation(l as u32) == world.representation(o), "{what}: object {o} in cell {c} (local {l})");
            }
        }
    }
    assert_eq!(ledger.overlaps(), &world.overlaps()[..], "{what}: the overlaps");
    assert_eq!(ledger.contacts(), &world.contacts()[..], "{what}: the contacts");
    let out = |list: &[Unmeshed]| list.iter().map(|u| (u.object, u.error.rule)).collect::<Vec<_>>();
    assert_eq!(out(ledger.unmeshed()), out(world.unmeshed()), "{what}: the objects out of the mesh");
}

fn shift(t: [f64; 3]) -> Pose {
    Pose { q: [0.0, 0.0, 0.0, 1.0], t }
}

/// The steps of the apart city of 49 boxes loaded with y up (7 x 7 parcels of 10 on the world's x and z, the boxes on
/// y = 0, at most 25 high), each named by its travel:
/// - "turn": the middle object turns and moves a little, on the middle parcel (the measurements' step);
/// - "cross": a box goes up over the roofs, along x across the city and back, along z and back, and down;
/// - "pass": two boxes of a row go up, and the one of column 4 goes through the one of column 2 over the middle
///   column until their centres meet, and back.
fn travels(city: &City) -> Vec<(&'static str, Vec<(u32, Pose)>)> {
    let objects = city_objects(city, Up::Y);
    let centre = |o: u32| {
        let (lo, hi) = frame_of(std::slice::from_ref(&objects[o as usize]));
        [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0)
    };
    let at = |row: u32, column: u32| row * 7 + column;
    assert_eq!(at(3, 3), city.middle());
    let mut steps: Vec<(&'static str, Vec<(u32, Pose)>)> = (1..=6).map(|k| ("turn", measured_step(at(3, 3), k, Up::Y))).collect();
    let a = at(1, 1);
    steps.extend([10.0, 30.0].map(|y| ("cross", vec![(a, shift([0.0, y, 0.0]))])));
    steps.extend((1..=14).chain((0..14).rev()).step_by(2).map(|k| ("cross", vec![(a, shift([3.0 * k as f64, 30.0, 0.0]))])));
    steps.extend((1..=14).chain((0..14).rev()).step_by(2).map(|k| ("cross", vec![(a, shift([0.0, 30.0, -3.0 * k as f64]))])));
    steps.extend([10.0, 0.0].map(|y| ("cross", vec![(a, shift([0.0, y, 0.0]))])));
    let (b, c) = (at(5, 2), at(5, 4));
    let (cb, cc) = (centre(b), centre(c));
    let pass = |k: f64, y: f64| vec![(b, shift([0.0, y, 0.0])), (c, shift([(cb[0] - cc[0]) * k / 10.0, y + y / 30.0, (cb[2] - cc[2]) * k / 10.0]))];
    steps.extend([pass(0.0, 15.0), pass(0.0, 30.0)].map(|p| ("pass", p)));
    steps.extend((1..=10).chain((0..10).rev()).map(|k| ("pass", pass(k as f64, 30.0))));
    steps.extend([pass(0.0, 15.0), pass(0.0, 0.0)].map(|p| ("pass", p)));
    steps
}

#[test]
fn a_city_in_cells_shows_what_the_single_world_shows() {
    // The City panel's load with y up into 2 x 2 and 3 x 2 cells, against the single world of the same city and steps.
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let steps = travels(&city);
    for cells in [Cells([2, 2]), Cells([3, 2])] {
        let what = format!("{} cells", cells.name());
        // Three threads for four and six cells: the cells take turns on them (T1.8a).
        let mut split = session_on(city_requests_in(&city, Up::Y, cells), 3);
        let mut single = session_of(city_requests(&city, Up::Y));
        assert_eq!(split.sectors().map(|s| s.cells()), Some(cells.count()));
        assert!(split.world().objects().is_empty(), "the world of the session stays empty");
        assert_eq!(Some(split.sectors().unwrap().ledger().map()), single.world().map(), "{what}: the cells map the box the single world maps");
        check(&split, &single, &format!("{what}, loaded"));
        let (mut moved, mut events) = ([0; 3], 0);
        for (k, (travel, poses)) in steps.iter().enumerate() {
            let at = format!("{what}, step {} ({travel})", k + 1);
            let ours = split.handle(Request::SetPoses(poses.clone()));
            assert_eq!(ours, single.handle(Request::SetPoses(poses.clone())), "{at}");
            let carried = split.sectors().unwrap().carried();
            assert_eq!(carried.events, single.world().report().unwrap().events, "{at}: the events");
            assert!(carried.paths.iter().flatten().all(|&p| p == "local"), "{at}: every change of a cell is local: {:?}", carried.paths);
            check(&split, &single, &at);
            for (total, x) in moved.iter_mut().zip([carried.entered, carried.left, carried.again]) {
                *total += x;
            }
            events += carried.events.len();
        }
        assert!(moved[0] > 0 && moved[1] > 0, "{what}: boxes enter and leave cells: {moved:?}");
        assert!(events >= 2, "{what}: the boxes going through each other start and end an overlap");

        // The cells' meshes are those of the same plans carried out one after another on this thread (K4).
        let here = digests_here(&city, cells, Balance::STEPS, &steps);
        assert_eq!(split.sectors().unwrap().digests(), here, "{what}: the digests of the pool's threads and of this thread");
        println!("{what}: {} steps, {events} events; entered {}, left {}, again {}", steps.len(), moved[0], moved[1], moved[2]);
    }
}

/// The digests of the cells of the city with the steps' plans carried out one after another on this thread, the cells
/// a change of the split builds (T1.8b) among them.
fn digests_here(city: &City, cells: Cells, balance: Balance, steps: &[(&str, Vec<(u32, Pose)>)]) -> Vec<u64> {
    let objects = city_objects(city, Up::Y);
    let frame = frame_of(&objects);
    let mut ledger = Ledger::new(frame, &cells.split(frame, Up::Y), CELL_ENTRY, CELL_EXIT).unwrap();
    ledger.set_balance(balance);
    let mut worlds: Vec<World> = (0..ledger.cells()).map(|_| World::new(city.seed)).collect();
    let mut carry = |ledger: &mut Ledger, plan: Plan| {
        let mut reports: Vec<_> = worlds.iter_mut().zip(plan.orders).map(|(w, orders)| carry_out(w, orders)).collect();
        let mut built = Vec::new();
        for orders in plan.build {
            let mut world = World::new(city.seed);
            reports.push(carry_out(&mut world, orders));
            built.push(world);
        }
        ledger.join(reports).unwrap();
        if !plan.sources.is_empty() {
            worlds = rearrange(std::mem::take(&mut worlds), built, &plan.sources);
        }
    };
    let (_, plan) = ledger.add_objects(objects);
    carry(&mut ledger, plan);
    for (_, poses) in steps {
        let plan = ledger.set_poses(poses).unwrap();
        carry(&mut ledger, plan);
    }
    worlds.iter().map(|w| w.mesh().digest()).collect()
}

#[test]
fn a_city_in_cells_splits_and_merges_on_the_pool() {
    // T1.8b (docs/mimari/hucre-zamanlama.md "3."): the apart city of 49 boxes in 2 x 2 cells with a balance of small
    // counts, on a pool of three threads. The nine boxes of the first cell rise and turn together: their poses split
    // it; a box goes over the roofs through the new membranes; then only a far box turns and the cells merge back.
    // After every step the cells show what the single world shows; the result line tells the change; the cells'
    // meshes are those of the same plans on this thread.
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let balance = Balance { split: 4, merge: 1, quiet: 4, most: 32 };
    let mut requests = city_requests_in(&city, Up::Y, Cells([2, 2]));
    if let Request::NewSectors { balance: b, .. } = &mut requests[0] {
        *b = balance;
    }
    let mut split = session_on(requests, 3);
    let mut single = session_of(city_requests(&city, Up::Y));
    let at = |row: u32, column: u32| row * 7 + column;
    let crowd: Vec<u32> = (0..3).flat_map(|r| (0..3).map(move |c| at(r, c))).collect();
    let crowded = |k: u32| crowd.iter().map(|&o| (o, Pose { q: [0.0, (k + o) as f64 % 7.0 / 300.0, 0.0, 1.0], t: [0.0, 0.5 + 0.2 * ((k + o) % 5) as f64, 0.0] })).collect::<Vec<_>>();
    let mut steps: Vec<(&str, Vec<(u32, Pose)>)> = (0..3).map(|k| ("crowd", crowded(k))).collect();
    let a = at(4, 1);
    let over: Vec<[f64; 3]> = [[0.0, 30.0, 0.0]].into_iter().chain((1..=8).chain((0..8).rev()).map(|k| [4.0 * k as f64, 30.0, -3.0 * k as f64])).chain([[0.0, 0.0, 0.0]]).collect();
    for (k, t) in over.into_iter().enumerate() {
        let mut poses = crowded(3 + k as u32);
        poses.push((a, shift(t)));
        poses.sort_by_key(|p| p.0);
        steps.push(("cross", poses));
    }
    steps.push(("quiet", crowd.iter().map(|&o| (o, Pose::REST)).collect()));
    steps.extend((1..=12).map(|k| ("quiet", vec![(at(6, 6), Pose { q: [0.0, (k % 2) as f64 / 200.0, 0.0, 1.0], t: [0.0; 3] })])));
    let mut counts = Vec::new();
    let mut lines = 0;
    let mut kept = KeptPieces::default();
    for (k, (travel, poses)) in steps.iter().enumerate() {
        let what = format!("step {} ({travel})", k + 1);
        assert_eq!(split.handle(Request::SetPoses(poses.clone())), single.handle(Request::SetPoses(poses.clone())), "{what}");
        let cells = split.sectors().unwrap();
        assert_eq!(cells.carried().events, single.world().report().unwrap().events, "{what}: the events");
        check(&split, &single, &what);
        assert_eq!(cells.worlds().len(), cells.ledger().cells());
        // The "Hücreler" layer follows the split (T1.12).
        check_glass(&sectors_draw(cells, Fill::NONE), cells.ledger().grid_split(), &what);
        // A change of the split fills every cell again (T1.15c).
        let filled = check_kept(&split, &mut kept, Fill::ALL, &what);
        assert!(cells.carried().split.is_none() || filled == cells.cells(), "{what}: the split changed, {filled} cells filled");
        lines += cells.carried().split.is_some() as usize;
        counts.push(cells.cells());
    }
    assert!(counts[0] > 4 && *counts.last().unwrap() == 4, "the crowd splits its cell, the quiet cells merge: {counts:?}");
    assert_eq!(lines as u32, split.sectors().unwrap().ledger().changes());
    assert_eq!(split.sectors().unwrap().digests(), digests_here(&city, Cells([2, 2]), balance, &steps), "the digests of the pool's threads and of this thread");
    println!("cells by step {counts:?}");
}

#[test]
fn a_scene_of_cells_refuses_what_it_does_not_carry() {
    let city = City::boxes(CityLayout::Apart, 9, 1);
    let mut session = session_of(city_requests_in(&city, Up::Y, Cells([2, 1])));
    let digests = session.sectors().unwrap().digests();
    let spec = ViewSpec { eye: visibility::Eye::Vertex(0), look: [1.0; 3], up: [0.0, 1.0, 0.0], angle: 1.0, aspect: 1.0 };
    let refused = [
        Request::RemoveObject(0),
        Request::SetSolid { objects: vec![0], solid: true },
        Request::SetGap { level: Some(1), width: None },
        Request::SetGap { level: Some(0), width: None },
        Request::PointScene { kind: SceneKind::Random, size: 10, extra: 0 },
        Request::Build(None),
        Request::Advance(1),
        Request::Flips(3),
        Request::SetFrame { lo: [0.0; 3], hi: [1.0; 3] },
        Request::PanicInCell(2),
    ];
    for request in refused {
        let what = request.brief();
        assert!(session.handle(request).is_err_and(|e| e.rule == "hucre-kapsam"), "{what}");
    }
    // A view is taken through the membranes (T1.7c), from a vertex the cells' numbering names; it changes no mesh.
    assert!(matches!(session.handle(Request::View(spec)), Ok(Done::CellsView(_))));
    let past = session.sectors().unwrap().vertices() as u32;
    assert!(session.handle(Request::View(ViewSpec { eye: visibility::Eye::Vertex(past), ..spec })).is_err_and(|e| e.rule == "kose-yok"));
    assert!(session.cells_viewed().is_none(), "a refused view leaves none");
    assert!(session.view_until(spec, tetra::visibility::ViewPhase::Flood).is_err_and(|e| e.rule == "hucre-kapsam"), "a view through the membranes is whole");
    assert_eq!(session.sectors().unwrap().digests(), digests, "a refused request changes nothing");
    assert_eq!(session.handle(Request::SetGap { level: None, width: None }), Ok(Done::Gap), "the gap mode stays off");

    // The update mode goes to every cell; a step the ledger rejects is the single world's rejection.
    let mut single = session_of(city_requests(&city, Up::Y));
    for s in [&mut session, &mut single] {
        s.handle(Request::SetMode(UpdateMode::Rebuild)).unwrap();
        assert_eq!(s.handle(Request::SetPoses(measured_step(4, 1, Up::Y))), Ok(Done::Step(1)));
        s.handle(Request::SetMode(UpdateMode::Local)).unwrap();
    }
    assert!(session.sectors().unwrap().carried().paths.iter().flatten().all(|&p| p == "rebuild"));
    for poses in [vec![(9, Pose::REST)], vec![(0, shift([-500.0, 0.0, 0.0]))]] {
        let ours: MeshError = session.handle(Request::SetPoses(poses.clone())).unwrap_err();
        assert_eq!(ours, single.handle(Request::SetPoses(poses)).unwrap_err());
    }
    assert_eq!(session.sectors().unwrap().ledger().steps(), 1);

    // An object added to the cells takes the next id.
    // A box 1 high over the roofs (at most 25 high).
    let mut added = city_objects(&city, Up::Y).remove(0);
    let high = added.positions.iter().map(|p| p[1]).fold(0.0, f64::max);
    added.name = "added".into();
    added.positions.iter_mut().for_each(|p| p[1] = 26.0 + p[1] / high);
    assert_eq!(session.handle(Request::AddObject(added)), Ok(Done::Object(9)));
    assert_eq!(session.sectors().unwrap().ledger().objects().len(), 10);

    // Clearing the objects ends the scene of cells, and so does a new world.
    assert_eq!(session.handle(Request::ClearObjects), Ok(Done::Cleared));
    assert!(session.sectors().is_none() && session.world().objects().is_empty());
    assert!(session.handle(Request::PanicInCell(0)).is_err_and(|e| e.rule == "hucre-kapsam"), "a single world has no cells");
    for request in city_requests_in(&city, Up::Y, Cells([3, 2])) {
        session.handle(request).unwrap();
    }
    assert_eq!(session.sectors().map(|s| s.cells()), Some(6));
    session.handle(Request::NewWorld { seed: 5 }).unwrap();
    assert!(session.sectors().is_none() && session.world().seed() == 5);
}

#[test]
fn a_panic_on_a_cells_thread_comes_back_to_the_caller() {
    // The test build unwinds: the unit panics on a worker of the pool, and the caller raises it again once the round is
    // over (K12; a release build ends the process at the first panic). With one thread it panics on the caller's.
    let city = City::boxes(CityLayout::Apart, 4, 1);
    for threads in [3, 1] {
        let mut session = session_on(city_requests_in(&city, Up::Y, Cells([2, 1])), threads);
        let caught = catch_unwind(AssertUnwindSafe(|| session.handle(Request::PanicInCell(1))));
        let message = caught.expect_err("the caller panics").downcast_ref::<String>().cloned().unwrap_or_default();
        assert_eq!(message, "the panic asked for in cell 1", "{threads} threads");
    }
}

/// The draw data of a scene of cells against its oracles (T1.7b; docs/mimari/hucreli-oturum.md "6."). The surfaces are
/// the single world's word for word. The mesh's arrays are each cell's own (`mesh_draw` of its world, which
/// tests/draw.rs holds to the core's packets), one cell after another, its vertices moved by the cells before it:
/// every position and vertex flag; the edges of the tets whose centroid its sub-box holds; the marked faces and
/// segments of the objects it is home to, objects by global ids. Returns the tets whose edges are drawn, the marked
/// faces and the curve subsegments.
fn check_draw(split: &Session, single: &Session, what: &str) -> [usize; 3] {
    let cells = split.sectors().expect("a scene of cells");
    let ledger = cells.ledger();
    let grid = ledger.grid_split();
    let ours = sectors_draw(cells, Fill::ALL);
    let theirs = mesh_draw(single.world(), Fill::ALL);
    assert_eq!(ours.surface, theirs.surface, "{what}: the surfaces");
    let ranges = |d: &MeshDraw| [d.surface_positions.clone(), d.triangles.clone(), d.surface_segments.clone(), d.unmeshed.clone(), d.creases.clone()];
    assert_eq!(ranges(&ours), ranges(&theirs), "{what}: the surfaces' arrays");
    let mut want: [Vec<u32>; 5] = Default::default();
    let (mut v, mut drawn) = (0u32, 0);
    for (c, w) in cells.worlds().iter().enumerate() {
        let (m, own) = (w.mesh(), mesh_draw(w, Fill::ALL));
        let words = |r: &std::ops::Range<usize>| &own.mesh[r.clone()];
        let global = |l: u32| ledger.ids(c as u32)[l as usize];
        let homed = |l: u32| ledger.home(global(l)) == Some(c as u32);
        let [positions, edges, marked, segments, flags] = &mut want;
        positions.extend(words(&own.positions));
        flags.extend(words(&own.flags));
        let mut keys = BTreeSet::new();
        for t in m.active_tets().filter(|&t| grid.cell_of_tet(m, t) == c as u32) {
            let r = m.tet(t).vertices();
            for i in 0..4 {
                for j in i + 1..4 {
                    keys.insert((r[i].min(r[j]), r[i].max(r[j])));
                }
            }
            drawn += 1;
        }
        for r in words(&own.edges).as_chunks::<EDGE_WORDS>().0.iter() {
            if keys.contains(&(r[0], r[1])) {
                edges.extend([r[0] + v, r[1] + v, r[2]]);
            }
        }
        for r in words(&own.marked).as_chunks::<MARKED_WORDS>().0.iter() {
            if homed(r[4]) {
                marked.extend([r[0] + v, r[1] + v, r[2] + v, r[3], global(r[4])]);
            }
        }
        // The segments are those of the mesh, in its order: an object's when the first wing's object is home here.
        for (r, s) in words(&own.segments).as_chunks::<SEGMENT_WORDS>().0.iter().zip(m.segments.values()) {
            if homed(m.facets[s.wings[0] as usize].object()) {
                segments.extend([r[0] + v, r[1] + v, r[2]]);
            }
        }
        v += m.positions.len() as u32;
    }
    let got = [&ours.positions, &ours.edges, &ours.marked, &ours.segments, &ours.flags].map(|r| &ours.mesh[r.clone()]);
    let names = ["positions", "edges", "marked faces", "segments", "vertex flags"];
    for ((got, want), name) in got.iter().zip(&want).zip(names) {
        assert!(*got == &want[..], "{what}: the {name}");
    }
    assert_eq!((ours.tet_count, ours.mesh_version), (cells.tets(), cells.version()), "{what}");
    // Every object's marked faces once, from its home: the objects the single world draws marked faces of.
    let objects = |d: &MeshDraw| d.mesh[d.marked.clone()].as_chunks::<MARKED_WORDS>().0.iter().map(|r| r[4]).collect::<BTreeSet<u32>>();
    assert_eq!(objects(&ours), objects(&theirs), "{what}: the objects with marked faces");
    [drawn, ours.marked.len() / MARKED_WORDS, ours.curves]
}

/// The draw data filled on the session's pool with the pieces kept from the fills before (T1.15b, T1.15c) is word for
/// word the one filled on this thread with nothing kept: the words do not depend on the threads or on what was kept
/// (K4). Returns the cells filled again.
fn check_kept(split: &Session, kept: &mut KeptPieces, fill: Fill, what: &str) -> usize {
    let cells = split.sectors().expect("a scene of cells");
    let ours = sectors_draw_on(cells, fill, Some(split.view_threads().pool()), kept);
    assert!(ours == sectors_draw(cells, fill), "{what}: the draw data with the kept pieces, {} threads", split.view_threads().threads());
    kept.filled
}

#[test]
fn a_city_in_cells_carries_the_envelope() {
    // T1.14 (docs/mimari/zarf-hizi.md "6."): the sunk city of 49 boxes (y up) with the envelope at w = 0.1 in 2 x 2
    // and 3 x 2 cells, the gap given before the objects as the measurements give it; the single world takes the same
    // requests. After the load, after steps of passing boxes, after an own width and a new width of the envelope, the
    // cells draw what the single world draws (the shells are drawn from their homes) and have its objects with a gap.
    // A level of the gap is refused and changes nothing; the gap mode off is carried (a small city).
    let city = City::boxes(CityLayout::Sunk, 49, 1);
    let objects = city_objects(&city, Up::Y);
    let names: Vec<String> = objects.iter().map(|o| o.name.clone()).collect();
    let boxes = passing(&city, &names, &spread(&boxes_of(names.iter().map(String::as_str)), 6));
    let envelope = Gap::Envelope(0.1);
    for cells in [Cells([2, 2]), Cells([3, 2])] {
        let what = format!("{} cells", cells.name());
        let mut split = session_on(setup_requests(&city, Up::Y, cells, envelope), 4);
        let mut single = session_of(setup_requests(&city, Up::Y, Cells::SINGLE, envelope));
        let mut kept = KeptPieces::default();
        let mut same = |split: &Session, single: &Session, at: &str| {
            assert_eq!(split.sectors().unwrap().ledger().gapped(), &single.world().gapped()[..], "{what}, {at}: the objects with a gap");
            check_draw(split, single, &format!("{what}, {at}"));
            check_kept(split, &mut kept, Fill::ALL, &format!("{what}, {at}"));
        };
        same(&split, &single, "loaded");
        assert_eq!(single.world().gapped().len(), 49, "every box crosses the floor");
        let changes = [
            Request::SetPoses(passing_step(&boxes, 3, Up::Y)),
            Request::SetGapWidth { object: boxes[1].0, width: Some(0.05) },
            Request::SetPoses(passing_step(&boxes, 5, Up::Y)),
            Request::SetGap { level: Some(0), width: Some(0.3) },
            Request::SetPoses(passing_step(&boxes, 6, Up::Y)),
        ];
        for (k, request) in changes.into_iter().enumerate() {
            let at = format!("change {k}: {}", request.brief());
            split.handle(request.clone()).unwrap();
            single.handle(request).unwrap();
            same(&split, &single, &at);
        }
        let digests = split.sectors().unwrap().digests();
        assert!(split.handle(Request::SetGap { level: Some(2), width: None }).is_err_and(|e| e.rule == "hucre-kapsam"), "{what}: a level of the gap");
        assert_eq!(split.sectors().unwrap().digests(), digests, "{what}: a refused gap changes nothing");
    }
    let small = City::boxes(CityLayout::Sunk, 9, 1);
    let mut split = session_of(setup_requests(&small, Up::Y, Cells([2, 1]), envelope));
    let mut single = session_of(setup_requests(&small, Up::Y, Cells::SINGLE, envelope));
    for s in [&mut split, &mut single] {
        s.handle(Request::SetGap { level: None, width: None }).unwrap();
    }
    assert!(split.sectors().unwrap().ledger().gapped().is_empty() && !split.sectors().unwrap().ledger().overlaps().is_empty(), "the gap mode is off");
    check(&split, &single, "the gap mode off");
    check_draw(&split, &single, "the gap mode off");
}

#[test]
fn a_city_in_cells_draws_what_the_single_world_draws() {
    // T1.7b: the 49 box city in 2 x 2 and 3 x 2 cells, loaded and every seventh step of the travels (a box over the
    // membranes, two boxes through each other).
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let steps = travels(&city);
    for cells in [Cells([2, 2]), Cells([3, 2])] {
        let what = format!("{} cells", cells.name());
        let mut split = session_on(city_requests_in(&city, Up::Y, cells), 3);
        let mut single = session_of(city_requests(&city, Up::Y));
        let mut most = [0; 3];
        // T1.15c: the cells filled again at each step, the arrays asked for changing at step 10 and back at 11.
        let (mut kept, mut filled) = (KeptPieces::default(), Vec::new());
        for k in 0..=steps.len() {
            if k > 0 {
                let poses = &steps[k - 1].1;
                split.handle(Request::SetPoses(poses.clone())).unwrap();
                single.handle(Request::SetPoses(poses.clone())).unwrap();
            }
            if k % 7 == 0 || k == steps.len() {
                let sizes = check_draw(&split, &single, &format!("{what}, step {k}"));
                most = [0, 1, 2].map(|i| most[i].max(sizes[i]));
            }
            let fill = if k == 10 { Fill { edges: true, surfaces: true, ..Fill::NONE } } else { Fill::ALL };
            filled.push(check_kept(&split, &mut kept, fill, &format!("{what}, step {k}")));
        }
        let n = split.sectors().unwrap().cells();
        assert!(filled[0] == n && filled[10] == n && filled[11] == n, "{what}: every cell is filled at first and when the layers change: {filled:?}");
        assert!(filled.iter().any(|&f| f < n), "{what}: a cell without orders is not filled again: {filled:?}");
        println!("{what}: the cells filled again by step {filled:?}");
        let tets: usize = split.sectors().unwrap().worlds().iter().map(|w| w.mesh().tet_count()).sum();
        println!("{what}: the edges of at most {} of {tets} tets drawn, {} marked faces, {} curve subsegments", most[0], most[1], most[2]);
        assert!(most[2] > 0, "{what}: the boxes going through each other draw intersection curves");
    }
}

#[test]
fn the_general_overlap_scene_in_cells_draws_what_the_single_world_draws() {
    // T1.15 (docs/mimari/zarf-hizi.md "6."): the general overlap scene's small size (24 small and 2 large bodies) with
    // the envelope at w = 0.1 in 2 x 2 cells, the gap given before the objects; 3 bodies walk 6 steps. After the load
    // and every step the cells draw what the single world draws, and the kept pieces on the pool give the same words.
    let clutter = Clutter { bodies: 24, large: 2, neighbours: 1.0, seed: 1 };
    let objects = clutter_scene(&clutter);
    let frame = frame_of(&objects);
    let gap = Request::SetGap { level: Some(0), width: Some(0.1) };
    let cells = Request::NewSectors { seed: 1, frame, split: Cells([2, 2]).split(frame, Up::Y), entry: CELL_ENTRY, exit: CELL_EXIT, balance: Balance::STEPS };
    let mut split = session_on(vec![cells, gap.clone(), Request::AddObjects(objects.clone())], 4);
    let mut single = session_of(vec![Request::NewWorld { seed: 1 }, gap, Request::AddObjects(objects)]);
    let mut kept = KeptPieces::default();
    let steps = clutter_walk(&clutter, 3, 6);
    for k in 0..=steps.len() {
        let what = format!("the general scene, step {k}");
        if k > 0 {
            split.handle(Request::SetPoses(steps[k - 1].clone())).unwrap();
            single.handle(Request::SetPoses(steps[k - 1].clone())).unwrap();
        }
        check(&split, &single, &what);
        check_draw(&split, &single, &what);
        check_kept(&split, &mut kept, Fill::ALL, &what);
    }
    assert!(!single.world().gapped().is_empty(), "bodies with a gap");
}

/// The "Hücreler" layer's draw data (T1.12; docs/mimari/hucreli-oturum.md "10."): every cell's sub-box once as glass in
/// its own colour, 36 vertices a cell in the order of the cells, at the display corners of the core's sub-box; the
/// membranes' outlines are the edges of the sub-boxes that are not edges of the cube, each once, every one on a
/// membrane. Returns the lines.
fn check_glass(draw: &MeshDraw, grid: &GridSplit, what: &str) -> usize {
    assert_eq!(draw.glass.len(), 36 * grid.cells(), "{what}: the glass");
    let mut colors = BTreeSet::new();
    for (c, faces) in draw.glass.chunks(36).enumerate() {
        let (lo, hi) = grid.sub_box(c as u32);
        let (lo, hi) = (to_display(&lo), to_display(&hi));
        assert!(faces.iter().all(|v| v.color == cell_glass_color(c as u32)), "{what}: the colour of cell {c}");
        assert!(faces.iter().all(|v| (0..3).all(|k| v.position[k] == lo[k] || v.position[k] == hi[k])), "{what}: cell {c} off its sub-box");
        let corners: BTreeSet<[u32; 3]> = faces.iter().map(|v| v.position.map(f32::to_bits)).collect();
        assert_eq!(corners.len(), 8, "{what}: the corners of cell {c}");
        // Each face once: the six planes, each with its two triangles, turning counter-clockwise seen from outside (the
        // glass draws the faces that face the camera).
        let mut planes = BTreeMap::new();
        let centre: [f64; 3] = [0, 1, 2].map(|k| (lo[k] as f64 + hi[k] as f64) / 2.0);
        for triangle in faces.chunks(3) {
            let k = (0..3).find(|&k| triangle.iter().all(|v| v.position[k] == triangle[0].position[k])).expect("a face on a plane of an axis");
            *planes.entry((k, triangle[0].position[k].to_bits())).or_insert(0) += 1;
            let p = [0, 1, 2].map(|i| triangle[i].position.map(f64::from));
            let (a, b) = ([0, 1, 2].map(|j| p[1][j] - p[0][j]), [0, 1, 2].map(|j| p[2][j] - p[0][j]));
            let normal = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
            assert!((0..3).map(|j| normal[j] * (p[0][j] - centre[j])).sum::<f64>() > 0.0, "{what}: a face of cell {c} turns inwards");
        }
        assert!(planes.len() == 6 && planes.values().all(|&n| n == 2), "{what}: the faces of cell {c}: {planes:?}");
        colors.insert(cell_glass_color(c as u32));
    }
    assert_eq!(colors.len(), grid.cells(), "{what}: a colour a cell");
    // The grid's segments, but the cube's edges: n_k segments along axis k on each of (n_k+1 + 1)(n_k+2 + 1) lines, 4
    // of the lines on the cube's edges.
    let n = [0, 1, 2].map(|k| grid.membranes()[k].len() + 1);
    let want: usize = (0..3).map(|k| n[k] * ((n[(k + 1) % 3] + 1) * (n[(k + 2) % 3] + 1) - 4)).sum();
    let lines: BTreeSet<[[u32; 3]; 2]> = draw.membranes.chunks(2).map(|l| [l[0].position.map(f32::to_bits), l[1].position.map(f32::to_bits)]).collect();
    assert_eq!((draw.membranes.len(), lines.len()), (2 * want, want), "{what}: the membranes' lines, each once");
    let planes: Vec<BTreeSet<u32>> = (0..3).map(|k| grid.membranes()[k].iter().map(|&m| to_display(&[m; 3])[0].to_bits()).collect()).collect();
    for l in draw.membranes.chunks(2) {
        assert!(l.iter().all(|v| v.color == MEMBRANE_COLOR), "{what}: the colour of a membrane");
        let on = (0..3).any(|k| l[0].position[k] == l[1].position[k] && planes[k].contains(&l[0].position[k].to_bits()));
        assert!(on, "{what}: a line off the membranes: {l:?}");
    }
    want
}

#[test]
fn a_city_in_cells_draws_its_cells_as_glass() {
    // T1.12: the 49 box city in 2 x 2 and 3 x 2 cells, loaded and after the travels; the single world has no glass.
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let single = session_of(city_requests(&city, Up::Y));
    let theirs = mesh_draw(single.world(), Fill::NONE);
    assert!(theirs.glass.is_empty() && theirs.membranes.is_empty(), "a single world has no cells");
    for cells in [Cells([2, 2]), Cells([3, 2])] {
        let what = format!("{} cells", cells.name());
        let mut split = session_of(city_requests_in(&city, Up::Y, cells));
        let glass = |split: &Session, what: &str| {
            let sectors = split.sectors().unwrap();
            // Whatever the layers: the glass of no arrays is that of them all.
            let (none, all) = (sectors_draw(sectors, Fill::NONE), sectors_draw(sectors, Fill::ALL));
            assert!(none.glass.iter().zip(&all.glass).all(|(a, b)| a.position == b.position && a.color == b.color), "{what}");
            check_glass(&none, sectors.ledger().grid_split(), what)
        };
        let lines = glass(&split, &format!("{what}, loaded"));
        for (_, poses) in travels(&city) {
            split.handle(Request::SetPoses(poses)).unwrap();
        }
        assert_eq!(glass(&split, &format!("{what}, after the travels")), lines);
        println!("{what}: {lines} membrane lines");
    }
}

/// The pairs of a draw data's lines of one colour, each with its ends as f32 bits, sorted: the outlines of the visible
/// parts, the traces or the silhouettes.
fn lines_of(draw: &ViewDraw, color: [u8; 4]) -> Vec<[[u32; 3]; 2]> {
    let bits = |v: &ColorVertex| v.position.map(f32::to_bits);
    let mut lines: Vec<[[u32; 3]; 2]> = draw.lines.as_chunks::<2>().0.iter().filter(|[a, _]| a.color == color).map(|[a, b]| [bits(a), bits(b)]).collect();
    lines.sort_unstable();
    lines
}

/// The area of the triangles of each colour (in display units): a visible cell has its facet's colour, an oracle's
/// triangle its facet's id.
fn areas(triangles: &[ColorVertex]) -> BTreeMap<[u8; 4], f64> {
    let mut areas = BTreeMap::new();
    for [a, b, c] in triangles.as_chunks::<3>().0 {
        let (u, v) = ([0, 1, 2].map(|k| (b.position[k] - a.position[k]) as f64), [0, 1, 2].map(|k| (c.position[k] - a.position[k]) as f64));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        *areas.entry(a.color).or_insert(0.0) += 0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    }
    areas
}

/// Two maps of areas by colour against each other: the same colours, the same areas.
fn same_areas(ours: &BTreeMap<[u8; 4], f64>, theirs: &BTreeMap<[u8; 4], f64>, what: &str) {
    assert_eq!(ours.keys().collect::<Vec<_>>(), theirs.keys().collect::<Vec<_>>(), "{what}: the colours");
    for (color, a) in ours {
        let b = theirs[color];
        assert!((a - b).abs() <= 1e-9 + 1e-5 * b, "{what}: colour {color:?}: area {a} against {b}");
    }
}

/// The grid point of the vertex the cells' numbering names.
fn cells_position(cells: &Sectors, n: u32) -> [i64; 3] {
    let (c, v) = cells.vertex(n).expect("a vertex of the cells");
    *cells.worlds()[c].mesh().position(v)
}

/// The view through the membranes against the single world's from the same grid point (T1.7c): the eye and the
/// camera, the frustum, the outlines of the visible parts (every ring edge, f32 bits; K20 renames no position), the
/// visible cells' area by colour (a facet's cells may be cut otherwise: its arrangement starts from its triangles in its
/// home's mesh, docs/mimari/sahne-hucreleri.md "6.7"), the counts of the parts, the traces. The silhouettes are the flood's: the cells' flood has more candidates, and their
/// silhouettes (docs/mimari/sahne-hucreleri.md "6.4", the leak). The GPU oracle's draw data: the surfaces word for word, the visible cells' area by facet id.
/// Returns the sizes of the two views: candidates, silhouettes, traces of the cells' view and of the single world's.
fn check_view(split: &mut Session, single: &mut Session, specs: (ViewSpec, ViewSpec), what: &str) -> [u32; 6] {
    let (ours, theirs) = specs;
    assert_eq!(cells_position(split.sectors().unwrap(), ours.eye.vertex().unwrap()), *single.world().mesh().position(theirs.eye.vertex().unwrap()), "{what}: the eye");
    let Ok(Done::CellsView(a)) = split.handle(Request::View(ours)) else { panic!("{what}: a view through the membranes") };
    let Ok(Done::View(b)) = single.handle(Request::View(theirs)) else { panic!("{what}: the single world's view") };
    let (x, y) = (view_draw(split).expect("the cells' view"), view_draw(single).expect("the single world's view"));
    assert_eq!(x.camera, y.camera, "{what}: the camera");
    let words = |v: &[ColorVertex]| bytemuck::cast_slice::<ColorVertex, u8>(v).to_vec();
    assert_eq!(words(&x.frustum), words(&y.frustum), "{what}: the frustum");
    assert_eq!(lines_of(&x, RING_COLOR), lines_of(&y, RING_COLOR), "{what}: the outlines of the visible parts");
    assert_eq!((x.counts.parts, x.counts.inner, x.counts.rings), (y.counts.parts, y.counts.inner, y.counts.rings), "{what}: the parts");
    assert_eq!(a.visible_facets, b.visible_facets, "{what}");
    same_areas(&areas(&x.cells), &areas(&y.cells), &format!("{what}: the visible cells"));
    // A trace's points are seen past its silhouette: its facet is a candidate of both views, and so is its silhouette.
    assert_eq!(lines_of(&x, TRACE_COLOR), lines_of(&y, TRACE_COLOR), "{what}: the traces");
    assert_eq!(lines_of(&x, SILHOUETTE_COLOR).len(), a.flood.silhouettes as usize, "{what}: a line for every silhouette");
    let (p, q) = (oracle_draw(split).expect("the cells' oracle"), oracle_draw(single).expect("the single world's oracle"));
    assert_eq!(words(&p.surfaces), words(&q.surfaces), "{what}: the oracle's surfaces");
    assert_eq!(p.camera, q.camera, "{what}: the oracle's camera");
    same_areas(&areas(&p.cells), &areas(&q.cells), &format!("{what}: the oracle's cells"));
    [a.flood.candidates, a.flood.silhouettes, lines_of(&x, TRACE_COLOR).len() as u32, b.flood.candidates, b.flood.silhouettes, lines_of(&y, TRACE_COLOR).len() as u32]
}

#[test]
fn a_city_in_cells_sees_what_the_single_world_sees() {
    // T1.7c: the 49 box city in 2 x 2 and 3 x 2 cells, seen from the measurement's four eyes once loaded, and from the
    // top corner of a box carried over the roofs and across the membranes; on 1 and 3 view threads (K4).
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let steps = travels(&city);
    let carried = 8;
    for cells in [Cells([2, 2]), Cells([3, 2])] {
        let what = format!("{} cells", cells.name());
        let mut split = session_of(city_requests_in(&city, Up::Y, cells));
        let mut single = session_of(city_requests(&city, Up::Y));
        let mut sizes = Vec::new();
        for eye in Eye::ALL {
            let ours = cells_eye_view(split.sectors().unwrap(), &city, eye, Up::Y).expect("the eye in the cells");
            let theirs = eye_view(single.world(), &city, eye, Up::Y).expect("the eye in the single world");
            sizes.push(check_view(&mut split, &mut single, (ours, theirs), &format!("{what}, {}", eye.name())));
        }
        // On three view threads the cells give the same view (K4).
        let mut threads = Session::with_view_threads(1, 3);
        for request in city_requests_in(&city, Up::Y, cells) {
            threads.handle(request).unwrap();
        }
        let spec = cells_eye_view(threads.sectors().unwrap(), &city, Eye::Roof, Up::Y).unwrap();
        split.handle(Request::View(spec)).unwrap();
        threads.handle(Request::View(spec)).unwrap();
        let words = |s: &Session| {
            let d = view_draw(s).unwrap();
            [&d.cells, &d.lines, &d.frustum].map(|v| bytemuck::cast_slice::<ColorVertex, u8>(v).to_vec())
        };
        assert!(words(&split) == words(&threads), "{what}: the view on 1 and 3 view threads");
        // The box of row 1, column 1 over the roofs and across the city: seen from its top corner, looking at the
        // centre of the cube along the roofs.
        for (k, (travel, poses)) in steps.iter().enumerate().take(24) {
            split.handle(Request::SetPoses(poses.clone())).unwrap();
            single.handle(Request::SetPoses(poses.clone())).unwrap();
            if k % 6 == 5 {
                let (ours, theirs) = top_corner(&split, &single, carried);
                let spec = |eye: u32| ViewSpec { eye: visibility::Eye::Vertex(eye), look: [-1.0, -0.3, 1.0], up: [0.0, 1.0, 0.0], angle: std::f64::consts::PI / 4.0, aspect: 16.0 / 9.0 };
                sizes.push(check_view(&mut split, &mut single, (spec(ours), spec(theirs)), &format!("{what}, step {} ({travel}), on box {carried}", k + 1)));
            }
        }
        println!("{what}: candidates, silhouettes, trace lines of the cells' views and of the single world's: {sizes:?}");
    }
}

#[test]
fn the_sunk_city_in_cells_holds_part_of_it_and_sees_what_the_single_world_sees() {
    // T1.21: the standard scene's small size (the sunk city of 49 boxes, the envelope at w = 0.1) in 2 x 2 cells: each
    // cell holds its own objects and their closure, part of the city. T1.24 (B-14): the shells are open walls of the
    // view through the membranes; in 2 x 2 and 3 x 2 cells, on 1 and 3 view threads, the measurement's four eyes see
    // what the single world sees (`check_view`, the GPU oracle too).
    let city = City::boxes(CityLayout::Sunk, 49, 1);
    let envelope = Gap::Envelope(0.1);
    let mut single = session_of(setup_requests(&city, Up::Y, Cells::SINGLE, envelope));
    for cells in [Cells([2, 2]), Cells([3, 2])] {
        for threads in [1, 3] {
            let mut split = session_on(setup_requests(&city, Up::Y, cells, envelope), threads);
            if cells == Cells([2, 2]) {
                let held: Vec<usize> = split.sectors().unwrap().held();
                assert!(held.iter().all(|&h| h < 50), "a cell holds part of the city: {held:?}");
            }
            for eye in Eye::ALL {
                let what = format!("the sunk city in {} cells, {threads} threads, {}", cells.name(), eye.name());
                let ours = cells_eye_view(split.sectors().unwrap(), &city, eye, Up::Y).expect("the eye in the cells");
                let theirs = eye_view(single.world(), &city, eye, Up::Y).expect("the eye in the single world");
                check_view(&mut split, &mut single, (ours, theirs), &what);
            }
        }
    }
}

/// The words of a scene of cells' panels against their oracles (T1.7c2; docs/mimari/hucreli-oturum.md "8."): the
/// Objects panel's list, the audit, the Statistics panel's numbers.
fn check_panels(split: &Session, single: &Session, what: &str) {
    let cells = split.sectors().unwrap();
    let ledger = cells.ledger();
    let n = ledger.objects().len() as u32;
    let lines = cell_list(cells, &[], Vec::new(), None);
    if n <= 30 {
        // Every object's report is the single world's; its placement is that of its home's mesh.
        let theirs = list(single.world(), &[], Vec::new(), None);
        assert_eq!(lines.len(), theirs.len(), "{what}: two lines an object");
        for (o, (ours, theirs)) in lines.as_chunks::<2>().0.iter().zip(theirs.as_chunks::<2>().0).enumerate() {
            assert_eq!(ours[0], theirs[0], "{what}: the report of object {o}");
            let home = ledger.home(o as u32).unwrap();
            let world = &cells.worlds()[home as usize];
            let local = ledger.local(o as u32, home).unwrap();
            let held: Vec<String> = ledger.held(o as u32).iter().map(|&(c, _)| c.to_string()).collect();
            let placement = placement_text(&world.placements()[local as usize].stats);
            assert_eq!(ours[1].text, format!("  cell {} (home {home}): {placement}", held.join(", ")), "{what}: the placement of object {o}");
            assert_eq!(report_text(&world.prepared()[local as usize].report), ours[0].text);
        }
    } else {
        // A line of the cells, then each cell's sums.
        assert_eq!(lines.len(), 1 + cells.cells(), "{what}: {lines:?}");
        assert!(lines.iter().all(|l| l.look == Look::Sum));
        for (c, world) in cells.worlds().iter().enumerate() {
            let held: Vec<_> = ledger.ids(c as u32).iter().enumerate().filter(|&(_, &o)| o != GONE).map(|(l, _)| (&world.prepared()[l].report, world.placements()[l].stats.clone())).collect();
            assert_eq!(lines[1 + c].text, format!("cell {c}: {}", sum_text(&held)), "{what}: the sums of cell {c}");
        }
    }
    // The audit of every cell's mesh, its violations by cell.
    for level in [1, 2] {
        let each: Vec<_> = cells.worlds().iter().map(|w| tetra::audit::audit(w.mesh(), level)).collect();
        let (line, bad, listed) = cells_audit_words(level, &each);
        assert!(!bad && line.starts_with(&format!("L{level}: 0 ")) && line.contains(" · per cell: "), "{what}: {line}");
        assert_eq!(listed.len(), each.iter().map(Vec::len).sum::<usize>().min(500), "{what}: L{level}");
        assert!(listed.iter().all(|l| l.text.starts_with("cell ")), "{what}: every violation names its cell");
    }
    // The numbers: every cell's as the core gives them, their sums, the objects each cell holds.
    let stats = MeshStats::of_cells(cells);
    let plain = |s: &MeshStats| MeshStats { took: 0.0, ..s.clone() };
    for (c, world) in cells.worlds().iter().enumerate() {
        assert_eq!(plain(&stats.cells[c]), plain(&MeshStats::of(world)), "{what}: the numbers of cell {c}");
    }
    assert_eq!(stats.tets as usize, cells.tets(), "{what}");
    let used: usize = cells.worlds().iter().map(|w| w.mesh().vertices.iter().filter(|v| !v.is_free()).count()).sum();
    assert_eq!(stats.vertices as usize, used, "{what}: the vertices in use");
    assert_eq!(stats.digest, format!("{:016x}", cells.digest()), "{what}");
    assert_eq!(stats.held, (0..cells.cells() as u32).map(|c| ledger.ids(c).iter().filter(|&&o| o != GONE).count()).collect::<Vec<_>>(), "{what}");
    assert_eq!(stats.moved, cells.moved(), "{what}");
    let rows = stats.rows();
    assert!(rows.iter().any(|(name, value)| *name == "Tets" && value.starts_with(&format!("{} (", stats.tets))), "{what}: {rows:?}");
    assert!(rows.iter().any(|(name, _)| *name == "Transfer"), "{what}");
}

#[test]
fn the_panels_of_a_city_in_cells_tell_what_the_cells_hold() {
    // T1.7c2: a city of 9 boxes (every object listed) and one of 49 (sums by cell), loaded and after the box over the
    // membranes; the transfers counted since the load.
    for (boxes, cells, steps) in [(9, Cells([2, 1]), 0), (49, Cells([2, 2]), 24)] {
        let city = City::boxes(CityLayout::Apart, boxes, 1);
        let what = format!("{boxes} boxes in {} cells", cells.name());
        let mut split = session_of(city_requests_in(&city, Up::Y, cells));
        let mut single = session_of(city_requests(&city, Up::Y));
        check_panels(&split, &single, &format!("{what}, loaded"));
        let mut moved = [0u64; 3];
        let travels = if steps > 0 { travels(&city) } else { Vec::new() };
        for (_, poses) in travels.iter().take(steps) {
            split.handle(Request::SetPoses(poses.clone())).unwrap();
            single.handle(Request::SetPoses(poses.clone())).unwrap();
            let c = split.sectors().unwrap().carried();
            assert!(c.step);
            for (total, x) in moved.iter_mut().zip([c.entered, c.left, c.again]) {
                *total += x as u64;
            }
        }
        assert_eq!(split.sectors().unwrap().moved(), moved, "{what}: the transfers of the steps since the load");
        if steps > 0 {
            assert!(moved[0] > 0, "{what}: the box entered cells");
            check_panels(&split, &single, &format!("{what}, after {steps} steps"));
        }
    }
}

#[test]
fn a_component_that_goes_down_does_so_in_every_cell_that_places_it() {
    // T1.7c2, the oracle of the step's path: the measurement's hook fails the first rung of the middle object's next
    // placement, in the single world and in every cell that holds it (four in 2 x 2: the membranes run through the
    // middle parcel). Each places it on the second rung: the cells' path is the single world's, every holding cell
    // logs the component in the single world's words with the cell named, and the representations stay the single
    // world's.
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let middle = city.middle();
    let mut split = session_of(city_requests_in(&city, Up::Y, Cells([2, 2])));
    let mut single = session_of(city_requests(&city, Up::Y));
    let holders: Vec<u32> = split.sectors().unwrap().ledger().held(middle).iter().map(|&(c, _)| c).collect();
    assert_eq!(holders.len(), 4, "the middle object is in every cell");
    for s in [&mut split, &mut single] {
        assert_eq!(s.handle(Request::FailNextStep { object: middle, first: true, second: false }), Ok(Done::Hook));
        s.handle(Request::SetPoses(measured_step(middle, 1, Up::Y))).unwrap();
    }
    let report = single.world().report().unwrap();
    assert_eq!(report.path(), "extended");
    let carried = split.sectors().unwrap().carried();
    assert_eq!(cells_path(carried.paths.iter().flatten().copied()), cells_path([report.path()]), "the path of the step: {:?}", carried.paths);
    let theirs = step_entries(single.world(), "Step 1", report);
    assert_eq!(theirs.len(), 1, "{theirs:?}");
    let words = |text: &str| text.split(" (").next().unwrap().to_string();
    let cells: Vec<u32> = carried.components.iter().map(|(c, component)| {
        assert!(component.objects.contains(&middle), "cell {c}: {component:?}");
        *c
    }).collect();
    assert_eq!(cells, holders, "every cell that holds the middle object took it down a rung");
    let ledger = split.sectors().unwrap().ledger();
    for (c, component) in &carried.components {
        let ours = tetra_viewer::motion::placement_entries(ledger, "Step 1", &[], std::slice::from_ref(component), &[]);
        assert_eq!(words(&ours[0].text), words(&theirs[0].text), "cell {c}");
    }
    check(&split, &single, "after the step the hook took down a rung");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "a minute unoptimised, 4 s in release: run with --release")]
fn the_shells_on_the_pool_give_the_same_meshes() {
    // T1.17 (K4; docs/mimari/zarf-compute.md "6."): the standard scene's small size (the sunk city of 49 boxes, y up,
    // w = 0.1) with 20 boxes passing through their neighbours, and the general overlap scene's small size walked by 12
    // bodies, the gap given before the objects; in a single world and in 2 x 2 cells, on 1, 2, 4 and 10 threads. The
    // single world builds the shells of a change in a round of their own, a cell lends them to the threads of the
    // cells' round (`pool::ShellThreads`). After the load and every step the digests are those on one thread; the
    // steps build several shells at once, in a cell too.
    let city = City::boxes(CityLayout::Sunk, 49, 1);
    let names: Vec<String> = city_objects(&city, Up::Y).iter().map(|o| o.name.clone()).collect();
    let boxes = passing(&city, &names, &spread(&boxes_of(names.iter().map(String::as_str)), 20));
    let envelope = Gap::Envelope(0.1);
    let clutter = Clutter { bodies: 24, large: 2, neighbours: 1.0, seed: 1 };
    let objects = clutter_scene(&clutter);
    let frame = frame_of(&objects);
    let gap = Request::SetGap { level: Some(0), width: Some(0.1) };
    let in_cells = Request::NewSectors { seed: 1, frame, split: Cells([2, 2]).split(frame, Up::Y), entry: CELL_ENTRY, exit: CELL_EXIT, balance: Balance::STEPS };
    let scenes = [
        ("the sunk city", setup_requests(&city, Up::Y, Cells::SINGLE, envelope), (1..=3).map(|s| passing_step(&boxes, s, Up::Y)).collect::<Vec<_>>()),
        ("the sunk city in cells", setup_requests(&city, Up::Y, Cells([2, 2]), envelope), (1..=3).map(|s| passing_step(&boxes, s, Up::Y)).collect()),
        ("the clutter", vec![Request::NewWorld { seed: 1 }, gap.clone(), Request::AddObjects(objects.clone())], clutter_walk(&clutter, 12, 3)),
        ("the clutter in cells", vec![in_cells, gap, Request::AddObjects(objects)], clutter_walk(&clutter, 12, 3)),
    ];
    for (what, requests, steps) in scenes {
        let run = |threads: usize| {
            let mut session = session_on(requests.clone(), threads);
            let digest = |s: &Session| s.sectors().map_or(s.world().mesh().digest(), |c| c.digest());
            let (mut digests, mut most) = (vec![digest(&session)], 0);
            for poses in &steps {
                session.handle(Request::SetPoses(poses.clone())).unwrap();
                digests.push(digest(&session));
                let lifted = match session.sectors() {
                    Some(cells) => cells.worlds().iter().map(|w| w.gap_lifted().len()).max().unwrap_or(0),
                    None => session.world().gap_lifted().len(),
                };
                most = most.max(lifted);
            }
            (digests, most)
        };
        let (one, most) = run(1);
        assert!(most >= SHELLS_APART, "{what}: a step builds {most} shells at most in a world");
        for threads in [2, 4, 10] {
            assert_eq!(run(threads).0, one, "{what}: the digests on {threads} threads");
        }
        println!("{what}: at most {most} shells built again in a world's step");
    }
}
