//! A scene opened without its tet mesh on the core thread (T1.38; docs/mimari/agsiz-sahne.md): its objects are prepared,
//! drawn as surfaces without any array of the mesh, listed and counted; the work that needs the mesh is refused and
//! changes nothing; "Tet ağını kur" builds the mesh and the scene stays the panels' (its number does not change). The
//! mesh the button builds is checked in tests/same_mesh.rs.

mod common;

use common::{glb_dir, glb_file, settle};
use tetra::scenes::{City, CityLayout};
use tetra_viewer::draw::{Fill, TRIANGLE_WORDS};
use tetra_viewer::log::Tone;
use tetra_viewer::motion::Gap;
use tetra_viewer::objects::{Look, envelope_text};
use tetra_viewer::worker::{Command, Update, Worker};

fn meshless() -> Worker {
    let mut worker = Worker::spawn(Fill { model: true, ..Fill::ALL });
    worker.send(Command::Meshless(true));
    worker
}

#[test]
fn a_glb_file_opens_without_its_mesh_and_the_button_builds_it() {
    let mut worker = meshless();
    worker.send(Command::Gap(Gap::Envelope(0.1)));
    worker.send(Command::OpenGlb(glb_dir().join("../parcalar/yapraklar.glb")));
    let opened = settle(&worker);
    let s = &opened.status;
    // The leaves: one node of 96 parts (K102), counted as the button's strip counts them.
    assert_eq!(s.bare.map(|b| (b.nodes, b.inputs, b.refused, b.triangles)), Some((1, 96, 0, 200)));
    assert_eq!((s.objects, s.tets, s.vertices, s.cells), (96, 0, 0, 1));
    assert!(s.glb.starts_with("yapraklar.glb: 1 node, 96 objects, 96 accepted, 0 refused; flipped 4; opening ") && s.glb.contains(" ms, preprocessing ") && s.glb.ends_with(" ms; tet mesh not built"), "{}", s.glb);
    assert_eq!(s.gap_line, "envelope, w = 0.1; applied once the tet mesh is built");
    assert!(opened.log_restart && opened.log[0].tone == Tone::Notice && opened.log[0].text.starts_with("yapraklar.glb opened, tet mesh not built: "), "{:?}", opened.log);
    // Drawn: the surfaces and the model's faces, no array of the mesh.
    let draw = opened.mesh.expect("the draw data");
    assert!(draw.mesh.is_empty() && draw.tet_count == 0 && draw.edge_count() == 0);
    assert!(draw.triangle_count() >= s.triangles && !draw.surface_segments.is_empty(), "{} triangles drawn", draw.triangle_count());
    let objects: std::collections::BTreeSet<u32> = draw.surface[draw.triangles.clone()].as_chunks::<TRIANGLE_WORDS>().0.iter().map(|t| t[3]).collect();
    assert_eq!(objects.len(), 96);
    assert!(draw.model.as_ref().is_some_and(|m| m.faces() > 0));
    // Listed: the node's row and a report of each part, no placement.
    let list = opened.list.expect("the list");
    assert!(list.from_top && list.lines[0].look == Look::Sum && list.lines[0].text.starts_with("96 objects, in all: ") && list.lines[1].look == Look::Group, "{:?}", &list.lines[..2]);
    assert!(list.lines.iter().all(|l| !l.text.starts_with("  edges: ")), "no placement without the mesh");
    assert_eq!(opened.names.as_ref().map(Vec::len), Some(96));
    assert_eq!(opened.groups.as_ref().map(Vec::len), Some(1));
    let scene = s.scene_epoch;
    // The work that needs the mesh is refused and changes nothing.
    worker.send(Command::Solid { object: 0, solid: true });
    worker.send(Command::Audit(2));
    let refused = settle(&worker);
    assert_eq!(refused.log.iter().filter(|e| e.tone == Tone::Refused && e.text.contains("tet mesh not built")).count(), 2, "{:?}", refused.log);
    assert!(refused.status.solid.is_empty() && refused.status.bare.is_some());
    // The button: the mesh of the load, the scene's number kept.
    worker.send(Command::BuildMesh);
    let built = settle(&worker);
    let s = &built.status;
    assert!(s.bare.is_none() && s.tets > 0 && s.objects > 0);
    assert_eq!(s.scene_epoch, scene, "building the mesh is no new scene");
    assert!(s.glb.starts_with("yapraklar.glb: 1 node, 96 objects, ") && s.glb.contains("; placement "), "{}", s.glb);
    assert!(built.log.iter().any(|e| e.text.starts_with("yapraklar.glb loaded: ")), "{:?}", built.log);
    let draw = built.mesh.expect("the draw data of the mesh");
    assert!(!draw.mesh.is_empty() && draw.tet_count == s.tets);
}

#[test]
fn a_file_added_before_the_mesh_is_prepared_with_the_scenes_mapping() {
    let mut worker = meshless();
    worker.send(Command::OpenGlb(glb_file("box")));
    let opened = settle(&worker);
    let scene = opened.status.scene_epoch;
    // The box under its hierarchy of nodes is far outside the cube the first box fixed: refused as the mesh refuses it.
    worker.send(Command::AddGlb(glb_file("box-in-a-hierarchy")));
    let refused = settle(&worker);
    let s = &refused.status;
    assert!(s.object_line.starts_with("box-in-a-hierarchy.glb: 1 node, 0 objects added, 1 refused; preprocessing ") && s.object_bad, "{}", s.object_line);
    assert!(refused.log.iter().any(|e| e.tone == Tone::Refused && e.text.starts_with("box: refused: cerceve-disi: box: ")), "{:?}", refused.log);
    assert_eq!((s.objects, s.scene_epoch, s.bare.map(|b| (b.inputs, b.refused))), (1, scene, Some((2, 1))));
    worker.send(Command::AddGlb(glb_file("needle")));
    let added = settle(&worker);
    assert_eq!((added.status.objects, added.status.scene_epoch), (2, scene), "an addition is no new scene");
    assert_eq!(added.names.as_deref(), Some(&["box".to_string(), "needle".to_string()][..]));
    assert!(!added.list.expect("the list").from_top);
    // A new scene ends the one before its mesh: a city opens without its mesh too, a sequence with it.
    worker.send(Command::City(City::boxes(CityLayout::Apart, 4, 1)));
    let city = settle(&worker);
    assert!(city.status.bare.is_some() && city.status.city.starts_with("4 objects, 4 accepted, 0 refused; opening ") && city.status.glb.is_empty(), "{}", city.status.city);
    assert_ne!(city.status.scene_epoch, scene);
    worker.send(Command::Sequence(tetra::scenes::MotionKind::BoxInBox));
    let sequence = settle(&worker);
    assert!(sequence.status.bare.is_none() && sequence.status.tets > 0);
}

/// The AI view's model without the tet mesh (T1.38c; agsiz-sahne.md "7."): the faces the core gives it are those of
/// the same scene with its mesh in the apart city with its floor, whose objects touch nothing, in the gap modes off,
/// the training's envelope and the window's; so the model lists the same faces for the same camera. The z-buffer
/// camera's eye inside a box is told.
#[test]
fn the_models_faces_without_the_mesh_are_those_with_it() {
    let city = City::boxes(CityLayout::ApartFloor, 100, 1);
    let faces = |meshless: bool, gap: Gap| {
        let mut worker = Worker::spawn(Fill { model: true, ..Fill::NONE });
        worker.send(Command::Meshless(meshless));
        worker.send(Command::Gap(gap));
        worker.send(Command::City(city));
        let update: Update = settle(&worker);
        assert_eq!(update.status.bare.is_some(), meshless);
        (worker, update.mesh.and_then(|m| m.model).expect("the model's faces"))
    };
    for gap in [Gap::Off, Gap::Envelope(0.01), Gap::Envelope(0.1)] {
        let (mut bare, without) = faces(true, gap);
        let (_, with) = faces(false, gap);
        assert!(without.faces() > 600, "{gap:?}: {} faces", without.faces());
        assert!(without == with, "{gap:?}: the faces differ");
        // The cube's corner is outside every object.
        bare.send(Command::Inside(Some([-0.49, 0.49, -0.49])));
        assert!(!settle(&bare).status.inside);
    }
    // The middle of an object (a convex box or ball), from its draw data's surface: inside.
    let mut worker = meshless();
    worker.send(Command::City(city));
    let opened = settle(&worker);
    let draw = opened.mesh.expect("the draw data");
    let at = |v: u32| [0, 1, 2].map(|k| f32::from_bits(draw.surface[draw.surface_positions.start + 3 * v as usize + k]) as f64);
    let ids: Vec<u32> = draw.surface[draw.triangles.clone()].as_chunks::<TRIANGLE_WORDS>().0.iter().filter(|t| t[3] == 1).flat_map(|t| [t[0], t[1], t[2]]).collect();
    let middle = [0, 1, 2].map(|k| ids.iter().map(|&v| at(v)[k]).sum::<f64>() / ids.len() as f64);
    worker.send(Command::Inside(Some(middle)));
    assert!(settle(&worker).status.inside, "{middle:?}");
    worker.send(Command::Inside(None));
    assert!(!settle(&worker).status.inside);
}

/// The counts and the envelope's warning (T1.38d; agsiz-sahne.md "8."): the leaves are one node of 96 objects and 200
/// triangles. At the window's w = 0.1 most of their open parts are small beside the envelope: the strip's numbers and
/// the log warn and suggest a narrower width; at w = 0.01, and with the gap off, they do not. The core never changes
/// the Gap section's mode.
#[test]
fn the_leaves_warn_of_the_envelope_at_the_windows_width() {
    let mut worker = meshless();
    worker.send(Command::Gap(Gap::Envelope(0.1)));
    worker.send(Command::OpenGlb(glb_dir().join("../parcalar/yapraklar.glb")));
    let wide = settle(&worker);
    let b = wide.status.bare.expect("without the mesh");
    assert_eq!((b.nodes, b.inputs, b.refused, b.triangles, b.width), (1, 96, 0, 200, Some(0.1)));
    assert!(b.envelope.warns() && b.envelope.open == 96, "{:?}", b.envelope);
    let text = envelope_text(0.1, &b.envelope).expect("the warning");
    assert!(text.starts_with("Envelope w = 0.1: ") && text.contains(" of 96 open parts ") && text.ends_with(" Suggested w = 0.01."), "{text}");
    assert!(wide.log.iter().any(|e| e.tone == Tone::Caution && e.text == text), "{:?}", wide.log);
    for gap in [Gap::Envelope(0.01), Gap::Off] {
        worker.send(Command::Gap(gap));
        let narrow = settle(&worker);
        let b = narrow.status.bare.expect("without the mesh");
        assert!(b.width.is_none_or(|w| envelope_text(w, &b.envelope).is_none()), "{gap:?}: {:?}", b.envelope);
        assert!(!narrow.log.iter().any(|e| e.tone == Tone::Caution), "{gap:?}: {:?}", narrow.log);
        assert_eq!(narrow.status.bare.map(|b| b.width), Some(if gap == Gap::Off { None } else { Some(0.01) }));
    }
}
