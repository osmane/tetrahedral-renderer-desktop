//! The Motion panel on the core thread (T0.6; kaynak:docs/mimari/goruntuleyici.md "Paneller", kaynak:docs/mimari/hareket.md
//! "7."): the update mode, a step of the sliders with its result line, its overlaps line and its entries in the log, a
//! refused step, an object left out of the mesh, a component that went down a rung, and "Oynat". The lines are the
//! world's report in the source project's panel's words: the same steps on a session of this thread are their oracle.

mod common;

use common::{gather, settle};
use tetra::scenes::{City, CityLayout, MotionKind, SceneKind, motion_scene};
use tetra::world::UpdateMode;
use tetra_viewer::draw::Fill;
use tetra_viewer::log::Tone;
use tetra_viewer::motion::{Circle, Gap, REST, Sliders, overlaps_line, path_name, pose_of, sliders_of};
use tetra_viewer::session::{Request, Session, Up, city_requests};
use tetra_viewer::worker::{Command, Update, Worker};

/// An apart city of nine boxes on the core thread and the same city on this thread.
fn apart() -> (Worker, Session, City) {
    let city = City::boxes(CityLayout::Apart, 9, 1);
    let mut session = Session::new(city.seed);
    for request in city_requests(&city, Up::Y) {
        session.handle(request).unwrap();
    }
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::City(city));
    let loaded = settle(&worker);
    assert!(loaded.log_restart && loaded.log.first().is_some_and(|e| e.tone == Tone::Notice && e.text.starts_with("City (apart, 9 boxes, seed 1) loaded: 9 objects")), "{:?}", loaded.log);
    assert_eq!(loaded.poses.as_deref(), Some(&[REST; 9][..]), "a new scene's objects stand at rest");
    assert_eq!(loaded.status.motion, "Step 0; the objects at rest.");
    (worker, session, city)
}

/// The sliders that move box `from` most of the way to where box `to` stands: the two cross.
fn towards(session: &Session, from: u32, to: u32) -> Sliders {
    let (a, b) = (session.world().centre(from), session.world().centre(to));
    [0.7 * (b[0] - a[0]), 0.7 * (b[1] - a[1]), 0.7 * (b[2] - a[2]), 0.0, 20.0, 0.0]
}

/// A step of the sliders on both threads; what the core thread gave back.
fn slide(worker: &mut Worker, session: &mut Session, object: u32, sliders: Sliders) -> Update {
    worker.send(Command::Slide { object, sliders });
    let _ = session.handle(Request::SetPoses(vec![(object, pose_of(&sliders))]));
    settle(worker)
}

#[test]
fn a_step_of_the_sliders_says_what_it_did() {
    let (mut worker, mut session, _) = apart();
    // The middle box into its neighbour: an overlap starts.
    let into = towards(&session, 4, 5);
    let step = slide(&mut worker, &mut session, 4, into);
    let report = session.world().report().unwrap().clone();
    assert!(step.status.motion.starts_with(&format!("Step 1 · {} · ", path_name(report.path()))) && step.status.motion.contains(" · last 1 step mean "), "{}", step.status.motion);
    assert!(!step.status.motion_bad);
    assert_eq!((step.status.overlaps.clone(), step.status.overlaps_event), overlaps_line(session.world(), &report));
    assert_eq!(step.status.overlaps, "Overlaps: box-4 × box-5 (crossing) · events: started box-4 × box-5 (crossing)");
    assert!(step.status.overlaps_event);
    assert_eq!(step.log.iter().map(|e| (e.tone, e.text.as_str())).collect::<Vec<_>>(), [(Tone::Event, "Step 1 · overlap started: box-4 × box-5 (crossing)")]);
    assert_eq!(step.poses.map(|p| p[4]), Some(into), "the sliders of the pose that stands");

    // Back to rest: the overlap ends; the mean is of two steps.
    let back = slide(&mut worker, &mut session, 4, REST);
    assert!(back.status.motion.contains(" · last 2 steps mean "), "{}", back.status.motion);
    assert_eq!(back.status.overlaps, "No overlap · events: ended box-4 × box-5 (crossing)");
    assert_eq!(back.log[0].text, "Step 2 · overlap ended: box-4 × box-5 (crossing)");

    // A new mode starts a new mean; its steps rebuild.
    worker.send(Command::Mode(UpdateMode::Rebuild));
    let mode = settle(&worker);
    assert_eq!(mode.status.motion, "Update mode: rebuild every step.");
    assert_eq!((mode.log[0].tone, mode.log[0].text.as_str()), (Tone::Notice, "Update mode: rebuild every step"));
    let rebuilt = slide(&mut worker, &mut session, 2, [0.0, 0.0, 0.0, 0.0, 45.0, 0.0]);
    assert!(rebuilt.status.motion.starts_with("Step 3 · rebuilt · ") && rebuilt.status.motion.contains(" · last 1 step mean "), "{}", rebuilt.status.motion);
    assert_eq!(rebuilt.status.overlaps, "No overlap");
    assert!(!rebuilt.status.overlaps_event && rebuilt.log.is_empty());

    // A new world keeps the panel's mode.
    worker.send(Command::City(City::boxes(CityLayout::Apart, 4, 1)));
    settle(&worker);
    worker.send(Command::Slide { object: 0, sliders: [0.0, 0.0, 0.0, 0.0, 10.0, 0.0] });
    let again = settle(&worker);
    assert!(again.status.motion.starts_with("Step 1 · rebuilt · "), "{}", again.status.motion);
}

#[test]
fn a_refused_step_leaves_the_sliders_at_the_pose_that_stands() {
    let (mut worker, mut session, _) = apart();
    let half = settle(&worker).status.half.expect("the city's mapping");
    let moved = [0.0, 0.0, 0.0, 0.0, 30.0, 0.0];
    slide(&mut worker, &mut session, 4, moved);
    // Out of the cube: only an invalid input refuses a step.
    let refused = slide(&mut worker, &mut session, 4, [3.0 * half, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(refused.status.steps, 1);
    assert!(refused.status.motion_bad && refused.status.motion.starts_with("Refused (") && refused.status.motion.ends_with("): cerceve-disi"), "{}", refused.status.motion);
    assert!(refused.log.len() == 1 && refused.log[0].tone == Tone::Refused && refused.log[0].text.starts_with("Step 2 · refused; the mesh did not change. cerceve-disi: "), "{:?}", refused.log);
    assert_eq!(refused.poses.map(|p| p[4]), Some(moved), "the panel gets the standing pose back");
}

#[test]
fn an_object_left_out_and_a_component_that_went_down_a_rung_are_warned_of() {
    let (mut worker, mut session, _) = apart();
    // The hook of the measurements: the middle box's placement fails at the first rung, then at both.
    worker.send(Command::Requests(vec![Request::FailNextStep { object: 4, first: true, second: false }]));
    let extended = slide(&mut worker, &mut session, 4, [0.0, 0.0, 0.0, 0.0, 5.0, 0.0]);
    assert!(extended.status.motion.starts_with("Step 1 · extended · "), "{}", extended.status.motion);
    assert!(extended.log.len() == 1 && extended.log[0].tone == Tone::Fallback, "{:?}", extended.log);
    assert!(extended.log[0].text.starts_with("Step 1 · the local placement failed; placed with the component extended (box-4). Why: ek-nokta-butcesi"), "{}", extended.log[0].text);

    worker.send(Command::Requests(vec![Request::FailNextStep { object: 4, first: true, second: true }]));
    let out = slide(&mut worker, &mut session, 4, [0.0, 0.0, 0.0, 0.0, 10.0, 0.0]);
    assert!(out.status.motion.starts_with("Step 2 · out of the mesh · ") && out.status.motion.ends_with(" · out of the mesh: box-4"), "{}", out.status.motion);
    let tones: Vec<Tone> = out.log.iter().map(|e| e.tone).collect();
    assert_eq!(tones, [Tone::Unmeshed, Tone::Fallback], "{:?}", out.log);
    assert!(out.log[0].text.starts_with("Step 2 · out of the mesh: box-4 could not be placed in the mesh at this step; the step was taken without it. ek-nokta-butcesi: "), "{}", out.log[0].text);
    assert!(out.log[1].text.contains("left out of the mesh: box-4"), "{}", out.log[1].text);
}

#[test]
fn playing_moves_the_object_along_its_circle() {
    let (mut worker, session, _) = apart();
    let circle = Circle::new(session.world(), 4, REST).unwrap();
    worker.send(Command::Play(Some(4)));
    let played = gather(&worker, |all| all.status.steps >= 4);
    assert_eq!(played.status.playing, Some(4));
    worker.send(Command::Play(None));
    let stopped = settle(&worker);
    assert_eq!(stopped.status.playing, None);
    // Every frame of the play is a step: the sliders stand at the circle's frame of the last step.
    let steps = stopped.status.steps;
    let poses = stopped.poses.or(played.poses).expect("the sliders follow the steps");
    assert_eq!(poses[4], circle.at(steps));
    assert!(!stopped.status.motion_bad && stopped.status.motion.starts_with(&format!("Step {steps} · ")), "{}", stopped.status.motion);
}

/// A sequence loaded as the panel loads it, on this thread: its objects in the rebuild mode, its scene points in the
/// local mode.
fn sequence_session(kind: MotionKind) -> Session {
    let scene = motion_scene(kind, 100);
    let mut session = Session::new(scene.seed);
    for request in [
        Request::SetMode(UpdateMode::Rebuild),
        Request::AddObjects(scene.objects.clone()),
        Request::SetMode(UpdateMode::Local),
        Request::PointScene { kind: SceneKind::Random, size: scene.points, extra: 0 },
    ] {
        session.handle(request).unwrap();
    }
    session
}

#[test]
fn a_sequence_goes_to_its_steps_and_plays() {
    let kind = MotionKind::BoxInBox;
    let scene = motion_scene(kind, 100);
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Sequence(kind));
    let loaded = settle(&worker);
    let sequence = loaded.status.sequence.expect("the sequence is loaded");
    assert_eq!((sequence.name, sequence.at, sequence.steps, sequence.playing), (kind.name(), 0, 100, false));
    let summary = format!("{}: {} objects, {} scene points, 100 steps; built in ", kind.name(), scene.objects.len(), scene.points);
    assert!(loaded.status.sequence_line.starts_with(&summary), "{}", loaded.status.sequence_line);
    assert!(loaded.log_restart && loaded.log[0].text.starts_with(&format!("Sequence {} loaded: ", kind.name())), "{:?}", loaded.log);

    // The first step with an overlap event, on this thread.
    let mut session = sequence_session(kind);
    let first = (1..=100).find(|&k| {
        session.handle(Request::SetPoses(scene.steps[k - 1].clone())).unwrap();
        !session.world().report().unwrap().events.is_empty()
    });
    let first = first.expect("the balls meet") as u32;

    // A step reached at once: the sequence's line, the panel's line of the world's step and the sliders of the poses.
    worker.send(Command::SequenceTo(first + 3));
    let jumped = settle(&worker);
    assert_eq!(jumped.status.sequence.map(|s| s.at), Some(first + 3));
    assert!(jumped.status.sequence_line.starts_with(&format!("Step {} · ", first + 3)) && jumped.status.motion.starts_with("Step 1 · "), "{} | {}", jumped.status.sequence_line, jumped.status.motion);
    let poses = jumped.poses.expect("the sliders show the poses");
    for &(object, pose) in &scene.steps[first as usize + 2] {
        assert_eq!(poses[object as usize], sliders_of(&pose));
    }
    assert!(jumped.log.iter().all(|e| e.text.starts_with(&format!("Sequence step {} · ", first + 3))), "{:?}", jumped.log);
    worker.send(Command::SequenceBy(-1));
    assert_eq!(settle(&worker).status.sequence.map(|s| s.at), Some(first + 2));

    // Playing from the start stops at the first step with an event (step 0 is a step too).
    worker.send(Command::SequenceTo(0));
    worker.send(Command::PlaySequence(Some(true)));
    let stopped = common::gather(&worker, |all| all.status.sequence.is_some_and(|s| !s.playing) && all.status.done == worker.sent && all.status.steps > 2);
    assert_eq!(stopped.status.sequence.map(|s| s.at), Some(first));
    assert!(stopped.status.overlaps_event, "{}", stopped.status.overlaps);
    assert!(stopped.log.iter().any(|e| e.tone == Tone::Event && e.text.starts_with(&format!("Sequence step {first} · overlap started: "))), "{:?}", stopped.log);

    // Without the stop it plays to the end, and from the end it starts again.
    worker.send(Command::SequenceTo(98));
    worker.send(Command::PlaySequence(Some(false)));
    let end = common::gather(&worker, |all| all.status.sequence.is_some_and(|s| s.at == 100 && !s.playing));
    assert!(end.status.sequence_line.starts_with("Step 100 · "), "{}", end.status.sequence_line);
    worker.send(Command::PlaySequence(Some(false)));
    common::gather(&worker, |all| all.status.sequence.is_some_and(|s| s.playing && (1..100).contains(&s.at)));
    worker.send(Command::PlaySequence(None));
    let paused = settle(&worker);
    assert!(paused.status.sequence.is_some_and(|s| !s.playing));

    // A city ends the sequence.
    worker.send(Command::City(City::boxes(CityLayout::Apart, 4, 1)));
    let city = settle(&worker);
    assert!(city.status.sequence.is_none() && city.status.sequence_line.is_empty());
}

#[test]
fn the_gap_mode_is_chosen_and_kept() {
    // The wall crossing at a step where the ball crosses the box's wall: with the mode on, the later object has a gap
    // and the pair's overlap is not reported.
    let kind = MotionKind::WallCrossing;
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Sequence(kind));
    worker.send(Command::SequenceTo(20));
    let crossing = settle(&worker);
    assert!(crossing.status.overlaps.starts_with("Overlaps: "), "{}", crossing.status.overlaps);
    worker.send(Command::Gap(Gap::Level(2)));
    let chosen = settle(&worker);
    assert!(chosen.status.motion.starts_with("Intersection gap: cell level 2 · gapped: ") && !chosen.status.motion_bad, "{}", chosen.status.motion);
    assert!(chosen.status.gap_line.starts_with("cell level 2 · gapped: ") && chosen.status.gap_line.ends_with(" ms"), "{}", chosen.status.gap_line);
    assert_eq!(chosen.status.overlaps, "No overlap", "a pair with a gap between them does not overlap");
    assert!(chosen.log.iter().any(|e| e.tone == Tone::Notice && e.text.starts_with("Intersection gap: cell level 2 · gapped: ")), "{:?}", chosen.log);
    // A step tells of the objects with a gap; the mean started again with the mode.
    worker.send(Command::SequenceTo(21));
    let step = settle(&worker);
    assert!(step.status.motion.contains(" · last 1 step mean ") && step.status.motion.contains(" · gapped: "), "{}", step.status.motion);

    // A new scene is given the mode once it is loaded.
    worker.send(Command::Sequence(kind));
    let again = settle(&worker);
    assert!(again.log.iter().any(|e| e.text.starts_with("Intersection gap: cell level 2")), "{:?}", again.log);
    assert!(again.status.gap_line.starts_with("cell level 2"), "{}", again.status.gap_line);
    worker.send(Command::SequenceTo(20));
    worker.send(Command::Digest);
    assert!(!settle(&worker).status.digest_gapped.is_empty());

    // Off: no object has a gap, and the line says nothing of gaps.
    worker.send(Command::Gap(Gap::Off));
    let off = settle(&worker);
    assert!(off.status.motion.starts_with("Intersection gap: off · ") && !off.status.motion.contains("gapped"), "{}", off.status.motion);
    assert!(off.status.gap_line.starts_with("off · ") && !off.status.gap_line.contains("gapped"), "{}", off.status.gap_line);
    worker.send(Command::Digest);
    assert!(settle(&worker).status.digest_gapped.is_empty());
}
