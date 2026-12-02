//! The view through the membranes (T1.6; docs/mimari/sahne-hucreleri.md "6."). Its oracle is the single world's view
//! ("6.9"): the same objects at the same poses, seen from the same grid point.
//!
//! The apart city of 49 boxes in 1 x 1, 2 x 2 and 3 x 2 cells, driven by the ledger on worlds of this thread, seen from
//! a roof inside a sub-box, roofs near a membrane and near the corner of the cells, a corner of the cube, a box lifted
//! above the city, the corner of a lifted box put on one membrane and that of another put on two.
//!
//! T1.6b1, the flood: every facet the single world's view sees is a candidate of the flood through the membranes, by
//! facet id and through the same region, and every silhouette with a visible run is one of its silhouettes, by front
//! and key. One cell floods as the single world; the flood does not depend on its workspace and changes no cell's mesh.
//!
//! T1.6b2, the wedges: the wedge of every silhouette of the flood through the membranes is traced; for a silhouette the
//! single world's flood has too (by front and key) its runs are the single world's, bound by bound as directions, with
//! labels by facet id and regions by owner sets. The wedges do not depend on their workspace and change no mesh; with
//! membranes some are walked by ghosts, some lie in a membrane's plane.
//!
//! T1.6b3a, the view: the visible parts through the membranes are the single world's in the form of `parts_words`
//! (rust/tetra-viewer/tests/camera.rs): facets by id, owners and corner keys by global ids, a plane of one mesh only by
//! its kind, corners as f32 bits; two edge keys that name one plane through the eye are equal (K20, B-4). No component
//! needs a witness ray; the view is the same on three threads.
//!
//! T1.6b3b, the witness rays ("6.6"): from every eye, on random segments into the city, the first surface crossing
//! through the cells (`SectorFlood::first_cut`) is the single world's (`Visibility::sight`): the same facet, or none.
//! A wall that fills the view, split by the membranes, has no label but a witness ray's; seen from an eye in another
//! cell and from one on a membrane, the view through the membranes is the single world's.
//!
//! T1.24b: open walls (docs/mimari/zarda-acik-duvar.md "5."): with the envelope every held object's shell is an open
//! object; the sunk city of 49 boxes in 1 x 1, 2 x 2 and 3 x 2 cells and the small general scene in 2 x 2 and 3 x 2,
//! seen from roofs, the cube's corners, held bodies' corners, their shells' open boundaries, the band of a gap and
//! the membranes, pass every check above: the open rules of the wedges and the slices of the witness rays carry
//! across the membranes.
//!
//! T1.6c: the view through the membranes is the same on 1, 2, 6 and 12 threads (K4); the measurement
//! (`the_views_through_the_membranes_measured`) times both views on 1 and 10 threads for 49 and 1,600 boxes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use tetra::error::MeshError;
use tetra::grid::{Point, S};
use tetra::mesh::{Mesh, VertexId};
use tetra::rng::Rng;
use tetra::walk::{Endpoint, WalkEvent, Walker};
use tetra::predicates::deep::{Dir, orient3d, plane_det};
use tetra::scenes::{City, CityLayout, Clutter, ObjectKind, city_scene, clutter_scene, object_scene};
use tetra::sectors::{Ledger, Plan, Split, carry_out};
use tetra::surface::{ObjectInput, Surface};
use tetra::visibility::{
    Arranged, ArrangementJob, Beyond, Blocker, Camera, Corner, CornerKey, Eye, FacetId, Frustum, Label, OneThread, PartView, PlaneKey, SectionIndex, SectorArrangementJob,
    SectorFlood, SectorFloodStats, SectorMesh, SectorView, SectorWedge, SectorWedgeJob, SectorWedgeStats, SectorWork, Verdict, ViewPhase, ViewStats, ViewWork,
    Visibility, Wedge, WedgeDir, WedgeFlood, WedgeJob, facet_ids, silhouette_key,
};
use tetra::world::{GapEnvelope, Pose, World, rotation_centre};

/// The entry and the exit distance of the cells, in world units (as in rust/tetra/tests/sectors.rs).
const ENTRY: f64 = 0.5;
const EXIT: f64 = 2.0;

/// The box of the objects' rest positions: the frame of every world.
fn frame(objects: &[ObjectInput]) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in objects.iter().flat_map(|o| &o.positions) {
        for k in 0..3 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    (lo, hi)
}

/// A split scene: the ledger and its cells' worlds, on this thread.
struct Cells {
    ledger: Ledger,
    worlds: Vec<World>,
}

impl Cells {
    /// The objects loaded at rest into n[0] x n[1] equal cells of their box.
    fn new(objects: &[ObjectInput], seed: u64, n: [usize; 2]) -> Self {
        let (lo, hi) = frame(objects);
        let ledger = Ledger::new((lo, hi), &Split::even(lo, hi, [n[0], n[1], 1]), ENTRY, EXIT).unwrap();
        let worlds = (0..ledger.cells()).map(|_| World::new(seed)).collect();
        let mut cells = Self { ledger, worlds };
        let (results, plan) = cells.ledger.add_objects(objects.to_vec());
        assert!(results.iter().all(Result::is_ok), "the ledger takes every object");
        cells.carry(plan);
        cells
    }

    fn carry(&mut self, plan: Plan) {
        let reports = self.worlds.iter_mut().zip(plan.orders).map(|(w, orders)| carry_out(w, orders)).collect();
        self.ledger.join(reports).expect("the cells do what the ledger plans");
    }

    fn step(&mut self, poses: &[(u32, Pose)]) {
        let plan = self.ledger.set_poses(poses).expect("a valid step");
        self.carry(plan);
    }

    /// What the view reads of every cell.
    fn meshes(&self) -> Vec<SectorMesh<'_>> {
        self.worlds.iter().enumerate().map(|(c, w)| SectorMesh { mesh: w.mesh(), placements: w.placements(), ids: self.ledger.ids(c as u32) }).collect()
    }
}

/// The single world of the same objects and frame.
fn single(objects: &[ObjectInput], seed: u64) -> World {
    let (lo, hi) = frame(objects);
    let mut w = World::new(seed);
    w.set_frame(lo, hi).unwrap();
    assert!(w.add_objects(objects.to_vec()).iter().all(Result::is_ok));
    w
}

/// The work of a view on this thread, keeping its wedges.
struct Keep(Vec<Wedge>);

impl ViewWork for Keep {
    fn wedges(&mut self, job: &WedgeJob, own: &mut WedgeFlood) -> Result<Vec<Wedge>, MeshError> {
        let wedges = job.trace_all(own)?;
        self.0 = wedges.clone();
        Ok(wedges)
    }

    fn arrangements<'a>(&mut self, job: &ArrangementJob<'a>) -> Vec<Arranged<'a>> {
        ViewWork::arrangements(&mut OneThread, job)
    }
}

/// A visible part by global names, as `parts_words` (rust/tetra-viewer/tests/camera.rs; T1.5a) words it: its facet by
/// id, its owners and the side each is seen from, its rings with corner keys (a plane of one mesh only as `Other(0)`:
/// "6.9") and corners as f32 bits.
type PlainPart = (FacetId, Vec<(u32, bool)>, Vec<Vec<(CornerKey, [u32; 3])>>);

fn plain(id: FacetId, owners: &[(u32, bool)], rings: &[Vec<Corner>]) -> PlainPart {
    let plane = |k: PlaneKey| if let PlaneKey::Other(_) = k { PlaneKey::Other(0) } else { k };
    let corner = |c: &Corner| {
        let key = match c.key {
            CornerKey::Planes([a, b]) => CornerKey::Planes([plane(a).min(plane(b)), plane(a).max(plane(b))]),
            k => k,
        };
        (key, c.position.map(|x| ((x / S as f64 - 0.5) as f32).to_bits()))
    };
    (id, owners.to_vec(), rings.iter().map(|r| r.iter().map(corner).collect()).collect())
}

/// The visible parts through the membranes against the single world's (T1.6b3a; K20): the same facets, owners, rings,
/// corners (f32 bits) and corner keys, except that two `Edge` keys naming one plane through the eye are equal: the eye
/// and the four ends of the two edges lie in one plane (exactly). A ring may then start at another corner, and the rings
/// of a part come in another order. Returns the corners whose keys are equal so only.
fn same_parts(cells: &[PlainPart], single: &[PlainPart], world: &World, eye: &Point, what: &str) -> u32 {
    let ends = |k: PlaneKey| match k {
        PlaneKey::Edge { object, ends } => Some(ends.map(|i| *world.mesh().position(world.placements()[object as usize].vertices[i as usize]))),
        _ => None,
    };
    let one_plane = |a: PlaneKey, b: PlaneKey| {
        a == b
            || match (ends(a), ends(b)) {
                (Some([p, q]), Some([r, t])) => orient3d(eye, &p, &q, &r) == 0 && orient3d(eye, &p, &q, &t) == 0,
                _ => false,
            }
    };
    let alike = |a: CornerKey, b: CornerKey| match (a, b) {
        (CornerKey::Planes([a0, a1]), CornerKey::Planes([b0, b1])) => one_plane(a0, b0) && one_plane(a1, b1) || one_plane(a0, b1) && one_plane(a1, b0),
        (a, b) => a == b,
    };
    assert_eq!(cells.iter().map(|x| x.0).collect::<Vec<_>>(), single.iter().map(|x| x.0).collect::<Vec<_>>(), "{what}: the facets with a visible part");
    let mut renamed = 0;
    for (x, y) in cells.iter().zip(single).filter(|(x, y)| x != y) {
        assert_eq!((&x.1, x.2.len()), (&y.1, y.2.len()), "{what}: facet {:?}: the owners and the number of rings", x.0);
        let mut free: Vec<&Vec<(CornerKey, [u32; 3])>> = y.2.iter().collect();
        for ring in &x.2 {
            // The single world's ring it is, from some corner on.
            let from = |r: &Vec<(CornerKey, [u32; 3])>, k: usize| ring.iter().zip(r.iter().cycle().skip(k)).all(|(c, d)| c.1 == d.1 && alike(c.0, d.0));
            let found = free.iter().enumerate().find_map(|(i, r)| (r.len() == ring.len()).then(|| (0..r.len()).find(|&k| from(r, k)).map(|k| (i, k))).flatten());
            let Some((i, k)) = found else {
                panic!("{what}: facet {:?}: the ring through the membranes {ring:?} is none of the single world's {:?}", x.0, y.2);
            };
            renamed += ring.iter().zip(free[i].iter().cycle().skip(k)).filter(|(c, d)| c.0 != d.0).count() as u32;
            free.remove(i);
        }
    }
    renamed
}

/// The grid box of the objects of a world.
fn grid_box(world: &World) -> (Point, Point) {
    let (mut lo, mut hi) = ([i64::MAX; 3], [i64::MIN; 3]);
    for p in world.placements() {
        for &v in &p.vertices {
            let q = world.mesh().position(v);
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(q[k]), hi[k].max(q[k]));
            }
        }
    }
    (lo, hi)
}

/// The first surface crossing through the cells against the single world's sight (T1.6b3b; "6.6") on `count` segments
/// from the eye to random grid points of the objects' box: both none, both at a face of one facet (by id), both at a
/// vertex of one place, or both at an edge. Returns the segments cut at a face, and those not cut.
fn same_cuts(cells: &Cells, flood: &SectorFlood, single: &World, eye: &Point, seed: u64, count: u32, what: &str) -> (u32, u32) {
    let meshes = cells.meshes();
    let mesh = single.mesh();
    let ids = facet_ids(mesh, single.placements(), |o| o);
    let at = eye_at(mesh, eye);
    let (lo, hi) = grid_box(single);
    let (mut rng, mut sight, mut walker) = (Rng::new(seed), Visibility::new(7), Walker::new(7));
    let (mut faces, mut open) = (0, 0);
    for _ in 0..count {
        let b: Point = [0, 1, 2].map(|k| rng.range(lo[k], hi[k]));
        let step = [0, 1, 2].map(|k| b[k] - eye[k]);
        let g = step.iter().fold(0i64, |g, &x| gcd(g, x.abs()));
        if g == 0 {
            continue;
        }
        let one = sight.sight(mesh, at, Endpoint::Point(b)).unwrap();
        let through = flood.first_cut(&meshes, step.map(|x| x / g), g, &mut walker).unwrap_or_else(|e| panic!("{what}: to {b:?}: {}: {}", e.rule, e.message));
        match (one.blocker, through) {
            (None, None) => open += 1,
            (Some(Blocker::Surface { at: WalkEvent::Face { mark, along: false, .. }, .. }), Some((c, WalkEvent::Face { mark: m, along: false, .. }))) => {
                assert_eq!(flood.facet_ids(c)[m as usize], ids[mark as usize], "{what}: the segment to {b:?} is cut at one facet");
                faces += 1;
            }
            (Some(Blocker::Surface { at: WalkEvent::Vertex { v, .. }, .. }), Some((c, WalkEvent::Vertex { v: w, .. }))) => {
                assert_eq!(meshes[c as usize].mesh.pos(w), mesh.pos(v), "{what}: the segment to {b:?} is cut at one vertex");
            }
            (Some(Blocker::Surface { at: WalkEvent::Edge { .. }, .. }), Some((_, WalkEvent::Edge { .. }))) => {}
            (x, y) => panic!("{what}: the segment to {b:?} is cut at {x:?} in the single world, through the cells at {y:?}"),
        }
    }
    (faces, open)
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The work of a view on scoped threads: each thread, with its own workspace, takes the next unit until none is left;
/// the results in order.
struct Threads(usize);

impl Threads {
    fn spread<T: Send>(&self, len: usize, unit: impl Fn(&mut WedgeFlood, usize) -> T + Sync) -> Vec<T> {
        let (unit, next) = (&unit, &AtomicUsize::new(0));
        let mut all: Vec<(usize, T)> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..self.0)
                .map(|_| {
                    s.spawn(move || {
                        let mut own = WedgeFlood::new(7);
                        let mut out = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            if i >= len {
                                break out;
                            }
                            out.push((i, unit(&mut own, i)));
                        }
                    })
                })
                .collect();
            threads.into_iter().flat_map(|t| t.join().expect("a unit")).collect()
        });
        all.sort_by_key(|x| x.0);
        all.into_iter().map(|x| x.1).collect()
    }
}

impl ViewWork for Threads {
    fn wedges(&mut self, job: &WedgeJob, _: &mut WedgeFlood) -> Result<Vec<Wedge>, MeshError> {
        self.spread(job.len(), |own, i| job.trace(own, i)).into_iter().collect()
    }

    fn arrangements<'a>(&mut self, job: &ArrangementJob<'a>) -> Vec<Arranged<'a>> {
        self.spread(job.len(), |_, i| job.cut(i))
    }
}

impl SectorWork for Threads {
    fn wedges(&mut self, job: &SectorWedgeJob, _: &mut WedgeFlood) -> Result<Vec<SectorWedge>, MeshError> {
        self.spread(job.len(), |own, i| job.trace(own, i)).into_iter().collect()
    }

    fn arrangements<'a>(&mut self, job: &SectorArrangementJob<'a>) -> Vec<Arranged<'a>> {
        self.spread(job.len(), |_, i| job.cut(i))
    }
}

/// A run of a wedge by global names: its bounds, its label by facet id, and its regions at s by owner sets.
type GlobalRun = (WedgeDir, WedgeDir, Label<FacetId>, Option<Vec<u32>>, Option<Vec<u32>>);

/// A wedge by global names: its plane's normal, the hidden side of its traces and its runs.
struct GlobalWedge {
    normal: Dir,
    hidden: i32,
    runs: Vec<GlobalRun>,
}

/// What the single world's view sees, by global names: the visible facets with the owner sets they are seen through,
/// the silhouettes with a visible run, the wedge of every silhouette, and (for one cell) all the candidates and
/// silhouettes of its flood.
struct Seen {
    visible: BTreeMap<FacetId, Vec<u32>>,
    visible_silhouettes: BTreeSet<(FacetId, PlaneKey)>,
    candidates: BTreeSet<FacetId>,
    /// The candidates the cover finds thin (T1.11b).
    thin: BTreeSet<FacetId>,
    silhouettes: BTreeSet<(FacetId, PlaneKey)>,
    wedges: BTreeMap<(FacetId, PlaneKey), GlobalWedge>,
    stats: ViewStats,
    parts: Vec<PlainPart>,
}

fn seen(world: &World, camera: &Camera) -> Seen {
    let mesh = world.mesh();
    let ids = facet_ids(mesh, world.placements(), |o| o);
    let mut view = PartView::new(7);
    let mut keep = Keep(Vec::new());
    let stats = view.view_with(mesh, camera, ViewPhase::Rings, &mut keep).unwrap();
    let flood = view.flood();
    let region = |f: u32| mesh.owner_sets[flood.region(f).expect("a candidate") as usize].clone();
    let visible = view.parts().iter().map(|p| (ids[p.facet as usize], region(p.facet))).collect();
    let (mut visible_silhouettes, mut silhouettes, mut wedges) = (BTreeSet::new(), BTreeSet::new(), BTreeMap::new());
    assert_eq!(keep.0.len(), flood.silhouettes().len());
    let set = |r: Option<u32>| r.map(|r| mesh.owner_sets[r as usize].clone());
    for (s, wedge) in flood.silhouettes().iter().zip(&keep.0) {
        let key = (ids[s.front as usize], silhouette_key(mesh, s, |o| o));
        silhouettes.insert(key);
        // A run is visible as the view takes it (`PartView::view_with`).
        if wedge.runs.iter().any(|r| r.label != Label::Hidden && r.front == flood.region(s.front)) {
            visible_silhouettes.insert(key);
        }
        let runs = wedge.runs.iter().map(|r| (r.from.clone(), r.to.clone(), r.label.map(|f| ids[f as usize]), set(r.arrival), set(r.front))).collect();
        wedges.insert(key, GlobalWedge { normal: wedge.normal.clone(), hidden: wedge.hidden, runs });
    }
    let candidates = flood.candidates().iter().map(|&f| ids[f as usize]).collect();
    let (all, verdicts) = flood.cover_verdicts();
    let thin = all.iter().zip(verdicts).filter(|(_, v)| **v == Verdict::Thin).map(|(&f, _)| ids[f as usize]).collect();
    let mut parts: Vec<PlainPart> = view.parts().iter().map(|p| plain(ids[p.facet as usize], &p.owners, &p.rings)).collect();
    parts.sort_by_key(|p| p.0);
    Seen { visible, visible_silhouettes, candidates, thin, silhouettes, wedges, stats, parts }
}

/// The labels and regions of runs, for a message.
fn labels(runs: &[GlobalRun]) -> Vec<String> {
    runs.iter()
        .map(|r| {
            let label = match r.2 {
                Label::Hidden => "hidden".to_string(),
                Label::Visible(Beyond::Facet(f)) => format!("facet {}.{}", f.object, f.index),
                Label::Visible(b) => format!("{b:?}"),
            };
            format!("{label} {:?} {:?}", r.3, r.4)
        })
        .collect()
}

/// A wedge through the membranes against the single world's wedge of the same silhouette (T1.6b2, "6.9"): the same
/// hidden side and runs. The silhouette's ends may be in the other order in the front's home: then the normal is the
/// opposite, the runs go the other way and a direction n x m is (-n) x (-m).
fn same_wedge(single: &GlobalWedge, cells: &SectorWedge, flood: &SectorFlood, what: &str) {
    let flipped = cells.normal != single.normal;
    assert!(!flipped || cells.normal == single.normal.neg(), "{what}: the wedge plane through the membranes is the single world's");
    let turn = |d: &WedgeDir| if flipped { WedgeDir { m: d.m.neg() } } else { d.clone() };
    let set = |r: Option<u32>| r.map(|r| flood.region_set(r).to_vec());
    let mut runs: Vec<GlobalRun> = cells.runs.iter().map(|r| (turn(&r.from), turn(&r.to), r.label, set(r.arrival), set(r.front))).collect();
    if flipped {
        runs.reverse();
        runs.iter_mut().for_each(|r| std::mem::swap(&mut r.0, &mut r.1));
    }
    assert_eq!(cells.hidden, if flipped { -single.hidden } else { single.hidden }, "{what}: the hidden side");
    let same = |a: &WedgeDir, b: &WedgeDir| plane_det(&single.normal, &a.m, &b.m) == 0;
    let alike = runs.len() == single.runs.len()
        && runs.iter().zip(&single.runs).all(|(a, b)| same(&a.0, &b.0) && same(&a.1, &b.1) && (&a.2, &a.3, &a.4) == (&b.2, &b.3, &b.4));
    assert!(alike, "{what}: the runs through the membranes {:?} are not the single world's {:?}", labels(&runs), labels(&single.runs));
}

/// True if a wedge plane through the eye is a membrane's plane.
fn in_membrane(normal: &Dir, eye: &Point, ledger: &Ledger) -> bool {
    let n = normal.grid().expect("a wedge plane of grid points");
    (0..3).any(|k| (0..3).all(|j| j == k || n[j] == 0) && ledger.membranes()[k].contains(&eye[k]))
}

/// What the wedges through the membranes of one eye did.
#[derive(Default)]
struct WedgeCounts {
    traced: u32,
    compared: u32,
    /// Candidate triangles the wedges examined without and with the index by home (T1.10b).
    examined: [u64; 2],
    in_membrane: u32,
    ghosts: u32,
    handed: u32,
    parts: u32,
    renamed: u32,
    view_ms: f64,
    cut: u32,
    open: u32,
}

/// The eye at a grid point of a mesh: the vertex there, or else a free eye (T1.32a; docs/mimari/gezer-kamera.md "2.").
fn eye_at(mesh: &Mesh, p: &Point) -> Eye {
    (0..mesh.vertices.len() as VertexId).find(|&v| !mesh.is_deep(v) && mesh.position(v) == p).map_or(Eye::Point(*p), Eye::Vertex)
}

/// The grid points of an object's vertices in the single world.
fn corners(world: &World, o: u32) -> Vec<Point> {
    world.placements()[o as usize].vertices.iter().map(|&v| *world.mesh().position(v)).collect()
}

/// The highest corners of an object.
fn roof(world: &World, o: u32) -> Vec<Point> {
    let all = corners(world, o);
    let top = all.iter().map(|p| p[2]).max().unwrap();
    all.into_iter().filter(|p| p[2] == top).collect()
}

/// A camera at grid point `eye` of the single world looking at grid point `at`.
fn camera(world: &World, eye: &Point, at: &Point) -> Camera {
    let look = [0, 1, 2].map(|k| (at[k] - eye[k]) as f64);
    let flat = look[0].hypot(look[1]);
    let up = if look[2].abs() > 4.0 * flat { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    Camera { eye: eye_at(world.mesh(), eye), frustum: Frustum::from_view(look, up, std::f64::consts::FRAC_PI_2, 16.0 / 9.0).unwrap() }
}

/// The translation that puts the rest coordinate p of an object rotating about c exactly at `target` (`Pose::apply`
/// adds (p - c) and c + t).
fn exact_shift(p: f64, c: f64, target: f64) -> f64 {
    let mut t = target - p;
    for _ in 0..64 {
        let at = (p - c) + (c + t);
        if at == target {
            return t;
        }
        t = if at < target { t.next_up() } else { t.next_down() };
    }
    panic!("no shift puts {p} at {target}");
}

/// The flood through the membranes and its wedges against the single world's view from one eye; returns the flood's
/// sizes and what the wedges did.
fn check(cells: &Cells, single: &World, eye: &Point, at: &Point, what: &str) -> (SectorFloodStats, WedgeCounts) {
    let camera = camera(single, eye, at);
    let t = Instant::now();
    let seen = seen(single, &camera);
    let single_ms = t.elapsed().as_secs_f64() * 1e3;
    let meshes = cells.meshes();
    let digests: Vec<u64> = meshes.iter().map(|m| m.mesh.digest()).collect();
    let mut flood = SectorFlood::new(7);
    let t = Instant::now();
    let stats = flood.flood(&cells.ledger, &meshes, eye, &camera.frustum).unwrap_or_else(|e| panic!("{what}: {}: {}", e.rule, e.message));
    let flood_ms = t.elapsed().as_secs_f64() * 1e3;
    let candidates: BTreeMap<FacetId, Vec<u32>> = flood.candidates().iter().map(|c| (c.id, flood.region_set(c.region).to_vec())).collect();
    let silhouettes: BTreeSet<(FacetId, PlaneKey)> = flood.silhouettes().iter().map(|s| (s.front, s.key)).collect();
    assert_eq!(silhouettes.len(), flood.silhouettes().len(), "{what}: a silhouette once by front and key");
    for (id, region) in &seen.visible {
        assert_eq!(candidates.get(id), Some(region), "{what}: the visible facet {id:?} is a candidate through the same region");
    }
    for key in &seen.visible_silhouettes {
        assert!(matches!(key.1, PlaneKey::Edge { .. }), "{what}: a silhouette of the apart city is named by its ends");
        assert!(silhouettes.contains(key), "{what}: the silhouette {key:?} with a visible run is a silhouette of the flood");
    }
    for s in flood.silhouettes() {
        assert_eq!(cells.ledger.home(s.front.object), Some(s.home), "{what}: a silhouette is found in its front's home");
    }
    // T1.11c: the cover keeps the facets with a point seen under the closed rule, and every facet of positive area seen
    // is a candidate of both floods: the cells keep the single world's candidates, through the same regions, but for
    // thin ones that one of the floods does not reach (B-8: seen only along the plane of a marked face, or along a
    // membrane's line).
    let (before, verdicts) = flood.cover_verdicts();
    assert_eq!(before.len(), verdicts.len(), "{what}: a verdict for every candidate");
    let kept: BTreeSet<FacetId> = candidates.keys().copied().collect();
    let thin: BTreeSet<FacetId> = before.iter().zip(verdicts).filter(|(_, v)| **v == Verdict::Thin).map(|(c, _)| c.id).collect();
    for x in kept.symmetric_difference(&seen.candidates) {
        assert!(thin.contains(x) || seen.thin.contains(x), "{what}: {x:?}, kept by one view only, is thin");
    }
    let (more, fewer) = (kept.difference(&seen.candidates).count(), seen.candidates.difference(&kept).count());
    println!("{what}: the cover keeps {} of {} candidates; thin ones only the cells keep {more}, only the single world {fewer}", kept.len(), before.len());
    if cells.ledger.cells() == 1 {
        assert_eq!(silhouettes, seen.silhouettes, "{what}: one cell has the single world's silhouettes");
        assert_eq!((stats.waves, stats.gates), (1, 0));
    }
    // Another workspace, and the same one again, flood the same.
    let mut other = SectorFlood::new(99);
    for f in [&mut other, &mut flood] {
        assert_eq!(f.flood(&cells.ledger, &meshes, eye, &camera.frustum).unwrap(), stats, "{what}: the sizes again");
        assert_eq!(f.candidates().iter().map(|c| c.id).collect::<Vec<_>>(), candidates.keys().copied().collect::<Vec<_>>(), "{what}: the candidates again");
        assert_eq!(f.silhouettes().iter().map(|s| (s.front, s.key)).collect::<BTreeSet<_>>(), silhouettes, "{what}: the silhouettes again");
    }
    // T1.9c: the gates hand their cones over. Without, their tets start with the frustum's cone whole (T1.9b): the
    // candidates and the silhouettes with the cones handed over are among those, and hold the visible ones (above).
    let mut whole = SectorFlood::new(7);
    whole.set_hand_over(false);
    let before = whole.flood(&cells.ledger, &meshes, eye, &camera.frustum).unwrap();
    let wider: BTreeMap<FacetId, Vec<u32>> = whole.candidates().iter().map(|c| (c.id, whole.region_set(c.region).to_vec())).collect();
    for (id, region) in &candidates {
        assert_eq!(wider.get(id), Some(region), "{what}: the candidate {id:?} with the cones handed over is one without, through the same region");
    }
    let wider: BTreeSet<(FacetId, PlaneKey)> = whole.silhouettes().iter().map(|s| (s.front, s.key)).collect();
    assert!(silhouettes.is_subset(&wider), "{what}: the silhouettes with the cones handed over are among those without");
    assert!(stats.gates <= before.gates && stats.waves == before.waves, "{what}: a gate tet no cone reaches does not start");

    // T1.6b2: every wedge through the membranes; those of the single world's silhouettes have its runs.
    let mut counts = WedgeCounts::default();
    let (mut own, mut fresh) = (WedgeFlood::new(7), WedgeFlood::new(99));
    let t = Instant::now();
    let wedges: Vec<SectorWedge> = (0..flood.silhouettes().len())
        .map(|i| flood.wedge(&meshes, i, &mut own).unwrap_or_else(|e| panic!("{what}: wedge {i}: {}: {}", e.rule, e.message)))
        .collect();
    let wedges_ms = t.elapsed().as_secs_f64() * 1e3;
    // T1.10b: through the candidates' triangles by home in box trees, the same wedges and sections, fewer triangles.
    let index: Vec<SectionIndex> = (0..meshes.len())
        .map(|h| {
            let mut x = SectionIndex::default();
            x.build(meshes[h].mesh, flood.candidates().iter().filter(|c| c.home as usize == h).map(|c| c.facet));
            x
        })
        .collect();
    let mut indexed = WedgeFlood::new(5);
    for (i, (s, wedge)) in flood.silhouettes().iter().zip(&wedges).enumerate() {
        counts.traced += 1;
        counts.ghosts += wedge.stats.ghosts;
        counts.handed += wedge.stats.handed;
        assert_eq!(&flood.wedge(&meshes, i, &mut fresh).unwrap(), wedge, "{what}: wedge {i} in another workspace");
        let through = flood.wedge_with(&meshes, Some(&index), i, &mut indexed).unwrap();
        assert_eq!(fresh.sections(), indexed.sections(), "{what}: wedge {i}: the sections through the index");
        assert_eq!((&through.normal, through.hidden, &through.runs), (&wedge.normal, wedge.hidden, &wedge.runs), "{what}: wedge {i} through the index");
        let plain = |x: &SectorWedgeStats| SectorWedgeStats { examined: 0, ..*x };
        assert_eq!(plain(&through.stats), plain(&wedge.stats), "{what}: wedge {i} through the index: sizes");
        assert!(through.stats.examined <= wedge.stats.examined, "{what}: wedge {i}: more triangles examined through the index");
        counts.examined[0] += wedge.stats.examined as u64;
        counts.examined[1] += through.stats.examined as u64;
        let Some(single) = seen.wedges.get(&(s.front, s.key)) else { continue };
        same_wedge(single, wedge, &flood, &format!("{what}, the wedge of {:?} from {:?}", s.key, s.front));
        counts.compared += 1;
        counts.in_membrane += in_membrane(&wedge.normal, eye, &cells.ledger) as u32;
    }
    if cells.ledger.cells() == 1 {
        assert_eq!(counts.compared, counts.traced, "{what}: one cell has the single world's wedges");
    }

    // T1.6b3a: the visible parts through the membranes are the single world's.
    let mut view = SectorView::new(7);
    let t = Instant::now();
    let view_stats = view.view(&cells.ledger, &meshes, eye, &camera.frustum).unwrap_or_else(|e| panic!("{what}: the view: {}: {}", e.rule, e.message));
    let view_ms = t.elapsed().as_secs_f64() * 1e3;
    assert_eq!((view_stats.unresolved, view_stats.conflicts), (0, 0), "{what}: no component needs a witness ray");
    let parts: Vec<PlainPart> = view.parts().iter().map(|p| plain(p.id, &p.owners, &p.rings)).collect();
    counts.renamed = same_parts(&parts, &seen.parts, single, eye, what);
    for n in [2, 6, 12] {
        let mut threads = SectorView::new(99);
        assert_eq!(threads.view_with(&cells.ledger, &meshes, eye, &camera.frustum, &mut Threads(n)).unwrap(), view_stats, "{what}: the view's sizes on {n} threads");
        assert_eq!(threads.parts(), view.parts(), "{what}: the view on {n} threads");
    }
    assert_eq!(meshes.iter().map(|m| m.mesh.digest()).collect::<Vec<_>>(), digests, "{what}: the view changes no mesh");
    counts.parts = parts.len() as u32;
    counts.view_ms = view_ms;

    // T1.6b3b: the first surface crossing through the cells is the single world's.
    let (faces, open) = same_cuts(cells, &flood, single, eye, eye[0] as u64 ^ eye[1] as u64, 120, what);
    assert!(faces > 0, "{what}: segments are cut at faces");
    (counts.cut, counts.open) = (faces, open);
    println!(
        "{what}: single {} candidates, {} visible, {} silhouettes, {} visible ({} components, {} witness rays; {single_ms:.0} ms the view); cells {} candidates, {} silhouettes, \
         {} eye cells, {} waves, {} gate tets, {} tets, {} found ({flood_ms:.1} ms; without the cones handed over {} candidates, {} silhouettes, {} tets); wedges {} traced, {} compared, {} in a membrane, \
         {} ghost beams, {} handovers ({wedges_ms:.0} ms), {} triangles examined, {} through the index; view {} visible parts, {} corners named by another edge of their plane ({:.0} ms); segments {} cut at a face, {} open",
        seen.candidates.len(),
        seen.visible.len(),
        seen.silhouettes.len(),
        seen.visible_silhouettes.len(),
        seen.stats.components,
        seen.stats.witnesses,
        stats.candidates,
        stats.silhouettes,
        stats.eye_cells,
        stats.waves,
        stats.gates,
        stats.reached,
        stats.found,
        before.candidates,
        before.silhouettes,
        before.reached,
        counts.traced,
        counts.compared,
        counts.in_membrane,
        counts.ghosts,
        counts.handed,
        counts.examined[0],
        counts.examined[1],
        counts.parts,
        counts.renamed,
        counts.view_ms,
        counts.cut,
        counts.open
    );
    (stats, counts)
}

#[test]
fn the_flood_through_the_membranes_holds_what_the_single_world_sees() {
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let objects = city_scene(&city);
    let at = |row: u32, column: u32| row * 7 + column;
    let (lo, hi) = frame(&objects);
    for n in [[1, 1], [2, 2], [3, 2]] {
        let mut cells = Cells::new(&objects, city.seed, n);
        let mut single = single(&objects, city.seed);
        let map = *cells.ledger.map();
        let ground = map.to_grid([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, lo[2]]).unwrap();
        // The meeting of the first membranes on x and on y (the middle of the city with one cell on an axis).
        let world_mid = |k: usize| if n[k] > 1 { lo[k] + (hi[k] - lo[k]) / n[k] as f64 } else { (lo[k] + hi[k]) / 2.0 };
        let mid = [world_mid(0), world_mid(1)];
        let grid_mid = map.to_grid([mid[0], mid[1], lo[2]]).unwrap();
        let what = |eye: &str| format!("{} x {} cells, {eye}", n[0], n[1]);

        let mut stats = BTreeMap::new();
        for (name, eye) in city_eyes(&city, &single, grid_mid) {
            stats.insert(name, check(&cells, &single, &eye, &ground, &what(name)));
        }

        // A box at the city's edge goes up above the city; the box nearest the middle goes up and puts the corner of
        // its roof on the membranes; the box of the first row nearest the membrane on x goes up and puts the corner of
        // its roof on that membrane alone.
        let above = at(6, 0);
        let centre = |o: u32| rotation_centre(&objects[o as usize].positions);
        let nearest = |boxes: &mut dyn Iterator<Item = u32>, d: &dyn Fn(u32) -> f64| boxes.min_by(|&a, &b| d(a).total_cmp(&d(b))).unwrap();
        let on = nearest(&mut (0..49u32), &|o| (centre(o)[0] - mid[0]).hypot(centre(o)[1] - mid[1]));
        let beside = nearest(&mut (0..7u32).map(|column| at(0, column)), &|o| (centre(o)[0] - mid[0]).abs());
        let lift = |o: u32, onto: [Option<f64>; 2]| {
            let (_, top) = frame(std::slice::from_ref(&objects[o as usize]));
            let c = centre(o);
            let t = [0, 1].map(|k| onto[k].map_or(0.0, |m| exact_shift(top[k], c[k], m)));
            (o, Pose { q: [0.0, 0.0, 0.0, 1.0], t: [t[0], t[1], 30.0] })
        };
        let poses = [lift(above, [None, None]), lift(on, [Some(mid[0]), Some(mid[1])]), lift(beside, [Some(mid[0]), None])];
        cells.step(&poses);
        single.set_poses(&poses).unwrap();
        let below = *corners(&single, above).iter().filter(|p| p[2] == corners(&single, above).iter().map(|p| p[2]).min().unwrap()).max_by_key(|p| p[0] + p[1]).unwrap();
        let on_corner = *roof(&single, on).iter().find(|p| p[0] == grid_mid[0] && p[1] == grid_mid[1]).expect("a roof corner on the membranes");
        let beside_corner = *roof(&single, beside).iter().filter(|p| p[0] == grid_mid[0]).max_by_key(|p| p[1]).expect("a roof corner on the membrane");
        stats.insert("above the city", check(&cells, &single, &below, &ground, &what("above the city")));
        stats.insert("on the membranes", check(&cells, &single, &on_corner, &ground, &what("on the membranes")));
        stats.insert("on a membrane", check(&cells, &single, &beside_corner, &ground, &what("on a membrane")));
        // Free eyes (T1.32a): over the street beside the first cell's roof, on the first membrane on x above the
        // ground (none on y), and inside the box nearest the middle; none is a vertex of a mesh.
        let roof_inside = city_eyes(&city, &single, grid_mid)[0].1;
        let over_street = [roof_inside[0] + S / 97, roof_inside[1] + S / 89, roof_inside[2] + S / 61];
        let over_membrane = [grid_mid[0], grid_mid[1] + S / 53, ground[2] + S / 23];
        let box_corners = corners(&single, at(3, 4));
        let in_box = [0, 1, 2].map(|k| box_corners.iter().map(|p| p[k]).sum::<i64>() / box_corners.len() as i64 + 3);
        for (name, eye) in [("free over a street", over_street), ("free on a membrane", over_membrane), ("free in a box", in_box)] {
            assert!(matches!(eye_at(single.mesh(), &eye), Eye::Point(_)), "{}: a free eye", what(name));
            stats.insert(name, check(&cells, &single, &eye, &ground, &what(name)));
        }
        let holding = cells.ledger.held(on).len() as u32;
        if n != [1, 1] {
            let membranes = cells.ledger.membranes();
            assert_eq!([on_corner[0], on_corner[1]], [membranes[0][0], membranes[1][0]], "the eye is on the first membranes");
            assert!(beside_corner[0] == membranes[0][0] && !membranes[1].contains(&beside_corner[1]), "the eye is on the first membrane on x alone");
            assert_eq!(stats["on the membranes"].0.eye_cells, 4, "{}: four cells hold the eye", what("on the membranes"));
            assert_eq!(stats["on a membrane"].0.eye_cells, 2, "{}: two cells hold the eye", what("on a membrane"));
            assert_eq!(holding, 4, "the lifted box is in the four cells");
            assert!(stats.values().any(|s| s.0.gates > 0 && s.0.waves > 1), "the floods go through the gates");
            // An eye inside a box sees its inner faces alone: no silhouette, no wedge.
            assert!(stats.iter().filter(|(name, _)| **name != "free in a box").all(|(_, s)| s.1.compared > 0), "{}: every eye compares wedges", what("every eye"));
            assert!(stats.values().any(|s| s.1.ghosts > 0 && s.1.handed > 0), "{}: wedges are handed over and walked by ghosts", what("an eye"));
            assert!(stats.values().any(|s| s.1.in_membrane > 0), "{}: a wedge plane is a membrane's plane", what("an eye"));
        }
    }
}

/// The eyes of a city's views (T1.6b1): a roof inside the first cell, the roofs nearest the membrane on x and the corner
/// of the cells (not on them; `mid` is that corner on the grid), and the corner of the cube above and outside the city.
fn city_eyes(city: &City, single: &World, mid: Point) -> [(&'static str, Point); 4] {
    let at = |row: u32, column: u32| row * city.columns() + column;
    let roofs: Vec<Point> = (0..city.objects).flat_map(|o| roof(single, o)).collect();
    let inside = *roof(single, at(1, 1)).iter().max_by_key(|p| p[0] + p[1]).unwrap();
    let off = |p: &Point| p[0] != mid[0] && p[1] != mid[1];
    let near_membrane = *roofs.iter().filter(|p| off(p) && (p[1] - mid[1]).abs() > S / 8).min_by_key(|p| (p[0] - mid[0]).abs()).unwrap();
    let near_corner = *roofs.iter().filter(|p| off(p)).min_by_key(|p| (p[0] - mid[0]).abs() + (p[1] - mid[1]).abs()).unwrap();
    let cube = (0..8).map(|v| *single.mesh().position(v)).find(|p| p.iter().all(|&x| x == S)).unwrap();
    [("roof inside", inside), ("roof near a membrane", near_membrane), ("roof near the corner", near_corner), ("cube corner", cube)]
}

/// The single world's view and the view through the membranes from one eye, each on one thread and on `threads`
/// threads, timed in ms; checked against each other (K20) and across the thread counts. Returns a row of the table.
fn timed(cells: &Cells, single: &World, eye: &Point, at: &Point, threads: usize, what: &str) -> String {
    let camera = camera(single, eye, at);
    let mesh = single.mesh();
    let ids = facet_ids(mesh, single.placements(), |o| o);
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    let (mut one, mut many) = (PartView::new(7), PartView::new(7));
    let t = Instant::now();
    let s1 = one.view_with(mesh, &camera, ViewPhase::Rings, &mut OneThread).unwrap();
    let single_one = ms(t);
    let t = Instant::now();
    many.view_with(mesh, &camera, ViewPhase::Rings, &mut Threads(threads)).unwrap();
    let single_many = ms(t);
    assert_eq!(one.parts(), many.parts(), "{what}: the single world's view on threads");
    let mut expected: Vec<PlainPart> = one.parts().iter().map(|p| plain(ids[p.facet as usize], &p.owners, &p.rings)).collect();
    expected.sort_by_key(|p| p.0);
    let meshes = cells.meshes();
    let (mut one, mut many) = (SectorView::new(7), SectorView::new(7));
    let t = Instant::now();
    let c1 = one.view(&cells.ledger, &meshes, eye, &camera.frustum).unwrap_or_else(|e| panic!("{what}: {}: {}", e.rule, e.message));
    let cells_one = ms(t);
    let t = Instant::now();
    let cn = many.view_with(&cells.ledger, &meshes, eye, &camera.frustum, &mut Threads(threads)).unwrap();
    let cells_many = ms(t);
    assert_eq!((one.parts(), c1), (many.parts(), cn), "{what}: the view through the membranes on threads");
    let parts: Vec<PlainPart> = one.parts().iter().map(|p| plain(p.id, &p.owners, &p.rings)).collect();
    let renamed = same_parts(&parts, &expected, single, eye, what);
    // T1.9d, T1.11d: the view through the membranes on the threads with the frustum flood (T1.6), with cones that the
    // gates do not hand over (T1.9b), with them handed over (T1.9c), all three without the cover, and with the cover
    // (T1.11c): the best of three, the same parts; candidates, silhouettes and ms.
    let mut earlier = Vec::new();
    let cone = Some(tetra::visibility::Cones::DEFAULT);
    for (cones, hand_over, cover) in [(None, false, false), (cone, false, false), (cone, true, false), (cone, true, true)] {
        let mut v = SectorView::new(7);
        v.set_cones(cones);
        v.set_hand_over(hand_over);
        v.set_cover(cover);
        let (mut best, mut stats) = (f64::MAX, None);
        for _ in 0..3 {
            let t = Instant::now();
            stats = Some(v.view_with(&cells.ledger, &meshes, eye, &camera.frustum, &mut Threads(threads)).unwrap());
            best = best.min(ms(t));
        }
        let s = stats.unwrap();
        // The single world's parts (K20): a corner's name depends on the candidates, which the floods change (B-4).
        let got: Vec<PlainPart> = v.parts().iter().map(|p| plain(p.id, &p.owners, &p.rings)).collect();
        same_parts(&got, &expected, single, eye, &format!("{what}, cones {}, hand over {hand_over}, cover {cover}", cones.is_some()));
        earlier.push(format!("{} / {} / {best:.0}", s.flood.candidates, s.flood.silhouettes));
    }
    // T1.11d: the single world's view on the threads without the cover (T1.9) and with it (T1.11b), the best of three.
    for cover in [false, true] {
        let mut v = PartView::new(7);
        v.set_cover(cover);
        let mut best = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            v.view_with(mesh, &camera, ViewPhase::Rings, &mut Threads(threads)).unwrap();
            best = best.min(ms(t));
        }
        earlier.push(format!("{best:.0}"));
    }
    format!(
        "{what} | {single_one:.0} | {single_many:.0} | {cells_one:.0} | {cells_many:.0} | {:.2} | {:.2} | {} / {} | {} / {} | {} | {} | {} | {} | {renamed} | {}",
        cells_one / single_one,
        cells_many / single_many,
        s1.flood.candidates,
        c1.flood.candidates,
        s1.flood.silhouettes,
        c1.flood.silhouettes,
        c1.ghosts,
        c1.handed,
        s1.witnesses,
        c1.witnesses,
        earlier.join(" | ")
    )
}

#[test]
#[ignore = "a measurement, in release: about 2 minutes; TETRA_SAMPLE=1 times one eye of 1,600 boxes"]
fn the_views_through_the_membranes_measured() {
    let sample = std::env::var("TETRA_SAMPLE").is_ok();
    println!(
        "boxes, cells, eye | single 1 | single 10 | cells 1 | cells 10 (ms) | cells / single on 1 | on 10 | candidates single / cells | silhouettes | \
         ghost beams | handovers | witness rays single | cells | corners renamed (K20) | cells on 10 without the cover: frustum flood (T1.6), cones without the handover (T1.9b), with it (T1.9c); with the cover (T1.11c): candidates / silhouettes / ms (the best of 3) | single on 10 without the cover (T1.9), with it (T1.11b): ms (the best of 3)"
    );
    for boxes in if sample { vec![1600] } else { vec![49, 1600] } {
        let city = City::boxes(CityLayout::Apart, boxes, 1);
        let objects = city_scene(&city);
        let (lo, hi) = frame(&objects);
        let t = Instant::now();
        let single = single(&objects, city.seed);
        let load = t.elapsed().as_secs_f64() * 1e3;
        for n in [[2, 2], [3, 2]] {
            let t = Instant::now();
            let cells = Cells::new(&objects, city.seed, n);
            let split = t.elapsed().as_secs_f64() * 1e3;
            let map = *cells.ledger.map();
            let ground = map.to_grid([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, lo[2]]).unwrap();
            let mid = map.to_grid([lo[0] + (hi[0] - lo[0]) / n[0] as f64, lo[1] + (hi[1] - lo[1]) / n[1] as f64, lo[2]]).unwrap();
            println!("{boxes} boxes: loaded in {load:.0} ms; {} x {} cells loaded in {split:.0} ms", n[0], n[1]);
            for (name, eye) in city_eyes(&city, &single, mid) {
                println!("{}", timed(&cells, &single, &eye, &ground, 10, &format!("{boxes}, {} x {}, {name}", n[0], n[1])));
                if sample {
                    return;
                }
            }
        }
    }
}

/// The box from `lo` to `hi` (`ObjectKind::Box`, outward).
fn cuboid(name: &str, lo: [f64; 3], hi: [f64; 3]) -> ObjectInput {
    let mut o = object_scene(ObjectKind::Box, 0, 0).remove(0);
    o.positions = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] })).collect();
    o.name = name.into();
    o
}

#[test]
fn a_wall_that_fills_the_view_is_seen_by_witness_rays_through_the_membranes() {
    // A wall 20 wide and 20 high, 4 units in front of a small box whose corners are the eyes; split into 3 x 2 cells,
    // so that the wall lies in three cells and the eyes in others, one eye on a membrane.
    let objects = vec![cuboid("wall", [-10.0, 4.0, 0.0], [10.0, 6.0, 20.0]), cuboid("eye", [-1.0, -1.0, 9.0], [0.0, 0.0, 10.0])];
    for n in [[1, 1], [3, 2], [2, 2]] {
        let cells = Cells::new(&objects, 5, n);
        let single = single(&objects, 5);
        let eye_box = corners(&single, 1);
        let wall = corners(&single, 0);
        let face = |y: i64| wall.iter().filter(|p| p[1] == y).copied().collect::<Vec<Point>>();
        let front = face(wall.iter().map(|p| p[1]).min().unwrap());
        let centre = [0, 1, 2].map(|k| (front.iter().map(|p| p[k]).min().unwrap() + front.iter().map(|p| p[k]).max().unwrap()) / 2);
        // The eye box's corner nearest the wall and its corner farthest in x on that side.
        let near = *eye_box.iter().max_by_key(|p| (p[1], p[0], p[2])).unwrap();
        let side = *eye_box.iter().filter(|p| p[1] == near[1]).min_by_key(|p| (p[0], -p[2])).unwrap();
        for (name, eye) in [("the near corner", near), ("the side corner", side)] {
            let what = format!("{} x {} cells, the wall from {name}", n[0], n[1]);
            let camera = camera(&single, &eye, &[eye[0], centre[1], eye[2]]);
            let mut view = PartView::new(7);
            let stats = view.view(single.mesh(), &camera).unwrap();
            assert!(stats.witnesses > 0, "{what}: the single world needs a witness ray");
            let ids = facet_ids(single.mesh(), single.placements(), |o| o);
            let mut expected: Vec<PlainPart> = view.parts().iter().map(|p| plain(ids[p.facet as usize], &p.owners, &p.rings)).collect();
            expected.sort_by_key(|p| p.0);
            let meshes = cells.meshes();
            let mut through = SectorView::new(7);
            let got = through.view(&cells.ledger, &meshes, &eye, &camera.frustum).unwrap_or_else(|e| panic!("{what}: {}: {}", e.rule, e.message));
            assert!(got.witnesses > 0 && got.unresolved == 0, "{what}: witness rays through the cells decide: {got:?}");
            let parts: Vec<PlainPart> = through.parts().iter().map(|p| plain(p.id, &p.owners, &p.rings)).collect();
            same_parts(&parts, &expected, &single, &eye, &what);
            let (faces, _) = same_cuts(&cells, through.flood(), &single, &eye, 31, 200, &what);
            assert!(faces > 0, "{what}: segments are cut at faces");
            let membranes = cells.ledger.membranes();
            println!(
                "{what}: {} visible parts; single {} witness rays; cells {} eye cells, {} witness rays; membranes {:?}, the eye at {:?}",
                parts.len(),
                stats.witnesses,
                got.flood.eye_cells,
                got.witnesses,
                membranes,
                eye
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// T1.24b: open walls through the membranes (docs/mimari/zarda-acik-duvar.md "5."). With the envelope every held object's
// shell is an open object in the mesh; the oracle is the single world's view with the same envelope.

/// The objects loaded at rest into n[0] x n[1] cells with the envelope at width w given before them.
fn enveloped_cells(objects: &[ObjectInput], seed: u64, n: [usize; 2], w: f64) -> Cells {
    let (lo, hi) = frame(objects);
    let ledger = Ledger::new((lo, hi), &Split::even(lo, hi, [n[0], n[1], 1]), ENTRY, EXIT).unwrap();
    let worlds = (0..ledger.cells()).map(|_| World::new(seed)).collect();
    let mut cells = Cells { ledger, worlds };
    let plan = cells.ledger.set_gap(Some(w)).unwrap();
    cells.carry(plan);
    let (results, plan) = cells.ledger.add_objects(objects.to_vec());
    assert!(results.iter().all(Result::is_ok), "the ledger takes every object");
    cells.carry(plan);
    cells
}

/// The single world with the envelope at width w given before the objects.
fn single_enveloped(objects: &[ObjectInput], seed: u64, w: f64) -> World {
    let (lo, hi) = frame(objects);
    let mut world = World::new(seed);
    world.set_frame(lo, hi).unwrap();
    world.set_gap_mode(Some(0), Some(GapEnvelope::new(w))).unwrap();
    assert!(world.add_objects(objects.to_vec()).iter().all(Result::is_ok));
    world
}

/// A vertex of an open boundary of a shell, the greatest by `key` among those `keep` takes.
fn open_corner(shell: &Surface, keep: impl Fn(&Point) -> bool, key: impl Fn(&Point) -> i64) -> Option<Point> {
    let boundary: BTreeSet<u32> = shell.segments.iter().filter(|s| s.is_open()).flat_map(|s| s.vertices).collect();
    boundary.iter().map(|&v| shell.vertices[v as usize]).filter(|p| keep(p)).max_by_key(|p| key(p))
}

#[test]
fn the_view_through_the_membranes_carries_open_walls() {
    let w = 0.1;
    let mut views = 0;
    // The standard scene's small size, z up: the sunk city of 49 boxes, every box held with its shell.
    let city = City::boxes(CityLayout::Sunk, 49, 1);
    let objects = city_scene(&city);
    let (lo, hi) = frame(&objects);
    let floor_top = objects[0].positions.iter().map(|p| p[2]).fold(f64::MIN, f64::max);
    let centre = |o: u32| rotation_centre(&objects[o as usize].positions);
    let rest_box = |o: u32| frame(std::slice::from_ref(&objects[o as usize]));
    for n in [[1, 1], [2, 2], [3, 2]] {
        let mut cells = enveloped_cells(&objects, city.seed, n, w);
        let mut single = single_enveloped(&objects, city.seed, w);
        assert_eq!(single.gapped().len(), 49, "every box is held");
        let map = *cells.ledger.map();
        let ground = map.to_grid([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, lo[2]]).unwrap();
        let world_mid = |k: usize| if n[k] > 1 { lo[k] + (hi[k] - lo[k]) / n[k] as f64 } else { (lo[k] + hi[k]) / 2.0 };
        let mid = [world_mid(0), world_mid(1)];
        let grid_mid = map.to_grid([mid[0], mid[1], lo[2]]).unwrap();
        let what = |eye: &str| format!("sunk 49 with the envelope, {} x {} cells, {eye}", n[0], n[1]);
        for (name, eye) in city_eyes(&city, &single, grid_mid) {
            check(&cells, &single, &eye, &ground, &what(name));
            views += 1;
        }
        // The eye on the open boundary of the middle box's shell, above the floor.
        let distance = |o: u32| (centre(o)[0] - mid[0]).hypot(centre(o)[1] - mid[1]);
        let middle = (1..=49u32).min_by(|&a, &b| distance(a).total_cmp(&distance(b))).unwrap();
        let top = map.to_grid([0.0, 0.0, floor_top]).unwrap()[2];
        let boundary = open_corner(single.representation(middle), |p| p[2] > top, |p| p[0] + p[1] + p[2]).expect("an open boundary above the floor");
        check(&cells, &single, &boundary, &ground, &what("on the shell's open boundary"));
        // A box put beside the middle box, its lowest corner w/2 off its side face and w/2 above the floor: in the band
        // of its gap, looking at it. Then the box nearest the middle goes up onto the membranes, and the box of the first
        // row nearest the membrane on x onto that membrane alone (as the closed test).
        let (mlo, mhi) = rest_box(middle);
        let free = |blo: [f64; 3], bhi: [f64; 3], skip: u32| {
            (1..=49u32).filter(|&o| o != middle && o != skip).all(|o| {
                let (l, h) = rest_box(o);
                (0..2).any(|k| bhi[k] + w < l[k] || h[k] + w < blo[k])
            })
        };
        let beside_box = (1..=49u32)
            .filter(|&o| o != middle)
            .find_map(|a| {
                let (alo, ahi) = rest_box(a);
                let size = [0, 1, 2].map(|k| ahi[k] - alo[k]);
                let mut corner = [mhi[0] + w / 2.0, (mlo[1] + mhi[1]) / 2.0, floor_top + w / 2.0];
                let (blo, bhi) = (corner, [0, 1, 2].map(|j| corner[j] + size[j]));
                free(blo, bhi, a).then(|| {
                    let t = [0, 1, 2].map(|j| corner[j] - alo[j]);
                    corner = map.to_grid(corner).unwrap().map(|x| x as f64);
                    (a, t, corner)
                })
            })
            .expect("a box fits beside the middle box");
        let mut poses = vec![(beside_box.0, Pose { q: [0.0, 0.0, 0.0, 1.0], t: beside_box.1 })];
        let nearest = |boxes: &mut dyn Iterator<Item = u32>, d: &dyn Fn(u32) -> f64| boxes.min_by(|&a, &b| d(a).total_cmp(&d(b))).unwrap();
        let on = nearest(&mut (1..=49u32).filter(|&o| o != middle && o != beside_box.0), &distance);
        let beside = nearest(&mut (1..=7u32).filter(|&o| o != middle && o != beside_box.0 && o != on), &|o| (centre(o)[0] - mid[0]).abs());
        let lift = |o: u32, onto: [Option<f64>; 2]| {
            let (_, top) = rest_box(o);
            let c = centre(o);
            let t = [0, 1].map(|k| onto[k].map_or(0.0, |m| exact_shift(top[k], c[k], m)));
            (o, Pose { q: [0.0, 0.0, 0.0, 1.0], t: [t[0], t[1], 30.0] })
        };
        if n != [1, 1] {
            poses.push(lift(on, [Some(mid[0]), Some(mid[1])]));
            poses.push(lift(beside, [Some(mid[0]), None]));
        }
        cells.step(&poses);
        single.set_poses(&poses).unwrap();
        assert!(single.gapped().len() < 49 && !single.gapped().contains(&beside_box.0), "the moved boxes are closed");
        let near = |p: &Point| (0..3).map(|k| (p[k] as f64 - beside_box.2[k]).abs()).sum::<f64>();
        let band = *corners(&single, beside_box.0).iter().min_by(|a, b| near(a).total_cmp(&near(b))).unwrap();
        let middle_centre = map.to_grid(centre(middle)).unwrap();
        check(&cells, &single, &band, &middle_centre, &what("in the band of a gap"));
        views += 2;
        if n != [1, 1] {
            let on_corner = *roof(&single, on).iter().find(|p| p[0] == grid_mid[0] && p[1] == grid_mid[1]).expect("a roof corner on the membranes");
            let beside_corner = *roof(&single, beside).iter().filter(|p| p[0] == grid_mid[0]).max_by_key(|p| p[1]).expect("a roof corner on the membrane");
            let on_both = check(&cells, &single, &on_corner, &ground, &what("on the membranes"));
            let on_one = check(&cells, &single, &beside_corner, &ground, &what("on a membrane"));
            assert_eq!((on_both.0.eye_cells, on_one.0.eye_cells), (4, 2), "{}: the cells holding the eyes", what("on the membranes"));
            views += 2;
        }
    }
    // The general overlap scene's small size: cube corners, a corner of the slab (whole), and held bodies' own corners and
    // their shells' open boundaries.
    let clutter = Clutter { bodies: 24, large: 2, neighbours: 1.0, seed: 1 };
    let objects = clutter_scene(&clutter);
    let (lo, hi) = frame(&objects);
    for n in [[2, 2], [3, 2]] {
        let cells = enveloped_cells(&objects, clutter.seed, n, w);
        let single = single_enveloped(&objects, clutter.seed, w);
        let gapped = single.gapped();
        assert!(gapped.len() >= 3, "bodies with a gap: {gapped:?}");
        let centre = cells.ledger.map().to_grid([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0)).unwrap();
        let what = |eye: String| format!("clutter 24 + 2 with the envelope, {} x {} cells, {eye}", n[0], n[1]);
        let cube = |c: i64| (0..8).map(|v| *single.mesh().position(v)).find(|p| p.iter().all(|&x| x == c)).unwrap();
        let slab = *single.placements()[0].vertices.iter().map(|&v| single.mesh().position(v)).max_by_key(|p| p[0] + p[1] + p[2]).unwrap();
        let mut eyes = vec![("the cube's top corner".to_string(), cube(S)), ("the cube's corner 0".to_string(), cube(0)), ("a corner of the slab".to_string(), slab)];
        for &x in gapped.iter().step_by(4).take(3) {
            let shell = single.representation(x);
            let own = shell.vertices.iter().zip(&shell.source).filter(|(_, s)| **s != u32::MAX).map(|(p, _)| *p).max_by_key(|p| p[0] - p[1] + p[2]).expect("a corner of its own");
            eyes.push((format!("a corner of held body {x}"), own));
            eyes.push((format!("the open boundary of {x}'s shell"), open_corner(shell, |_| true, |p| p[0] + p[1] - p[2]).expect("an open boundary")));
        }
        for (name, eye) in eyes {
            check(&cells, &single, &eye, &centre, &what(name));
            views += 1;
        }
    }
    assert_eq!(views, 6 + 8 + 8 + 2 * 9);
}
