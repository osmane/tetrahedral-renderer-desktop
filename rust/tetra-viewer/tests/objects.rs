//! The glb files of the Scene panel and the Objects panel on the core thread (T0.7b, T0.7c; docs/mimari/glb-ve-nesneler.md, kaynak:web/js/panels.js
//! `loadGlb`): a file opened is a new scene, its result line counts the objects, the accepted and the refused ones, and
//! the log starts again with the load, the refusals, the surfaces' warnings and the reader's, in the source project's
//! panel's words. The options of the panels stay. A file added, an object removed, marked solid or given its own width
//! write the Objects panel's line, list and log entries; a change ends the sequence and keeps the other poses.

mod common;

use common::{glb_file, settle, square_glb};
use tetra::scenes::{City, CityLayout, MotionKind};
use tetra::world::{GapEnvelope, UpdateMode, World};
use tetra_viewer::draw::Fill;
use tetra_viewer::log::Tone;
use tetra_viewer::motion::{Gap, REST};
use tetra_viewer::objects::Look;
use tetra_viewer::session::Cells;
use tetra_viewer::worker::{Command, Update, Worker};

/// Opens a file on the core thread; what came back.
fn open(worker: &mut Worker, path: std::path::PathBuf) -> Update {
    worker.send(Command::OpenGlb(path));
    settle(worker)
}

/// The log as (tone, text), the oldest entry first.
fn log(update: &Update) -> Vec<(Tone, &str)> {
    update.log.iter().map(|e| (e.tone, e.text.as_str())).collect()
}

#[test]
fn a_glb_file_is_opened_as_a_new_scene() {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Sequence(MotionKind::BoxInBox));
    settle(&worker);
    let opened = open(&mut worker, glb_file("ball-through-wall"));
    let s = &opened.status;
    assert!(s.glb.starts_with("ball-through-wall.glb: 2 nodes, 2 objects, 2 accepted, 0 refused; placement ") && s.glb.ends_with(" ms"), "{}", s.glb);
    assert!(!s.glb_bad);
    assert_eq!((s.objects, s.city.as_str(), s.sequence), (2, "", None), "a glb file ends the sequence");
    assert_eq!(s.motion, "Step 0; the objects at rest.");
    assert!(opened.log_restart, "a new scene starts the log again");
    let entries = log(&opened);
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert!(entries[0].0 == Tone::Notice && entries[0].1.starts_with("ball-through-wall.glb loaded: 2 nodes, 2 objects, 2 accepted, 0 refused; placement "), "{entries:?}");
    assert_eq!(opened.names.as_deref(), Some(&["wall".to_string(), "ball".to_string()][..]));
    assert_eq!(opened.poses.as_deref(), Some(&[REST; 2][..]), "a new scene's objects stand at rest");
    // A city is another new scene: the glb line goes.
    worker.send(Command::City(City::boxes(CityLayout::Apart, 4, 1)));
    assert_eq!(settle(&worker).status.glb, "");
}

#[test]
fn the_refusals_and_warnings_of_a_file_go_to_its_line_and_the_log() {
    let mut worker = Worker::spawn(Fill::NONE);
    // An object its rule refuses: the line is red, the log names it with the core's message.
    let mixed = open(&mut worker, glb_file("mixed-box"));
    assert!(mixed.status.glb.starts_with("mixed-box.glb: 1 node, 1 object, 0 accepted, 1 refused; placement "), "{}", mixed.status.glb);
    assert!(mixed.status.glb_bad);
    assert_eq!((mixed.status.objects, mixed.status.motion.as_str()), (0, "No objects."));
    let entries = log(&mixed);
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert!(entries[1].0 == Tone::Refused && entries[1].1.starts_with("mixed-box: refused: karisik-yon: mixed-box: "), "{entries:?}");
    // A surface turned outward is a warning of the surface.
    let inward = open(&mut worker, glb_file("inward-box"));
    assert_eq!(log(&inward)[1], (Tone::Caution, "inward-box: inside out, turned"));
    assert!(!inward.status.glb_bad);
    // A file the reader refuses, and one that is not there: the scene is empty, the line tells why.
    let draco = open(&mut worker, glb_file("draco-box"));
    let why = "draco-box.glb: could not be read: KHR_draco_mesh_compression: Draco compression is not supported";
    assert_eq!((draco.status.glb.as_str(), draco.status.glb_bad, draco.status.objects), (why, true, 0));
    assert_eq!(log(&draco), [(Tone::Refused, why)]);
    let missing = open(&mut worker, glb_file("no-such-file"));
    assert!(missing.status.glb.starts_with("no-such-file.glb: could not be read: ") && missing.status.glb_bad, "{}", missing.status.glb);
    // The reader's warnings, after the load: a primitive of lines is skipped. The square's corners run (0, 0), (1, 0),
    // (0, 1), (1, 1): a strip covers it; a fan would fold its second triangle onto the first (`kendini-kesen`, T1.36).
    let dir = std::env::temp_dir().join(format!("tetra-viewer-objects-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let square = dir.join("square.glb");
    std::fs::write(&square, square_glb(r#"[{"attributes":{"POSITION":0},"mode":1},{"attributes":{"POSITION":0},"indices":1,"mode":5}]"#, &[0, 1, 2, 3], "")).unwrap();
    let warned = open(&mut worker, square.clone());
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(warned.status.glb.starts_with("square.glb: 1 node, 1 object, 1 accepted, 0 refused"), "{}", warned.status.glb);
    assert_eq!(log(&warned).last(), Some(&(Tone::Caution, "square.glb: square: primitive 0: mode 1 (lines) is skipped")));
}

#[test]
fn a_file_opened_keeps_the_options_of_the_panels() {
    let mut worker = Worker::spawn(Fill::NONE);
    // The panel's mode comes back after the file's objects are loaded in the rebuild mode, and its gap mode stays.
    worker.send(Command::Mode(UpdateMode::Rebuild));
    worker.send(Command::Gap(Gap::Level(2)));
    settle(&worker);
    open(&mut worker, glb_file("ball-through-wall"));
    worker.send(Command::Digest);
    assert_eq!(settle(&worker).status.digest_gapped, [1], "the ball has a gap");
    worker.send(Command::Slide { object: 1, sliders: [0.05, 0.0, 0.0, 0.0, 0.0, 0.0] });
    let step = settle(&worker);
    assert!(step.status.motion.starts_with("Step 1 · rebuilt · "), "{}", step.status.motion);
}

#[test]
fn a_file_opened_after_a_city_in_cells_takes_the_gap_before_its_objects() {
    // B-11 (T1.29): the cells go with their objects and leave an empty world of their seed without the gap mode. The
    // file opened then takes the panel's envelope before its objects, as in a world whose mode stays: its mesh is that
    // of the same calls on a `World`.
    let mut worker = Worker::spawn(Fill::NONE);
    let gap = Gap::Envelope(0.03);
    worker.send(Command::Gap(gap));
    worker.send(Command::Cells(Cells([2, 1])));
    worker.send(Command::City(City::boxes(CityLayout::Sunk, 9, 1)));
    settle(&worker);
    open(&mut worker, glb_file("ball-through-wall"));
    worker.send(Command::Digest);
    let opened = settle(&worker);
    assert_eq!(opened.status.digest_gapped, [1], "the ball has a gap");
    let mut world = World::new(1);
    let (level, width) = gap.mode();
    world.set_gap_mode(level, width.map(GapEnvelope::new)).unwrap();
    world.set_mode(UpdateMode::Rebuild);
    let inputs = tetra_viewer::glb::read(&std::fs::read(glb_file("ball-through-wall")).unwrap()).unwrap().parts().inputs;
    assert!(world.add_objects(inputs).iter().all(Result::is_ok));
    world.set_mode(UpdateMode::Local);
    assert_eq!(opened.status.digest, Some(world.mesh().digest()));
}

/// Adds a file's objects on the core thread; what came back.
fn add(worker: &mut Worker, path: std::path::PathBuf) -> Update {
    worker.send(Command::AddGlb(path));
    settle(worker)
}

#[test]
fn a_glb_file_added_to_the_scene_keeps_the_poses_and_tells_of_the_change() {
    let mut worker = Worker::spawn(Fill::NONE);
    let opened = open(&mut worker, glb_file("box"));
    let scene = opened.status.scene_epoch;
    assert_eq!(opened.status.object_line, "No change.");
    let list = opened.list.expect("a new scene's list");
    // The file's node is a group of one part: its row, then the box's lines (K102).
    assert!(list.from_top && list.lines.len() == 3 && list.lines[0].text == "box: 1 part, 1 accepted, 0 refused" && list.lines[1].text == "box: 8 vertices (8 input), 12 triangles, 6 facets, 12 constraint edges", "{list:?}");
    let moved = [0.2, 0.0, 0.0, 0.0, 10.0, 0.0];
    worker.send(Command::Slide { object: 0, sliders: moved });
    settle(&worker);
    // The needle stands inside the box: it is placed in the mesh as it is, the box keeps its pose.
    let added = add(&mut worker, glb_file("needle"));
    let s = &added.status;
    assert!(s.object_line.starts_with("needle.glb: 1 node, 1 object added · ") && s.object_line.contains(" ms · placed again: "), "{}", s.object_line);
    assert!(!s.object_bad);
    assert_eq!((s.objects, s.scene_epoch), (2, scene), "an addition is no new scene");
    assert_eq!(added.poses.as_deref(), Some(&[moved, REST][..]), "the other objects keep their poses");
    assert_eq!(added.names.as_deref(), Some(&["box".to_string(), "needle".to_string()][..]));
    let list = added.list.expect("the list made again");
    assert!(!list.from_top, "a change leaves the list where it was scrolled");
    assert_eq!(list.lines.iter().filter(|l| l.look == Look::Plain).count(), 2, "{list:?}");
    assert_eq!(added.log.last().map(|e| (e.tone, e.text.as_str())), Some((Tone::Notice, s.object_line.as_str())), "the notice comes last");
    assert!(!added.log_restart, "the log goes on");
}

#[test]
fn a_refused_object_and_an_unread_file_leave_the_scene() {
    let mut worker = Worker::spawn(Fill::NONE);
    open(&mut worker, glb_file("box"));
    // The box under its hierarchy of nodes is far outside the cube the first box fixed.
    let refused = add(&mut worker, glb_file("box-in-a-hierarchy"));
    assert_eq!((refused.status.object_line.as_str(), refused.status.object_bad, refused.status.objects), ("box-in-a-hierarchy.glb: 1 node, 0 objects added, 1 refused", true, 1));
    let entries = log(&refused);
    assert!(entries[0].0 == Tone::Refused && entries[0].1.starts_with("box: refused: cerceve-disi: box: "), "{entries:?}");
    assert_eq!(entries[1], (Tone::Notice, "box-in-a-hierarchy.glb: 1 node, 0 objects added, 1 refused"));
    let lines = refused.list.clone().expect("the list").lines;
    assert_eq!(lines.last().map(|l| (l.look, l.text.as_str())), Some((Look::Refused, entries[0].1)));
    let unread = add(&mut worker, glb_file("draco-box"));
    let why = "draco-box.glb: could not be read: KHR_draco_mesh_compression: Draco compression is not supported";
    assert_eq!((unread.status.object_line.as_str(), unread.status.object_bad, unread.status.objects), (why, true, 1));
    assert_eq!(log(&unread), [(Tone::Refused, why)]);
    assert!(unread.list.is_none(), "nothing changed");
}

#[test]
fn an_object_is_removed_marked_solid_and_given_its_own_width() {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Gap(Gap::Envelope(0.03)));
    open(&mut worker, glb_file("ball-through-wall"));
    // The wall marked solid: the shells beside it are built again.
    worker.send(Command::Solid { object: 0, solid: true });
    let solid = settle(&worker);
    assert!(solid.status.object_line.starts_with("wall: solid · gapped: ball · ") && solid.status.object_line.ends_with(" ms"), "{}", solid.status.object_line);
    assert_eq!((solid.status.solid.as_slice(), log(&solid).as_slice()), (&[0][..], &[(Tone::Notice, "wall: solid · gapped: ball")][..]));
    // The ball's own width, then the mode's again; a width the core refuses changes nothing.
    worker.send(Command::GapWidth { object: 1, width: Some(0.05) });
    let width = settle(&worker);
    assert!(width.status.object_line.starts_with("ball: w = 0.05 · gapped: ball · "), "{}", width.status.object_line);
    assert_eq!(width.status.widths, [(1, 0.05)]);
    worker.send(Command::GapWidth { object: 1, width: Some(-1.0) });
    let bad = settle(&worker);
    assert!(bad.status.object_bad && bad.status.object_line.starts_with("ball: refused: yarik-zarfi: ball: "), "{}", bad.status.object_line);
    assert_eq!((bad.log[0].tone, bad.status.widths.as_slice()), (Tone::Refused, &[(1, 0.05)][..]));
    worker.send(Command::GapWidth { object: 1, width: None });
    assert!(settle(&worker).status.object_line.starts_with("ball: the mode's w · gapped: ball · "));
    // The wall removed: the ball is placed again without it; its id stays, empty.
    worker.send(Command::RemoveObject(0));
    let removed = settle(&worker);
    let s = &removed.status;
    assert!(s.object_line.starts_with("wall removed · ") && s.object_line.contains(" · placed again: "), "{}", s.object_line);
    assert_eq!((s.removed.as_slice(), s.solid.as_slice(), s.objects), (&[0][..], &[][..], 2), "a removed object is no longer solid");
    let lines = removed.list.clone().expect("the list").lines;
    // The ball's group with its lines; the wall's group, with no object left, after it.
    assert!(lines.len() == 4 && lines[1].text.starts_with("ball: ") && lines[3].text == "wall: 1 part, 1 accepted, 0 refused; removed 1", "{lines:?}");
    assert_eq!(log(&removed).last().map(|e| e.1), Some(s.object_line.as_str()));
    // An object that is not there: refused, nothing changes.
    worker.send(Command::RemoveObject(0));
    let again = settle(&worker);
    assert!(again.status.object_bad && again.status.object_line.starts_with("wall: refused: nesne-yok: "), "{}", again.status.object_line);
}

#[test]
fn a_change_ends_the_sequence_and_a_large_scene_lists_its_sums() {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Sequence(MotionKind::BoxInBox));
    let loaded = settle(&worker);
    assert!(loaded.status.sequence.is_some());
    assert!(loaded.list.expect("the sequence's objects").lines.iter().all(|l| l.look == Look::Plain && l.text.contains(": ")));
    let added = add(&mut worker, glb_file("needle"));
    assert_eq!((added.status.sequence, added.status.sequence_line.as_str()), (None, ""), "an object change ends the sequence");
    // A city of more than 30 objects: a line of sums, and after a change the lines of the objects it placed.
    worker.send(Command::City(City::boxes(CityLayout::Apart, 40, 1)));
    let city = settle(&worker);
    let list = city.list.expect("the city's list");
    assert!(list.from_top && list.lines.len() == 1 && list.lines[0].look == Look::Sum && list.lines[0].text.starts_with("40 objects, in all: "), "{list:?}");
    worker.send(Command::RemoveObject(5));
    let removed = settle(&worker);
    let lines = removed.list.expect("the list").lines;
    assert!(lines[0].look == Look::Sum && lines[0].text.starts_with("39 objects, in all: "), "{lines:?}");
}

/// The leaves of B-19's tree opened with the window's envelope, w = 0.1 (K101, K102; docs/mimari/girdi-parcalari.md
/// "7."): the node's 96 parts are its objects, 4 of them turned; the envelope swallows the leaves another leaf touches
/// (T1.35), and the line and the log tell them, a few by name and all counted by their rule.
#[test]
fn the_parts_of_a_node_and_those_out_of_the_mesh_go_to_the_line_and_the_log() {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Gap(Gap::Envelope(0.1)));
    settle(&worker);
    let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/test/fixtures/parcalar/yapraklar.glb");
    let opened = open(&mut worker, file);
    let s = &opened.status;
    assert!(s.glb.starts_with("yapraklar.glb: 1 node, 96 objects, 96 accepted, 0 refused; flipped 4; out of the mesh 42; placement "), "{}", s.glb);
    assert_eq!(s.objects, 96);
    let entries = log(&opened);
    assert!(entries.contains(&(Tone::Caution, "foliage-1: 4 parts were flipped")), "{entries:?}");
    let out: Vec<&str> = entries.iter().filter(|e| e.0 == Tone::Unmeshed).map(|e| e.1).collect();
    assert_eq!(out.len(), 6, "{out:?}");
    assert!(out[..5].iter().all(|e| e.starts_with("foliage-1/") && e.contains(": out of the mesh: yarik-bos: ")), "{out:?}");
    assert_eq!(out[5], "… and 37 more objects out of the mesh; all by rule: yarik-bos 42");
}

/// The groups of a file opened go to the panels with the names; the object the Objects panel selects has its lines in
/// the status, in its group (T1.34b). A scene of more than 30 objects lists the row of the node under the line of sums.
#[test]
fn the_panels_get_the_groups_and_the_lines_of_the_selected_part() {
    let mut worker = Worker::spawn(Fill::NONE);
    let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/test/fixtures/parcalar/yapraklar.glb");
    let opened = open(&mut worker, file);
    let groups = opened.groups.expect("the groups come with the names");
    assert_eq!((groups.len(), groups[0].name.as_str(), groups[0].objects.len(), groups[0].turned), (1, "foliage-1", 96, 4));
    let list = opened.list.expect("a new list");
    let shape: Vec<(Look, Option<u32>)> = list.lines.iter().map(|l| (l.look, l.group)).collect();
    assert_eq!(shape, [(Look::Sum, None), (Look::Group, Some(0))]);
    assert_eq!(list.lines[1].text, "foliage-1: 96 parts, 96 accepted, 0 refused; flipped 4");
    assert!(opened.status.focus.is_empty());
    worker.send(Command::Focus(Some(12)));
    let focused = settle(&worker);
    let focus = &focused.status.focus;
    assert_eq!(focus.iter().map(|l| l.group).collect::<Vec<_>>(), [Some(0), Some(0)]);
    assert!(focus[0].text.starts_with("foliage-1/12: ") && focus[1].text.starts_with("  edges: "), "{focus:?}");
    // An object of no group has none.
    let boxes = open(&mut worker, glb_file("ball-through-wall"));
    assert!(boxes.status.focus.is_empty() && boxes.groups.is_some_and(|g| g.len() == 2));
}
