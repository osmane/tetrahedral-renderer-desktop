//! The draw data against its oracle (docs/mimari/kabuk.md "6."): the viewer reads the mesh and the objects'
//! representations itself, and every array it writes must be what the core's packets hold
//! (`tetra::inspect::draw_packet`, `surface_packet`; kaynak:docs/mimari/goruntuleyici.md "Çizim paketi", "Yüzey
//! paketi"), read the way the source project's viewer reads them.

use std::collections::BTreeMap;

use tetra::inspect::{self, header, surface_header};
use tetra::scenes::{City, CityLayout, MotionKind, SceneKind, motion_scene};
use tetra_viewer::draw::{EDGE_WORDS, Fill, MARKED_WORDS, SEGMENT_WORDS, TRIANGLE_WORDS, mesh_draw};
use tetra_viewer::session::{Request, Session, Up, city_requests, measured_step, middle_object};

const NONE: u32 = u32::MAX;

/// `count` words of a packet from the start its header field gives.
fn array(packet: &[u32], field: usize, count: u32) -> &[u32] {
    let start = packet[field] as usize;
    &packet[start..start + count as usize]
}

/// Compares every array of the draw data of the session's world with the packets. Returns what the scene held, for
/// the caller to check that it had what it was built for: [marked faces, curve subsegments, shared facets, objects
/// out of the mesh, owner sets].
fn check(session: &Session, scene: &str) -> [usize; 5] {
    let world = session.world();
    let draw = mesh_draw(world, Fill::ALL);
    let (mut mesh, mut surface) = (Vec::new(), Vec::new());
    inspect::draw_packet(world.mesh(), &mut mesh);
    inspect::surface_packet(world, &mut surface);

    let vertices = mesh[header::VERTICES];
    assert_eq!(draw.mesh[draw.positions.clone()], *array(&mesh, header::POSITIONS, 3 * vertices), "{scene}: the mesh's positions");
    assert_eq!(draw.mesh[draw.edges.clone()], *array(&mesh, header::EDGE_LIST, EDGE_WORDS as u32 * mesh[header::EDGES]), "{scene}: the edges and their degrees");
    assert_eq!(draw.tet_count, mesh[header::TETS] as usize, "{scene}: the tets counted");
    assert_eq!(draw.mesh[draw.marked.clone()], *array(&mesh, header::MARKED_LIST, MARKED_WORDS as u32 * mesh[header::MARKED]), "{scene}: the marked faces");
    let segments = array(&mesh, header::SEGMENT_LIST, SEGMENT_WORDS as u32 * mesh[header::SEGMENTS]);
    assert_eq!(draw.mesh[draw.segments.clone()], *segments, "{scene}: the constraint segments");
    let curves = segments.chunks(SEGMENT_WORDS).filter(|s| s[2] & 8 != 0).count();
    assert_eq!(draw.curves, curves, "{scene}: the subsegments of intersection curves");
    assert_eq!(draw.mesh[draw.flags.clone()], *array(&mesh, header::VERTEX_FLAGS, vertices), "{scene}: the vertices' flags");
    assert_eq!(draw.mesh.len(), draw.flags.end, "nothing else is in the mesh's words");

    // The surfaces, as the source project's viewer draws them: a shared facet once, from its first owner; a triangle
    // in the hue of its facet's rest facet (the first triangle's; its own facet if that was dropped at rest).
    let positions = array(&surface, surface_header::POSITIONS, 3 * surface[surface_header::VERTICES]);
    let triangles = array(&surface, surface_header::TRIANGLE_LIST, 8 * surface[surface_header::TRIANGLES]);
    let mut first_owner = Vec::new();
    let mut at = surface[surface_header::SHARED_LIST] as usize;
    for _ in 0..surface[surface_header::SHARED] {
        first_owner.push(surface[at + 1]);
        at += 1 + 2 * surface[at] as usize;
    }
    let mut rest: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for t in triangles.chunks(8) {
        rest.entry((t[4], t[3])).or_insert(if t[6] == NONE { t[3] } else { t[6] });
    }
    let drawn: Vec<u32> = triangles.chunks(8).filter(|t| t[7] == NONE || first_owner[t[7] as usize] == t[4]).flat_map(|t| [t[0], t[1], t[2], t[4], rest[&(t[4], t[3])], 0]).collect();
    assert_eq!(draw.surface[draw.triangles.clone()], drawn, "{scene}: the surfaces' triangles");
    assert_eq!(draw.triangle_count(), drawn.len() / TRIANGLE_WORDS);
    assert_eq!(draw.surface[draw.surface_segments.clone()], *array(&surface, surface_header::SEGMENT_LIST, 3 * surface[surface_header::SEGMENTS]), "{scene}: the surfaces' constraint edges");

    // The objects out of the mesh: their positions follow the representations', their triangles name them there.
    let mut at = surface[surface_header::UNMESHED_LIST] as usize;
    let out_of_mesh = surface[at] as usize;
    at += 1;
    let (mut expected_positions, mut expected_triangles) = (positions.to_vec(), Vec::new());
    for _ in 0..out_of_mesh {
        let [object, v, t] = [surface[at], surface[at + 1], surface[at + 2]];
        let base = (expected_positions.len() / 3) as u32;
        at += 3;
        expected_positions.extend(&surface[at..at + 3 * v as usize]);
        at += 3 * v as usize;
        for triangle in surface[at..at + 4 * t as usize].chunks(4) {
            expected_triangles.extend([triangle[0] + base, triangle[1] + base, triangle[2] + base, object, triangle[3], 0]);
        }
        at += 4 * t as usize;
    }
    assert_eq!(draw.surface[draw.surface_positions.clone()], expected_positions, "{scene}: the surfaces' positions");
    assert_eq!(draw.surface[draw.unmeshed.clone()], expected_triangles, "{scene}: the objects out of the mesh");
    assert_eq!((draw.creases.start, draw.surface.len()), (draw.unmeshed.end, draw.creases.end), "the creases close the surfaces' words");
    assert_eq!(draw.creases.is_empty(), out_of_mesh == 0);
    assert_eq!(draw.buffer_bytes(), 4 * (draw.mesh.len() + draw.surface.len()));
    [mesh[header::MARKED] as usize, curves, first_owner.len(), out_of_mesh, mesh[header::OWNER_SETS] as usize]
}

fn city(layout: CityLayout, objects: u32) -> (Session, City) {
    let city = City::boxes(layout, objects, 1);
    let mut session = Session::new(city.seed);
    for request in city_requests(&city, Up::Y) {
        session.handle(request).unwrap();
    }
    (session, city)
}

#[test]
fn a_city_with_contacts_and_a_step() {
    // The boxes stand on the floor: facets shared by two objects, drawn once.
    let (mut session, city) = city(CityLayout::Grounded, 9);
    let [marked, _, shared, out, _] = check(&session, "grounded");
    assert!(marked > 100 && shared >= 9 && out == 0, "{marked} marked faces, {shared} shared facets");
    let object = middle_object(session.world(), &city).unwrap();
    session.handle(Request::SetPoses(measured_step(object, 3, Up::Y))).unwrap();
    check(&session, "grounded, stepped");
}

#[test]
fn a_city_with_crossings_and_scene_points() {
    // The boxes sink into the floor: intersection curves. The scene points add vertices that no object holds.
    let (mut session, _) = city(CityLayout::Sunk, 9);
    session.handle(Request::PointScene { kind: SceneKind::Random, size: 60, extra: 0 }).unwrap();
    let [_, curves, _, out, owners] = check(&session, "sunk");
    assert!(curves >= 9 * 4 && out == 0 && owners >= 3, "{curves} curve subsegments, {owners} owner sets");
}

#[test]
fn an_object_out_of_the_mesh() {
    // The measurement's hook: the placement of the middle box fails at both rungs, so the step leaves it out.
    let (mut session, city) = city(CityLayout::Apart, 9);
    let object = middle_object(session.world(), &city).unwrap();
    session.handle(Request::FailNextStep { object, first: true, second: true }).unwrap();
    session.handle(Request::SetPoses(measured_step(object, 1, Up::Y))).unwrap();
    assert_eq!(session.world().unmeshed().len(), 1);
    let [_, _, _, out, _] = check(&session, "a box out of the mesh");
    assert_eq!(out, 1);
    let draw = mesh_draw(session.world(), Fill::ALL);
    assert_eq!((draw.triangle_count(), draw.unmeshed.len() / TRIANGLE_WORDS), (8 * 12, 12));
    assert_eq!(draw.creases.len() / 2, 12, "the twelve edges of the box, without its faces' diagonals");
}

#[test]
fn objects_that_pass_through_each_other() {
    // Two icospheres on their way through each other: a common inside (an owner set of two objects), curves.
    let scene = motion_scene(MotionKind::BallsThrough, 100);
    let mut session = Session::new(scene.seed);
    session.handle(Request::AddObjects(scene.objects.clone())).unwrap();
    // Every sixth step is checked, until one is checked where they cross.
    let mut crossing = None;
    for (k, step) in scene.steps.iter().enumerate() {
        session.handle(Request::SetPoses(step.clone())).unwrap();
        if k % 6 == 5 {
            let held = check(&session, &format!("balls through, step {}", k + 1));
            if held[1] > 0 && held[4] >= 4 {
                crossing = Some(k + 1);
                break;
            }
        }
    }
    assert!(crossing.is_some(), "a checked step has the two objects crossing");
}

#[test]
fn the_shells_of_the_gap_mode() {
    // T0.6c: a sequence whose objects cross, with the gap mode on at a cell level and with the envelope (whose kept
    // facets spread over several input triangles). A shell is drawn by its pieces, as the surface packet gives it.
    for (kind, level, width, step) in [(MotionKind::WallCrossing, 2, None, 20), (MotionKind::BallsThrough, 0, Some(1.0 / 32.0), 40), (MotionKind::CylinderTwoBoxes, 0, Some(0.03), 30)] {
        let scene = motion_scene(kind, 100);
        let mut session = Session::new(scene.seed);
        session.handle(Request::AddObjects(scene.objects.clone())).unwrap();
        session.handle(Request::SetGap { level: Some(level), width }).unwrap();
        session.handle(Request::SetPoses(scene.steps[step - 1].clone())).unwrap();
        let world = session.world();
        let shells = world.gapped();
        assert!(!shells.is_empty(), "{}: an object has a gap at step {step}", kind.name());
        check(&session, &format!("{}, gap level {level}, envelope {width:?}, step {step}", kind.name()));
        // The pieces are no fewer than the shells' triangles, and some lie beyond the shells' vertices.
        let draw = mesh_draw(world, Fill { surfaces: true, ..Fill::NONE });
        let own: usize = shells.iter().map(|&o| world.representation(o).triangles.len()).sum();
        let pieces = draw.surface[draw.triangles.clone()].chunks(TRIANGLE_WORDS).filter(|t| shells.contains(&t[3])).count();
        assert!(pieces >= own, "{}: {pieces} pieces, {own} triangles of the shells", kind.name());
    }
}

#[test]
fn only_the_arrays_asked_for_are_filled() {
    let (session, _) = city(CityLayout::Grounded, 4);
    let world = session.world();
    let none = mesh_draw(world, Fill::NONE);
    assert!(none.mesh.is_empty() && none.surface.is_empty() && none.tet_count == world.mesh().tet_count());
    let edges = mesh_draw(world, Fill { edges: true, ..Fill::NONE });
    assert!(!edges.positions.is_empty() && edges.edge_count() > 0 && edges.surface.is_empty());
    assert_eq!(edges.mesh.len(), edges.positions.len() + edges.edges.len(), "the positions and the edges alone");
    let surfaces = mesh_draw(world, Fill { surfaces: true, ..Fill::NONE });
    assert!(surfaces.mesh.is_empty() && surfaces.triangle_count() > 0);
    let all = mesh_draw(world, Fill::ALL);
    assert_eq!(all.mesh[all.edges.clone()], edges.mesh[edges.edges.clone()]);
    assert_eq!(all.surface, surfaces.surface);
}
