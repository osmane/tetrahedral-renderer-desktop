//! The Build, Audit and Statistics panels on the core thread (T0.8;  kaynak:docs/mimari/goruntuleyici.md "Adım adım kurma"): a step back is
//! the mesh built again from the base, a step forward goes on without rebuilding, and both reach the same mesh; the
//! base and the whole scene; "Oynat" to the end; random flips and the line of the last operation, which are the core's
//! operation log. The oracle is the same calls on a session of this thread.

mod common;

use common::{digest, settle};
use tetra::scenes::SceneKind;
use tetra_viewer::draw::Fill;
use tetra_viewer::session::{Request, Session};
use tetra_viewer::stats::MeshStats;
use tetra_viewer::worker::{Build, Command, Update, Worker};

const POINTS: u32 = 300;

/// A random scene of `POINTS` points on the cube, on the core thread and on this one.
fn scene() -> (Worker, Session) {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Scene { kind: SceneKind::Random, size: POINTS, extra: 0 });
    let built = settle(&worker);
    assert_eq!((built.status.built, built.status.total), (POINTS as usize, POINTS as usize));
    let mut session = Session::new(1);
    session.handle(Request::PointScene { kind: SceneKind::Random, size: POINTS, extra: 0 }).unwrap();
    (worker, session)
}

fn build(worker: &mut Worker, ask: Build) -> Update {
    worker.send(Command::Build(ask));
    settle(worker)
}

fn digest_of(session: &Session) -> String {
    format!("{:016x}", session.world().mesh().digest())
}

#[test]
fn a_step_back_and_steps_forward_reach_the_same_mesh() {
    let (mut worker, mut session) = scene();
    let all = digest(&mut worker);
    assert_eq!(all, digest_of(&session));
    // Step 120 built again from the base, and step 120 reached from step 20 by steps forward.
    let back = build(&mut worker, Build::To(120));
    assert_eq!((back.status.built, back.status.total), (120, POINTS as usize));
    let at_120 = digest(&mut worker);
    session.handle(Request::Build(Some(120))).unwrap();
    assert_eq!(at_120, digest_of(&session));
    build(&mut worker, Build::To(20));
    build(&mut worker, Build::Forward(100));
    assert_eq!(digest(&mut worker), at_120, "forward from 20 by 100 is step 120");
    for _ in 0..10 {
        build(&mut worker, Build::Forward(1));
    }
    session.handle(Request::Build(Some(130))).unwrap();
    assert_eq!(digest(&mut worker), digest_of(&session));
    // The base, then the whole scene.
    let reset = build(&mut worker, Build::To(0));
    assert_eq!(reset.status.built, 0);
    session.handle(Request::Build(Some(0))).unwrap();
    assert_eq!(digest(&mut worker), digest_of(&session), "Reset gives the base");
    let end = build(&mut worker, Build::To(POINTS as usize));
    assert!(end.status.last_op.contains(" insert vertex "), "{}", end.status.last_op);
    assert_eq!(digest(&mut worker), all, "Sona git gives the whole scene");
    // Forward past the end stops at the end.
    assert_eq!(build(&mut worker, Build::Forward(100)).status.built, POINTS as usize);
}

#[test]
fn playing_goes_to_the_end_from_the_base() {
    let (mut worker, _) = scene();
    let all = digest(&mut worker);
    // At the end, "Oynat" starts again from the base.
    worker.send(Command::Build(Build::Play(true)));
    let ended = common::gather(&worker, |u| u.status.done == worker.sent && !u.status.building && u.status.built == POINTS as usize);
    assert!(!ended.status.building);
    assert_eq!(digest(&mut worker), all);
    // Stopped half way, it stays where it is.
    build(&mut worker, Build::To(0));
    worker.send(Command::Build(Build::Play(true)));
    common::gather(&worker, |u| u.status.built >= 50);
    let stopped = build(&mut worker, Build::Play(false));
    assert!(!stopped.status.building && stopped.status.built < POINTS as usize, "{}", stopped.status.built);
}

#[test]
fn random_flips_and_the_last_operation_are_the_cores() {
    let (mut worker, mut session) = scene();
    let flipped = build(&mut worker, Build::Flips(1));
    session.handle(Request::Flips(1)).unwrap();
    let mesh = session.world().mesh();
    let entry = mesh.log.last().unwrap();
    assert_eq!(flipped.status.last_op, entry.text());
    assert!(["flip-", "edge-removal"].iter().any(|k| entry.text().contains(k)), "{}", entry.text());
    assert_eq!(digest(&mut worker), digest_of(&session));
    let hundred = build(&mut worker, Build::Flips(100));
    session.handle(Request::Flips(100)).unwrap();
    assert_eq!(hundred.status.last_op, session.world().mesh().log.last().unwrap().text());
    assert_eq!(digest(&mut worker), digest_of(&session));
    // A step drops the flips: the mesh is built again from the base.
    build(&mut worker, Build::To(POINTS as usize));
    session.handle(Request::Build(None)).unwrap();
    assert_eq!(digest(&mut worker), digest_of(&session));
}

#[test]
fn an_audit_is_of_the_mesh_as_it_is() {
    let (mut worker, _) = scene();
    assert_eq!(settle(&worker).status.audit_line, "Audit not run.");
    for level in [1, 2] {
        worker.send(Command::Audit(level));
        let audited = settle(&worker);
        assert_eq!((audited.status.audit_line.clone(), audited.status.audit_bad), (format!("L{level}: 0 violations"), false));
        assert_eq!(audited.audit.as_deref(), Some(&[][..]));
    }
    // A scene with objects: their constraints may leave warnings, which fail no audit.
    worker.send(Command::OpenGlb(common::glb_file("ball-through-wall")));
    worker.send(Command::Audit(2));
    let objects = settle(&worker);
    let line = &objects.status.audit_line;
    assert!(!objects.status.audit_bad && (line == "L2: 0 violations" || line.starts_with("L2: 0 errors, ")), "{line}");
    // A change of the mesh clears the audit.
    let changed = build(&mut worker, Build::Flips(1));
    assert_eq!((changed.status.audit_line.as_str(), changed.status.audit_bad), ("Audit not run.", false));
    assert_eq!(changed.audit.as_deref(), Some(&[][..]));
}

/// The numbers without the time they took.
fn numbers(stats: &MeshStats) -> MeshStats {
    MeshStats { took: 0.0, ..stats.clone() }
}

#[test]
fn the_numbers_are_the_cores_once_the_mesh_is_still() {
    let (mut worker, mut session) = scene();
    worker.send(Command::Stats(true));
    let taken = common::gather(&worker, |u| u.status.stats_fresh && u.status.stats.is_some());
    let stats = taken.status.stats.unwrap();
    assert_eq!(numbers(&stats), numbers(&MeshStats::of(session.world())));
    assert_eq!((stats.tets as usize, stats.points, stats.skipped), (session.world().mesh().tet_count(), POINTS as usize, 0));
    assert_eq!(stats.digest, digest_of(&session));
    assert_eq!(stats.rows()[0], ("Vertices", stats.vertices.to_string()));
    // A change: the numbers are taken again once the mesh is still.
    worker.send(Command::Build(Build::Flips(10)));
    session.handle(Request::Flips(10)).unwrap();
    let again = common::gather(&worker, |u| u.status.done == worker.sent && u.status.stats_fresh);
    assert_eq!(numbers(again.status.stats.as_ref().unwrap()), numbers(&MeshStats::of(session.world())));
    // With the panel closed, none are taken.
    worker.send(Command::Stats(false));
    build(&mut worker, Build::Flips(1));
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!worker.take().status.stats_fresh);
}
