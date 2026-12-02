//! The tet mesh camera (docs/mimari/kabuk.md "5.", "6."; kaynak:docs/mimari/gorunen-yuzeyler.md).
//!
//! The same input gives the same view (K10): the rows of tools/test/fixtures/kamera.txt were written through the C
//! interface of the source project (world_new, world_add_objects, world_scene and world_build, world_camera_view) and
//! are replayed here as the viewer's requests; the camera packet of every row must hash as it is pinned, and so must
//! what the view sees whatever its cells (T1.5a: the visible parts and the components). The draw data
//! of a view is read from that packet, and is checked against it; so is what the GPU oracle draws its images from.
//!
//! The camera of the panel lives on the core thread: it holds its eye by its key, is aimed at the centre from where
//! the eye is, and its view follows the changes of the mesh.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::settle;
use tetra::grid::S;
use tetra::inspect::camera_header as header;
use tetra::scenes::{City, CityLayout, MotionKind, ObjectKind, SceneKind, motion_scene, object_scene};
use tetra::visibility::{self, Camera, CornerKey, PartView, PlaneKey};
use tetra_viewer::camera::{Aim, CameraAsk, EyeAsk, Scene, Tracked};
use tetra_viewer::draw::{ColorVertex, Fill, ViewCounts, mesh_draw, view_draw};
use tetra_viewer::measure::view_phases;
use tetra_viewer::oracle::oracle_draw;
use tetra_viewer::session::{Cells, Done, Eye, Request, Session, Up, ViewSpec, city_requests, measured_step};
use tetra_viewer::worker::{CITY_LIVE_VIEW, Command, Worker};

const CAMERA: &str = include_str!("../../../tools/test/fixtures/kamera.txt");

/// The thread counts the views of the fixture are taken on (the acceptance of T1.1).
const VIEW_THREADS: [usize; 4] = [1, 2, 6, 12];

/// FNV-1a (32 bits) over the words as little-endian u32: the hash of tools/test/fixtures/kamera.txt.
fn fnv32(words: &[u32]) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in words.iter().flat_map(|w| w.to_le_bytes()) {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}

/// The words of a plane's key (`parts_words`).
fn plane_words(key: PlaneKey, out: &mut Vec<u32>) {
    match key {
        PlaneKey::Edge { object, ends } => out.extend([0, object, ends[0], ends[1]]),
        PlaneKey::Frustum(i) => out.extend([1, i as u32]),
        PlaneKey::Other(x) => out.extend([2, x as u32, (x >> 32) as u32]),
    }
}

/// The visible parts of the session's last view as words (T1.5a; K17): what is seen, whatever the cells. By facet: its
/// owners with the side each is seen from, its rings, and each corner's key and display position (f32, as the packet
/// gives it).
fn parts_words(session: &Session) -> Vec<u32> {
    let mut out = Vec::new();
    for part in session.parts().parts() {
        out.extend([part.facet, part.owners.len() as u32, part.rings.len() as u32]);
        for &(object, inside) in &part.owners {
            out.extend([object, inside as u32]);
        }
        for ring in &part.rings {
            out.push(ring.len() as u32);
            for corner in ring {
                match corner.key {
                    CornerKey::Vertex { object, index } => out.extend([0, object, index]),
                    CornerKey::Planes([a, b]) => {
                        out.push(1);
                        plane_words(a, &mut out);
                        plane_words(b, &mut out);
                    }
                }
                out.extend(corner.position.map(|c| ((c / S as f64 - 0.5) as f32).to_bits()));
            }
        }
    }
    out
}

/// The oracle of what a view sees (T1.5a): the visible parts' words and hash (`parts_words`), then the view's
/// components, conflicts, witness rays and unresolved components.
fn seen(session: &Session) -> String {
    let words = parts_words(session);
    let s = session.viewed().expect("a view").stats;
    format!("{} {} {} {} {} {}", words.len(), fnv32(&words), s.components, s.conflicts, s.witnesses, s.unresolved)
}

/// Three f32 of a packet from a word on.
fn point(packet: &[u32], at: usize) -> [f32; 3] {
    [0, 1, 2].map(|k| f32::from_bits(packet[at + k]))
}

/// The draw data of the session's view against its camera packet `p`, read the way the source project's viewer
/// reads it. Returns the sizes of the view.
fn check_draw(session: &Session, p: &[u32], row: &str) -> ViewCounts {
    let draw = view_draw(session).expect("the session has a view");
    // A cell of n corners is a fan of n - 2 triangles from its first corner.
    let cells: Vec<&[u32]> = p[p[header::CELL_LIST] as usize..][..4 * p[header::CELLS] as usize].chunks(4).collect();
    assert_eq!(draw.cells.len(), cells.iter().map(|c| 3 * (c[2] as usize - 2)).sum::<usize>(), "{row}: the cells' triangles");
    let (mut vertex, mut corner) = (0, p[header::CELL_CORNER_LIST] as usize);
    for cell in &cells {
        let corners = cell[2] as usize;
        for k in 1..corners - 1 {
            let fan: Vec<[f32; 3]> = draw.cells[vertex..vertex + 3].iter().map(|v| v.position).collect();
            assert_eq!(fan, [0, k, k + 1].map(|i| point(p, corner + 3 * i)), "{row}: a cell's fan");
            assert!(draw.cells[vertex..vertex + 3].iter().all(|v| v.color == draw.cells[vertex].color && v.color[3] == 255));
            vertex += 3;
        }
        corner += 3 * corners;
    }
    // The lines: every edge of every ring, then the traces, then the silhouettes.
    let (ring_corners, traces, silhouettes) = (p[header::RING_CORNERS] as usize, p[header::TRACES] as usize, p[header::SILHOUETTES] as usize);
    assert_eq!(draw.lines.len(), 2 * (ring_corners + traces + silhouettes), "{row}: the lines");
    let (mut line, mut first) = (0, p[header::RING_CORNER_LIST] as usize);
    for &corners in &p[p[header::RING_LIST] as usize..][..p[header::RINGS] as usize] {
        let corners = corners as usize;
        for i in 0..corners {
            let ends = [draw.lines[line].position, draw.lines[line + 1].position];
            assert_eq!(ends, [point(p, first + 3 * i), point(p, first + 3 * ((i + 1) % corners))], "{row}: an edge of a ring");
            line += 2;
        }
        first += 3 * corners;
    }
    for t in 0..traces {
        let at = p[header::TRACE_LIST] as usize + 7 * t + 1;
        assert_eq!([draw.lines[line].position, draw.lines[line + 1].position], [point(p, at), point(p, at + 3)], "{row}: a trace");
        line += 2;
    }
    // A silhouette names its vertices: they are where the mesh's draw data puts them.
    let mesh = mesh_draw(session.world(), Fill { vertices: true, ..Fill::NONE });
    for &v in &p[p[header::SILHOUETTE_LIST] as usize..][..2 * silhouettes] {
        assert_eq!(draw.lines[line].position, point(&mesh.mesh, mesh.positions.start + 3 * v as usize), "{row}: an end of a silhouette");
        line += 1;
    }
    // The frustum: four rays from the eye, each followed by an edge of the loop of their ends.
    let camera = draw.camera.expect("the camera of the view");
    let eye = point(p, p[header::FRUSTUM] as usize);
    assert_eq!(camera.eye, eye, "{row}");
    assert_eq!(draw.frustum.len(), 16);
    for (k, ray) in draw.frustum.chunks(4).enumerate() {
        let end = |i: usize| point(p, p[header::FRUSTUM] as usize + 3 * (1 + i % 4));
        assert_eq!([ray[0].position, ray[1].position, ray[2].position, ray[3].position], [eye, end(k), end(k), end(k + 1)], "{row}: the frustum");
    }
    let spec = session.viewed().unwrap().spec;
    assert_eq!((camera.look, camera.up, camera.angle, camera.aspect), (spec.look.map(|c| c as f32), spec.up.map(|c| c as f32), spec.angle as f32, spec.aspect as f32));
    let parts = p[p[header::PART_LIST] as usize..][..6 * p[header::PARTS] as usize].chunks(6);
    let counts = ViewCounts { parts: p[header::PARTS] as usize, inner: parts.filter(|part| part[4] == 1).count(), rings: p[header::RINGS] as usize, cells: cells.len(), traces, silhouettes };
    assert_eq!(draw.counts, counts, "{row}: the sizes of the view");

    // What the GPU oracle draws: the cells as the view draws them and the triangles the surfaces layer draws, each
    // with the id of its facet. A cell's id is one the surfaces have: a cell of a facet several objects share takes
    // the id of the owner that draws the facet.
    let oracle = oracle_draw(session).expect("the oracle's draw data");
    assert_eq!(oracle.camera, camera, "{row}");
    assert!(oracle.cells.iter().map(|v| v.position).eq(draw.cells.iter().map(|v| v.position)), "{row}: the oracle's cells");
    let surfaces = mesh_draw(session.world(), Fill { surfaces: true, ..Fill::NONE });
    assert_eq!(oracle.surfaces.len(), 3 * surfaces.triangle_count(), "{row}: the oracle's surfaces");
    let ids: BTreeSet<[u8; 4]> = oracle.surfaces.iter().map(|v| v.color).collect();
    assert!(!ids.contains(&[0; 4]) && oracle.cells.iter().all(|v| ids.contains(&v.color)), "{row}: the ids of the cells are ids of the surfaces");
    assert!(oracle.surfaces.chunks(3).chain(oracle.cells.chunks(3)).all(|t| t[0].color == t[1].color && t[1].color == t[2].color));
    counts
}

#[test]
fn the_views_of_the_fixture_and_their_draw_data() {
    let (mut rows, mut inner, mut traces, mut silhouettes) = (0, 0, 0, 0);
    for row in CAMERA.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let f: Vec<&str> = row.split_whitespace().collect();
        let [seed, points, eye] = [1, 2, 3].map(|i| f[i].parse::<u32>().unwrap());
        let p: Vec<f64> = f[4..12].iter().map(|x| x.parse().unwrap()).collect();
        // An object scene by its kind, or "m" and a motion kind: its objects at rest.
        let objects = match f[0].strip_prefix('m') {
            Some(m) => motion_scene(MotionKind::from_code(m.parse().unwrap()).unwrap(), 1).objects,
            None => object_scene(ObjectKind::from_code(f[0].parse().unwrap()).unwrap(), 0, 1),
        };
        let mut session = Session::new(seed as u64);
        match session.handle(Request::AddObjects(objects)).unwrap() {
            Done::Objects { accepted, .. } => assert!(!accepted.is_empty(), "{row}"),
            other => panic!("{row}: {other:?}"),
        }
        session.handle(Request::PointScene { kind: SceneKind::Random, size: points, extra: 0 }).unwrap();
        let before = session.world().mesh().digest();
        let spec = ViewSpec { eye: visibility::Eye::Vertex(eye), look: [p[0], p[1], p[2]], up: [p[3], p[4], p[5]], angle: p[6], aspect: p[7] };
        // The view does not depend on the threads its wedges are traced on (T1.1b).
        for threads in VIEW_THREADS {
            session.set_view_threads(threads);
            session.handle(Request::View(spec)).unwrap_or_else(|e| panic!("{row}: {e}"));
            assert_eq!(seen(&session), f[14..20].join(" "), "{row}: what is seen, {threads} view threads");
            let packet = session.camera_packet().expect("the packet of the view");
            assert_eq!(format!("{} {}", packet.len(), fnv32(&packet)), format!("{} {}", f[12], f[13]), "{row}: {threads} view threads");
        }
        let packet = session.camera_packet().unwrap();
        assert_eq!(session.world().mesh().digest(), before, "{row}: a view leaves the mesh as it is");
        // A free eye at the eye vertex's grid point gives the row's packet bit for bit (T1.32a;
        // docs/mimari/gezer-kamera.md "3.").
        let mesh = session.world().mesh();
        assert!(!mesh.is_deep(eye), "{row}: the eye is a grid point");
        let free = Camera { eye: tetra::visibility::Eye::Point(*mesh.position(eye)), frustum: session.viewed().unwrap().camera.frustum };
        let mut view = PartView::new(seed as u64);
        let stats = view.view(mesh, &free).unwrap_or_else(|e| panic!("{row}: {e}"));
        let mut words = Vec::new();
        tetra::inspect::camera_packet(session.world(), &view, &free, &stats, &mut words);
        assert_eq!(words, packet, "{row}: the free eye at the vertex");
        let counts = check_draw(&session, &packet, row);
        (rows, inner, traces, silhouettes) = (rows + 1, inner + counts.inner, traces + counts.traces, silhouettes + counts.silhouettes);
    }
    assert!(rows >= 8 && inner > 0 && traces > 0 && silhouettes > 0, "{rows} rows: {inner} parts seen from inside, {traces} traces, {silhouettes} silhouettes");
}

const CITY_VIEWS: &str = include_str!("../../../tools/test/fixtures/sehir-gorus.txt");

/// A row of tools/test/fixtures/sehir-gorus.txt: the city, the camera, the packet's words and hash, what is seen
/// (`seen`), the row.
struct CityView {
    city: City,
    spec: ViewSpec,
    packet: String,
    seen: String,
    row: &'static str,
}

impl CityView {
    fn all() -> Vec<CityView> {
        let rows = CITY_VIEWS.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty());
        rows.map(|row| {
            let f: Vec<&str> = row.split_whitespace().collect();
            let layout = CityLayout::ALL.into_iter().chain(CityLayout::TILED).find(|l| l.name() == f[0]).expect("a layout");
            let [boxes, seed, eye] = [1, 2, 3].map(|i| f[i].parse::<u32>().unwrap());
            let p: Vec<f64> = f[4..12].iter().map(|x| x.parse().unwrap()).collect();
            let spec = ViewSpec { eye: visibility::Eye::Vertex(eye), look: [p[0], p[1], p[2]], up: [p[3], p[4], p[5]], angle: p[6], aspect: p[7] };
            CityView { city: City::boxes(layout, boxes, seed as u64), spec, packet: format!("{} {}", f[12], f[13]), seen: f[14..20].join(" "), row }
        })
        .collect()
    }

    /// The city loaded as the window loads it.
    fn session(&self) -> Session {
        let mut session = Session::new(self.city.seed);
        for request in city_requests(&self.city, Up::Y) {
            session.handle(request).unwrap();
        }
        session
    }
}

/// The views from above of tools/test/fixtures/sehir-gorus.txt (T1.4a; docs/bulgular/B-2.md "1."): each city is loaded
/// as the window loads it, the row's camera is the one the panel aims at the centre from the row's eye, and the view on
/// every thread count gives the row's packet.
#[test]
#[cfg_attr(debug_assertions, ignore = "minutes unoptimised, 15 s in release: run with --release")]
fn the_city_views_of_the_fixture() {
    let views = CityView::all();
    assert_eq!(views.len(), 7);
    for view in views {
        let mut session = view.session();
        let CityView { city, spec, packet, seen: sees, row } = view;
        let ask = CameraAsk::Panel { eye: EyeAsk::Vertex(spec.eye.vertex().unwrap()), aim: Aim::Centre, angle: 60.0, aspect: 1.78 };
        let (_, aimed) = Tracked::new(Scene::World(session.world()), Some(&city), 0, ask, None).unwrap().settle(Scene::World(session.world()), 0);
        assert_eq!(aimed, Ok(spec), "{row}: the panel's camera");
        let before = session.world().mesh().digest();
        for threads in VIEW_THREADS {
            session.set_view_threads(threads);
            session.handle(Request::View(spec)).unwrap_or_else(|e| panic!("{row}: {e}"));
            assert_eq!(seen(&session), sees, "{row}: what is seen, {threads} view threads");
            let got = session.camera_packet().expect("the packet of the view");
            assert_eq!(format!("{} {}", got.len(), fnv32(&got)), packet, "{row}: {threads} view threads");
        }
        assert_eq!(session.world().mesh().digest(), before, "{row}: a view leaves the mesh as it is");
    }
}

/// The views of tools/test/fixtures/sehir-gorus.txt timed by their phases on 1 and 10 view threads (T1.4;
/// docs/bulgular/B-2.md "1."), with the viewer's measurement (`measure::view_phases`): each phase the best of 3 views,
/// of 1 for a view over a second. Also the most cells of one facet, and the view's draw data: the vertices of its cells
/// and lines (T1.5d).
#[test]
#[ignore = "a measurement, in release: about 20 s"]
fn the_city_views_measured() {
    println!("city | view threads | view ms | flood | wedges | arrangements | links, labels, rings | cells | most of a facet | visible cell corners | draw data MB | packet");
    for view in CityView::all() {
        let mut session = view.session();
        for threads in [1, 10] {
            session.set_view_threads(threads);
            let (stats, p) = view_phases(&mut session, view.spec, 3).unwrap();
            let got = session.camera_packet().expect("the packet of the view");
            let packet = format!("{} {}", got.len(), fnv32(&got));
            let name = format!("{} {}", view.city.layout.name(), view.city.objects);
            let same = if packet == view.packet { "" } else { " DIFFERS" };
            let draw = view_draw(&session).expect("the draw data of the view");
            let bytes = (draw.cells.len() + draw.lines.len() + draw.frustum.len()) * std::mem::size_of::<ColorVertex>();
            let mut by_facet: BTreeMap<u32, u32> = BTreeMap::new();
            session.parts().cells().iter().for_each(|c| *by_facet.entry(c.facet).or_default() += 1);
            println!(
                "{name} | {threads} | {:.1} | {:.2} | {:.1} | {:.1} | {:.1} | {} | {} | {} | {:.2} | {packet}{same}",
                p.whole,
                p.flood,
                p.wedges,
                p.arrangements,
                p.rest,
                stats.cells,
                by_facet.values().max().copied().unwrap_or(0),
                got[header::CELL_CORNERS],
                bytes as f64 / 1e6
            );
        }
    }
}

#[test]
fn a_city_view_does_not_depend_on_the_threads() {
    // Hundreds of wedges, spread over the threads as they come free: the camera packet is the same on every count. The
    // apart city: from the cube corner every box is seen, the cones cull no silhouette (T1.9b; the grounded city's
    // corner has 82 wedges with cones).
    let city = City::boxes(CityLayout::Apart, 50, 1);
    let mut session = Session::new(city.seed);
    for request in city_requests(&city, Up::Z) {
        session.handle(request).unwrap();
    }
    let spec = ViewSpec { eye: visibility::Eye::Vertex(0), look: [1.0, 1.0, 1.0], up: [0.0, 0.0, 1.0], angle: std::f64::consts::PI / 4.0, aspect: 16.0 / 9.0 };
    let mut packets = Vec::new();
    for threads in VIEW_THREADS.into_iter().chain([3, 1]) {
        session.set_view_threads(threads);
        let Done::View(stats) = session.handle(Request::View(spec)).unwrap() else { panic!("a view") };
        assert!(stats.wedges >= 100, "{stats:?}");
        assert_eq!(session.view_threads().threads(), threads);
        packets.push((threads, stats.wedges, fnv32(&session.camera_packet().unwrap())));
    }
    assert!(packets.iter().all(|p| (p.1, &p.2) == (packets[0].1, &packets[0].2)), "{packets:?}");
}

#[test]
fn a_view_that_is_refused_leaves_no_view() {
    let mut session = Session::new(1);
    let spec = ViewSpec { eye: visibility::Eye::Vertex(0), look: [1.0, 1.0, 1.0], up: [0.0, 1.0, 0.0], angle: 1.0, aspect: 1.5 };
    session.handle(Request::View(spec)).unwrap();
    assert!(session.viewed().is_some() && view_draw(&session).is_some());
    // An up direction along the look: the core refuses the camera.
    let refused = session.handle(Request::View(ViewSpec { up: [1.0, 1.0, 1.0], ..spec }));
    assert!(refused.is_err_and(|e| e.to_string().starts_with("kamera-gecersiz")));
    assert!(session.viewed().is_none() && session.camera_packet().is_none() && view_draw(&session).is_none());
}

fn panel(eye: EyeAsk, aim: Aim) -> Command {
    Command::Camera(CameraAsk::Panel { eye, aim, angle: 60.0, aspect: 1.5 })
}

#[test]
fn the_camera_follows_its_eye_and_the_mesh() {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::City(City::boxes(CityLayout::Apart, 9, 1)));
    worker.send(Command::Camera(CameraAsk::START));
    let idle = settle(&worker);
    // Not following: the camera is aimed and told to the panels, and no view is taken.
    let camera = idle.status.camera.expect("the camera");
    assert_eq!((camera.eye, camera.yaw, camera.pitch, camera.centred, camera.angle, camera.aspect), (0, 135.0, 35.3, true, 60.0, 1.78));
    assert!(idle.status.views == 0 && idle.view.is_none() && !idle.status.live);

    // Following: a view at once, and none again while nothing changes.
    worker.send(Command::Live(true));
    let first = settle(&worker);
    assert!(first.status.live && first.status.views == 1 && !first.status.view_bad);
    assert!(first.status.view.starts_with("0: ") && first.status.view.contains(" visible parts (0 from inside), ") && first.status.view.ends_with(" ms"), "{}", first.status.view);
    assert_eq!(first.view.expect("the view").camera.expect("its camera").eye, [-0.5; 3]);
    worker.send(Command::Digest);
    assert_eq!(settle(&worker).status.views, 1);

    // The measurement's camera on the roof of the middle box: its look is given whole, the angles tell it.
    worker.send(Command::Camera(CameraAsk::Measured(Eye::Roof)));
    let roof = settle(&worker);
    let measured = roof.status.camera.unwrap();
    assert_eq!((measured.yaw, measured.pitch, measured.centred, measured.angle, measured.aspect), (45.0, -10.0, false, 45.0, 16.0 / 9.0));
    assert_eq!(roof.status.views, 2);

    // That corner as the eye of a camera that looks at the centre. The box moves: its corner is found again by its
    // key, the camera is aimed from where the corner is now, and the view is taken again.
    worker.send(panel(EyeAsk::Vertex(measured.eye), Aim::Centre));
    let before = settle(&worker);
    let (aimed, at) = (before.status.camera.unwrap(), before.view.expect("the view from the roof").camera.unwrap());
    assert!(aimed.centred && aimed.eye == measured.eye && before.status.views == 3);
    let object = before.status.middle.expect("the middle box");
    for k in 1..=5 {
        worker.send(Command::Poses(measured_step(object, k, Up::Y)));
    }
    let after = settle(&worker);
    assert!(after.status.steps == 5 && after.status.views > 3 && !after.status.view_bad, "{}", after.status.view);
    let moved = after.view.expect("the view after the steps").camera.unwrap();
    assert!(moved.eye != at.eye && moved.eye[1] == at.eye[1], "the eye moved with its box, along the ground: {:?} -> {:?}", at.eye, moved.eye);
    let follows = after.status.camera.unwrap();
    assert!(follows.centred && (follows.yaw, follows.pitch) != (aimed.yaw, aimed.pitch), "aimed anew: {aimed:?} -> {follows:?}");

    // A new scene keeps the eye's number and a look given by hand; the view is of the new world.
    worker.send(panel(EyeAsk::Vertex(3), Aim::Angles { yaw: 20.0, pitch: -5.5 }));
    worker.send(Command::City(City::boxes(CityLayout::Grounded, 4, 2)));
    let next = settle(&worker);
    let kept = next.status.camera.unwrap();
    assert_eq!((kept.eye, kept.yaw, kept.pitch, kept.centred), (3, 20.0, -5.5, false));
    assert!(next.status.views > after.status.views && next.status.view.starts_with("3: ") && !next.status.view_bad, "{}", next.status.view);
    assert_eq!(next.view.expect("the view of the new city").camera.unwrap().eye, [0.5, 0.5, -0.5], "cube corner 3");

    // Not following, a view is taken when it is asked for, and the old one stays through a step.
    worker.send(Command::Live(false));
    worker.send(Command::Poses(measured_step(next.status.middle.unwrap(), 1, Up::Y)));
    let still = settle(&worker);
    assert!(still.status.steps == 1 && still.status.views == next.status.views && still.view.is_none(), "{}", still.status.motion);
    worker.send(Command::View);
    assert_eq!(settle(&worker).status.views, next.status.views + 1);
}

#[test]
fn an_eye_that_is_gone_leaves_no_view() {
    // The boxes of a sunk city cross its floor: the mesh has intersection points, which have no key.
    let city = City::boxes(CityLayout::Sunk, 4, 1);
    let mut session = Session::new(city.seed);
    for request in city_requests(&city, Up::Y) {
        session.handle(request).unwrap();
    }
    let world = session.world();
    let keyless = (0..world.mesh().vertices.len() as u32).find(|&v| !world.mesh().vertices[v as usize].is_free() && world.vertex_key(v).is_none()).expect("a vertex without a key");

    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::City(city));
    worker.send(Command::Live(true));
    worker.send(panel(EyeAsk::Vertex(keyless), Aim::Centre));
    let seen = settle(&worker);
    assert!(!seen.status.view_bad && seen.view.is_some_and(|v| v.camera.is_some()), "{}", seen.status.view);

    // A step places the objects again: the eye cannot be found, the line tells why and nothing is drawn.
    worker.send(Command::Poses(measured_step(seen.status.middle.expect("the middle box"), 1, Up::Y)));
    let gone = settle(&worker);
    assert_eq!(gone.status.steps, 1, "{}", gone.status.motion);
    assert!(gone.status.view_bad && gone.status.view.starts_with(&format!("{keyless}: kose-yok: ")), "{}", gone.status.view);
    let dropped = gone.view.expect("the view is dropped");
    assert!(dropped.camera.is_none() && dropped.cells.is_empty() && dropped.lines.is_empty() && dropped.frustum.is_empty());
    assert_eq!(gone.status.camera.unwrap().eye, keyless, "the panel keeps the eye's number");

    // A number that names no vertex.
    worker.send(panel(EyeAsk::Vertex(1_000_000), Aim::Centre));
    let missing = settle(&worker);
    assert!(missing.status.view_bad && missing.status.view == "1000000: kose-yok: vertex 1000000 is not in the mesh", "{}", missing.status.view);

    // A random eye is a vertex in use, and it looks at the centre.
    for draw in [0, 7, 0x9e37_79b9_7f4a_7c15] {
        worker.send(panel(EyeAsk::Random(draw), Aim::Centre));
        let random = settle(&worker);
        let camera = random.status.camera.unwrap();
        assert!((camera.eye as usize) < random.status.vertices && camera.centred && !random.status.view_bad, "{camera:?}: {}", random.status.view);
        assert!(random.view.is_some_and(|v| v.camera.is_some()));
    }

    // A measurement's eye in a scene without its object: the camera stays as it was and the log tells why.
    worker.send(Command::Live(false));
    worker.send(Command::Requests(vec![Request::NewWorld { seed: 5 }]));
    worker.send(Command::Camera(CameraAsk::Measured(Eye::Roof)));
    let none = settle(&worker);
    assert!(none.status.view_bad && none.status.view.starts_with("no eye"), "{}", none.status.view);
    assert!(none.log.iter().any(|l| l.text.starts_with("Camera view: no eye")), "{:?}", none.log);
    assert!(none.status.camera.is_some_and(|c| c.centred), "the camera of the panel is still there");
}

#[test]
fn a_comparison_is_of_a_view_of_the_mesh_as_it_is() {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::City(City::boxes(CityLayout::Grounded, 9, 1)));
    worker.send(Command::Camera(CameraAsk::START));
    // Not following: the comparison takes the view it needs, once.
    worker.send(Command::Compare);
    let first = settle(&worker);
    let oracle = first.oracle.expect("the oracle's draw data");
    assert!(first.status.views == 1 && !oracle.surfaces.is_empty() && !oracle.cells.is_empty() && oracle.camera.eye == [-0.5; 3]);
    assert_eq!(first.view.expect("the view is drawn too").camera, Some(oracle.camera));
    worker.send(Command::Compare);
    let again = settle(&worker);
    assert!(again.status.views == 1 && again.oracle.is_some() && again.view.is_none());
    // After a step the view is of another mesh: it is taken again.
    worker.send(Command::Poses(measured_step(first.status.middle.expect("the middle box"), 1, Up::Y)));
    worker.send(Command::Compare);
    let stepped = settle(&worker);
    assert!(stepped.status.steps == 1 && stepped.status.views == 2 && stepped.oracle.is_some(), "{}", stepped.status.motion);
    // Without a view there is nothing to compare.
    worker.send(panel(EyeAsk::Vertex(1_000_000), Aim::Centre));
    worker.send(Command::Compare);
    let none = settle(&worker);
    assert!(none.oracle.is_none() && none.status.view_bad, "{}", none.status.view);
}

#[test]
fn a_large_city_stops_a_view_that_follows() {
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::Camera(CameraAsk::START));
    worker.send(Command::Live(true));
    worker.send(Command::City(City::boxes(CityLayout::Apart, 9, 1)));
    let small = settle(&worker);
    assert!(small.status.live && small.status.views >= 1 && small.view.is_some_and(|v| v.camera.is_some()));

    // The rule of the source project's viewer: the view of a city this large is asked for by the box.
    let boxes = CITY_LIVE_VIEW as u32 + 1;
    worker.send(Command::City(City::boxes(CityLayout::Apart, boxes, 1)));
    let large = settle(&worker);
    assert!(!large.status.live && !large.status.view_bad);
    assert!(large.status.view.starts_with(&format!("View not taken: continuous refresh was turned off in a city of {boxes} objects")), "{}", large.status.view);
    assert_eq!(large.status.views, small.status.views, "no view of the large city was taken");
    assert!(large.view.is_some_and(|v| v.camera.is_none()), "the view of the small city is dropped");
    assert!(large.log.iter().any(|l| l.text.starts_with("Camera view: ")), "{:?}", large.log);

    // A city that is not following is left alone.
    worker.send(Command::City(City::boxes(CityLayout::Apart, 9, 1)));
    let again = settle(&worker);
    assert!(!again.status.live && again.status.views == small.status.views);
}

/// The cone flood's representations that T1.9a measured (docs/mimari/konili-taskin.md "4."), the view's
/// (`Cones::DEFAULT`) among them.
const CONES: [tetra::visibility::Cones; 5] = {
    use tetra::visibility::{Cones, Keep};
    [
        Cones { axes: 2, keep: Keep::Tet },
        Cones { axes: 2, keep: Keep::Face },
        Cones { axes: 2, keep: Keep::Most(3) },
        Cones::DEFAULT,
        Cones { axes: 4, keep: Keep::Most(3) },
    ]
};

/// The best of `runs` timings of f (of one if a run takes over a second), in milliseconds, with f's last value.
fn best<T>(runs: usize, mut f: impl FnMut() -> T) -> (T, f64) {
    let mut least = f64::MAX;
    let mut value = None;
    for k in 0..runs {
        let t = std::time::Instant::now();
        value = Some(f());
        least = least.min(tetra_viewer::measure::ms(t));
        if k == 0 && least > 1000.0 {
            break;
        }
    }
    (value.expect("a run"), least)
}

#[test]
#[ignore = "a measurement, in release: about 30 s (TETRA_CONES=all: about 60 s)"]
fn the_cone_floods_measured() {
    // T1.9 (docs/mimari/konili-taskin.md "6.", "7."): the cities and eyes of --measure-core; per view the frustum flood
    // and the view's cone flood (`Cones::DEFAULT`; with TETRA_CONES=all every representation T1.9a compared): tets
    // taken, swept by the first sweep, processed, processed again, forced (cycles), candidates, hidden candidates (no visible part) per visible facet, the share
    // of the frustum flood's hidden candidates culled, silhouettes, the flood alone on one thread and the whole view on
    // 10 view threads (the best of five, the two floods' views alternating). Every cone flood keeps every visible facet
    // with its region, its candidates are the frustum flood's, and the view on it gives the same parts.
    // TETRA_VIEWS=<text> takes the views whose name holds the text.
    use tetra::visibility::{Camera, CameraView, Cones, Frustum, PartView, ViewPhase};
    use tetra_viewer::measure::{load, ms};
    use tetra_viewer::pool::ViewThreads;
    use tetra_viewer::session::eye_view;
    let all = std::env::var("TETRA_CONES").is_ok_and(|v| v == "all");
    let only = std::env::var("TETRA_VIEWS").unwrap_or_default();
    let cones: Vec<Cones> = if all { CONES.to_vec() } else { vec![Cones::DEFAULT] };
    let mut views: Vec<(City, Eye)> = Vec::new();
    for layout in CityLayout::ALL {
        views.extend(Eye::ALL.map(|e| (City::boxes(layout, 200, 1), e)));
    }
    views.extend([Eye::Street, Eye::Roof, Eye::Corner].map(|e| (City::boxes(CityLayout::Apart, 1600, 1), e)));
    println!(
        "city | eye | flood | tets | swept | processed | again | forced | candidates | hidden / visible | hidden culled | silhouettes | flood ms | view ms (10 threads) | longer | parts | blind wedges"
    );
    let mut threads = ViewThreads::new(10);
    let mut loaded: Option<(City, Session)> = None;
    for (city, eye) in views {
        let name = format!("{} {} | {}", city.layout.name(), city.objects, eye.name());
        if !name.contains(&only) {
            continue;
        }
        if loaded.as_ref().is_none_or(|(c, _)| (c.layout, c.objects) != (city.layout, city.objects)) {
            loaded = Some((city, load(&city, Up::Z).0));
        }
        let session = &loaded.as_ref().unwrap().1;
        let world = session.world();
        let mesh = world.mesh();
        let spec = eye_view(world, &city, eye, Up::Z).expect("the eye");
        let camera = Camera { eye: spec.eye, frustum: Frustum::from_view(spec.look, spec.up, spec.angle, spec.aspect).unwrap() };
        let mut view = PartView::new(city.seed);
        view.set_cover(false);
        view.set_cones(None);
        let stats = view.view_with(mesh, &camera, ViewPhase::Rings, &mut threads).unwrap();
        let parts = view.parts().to_vec();
        let flood = view.flood();
        let visible: Vec<(u32, u32)> = parts.iter().map(|p| (p.facet, flood.region(p.facet).unwrap())).collect();
        let frustum: BTreeMap<u32, u32> = flood.candidates().iter().map(|&f| (f, flood.region(f).unwrap())).collect();
        let vis = visible.len() as u32;
        let mut plain = CameraView::new(city.seed);
        plain.set_cover(false);
        plain.set_cones(None);
        let (fs, flood_ms) = best(3, || plain.flood(mesh, &camera).unwrap());
        let hidden = fs.candidates - vis;
        let mut rows = Vec::new();
        let mut frustum_view_ms = f64::MAX;
        for c in &cones {
            let mut cv = CameraView::new(city.seed);
            cv.set_cover(false);
            cv.set_cones(Some(*c));
            let (cs, cone_ms) = best(3, || cv.flood(mesh, &camera).unwrap());
            let more = cv.cone_stats();
            for &f in cv.candidates() {
                assert_eq!(frustum.get(&f), cv.region(f).as_ref(), "{name} {}: candidate {f}", c.name());
            }
            for &(f, region) in &visible {
                assert_eq!(cv.region(f), Some(region), "{name} {}: facet {f} has a visible part", c.name());
            }
            // The two views alternate, the best of five each: a slow spell of the machine falls on both.
            let mut cone_view = PartView::new(city.seed);
            cone_view.set_cover(false);
            cone_view.set_cones(Some(*c));
            let mut cone_view_ms = f64::MAX;
            let mut blind = 0;
            for k in 0..5 {
                let t = std::time::Instant::now();
                view.view_with(mesh, &camera, ViewPhase::Rings, &mut threads).unwrap();
                frustum_view_ms = frustum_view_ms.min(ms(t));
                let t = std::time::Instant::now();
                blind = cone_view.view_with(mesh, &camera, ViewPhase::Rings, &mut threads).unwrap().blind_wedges;
                cone_view_ms = cone_view_ms.min(ms(t));
                if k == 0 && cone_view_ms > 1000.0 {
                    break;
                }
            }
            let same = if cone_view.parts() == &parts[..] { "same" } else { "DIFFER" };
            let left = cs.candidates - vis;
            let unclipped = if more.unclipped > 0 || more.plain {
                format!(" ({} unclipped{})", more.unclipped, if more.plain { ", plain" } else { "" })
            } else {
                String::new()
            };
            rows.push((
                format!(
                    "{name} | {} | {} | {} | {} | {} | {} | {} | {:.2} | {:.0}% | {} | {cone_ms:.2}",
                    c.name(),
                    cs.reached,
                    more.swept,
                    more.processed,
                    more.again,
                    more.forced,
                    cs.candidates,
                    left as f64 / vis.max(1) as f64,
                    if hidden == 0 { 0.0 } else { 100.0 * (hidden - left) as f64 / hidden as f64 },
                    cs.silhouettes,
                ),
                cone_view_ms,
                format!("{same}{unclipped} | {blind} of {}", cs.silhouettes),
            ));
        }
        println!(
            "{name} | frustum | {} | {} | {} | 0 | 0 | {} | {:.2} | | {} | {flood_ms:.2} | {frustum_view_ms:.1} | | {} | {} of {}",
            fs.reached,
            fs.reached,
            fs.reached,
            fs.candidates,
            hidden as f64 / vis.max(1) as f64,
            fs.silhouettes,
            stats.visible_facets,
            stats.blind_wedges,
            fs.silhouettes
        );
        for (row, cone_view_ms, same) in rows {
            let longer = cone_view_ms - frustum_view_ms;
            println!("{row} | {cone_view_ms:.1} | {longer:+.1} ms ({:+.0}%) | {same}", 100.0 * longer / frustum_view_ms);
        }
    }
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The thin facets of a covered flood checked by walks (T1.11b; docs/mimari/ortme.md "3." Tanık): the grid points on
/// the edges of a thin facet's triangles (all of them on a short edge, 1,025 spread over a long one) whose direction from
/// the eye lies in its witness (`Witness::holds`) and in the open frustum; the walk from the eye to each of the first
/// four crosses no surface (`Visibility::sight`). Returns the thin facets with a witness segment and with a witness
/// point, and of them those walked and those whose witness meets no such grid point.
fn walk_witnesses(mesh: &tetra::mesh::Mesh, camera: &tetra::visibility::Camera, flood: &tetra::visibility::CameraView, what: &str) -> [u32; 4] {
    use tetra::visibility::{Visibility, Witness};
    use tetra::walk::Endpoint;
    let e = *camera.eye.pos(mesh).grid().expect("an eye on the grid");
    let mut sight = Visibility::new(1);
    let mut counts = [0u32; 4];
    for (f, w) in flood.cover_witnesses() {
        counts[if matches!(w, Witness::Segment { .. }) { 0 } else { 1 }] += 1;
        let mut found: Vec<[i64; 3]> = Vec::new();
        'edges: for tri in &mesh.facets[*f as usize].triangles {
            for k in 0..3 {
                let (Some(p), Some(q)) = (mesh.pos(tri[k]).grid(), mesh.pos(tri[(k + 1) % 3]).grid()) else { continue };
                let step = [0, 1, 2].map(|i| q[i] - p[i]);
                let g = step.iter().fold(0, |g, &x| gcd(g, x.abs())).max(1);
                let at = |j: i64| [0, 1, 2].map(|i| p[i] + j * (step[i] / g));
                let samples: Vec<i64> = if g <= 1024 { (0..=g).collect() } else { (0..=1024).map(|j| (j as i128 * g as i128 / 1024) as i64).collect() };
                for j in samples {
                    let b = at(j);
                    let d = [0, 1, 2].map(|i| b[i] - e[i]);
                    if found.contains(&b) || !camera.frustum.contains(&d) || !w.holds(&d.map(|x| x as i128)) {
                        continue;
                    }
                    found.push(b);
                    if found.len() == 4 {
                        break 'edges;
                    }
                }
            }
        }
        if found.is_empty() {
            counts[3] += 1;
            continue;
        }
        counts[2] += 1;
        for b in found {
            let s = sight.sight(mesh, camera.eye, Endpoint::Point(b)).unwrap();
            assert!(s.visible(), "{what}: thin facet {f}: the walk to {b:?} on its witness {w} is cut: {:?}", s.blocker);
        }
    }
    counts
}

#[test]
#[cfg_attr(debug_assertions, ignore = "minutes unoptimised, seconds in release: run with --release")]
fn the_thin_facets_are_seen_by_walks() {
    // T1.11b (docs/mimari/ortme.md "3." Tanık): the four eyes of --measure-core in the three cities of 200 boxes. Every
    // thin facet's witness that meets a grid point in the open frustum is seen there by a walk (`walk_witnesses`); the
    // apart street eye, in the plane of the boxes' bases, sees the side faces of the boxes along their lower edges. The
    // other way round, a walk to a vertex of a hidden facet in the open frustum is cut.
    use tetra::visibility::{Camera, Frustum, PartView, Verdict, Visibility};
    use tetra::walk::Endpoint;
    use tetra_viewer::measure::load;
    use tetra_viewer::session::eye_view;
    let mut total = [0u32; 4];
    let mut cut = 0;
    let mut sight = Visibility::new(1);
    for layout in CityLayout::ALL {
        let city = City::boxes(layout, 200, 1);
        let session = load(&city, Up::Z).0;
        let mesh = session.world().mesh();
        for eye in Eye::ALL {
            let spec = eye_view(session.world(), &city, eye, Up::Z).expect("the eye");
            let camera = Camera { eye: spec.eye, frustum: Frustum::from_view(spec.look, spec.up, spec.angle, spec.aspect).unwrap() };
            let mut view = PartView::new(city.seed);
            view.view(mesh, &camera).unwrap();
            let what = format!("{} 200 {}", layout.name(), eye.name());
            let counts = walk_witnesses(mesh, &camera, view.flood(), &what);
            let e = *camera.eye.pos(mesh).grid().unwrap();
            let (all, verdicts) = view.flood().cover_verdicts();
            let mut hidden = 0;
            for (&f, _) in all.iter().zip(verdicts).filter(|(_, v)| **v == Verdict::Hidden) {
                for &x in mesh.facets[f as usize].triangles.iter().flatten() {
                    let b = *mesh.pos(x).grid().unwrap();
                    if camera.frustum.contains(&[0, 1, 2].map(|i| b[i] - e[i])) {
                        assert!(!sight.sight(mesh, camera.eye, Endpoint::Point(b)).unwrap().visible(), "{what}: hidden facet {f} is seen at {b:?}");
                        hidden += 1;
                    }
                }
            }
            println!(
                "{what}: thin {} ({} segments, {} points), {} walked, {} without a grid point; walks to vertices of hidden facets cut {hidden}",
                counts[0] + counts[1],
                counts[0],
                counts[1],
                counts[2],
                counts[3]
            );
            (0..4).for_each(|k| total[k] += counts[k]);
            cut += hidden;
        }
    }
    assert!(total[2] > 0 && cut > 0, "a thin facet walked: {total:?}; walks cut: {cut}");
}

#[test]
#[ignore = "a measurement, in release: about 1 minute"]
fn the_cover_measured() {
    // T1.11a, T1.11b (docs/mimari/ortme.md "4."): the cities and eyes of --measure-core; per view the cone flood of T1.9
    // and the view's flood, sorted by the cover: the facet planes through the eye, tets reached, candidates, hidden
    // candidates (no visible part), the cover's verdicts (seen, thin, hidden, unknown), silhouettes, blind wedges,
    // silhouettes of objects without a visible part, the flood alone on one thread (best of three) and the whole view
    // on 10 view threads (best of five, the two views alternating); the thin facets by their witnesses (segment, point)
    // and those walked (`walk_witnesses`). The parts must be the same and a facet seen by the cover iff it has a visible
    // part. TETRA_VIEWS=<text> takes the views whose name holds the text.
    use tetra::visibility::{Camera, CameraView, Frustum, PartView, Verdict, ViewPhase};
    use tetra_viewer::measure::{load, ms};
    use tetra_viewer::pool::ViewThreads;
    use tetra_viewer::session::eye_view;
    let only = std::env::var("TETRA_VIEWS").unwrap_or_default();
    let mut views: Vec<(City, Eye)> = Vec::new();
    for layout in CityLayout::ALL {
        views.extend(Eye::ALL.map(|e| (City::boxes(layout, 200, 1), e)));
    }
    views.extend([Eye::Street, Eye::Roof, Eye::Corner].map(|e| (City::boxes(CityLayout::Apart, 1600, 1), e)));
    println!(
        "city | eye | planes at the eye | flood | tets | candidates | hidden | seen / thin / hidden / unknown | silhouettes | blind wedges | of unseen objects | flood ms | view ms (10 threads) | longer | parts"
    );
    let mut threads = ViewThreads::new(10);
    let mut loaded: Option<(City, Session)> = None;
    for (city, eye) in views {
        let name = format!("{} {} | {}", city.layout.name(), city.objects, eye.name());
        if !name.contains(&only) {
            continue;
        }
        if loaded.as_ref().is_none_or(|(c, _)| (c.layout, c.objects) != (city.layout, city.objects)) {
            loaded = Some((city, load(&city, Up::Z).0));
        }
        let session = &loaded.as_ref().unwrap().1;
        let mesh = session.world().mesh();
        let spec = eye_view(session.world(), &city, eye, Up::Z).expect("the eye");
        let camera = Camera { eye: spec.eye, frustum: Frustum::from_view(spec.look, spec.up, spec.angle, spec.aspect).unwrap() };
        let e = camera.eye.pos(mesh);
        let planes = mesh.facets.iter().filter(|f| !f.is_free() && f.side(e) == 0).count();
        let mut plain = PartView::new(city.seed);
        plain.set_cover(false);
        let stats = plain.view_with(mesh, &camera, ViewPhase::Rings, &mut threads).unwrap();
        let parts = plain.parts().to_vec();
        let visible: BTreeSet<u32> = parts.iter().map(|p| p.facet).collect();
        let seen_objects: BTreeSet<u32> = visible.iter().flat_map(|&f| mesh.facets[f as usize].owners.iter().map(|o| o.0)).collect();
        let unseen = |view: &PartView| {
            view.flood().silhouettes().iter().filter(|s| mesh.facets[s.front as usize].owners.iter().all(|o| !seen_objects.contains(&o.0))).count()
        };
        let mut covered = PartView::new(city.seed);
        let cstats = covered.view_with(mesh, &camera, ViewPhase::Rings, &mut threads).unwrap();
        let same = if covered.parts() == &parts[..] { "same" } else { "DIFFER" };
        let (all, verdicts) = covered.flood().cover_verdicts();
        let mut counts = [0u32; 4];
        let mut wrong = 0;
        for (f, v) in all.iter().zip(verdicts) {
            counts[match v {
                Verdict::Seen => 0,
                Verdict::Thin => 1,
                Verdict::Hidden => 2,
                Verdict::Unknown => 3,
            }] += 1;
            if (*v == Verdict::Seen) != visible.contains(f) && *v != Verdict::Unknown {
                wrong += 1;
            }
        }
        if std::env::var("TETRA_WITNESSES").is_ok() {
            let e = *camera.eye.pos(mesh).grid().unwrap();
            println!("eye {e:?}, look {:?}", spec.look);
            for (f, w) in covered.flood().cover_witnesses() {
                let facet = &mesh.facets[*f as usize];
                let pts: Vec<_> = facet.triangles.iter().flat_map(|t| t.iter().map(|&v| *mesh.pos(v).grid().unwrap())).collect();
                println!("  thin {f} (owners {:?}, normal {:?}): {w}; points {pts:?}", facet.owners, facet.normal);
            }
        }
        let mut cv = CameraView::new(city.seed);
        cv.set_cover(false);
        let (fs, flood_ms) = best(3, || cv.flood(mesh, &camera).unwrap());
        let walked = walk_witnesses(mesh, &camera, covered.flood(), &name);
        let mut cc = CameraView::new(city.seed);
        let (cs, cover_ms) = best(3, || cc.flood(mesh, &camera).unwrap());
        // The view's flood phase (the flood, and the cover with it) alone, the best of five; the cover's units on the
        // threads within it.
        let (_, flood_phase) = best(5, || plain.view_with(mesh, &camera, ViewPhase::Flood, &mut threads).unwrap());
        let mut units_ms = f64::MAX;
        let (_, cover_phase) = best(5, || {
            covered.view_with(mesh, &camera, ViewPhase::Flood, &mut threads).unwrap();
            let (a, b) = threads.times.covers.expect("the cover's units");
            units_ms = units_ms.min((b - a).as_secs_f64() * 1e3);
        });
        let (mut view_ms, mut cover_view_ms) = (f64::MAX, f64::MAX);
        for k in 0..5 {
            let t = std::time::Instant::now();
            plain.view_with(mesh, &camera, ViewPhase::Rings, &mut threads).unwrap();
            view_ms = view_ms.min(ms(t));
            let t = std::time::Instant::now();
            covered.view_with(mesh, &camera, ViewPhase::Rings, &mut threads).unwrap();
            cover_view_ms = cover_view_ms.min(ms(t));
            if k == 0 && view_ms > 1000.0 {
                break;
            }
        }
        let vis = visible.len() as u32;
        println!(
            "{name} | {planes} | cone | {} | {} | {} | | {} | {} | {} | {flood_ms:.2} | {view_ms:.1} | |",
            fs.reached,
            fs.candidates,
            fs.candidates - vis,
            fs.silhouettes,
            stats.blind_wedges,
            unseen(&plain)
        );
        let longer = cover_view_ms - view_ms;
        println!(
            "    after the flood: cone {:.1} ms, cover {:.1} ms ({:+.0}%); flood phase on 10 threads: cone {flood_phase:.2} ms, cover {cover_phase:.2} ms (its units {units_ms:.2} ms)",
            view_ms - flood_phase,
            cover_view_ms - cover_phase,
            100.0 * (cover_view_ms - cover_phase - view_ms + flood_phase) / (view_ms - flood_phase)
        );
        println!(
            "{name} | {planes} | cover | {} | {} | {} | {} / {} / {} / {} | {} | {} | {} | {cover_ms:.2} | {cover_view_ms:.1} | {longer:+.1} ms ({:+.0}%) | {same}{} | thin: {} segments, {} points, {} walked, {} without a grid point",
            cs.reached,
            cs.candidates,
            cs.candidates - vis,
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            cs.silhouettes,
            cstats.blind_wedges,
            unseen(&covered),
            100.0 * longer / view_ms,
            if wrong > 0 { format!(", {wrong} seen without a part or the reverse") } else { String::new() },
            walked[0],
            walked[1],
            walked[2],
            walked[3]
        );
        if std::env::var("TETRA_EXACT_CONES").is_ok() {
            // The flood with exact cones (docs/mimari/ortme.md "2.1"), at most 3 million passes.
            let t = std::time::Instant::now();
            let x = tetra::visibility::exact_cone_flood(mesh, camera.eye.vertex().expect("a vertex eye"), &camera.frustum, 3_000_000).expect("grid points");
            println!(
                "    exact cones: tets {}, cones {} ({:.1} a tet), most {}, passes {}, candidates {} (cover {}){}, {:.0} ms",
                x.tets,
                x.cones,
                x.cones as f64 / x.tets.max(1) as f64,
                x.most,
                x.passes,
                x.candidates,
                cs.candidates,
                if x.stopped { ", STOPPED" } else { "" },
                ms(t)
            );
        }
        if std::env::var("TETRA_COVER_STATS").is_ok() {
            let st = cc.cover_stats();
            println!("    triangles {}, units {}, pairs {}, nearer {}, pieces {}, residues {}, seen by a sample {}", st.triangles, st.units, st.pairs, st.nearer, st.pieces, st.residues, st.sampled);
        }
    }
}

#[test]
#[ignore = "a measurement, in release: about 2 minutes"]
fn the_sections_measured() {
    // T1.10a (docs/mimari/kesit-dizini.md "2."): the share of the wedges' sections in the view, on the cities and eyes
    // of --measure-core, on 1 and 10 view threads. The view is cut after the flood, after the sections (every wedge
    // finds the sections of the candidates' triangles in its plane, `ViewPhase::Sections`), after the wedges, and
    // whole; each the best of three (of one past a second). The sections' share is (sections - flood) / whole. Beside
    // it the triangles examined, the sections kept, the wedges, the beams and the blind wedges. T1.10b: each view
    // without the index (every wedge looks at every candidate triangle, `PartView::set_index(false)`) and with it.
    use tetra::visibility::{Camera, Frustum, PartView, ViewPhase};
    use tetra_viewer::measure::load;
    use tetra_viewer::pool::ViewThreads;
    use tetra_viewer::session::eye_view;
    let mut views: Vec<(City, Eye)> = Vec::new();
    for layout in CityLayout::ALL {
        views.extend(Eye::ALL.map(|e| (City::boxes(layout, 200, 1), e)));
    }
    views.extend([Eye::Street, Eye::Roof, Eye::Corner].map(|e| (City::boxes(CityLayout::Apart, 1600, 1), e)));
    println!("city | eye | threads | index | flood ms | to the sections | to the wedges | view ms | sections' share | triangles examined | sections | wedges | beams | blind wedges");
    let mut loaded: Option<(City, Session)> = None;
    for (city, eye) in views {
        if loaded.as_ref().is_none_or(|(c, _)| (c.layout, c.objects) != (city.layout, city.objects)) {
            loaded = Some((city, load(&city, Up::Z).0));
        }
        let session = &loaded.as_ref().unwrap().1;
        let mesh = session.world().mesh();
        let spec = eye_view(session.world(), &city, eye, Up::Z).expect("the eye");
        let camera = Camera { eye: spec.eye, frustum: Frustum::from_view(spec.look, spec.up, spec.angle, spec.aspect).unwrap() };
        for (n, indexed) in [(1, false), (1, true), (10, false), (10, true)] {
            let mut threads = ViewThreads::new(n);
            let mut view = PartView::new(city.seed);
            view.set_index(indexed);
            let mut cut = |last: ViewPhase| best(3, || view.view_with(mesh, &camera, last, &mut threads).unwrap());
            let (_, flood) = cut(ViewPhase::Flood);
            let (sections, to_sections) = cut(ViewPhase::Sections);
            let (_, to_wedges) = cut(ViewPhase::Wedges);
            let (s, whole) = cut(ViewPhase::Rings);
            println!(
                "{} {} | {} | {n} | {} | {flood:.2} | {to_sections:.1} | {to_wedges:.1} | {whole:.1} | {:.0}% | {} | {} | {} | {} | {}",
                city.layout.name(),
                city.objects,
                eye.name(),
                if indexed { "yes" } else { "no" },
                100.0 * (to_sections - flood) / whole,
                sections.examined,
                sections.sections,
                s.wedges,
                s.beams,
                s.blind_wedges
            );
        }
    }
}

#[test]
fn a_free_eye_roams_through_the_city() {
    // T1.32b (docs/mimari/gezer-kamera.md "4."; K57): a zero move frees the eye where its vertex stands, and it sees what
    // the vertex sees; moves carry it and the cube bounds it, the panels keep the number it was freed from; a new scene
    // keeps it where it is; a free eye at a display position; in a scene of cells it sees through the membranes; the
    // vertex again when the panels ask for it.
    let mut worker = Worker::spawn(Fill::NONE);
    worker.send(Command::City(City::boxes(CityLayout::Apart, 9, 1)));
    worker.send(Command::Live(true));
    worker.send(Command::Camera(CameraAsk::Measured(Eye::Street)));
    let street = settle(&worker).status.camera.expect("the street camera").eye;
    let aim = Aim::Angles { yaw: 60.0, pitch: -5.0 };
    worker.send(panel(EyeAsk::Vertex(street), aim));
    let at_vertex = settle(&worker);
    let (vertex_view, views) = (at_vertex.view.expect("the vertex's view"), at_vertex.status.views);
    assert!(!at_vertex.status.view_bad && vertex_view.counts.cells > 0, "{}", at_vertex.status.view);

    let pass = |by: [f64; 3]| EyeAsk::Move { by, through_walls: true };
    let stop = |by: [f64; 3]| EyeAsk::Move { by, through_walls: false };
    worker.send(panel(stop([0.0; 3]), aim));
    let freed = settle(&worker);
    let state = freed.status.camera.unwrap();
    let at = state.free.expect("a free eye");
    let view = freed.view.expect("the free eye's view");
    assert!(state.eye == street && freed.status.views == views + 1, "{state:?}");
    assert!(freed.status.view.starts_with("free eye (") && !freed.status.view_bad, "{}", freed.status.view);
    let words = |line: &str| line.split_once(": ").map(|(_, rest)| rest.rsplit_once("; ").map_or(rest, |(counts, _)| counts).to_string());
    assert_eq!(words(&freed.status.view), words(&at_vertex.status.view), "the counts of the vertex's view");
    assert_eq!((view.cells, view.lines, view.frustum), (vertex_view.cells, vertex_view.lines, vertex_view.frustum), "the vertex's view");
    assert_eq!(view.camera.unwrap().eye, vertex_view.camera.unwrap().eye);

    // A move carries it by the display displacement, to the grid's rounding; the next view is taken from there.
    worker.send(panel(pass([0.01, 0.002, -0.005]), aim));
    let moved = settle(&worker);
    let now = moved.status.camera.unwrap().free.unwrap();
    assert!((0..3).all(|k| (now[k] - at[k] - [0.01, 0.002, -0.005][k]).abs() < 1e-11), "{at:?} -> {now:?}");
    assert!(moved.status.views == views + 2 && !moved.status.view_bad, "{}", moved.status.view);
    // The cube bounds it: a move out of it stops on its face.
    worker.send(panel(stop([0.0, 5.0, 0.0]), aim));
    let bounded = settle(&worker);
    assert_eq!(bounded.status.camera.unwrap().free.unwrap()[1], 0.5, "on the cube's top face");
    worker.send(panel(pass([0.0, -0.45, 0.0]), aim));
    assert!(settle(&worker).status.camera.unwrap().free.unwrap()[1] < 0.06);

    // T1.32c: the street eye's box stops the eye. The eye is freed at the street corner again and stepped off the box
    // and up from its base (the corner lies on its surface, and a step in the base's plane runs along it); a move back
    // into the box stops before its wall and slides along it, outside the box.
    worker.send(panel(EyeAsk::Vertex(street), aim));
    worker.send(panel(stop([0.0; 3]), aim));
    let corner = settle(&worker).status.camera.unwrap().free.unwrap();
    worker.send(panel(pass([0.002, 0.003, -0.002]), aim));
    let off = settle(&worker).status.camera.unwrap();
    assert!(!off.at_wall, "{off:?}");
    worker.send(panel(stop([-0.02, 0.0, 0.01]), aim));
    let walled = settle(&worker);
    let at_wall = walled.status.camera.unwrap();
    let now = at_wall.free.unwrap();
    assert!(at_wall.at_wall && !walled.status.view_bad, "{at_wall:?} {}", walled.status.view);
    assert!(now[0] > corner[0] || now[2] < corner[2], "outside the box (x <= {}, z >= {}): {now:?}", corner[0], corner[2]);
    assert!(walled.status.view.contains("(0 from inside)"), "nothing seen from inside: {}", walled.status.view);
    // Through the walls it goes into the box: the view sees the box's inside.
    worker.send(panel(pass([-0.01, 0.002, 0.004]), aim));
    let inside = settle(&worker);
    assert!(!inside.status.camera.unwrap().at_wall && inside.status.view.contains(" from inside)") && !inside.status.view.contains("(0 from inside)"), "{}", inside.status.view);
    let back = inside.status.camera.unwrap().free.unwrap();

    // A new scene keeps the free eye where it is; the view is of the new world.
    worker.send(Command::City(City::boxes(CityLayout::Grounded, 4, 2)));
    let next = settle(&worker);
    assert_eq!(next.status.camera.unwrap().free, Some(back), "the free eye stays");
    assert!(next.status.views > views + 3 && !next.status.view_bad, "{}", next.status.view);

    // A free eye at a display position; in a scene of cells it sees through the membranes.
    worker.send(Command::Cells(Cells([2, 2])));
    worker.send(Command::City(City::boxes(CityLayout::Apart, 16, 1)));
    worker.send(panel(EyeAsk::Point([0.003, 0.01, 0.002]), Aim::Centre));
    let cells = settle(&worker);
    assert!(cells.status.cells == 4 && !cells.status.view_bad, "{}", cells.status.view);
    assert!(cells.status.view.starts_with("free eye (0.0030, 0.0100, 0.0020): ") && cells.status.view.contains(" at the eye), "), "{}", cells.status.view);
    assert!(cells.view.expect("the view through the membranes").counts.cells > 0);

    // The vertex again.
    worker.send(panel(EyeAsk::Vertex(0), Aim::Centre));
    let vertex = settle(&worker);
    assert!(vertex.status.camera.unwrap().free.is_none() && vertex.status.view.starts_with("0: "), "{}", vertex.status.view);
}

#[test]
fn a_free_eye_stops_before_the_walls_of_the_standard_scene() {
    // T1.32c (docs/mimari/gezer-kamera.md "5."): the standard scene (sunk, the envelope w = 0.1; 50 boxes) loaded as the
    // window loads it; the envelope's shells are open walls (T1.24). Steps from random grid points over the city towards
    // the objects' corners, from half to one and a half times the way: the eye goes where the sight reaches, to where it
    // stopped and from there along the wall; a clear step ends at its target, a step that meets a wall elsewhere.
    use tetra::grid::{Point, S};
    use tetra::rng::Rng;
    use tetra::visibility::Visibility;
    use tetra::walk::Endpoint;
    let city = City::boxes(CityLayout::Sunk, 50, 1);
    let (session, _, _) = tetra_viewer::measure::load_with(&city, Up::Y, tetra_viewer::motion::Gap::Envelope(0.1));
    let mesh = session.world().mesh();
    assert!(!mesh.open_objects.is_empty(), "the shells are open walls");
    let targets: Vec<Point> = session.world().placements().iter().flat_map(|p| &p.vertices).filter(|&&v| !mesh.is_deep(v)).map(|&v| *mesh.position(v)).collect();
    let (lo, hi) = ([0, 1, 2].map(|k| targets.iter().map(|p| p[k]).min().unwrap()), [0, 1, 2].map(|k| targets.iter().map(|p| p[k]).max().unwrap()));
    let (mut rng, mut sight) = (Rng::new(0x57a9), Visibility::new(1));
    let (mut cut, mut moved) = (0, 0);
    for _ in 0..60 {
        let a: Point = [0, 1, 2].map(|k| rng.range(lo[k], hi[k]));
        let t = targets[rng.below(targets.len() as u64) as usize];
        let f = 0.5 + rng.unit_f64();
        let b: Point = [0, 1, 2].map(|k| (a[k] + (f * (t[k] - a[k]) as f64) as i64).clamp(0, S));
        let step = sight.step_eye(mesh, a, b).unwrap_or_else(|e| panic!("{a:?} -> {b:?}: {e}"));
        let mut reaches = |p: Point, q: Point| sight.sight(mesh, Endpoint::Point(p), Endpoint::Point(q)).unwrap().blocker.is_none();
        assert!(reaches(a, step.stop) && reaches(step.stop, step.at), "{a:?} -> {b:?}: {step:?}");
        assert_eq!(reaches(a, b), !step.stopped, "{a:?} -> {b:?}: {step:?}");
        if step.stopped {
            assert_ne!(step.at, b);
            cut += 1;
            moved += (step.at != a) as u32;
        } else {
            assert_eq!(step.at, b);
        }
    }
    assert!(cut >= 20 && moved >= 10, "{cut} met a wall, {moved} of those moved");
}
