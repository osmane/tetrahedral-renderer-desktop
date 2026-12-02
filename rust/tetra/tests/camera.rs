//! Frustum flood of a tet mesh camera (T4.2a, T4.3b; docs/mimari/gorunen-yuzeyler.md "3. Frustumlu taşkın", "8.
//! Doğrulama"). The oracle does not know the mesh: it casts exact rays from the eye against every glb triangle (ray
//! parameters are compared as fractions in 256 bits) and applies K26: the first hit is visible, from either side.
//! Every facet it sees must be a candidate; the silhouettes equal a brute force over every constraint edge; facets
//! wholly outside the frustum are not candidates. Each scene is looked at from six shots: a vertex outside the
//! objects, a surface vertex looking out of its object, into it and past it along the tangent cone, a vertex inside an
//! object and a cube corner.
//!
//! Silhouette wedges (T4.2b; "4. Silüet kaması") are compared with a brute force for convex objects that does not use
//! the mesh: every direction where a section of a glb triangle starts or ends splits the silhouette's directions, and
//! one ray between each two clips every object's facet planes exactly (big integer fractions).
//!
//! Crossing and nested objects (T5.2c1): the overlapping states of `common::crossing::overlap_worlds`, with three more
//! eyes (in a common inside, at an intersection point, on a surface inside another object), against ray casting on the
//! representations.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::time::Instant;

use common::big::{Big, BigV, bigv, cross as big_cross, dot as big_dot};
use common::crossing::overlap_worlds;
use common::oracle::{Caster, Ray, RayCaster, cross, directions, dot, seen_in, sub};
use common::{SEED, grid, random_points, scene, scene_unshifted, step};
use tetra::grid::{Point, Q, S};
use tetra::mesh::{Mesh, VertexId, VertexKind, reason};
use tetra::ops::Inserter;
use tetra::recover::Placement;
use tetra::rng::Rng;
use tetra::scenes::{MotionKind, ObjectKind, SceneKind, motion_scene, object_scene, scene_points};
use tetra::surface::{ObjectInput, Surface, prepare_scene};
use tetra::visibility::{
    Arranged, ArrangementJob, Beyond, Camera, CameraView, Cones, Eye, CoverJob, CoverScratch, FloodStats, Frustum, Keep, Label, PartView, Run, SectionIndex,
    Silhouette, Sorted, ViewPhase, ViewStats, ViewWork, Verdict, VisiblePart, Visibility, Wedge, WedgeFlood, WedgeJob, WedgeStats, faces_eye, EYE_GAP, EyeStep,
};
use tetra::walk::Endpoint;
use tetra::walk::vertex_star;

/// The common and the joined owner sets of a vertex's star.
fn star_owners(mesh: &Mesh, v: VertexId) -> (Vec<u32>, Vec<u32>) {
    let sets: Vec<&Vec<u32>> = vertex_star(mesh, v).iter().map(|&t| &mesh.owner_sets[mesh.tet(t).owner() as usize]).collect();
    let common = sets[0].iter().copied().filter(|o| sets.iter().all(|s| s.contains(o))).collect();
    let mut joined: Vec<u32> = sets.iter().flat_map(|s| s.iter().copied()).collect();
    joined.sort_unstable();
    joined.dedup();
    (common, joined)
}

fn world(p: &Point) -> [f64; 3] {
    p.map(|x| x as f64)
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn centroid(points: &[Point]) -> [f64; 3] {
    let n = points.len() as f64;
    [0, 1, 2].map(|k| points.iter().map(|p| p[k] as f64).sum::<f64>() / n)
}

/// An up direction not parallel to the look direction.
fn up_for(look: [f64; 3]) -> [f64; 3] {
    let m = look.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    if look[2].abs() >= 0.9 * m { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] }
}

/// A camera of a scene: its kind, eye and view parameters.
struct Shot {
    kind: &'static str,
    eye: VertexId,
    look: [f64; 3],
    angle: f64,
    aspect: f64,
}

impl Shot {
    fn camera(&self) -> Camera {
        Camera { eye: Eye::Vertex(self.eye), frustum: Frustum::from_view(self.look, up_for(self.look), self.angle, self.aspect).unwrap() }
    }
}

/// The shot kinds of T4.2, before the surface eye looked into its object (K26).
const T42_SHOTS: [&str; 4] = ["outside", "surface", "inside", "corner"];

/// The six shots of a scene (docs/mimari/gorunen-yuzeyler.md "8. Doğrulama"): the first skeleton point outside every
/// object looking at the cube centre; a vertex of the first object's surface looking away from it (towards the last
/// object when there are two), into it (at its centroid) and along its tangent cone (perpendicular to the direction
/// from the centroid, so that the cone cuts the frustum); the first skeleton point strictly inside an object; cube
/// corner 0 looking at the centre.
fn shots(mesh: &Mesh, surfaces: &[Surface], placements: &[Placement]) -> Vec<Shot> {
    let centre = [S as f64 / 2.0; 3];
    let skeleton = free_points(mesh);
    let outside = *skeleton.iter().find(|&&v| star_owners(mesh, v).1.is_empty()).expect("a skeleton point outside the objects");
    let inside = *skeleton.iter().find(|&&v| !star_owners(mesh, v).0.is_empty()).expect("a skeleton point inside an object");
    let owner = star_owners(mesh, inside).0[0] as usize;
    let first = centroid(&surfaces[0].vertices);
    let target = if surfaces.len() > 1 { centroid(&surfaces[surfaces.len() - 1].vertices) } else { [2.0 * S as f64, first[1], first[2]] };
    let distance = |v: VertexId| {
        let d = minus(world(mesh.position(v)), target);
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
    };
    let surface = *placements[0].vertices.iter().min_by(|&&a, &&b| distance(a).total_cmp(&distance(b))).unwrap();
    let surface_look =
        if surfaces.len() > 1 { minus(target, world(mesh.position(surface))) } else { minus(world(mesh.position(surface)), first) };
    let inside_look = minus(centroid(&surfaces[owner].vertices), world(mesh.position(inside)));
    // The tangent shot looks atan(1.5) ≈ 56° off the inward direction: its inscribed 45° cone holds directions from
    // ~11° to ~101° off it, into the object and out of it.
    let inward = unit(minus(first, world(mesh.position(surface))));
    let across = unit(cross_f64(&inward, &up_for(inward)));
    let tangent = [0, 1, 2].map(|k| inward[k] + 1.5 * across[k]);
    vec![
        Shot { kind: "outside", eye: outside, look: minus(centre, world(mesh.position(outside))), angle: PI / 3.0, aspect: 16.0 / 9.0 },
        Shot { kind: "surface", eye: surface, look: surface_look, angle: PI / 2.0, aspect: 1.5 },
        Shot { kind: "surface-in", eye: surface, look: minus(first, world(mesh.position(surface))), angle: PI / 2.0, aspect: 1.5 },
        Shot { kind: "tangent", eye: surface, look: tangent, angle: PI / 2.0, aspect: 1.5 },
        Shot { kind: "inside", eye: inside, look: if inside_look == [0.0; 3] { [1.0, 0.0, 0.0] } else { inside_look }, angle: 1.75, aspect: 1.0 },
        Shot { kind: "corner", eye: 0, look: centre, angle: 0.7, aspect: 16.0 / 9.0 },
    ]
}

/// The skeleton points of a test scene (volume Steiner points) and the scene points of a world (input vertices without
/// a source), in id order.
fn free_points(mesh: &Mesh) -> Vec<VertexId> {
    (8..mesh.vertices.len() as VertexId)
        .filter(|&v| {
            let r = &mesh.vertices[v as usize];
            r.kind() == VertexKind::VolumeSteiner as i32 || (r.kind() == VertexKind::Input as i32 && r.source() < 0)
        })
        .collect()
}

/// The shots of an overlapping state (T5.2c, arsiv/gorevler/T5.2.md): the six of `shots` and, where the state
/// has them, three eyes looking at the first object's centre: a scene point in the common inside of two objects
/// ("common"), the first intersection point ("crossing") and the first vertex of an object's surface strictly inside
/// another object ("covered").
fn overlap_shots(mesh: &Mesh, surfaces: &[Surface], placements: &[Placement]) -> Vec<Shot> {
    let mut out = shots(mesh, surfaces, placements);
    let first = centroid(&surfaces[0].vertices);
    let looking = |kind: &'static str, eye: VertexId| {
        let look = minus(first, world(mesh.position(eye)));
        Shot { kind, eye, look: if look == [0.0; 3] { [1.0, 0.0, 0.0] } else { look }, angle: PI / 2.0, aspect: 1.5 }
    };
    if let Some(&v) = free_points(mesh).iter().find(|&&v| star_owners(mesh, v).0.len() >= 2) {
        out.push(looking("common", v));
    }
    if let Some(v) = (8..mesh.vertices.len() as VertexId).find(|&v| mesh.vertices[v as usize].kind() == VertexKind::Intersection as i32) {
        out.push(looking("crossing", v));
    }
    let covered = placements.iter().find_map(|p| {
        p.vertices.iter().copied().find(|&v| {
            let r = &mesh.vertices[v as usize];
            r.kind() == VertexKind::Input as i32 && star_owners(mesh, v).0.iter().any(|&o| o != p.object)
        })
    });
    if let Some(v) = covered {
        out.push(looking("covered", v));
    }
    out
}

fn cross_f64(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let m = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|x| x / m)
}

/// The silhouettes by brute force: every constraint (sub)segment with a candidate facet among its wings gives its
/// original segment for that front if, for an owner of the front (in the front's owner order), the owner's other wing
/// there has the eye on another side of its plane or on it, as that owner sees the sides (K26; per owner, so that at a
/// subsegment of an intersection curve each object's two wings pair, T5.2c, and at a contact each owner's,
/// docs/mimari/kesin-temas.md "8."). Its ends are the vertices used once by its subsegments.
fn brute_silhouettes(mesh: &Mesh, camera: &Camera, candidates: &BTreeSet<u32>) -> Vec<Silhouette> {
    let e = mesh.position(camera.eye.vertex().unwrap());
    let side = |f: u32, x: u32| mesh.facets[f as usize].side_of(x, e).unwrap();
    let mut by_root: BTreeMap<(u64, u32), (u32, BTreeMap<VertexId, u32>)> = BTreeMap::new();
    for (&(a, b), segment) in &mesh.segments {
        for &front in segment.wings.iter().filter(|f| candidates.contains(f)) {
            let back = mesh.facets[front as usize].owners.iter().find_map(|&(x, _)| {
                let mine: Vec<u32> = segment.wings.iter().copied().filter(|&g| mesh.facets[g as usize].owners.iter().any(|&(o, _)| o == x)).collect();
                assert_eq!(mine.len(), 2, "segment ({a}, {b}): two wings of object {x}");
                let other = if mine[0] == front { mine[1] } else { mine[0] };
                (side(other, x) != side(front, x)).then_some(other)
            });
            if let Some(back) = back {
                let entry = by_root.entry((segment.root(), front)).or_insert((back, BTreeMap::new()));
                *entry.1.entry(a).or_default() += 1;
                *entry.1.entry(b).or_default() += 1;
            }
        }
    }
    let mut out = Vec::new();
    for ((root, front), (back, uses)) in by_root {
        let ends: Vec<VertexId> = uses.into_iter().filter(|&(_, n)| n == 1).map(|(v, _)| v).collect();
        assert_eq!(ends.len(), 2, "segment {root}");
        let (pa, pb) = (mesh.position(ends[0]), mesh.position(ends[1]));
        if cross(&sub(pa, e), &sub(pb, e)) != [0; 3] && camera.frustum.meets(e, &[*pa, *pb]) {
            out.push(Silhouette { segment: root, ends: [ends[0], ends[1]], front, back: Some(back) });
        }
    }
    out
}

/// The scenes of T4.1 with 500 skeleton points and each object's vertex centroid (an inside eye for every scene).
fn camera_scene(kind: ObjectKind, param: u32) -> (Vec<ObjectInput>, Vec<Point>) {
    with_points(object_scene(kind, param, SEED))
}

/// Three convex objects side by side: the box, an icosphere beyond its +x side and a cylinder beyond its +y side.
fn three_objects() -> Vec<ObjectInput> {
    let shifted = |kind: ObjectKind, param: u32, by: [f64; 3]| {
        object_scene(kind, param, SEED).into_iter().map(move |mut o| {
            o.positions.iter_mut().for_each(|p| (0..3).for_each(|k| p[k] += by[k]));
            o
        })
    };
    let mut objects = object_scene(ObjectKind::Box, 0, SEED);
    objects.extend(shifted(ObjectKind::Icosphere, 1, [3.5, 0.0, 0.0]));
    objects.extend(shifted(ObjectKind::CylinderFanCap, 0, [0.5, 3.2, 0.0]));
    objects
}

fn with_points(objects: Vec<ObjectInput>) -> (Vec<ObjectInput>, Vec<Point>) {
    let (_, prepared) = prepare_scene(&objects).unwrap();
    let mut points = random_points(500, SEED);
    for p in &prepared {
        let c = centroid(&p.surface.as_ref().unwrap().vertices);
        points.push(c.map(|x| (x / Q as f64).round() as i64 * Q));
    }
    (objects, points)
}

#[derive(Default)]
struct Tally {
    stats: FloodStats,
    visible: usize,
    counted: usize,
}

/// One camera against the oracle: every candidate faces the eye and has a triangle meeting the frustum, every facet a
/// ray sees is a candidate, the silhouettes equal the brute force. Returns the oracle's visible facets.
fn check(mesh: &Mesh, surfaces: &[Surface], placements: &[Placement], view: &mut CameraView, camera: &Camera, rays: usize, what: &str) -> (FloodStats, BTreeSet<u32>, usize) {
    let stats = view.flood(mesh, camera).unwrap();
    let e = mesh.position(camera.eye.vertex().unwrap());
    let candidates: BTreeSet<u32> = view.candidates().iter().copied().collect();
    assert_eq!(candidates.len(), view.candidates().len(), "{what}: a facet is a candidate once");
    // A candidate is seen from its region, and every region is one of the eye's star (K26).
    let star: BTreeSet<u32> = vertex_star(mesh, camera.eye.vertex().unwrap()).iter().map(|&t| mesh.tet(t).owner()).collect();
    for &f in &candidates {
        let region = view.region(f).unwrap();
        assert!(star.contains(&region), "{what}: candidate {f} is seen from region {region}, not one of the eye's star");
        assert!(faces_eye(mesh, f, e, &mesh.owner_sets[region as usize]), "{what}: candidate {f} faces the eye");
        let tris = &mesh.facets[f as usize].triangles;
        assert!(tris.iter().any(|t| camera.frustum.meets(e, &t.map(|v| *mesh.position(v)))), "{what}: candidate {f} meets the frustum");
    }
    let caster = RayCaster::new(e, surfaces, placements);
    let mut rng = Rng::new(SEED ^ camera.eye.vertex().unwrap() as u64);
    let mut visible = BTreeSet::new();
    let mut counted = 0;
    for d in directions(&camera.frustum, rays, &mut rng) {
        match caster.cast(&d) {
            Ray::Hit(f) => {
                assert!(candidates.contains(&f), "{what}: direction {d:?} sees facet {f}, which is not a candidate");
                visible.insert(f);
                counted += 1;
            }
            Ray::Nothing => counted += 1,
            Ray::Boundary => {}
        }
    }
    assert_eq!(view.silhouettes(), brute_silhouettes(mesh, camera, &candidates), "{what}: silhouettes");
    (stats, visible, counted)
}

#[test]
fn every_facet_the_oracle_sees_is_a_candidate() {
    let mut totals: BTreeMap<&str, Tally> = BTreeMap::new();
    for (kind, param) in [
        (ObjectKind::Box, 0),
        (ObjectKind::Icosphere, 1),
        (ObjectKind::NearPair, 5),
        (ObjectKind::Schonhardt, 0),
        (ObjectKind::CylinderFanCap, 0),
        (ObjectKind::RandomConvex, 60),
    ] {
        let (objects, points) = camera_scene(kind, param);
        let (mesh, surfaces, placements) = scene(&objects, &points, SEED);
        let digest = mesh.digest();
        let mut view = CameraView::new(SEED);
        for shot in shots(&mesh, &surfaces, &placements) {
            let camera = shot.camera();
            let what = format!("{} / {} eye {} at {:?}", kind.name(), shot.kind, shot.eye, mesh.position(shot.eye));
            let (stats, visible, counted) = check(&mesh, &surfaces, &placements, &mut view, &camera, 10_000, &what);
            // Candidates are seen from outside the objects, from the inside of the inside eye's object, and from both
            // for a surface eye; looking into its object it sees inner faces.
            let regions: BTreeSet<Vec<u32>> = view.candidates().iter().map(|&f| mesh.owner_sets[view.region(f).unwrap() as usize].clone()).collect();
            let (common, joined) = star_owners(&mesh, shot.eye);
            match shot.kind {
                "inside" => assert_eq!(regions, BTreeSet::from([common]), "{what}: regions"),
                "outside" | "corner" => assert!(regions.iter().all(|r| r.is_empty()), "{what}: regions {regions:?}"),
                _ => assert!(regions.iter().all(|r| r.is_empty() || *r == joined), "{what}: regions {regions:?}"),
            }
            if shot.kind == "surface-in" {
                assert!(regions.contains(&joined), "{what}: inner faces are candidates");
            }
            assert!(counted >= 9_900, "{what}: {counted} of 10^4 directions counted");
            if shot.kind != "surface" {
                assert!(!visible.is_empty(), "{what}: the camera sees something");
            }
            println!(
                "{:>16} {:>7}: {:>5} tets reached, {:>4} walls, {:>3} candidates, {:>3} visible, {:>3} silhouettes",
                kind.name(),
                shot.kind,
                stats.reached,
                stats.walls,
                stats.candidates,
                visible.len(),
                stats.silhouettes
            );
            let t = totals.entry(shot.kind).or_default();
            t.stats.reached += stats.reached;
            t.stats.candidates += stats.candidates;
            t.stats.silhouettes += stats.silhouettes;
            t.visible += visible.len();
            t.counted += counted;
        }
        assert_eq!(mesh.digest(), digest, "{}: floods do not change the mesh", kind.name());
    }
    for (kind, t) in totals {
        println!(
            "{kind:>7} eyes: {} tets reached, {} candidates, {} visible facets, {} silhouettes, {} directions counted",
            t.stats.reached, t.stats.candidates, t.visible, t.stats.silhouettes, t.counted
        );
    }
}

/// The box scene with skeleton points (the box is [S/4, 3S/4] in z, S/2 ± 3S/16 in x and S/2 ± S/8 in y).
fn box_scene() -> (Mesh, Vec<Surface>, Vec<Placement>) {
    let (objects, points) = camera_scene(ObjectKind::Box, 0);
    scene(&objects, &points, SEED)
}

#[test]
fn facets_outside_the_frustum_are_not_candidates() {
    let (mesh, surfaces, placements) = box_scene();
    let mut view = CameraView::new(SEED);
    let at = |look: [f64; 3], angle: f64| Camera { eye: Eye::Vertex(0), frustum: Frustum::from_view(look, up_for(look), angle, 1.0).unwrap() };
    // From corner 0 at the origin: away from the box, and along +x with half angles of 10°, while every point of the
    // box is at least 33° off the x axis.
    for (camera, what) in [(at([-1.0, -1.0, -1.0], 1.0), "looking away"), (at([1.0, 0.0, 0.0], PI / 9.0), "looking beside")] {
        let stats = view.flood(&mesh, &camera).unwrap();
        assert!(view.candidates().is_empty() && view.silhouettes().is_empty(), "{what}: {stats:?} {:?}", view.candidates());
    }
    // Looking at the box from the corner with a view that holds only part of it, and with a very narrow one.
    let (stats, visible, _) = check(&mesh, &surfaces, &placements, &mut view, &at([1.0, 1.0, 1.0], 0.3), 2000, "box / narrow");
    assert!(!visible.is_empty() && stats.candidates as usize >= visible.len(), "{stats:?}");
    let stats = view.flood(&mesh, &at([1.0, 1.0, 1.0], 0.05)).unwrap();
    assert!(stats.candidates >= 1, "the centre ray from the corner hits the box: {stats:?}");
    for &f in view.candidates() {
        let n = mesh.facets[f as usize].normal;
        assert!(n.iter().all(|&x| x <= 0), "seen from the origin the box shows its -x, -y or -z facets only: {n:?}");
    }
}

#[test]
fn unknown_eyes_are_refused_and_floods_are_deterministic() {
    let (mesh, _, _) = box_scene();
    let digest = mesh.digest();
    let frustum = Frustum::from_view([1.0, 1.0, 1.0], [0.0, 0.0, 1.0], 1.0, 1.0).unwrap();
    let mut view = CameraView::new(SEED);
    let unknown = Camera { eye: Eye::Vertex(mesh.vertices.len() as VertexId), frustum };
    assert_eq!(view.flood(&mesh, &unknown).unwrap_err().rule, "kose-yok");
    let camera = Camera { eye: Eye::Vertex(0), frustum };
    let first = view.flood(&mesh, &camera).unwrap();
    let (candidates, silhouettes) = (view.candidates().to_vec(), view.silhouettes().to_vec());
    let mut fresh = CameraView::new(SEED);
    assert_eq!(fresh.flood(&mesh, &camera).unwrap(), first);
    assert_eq!((fresh.candidates(), fresh.silhouettes()), (&candidates[..], &silhouettes[..]));
    assert!(!candidates.is_empty() && !silhouettes.is_empty(), "the box is seen from its corner with silhouettes: {first:?}");
    assert_eq!(mesh.digest(), digest);
}

#[test]
#[ignore = "10^5 tets; run in release with --ignored --nocapture"]
fn floods_in_a_large_scene() {
    let mut objects = object_scene(ObjectKind::NearPair, 5, SEED);
    objects.extend(object_scene(ObjectKind::RandomConvex, 300, SEED).into_iter().map(|mut o| {
        o.positions.iter_mut().for_each(|p| p[1] += 3.0);
        o
    }));
    let (mesh, surfaces, placements) = scene(&objects, &random_points(16_000, SEED), SEED);
    assert!(mesh.tet_count() >= 100_000);
    let centre = [S as f64 / 2.0; 3];
    let outside: Vec<VertexId> =
        (8..mesh.vertices.len() as VertexId).filter(|&v| mesh.vertices[v as usize].flags() >> 1 & 3 == VertexKind::VolumeSteiner as i32).collect();
    let eyes: Vec<VertexId> = (0..20).map(|k| outside[k * outside.len() / 20]).filter(|&v| star_owners(&mesh, v).1.is_empty()).collect();
    let cameras: Vec<Camera> = eyes
        .iter()
        .map(|&v| {
            let look = minus(centre, world(mesh.position(v)));
            Camera { eye: Eye::Vertex(v), frustum: Frustum::from_view(look, up_for(look), PI / 3.0, 16.0 / 9.0).unwrap() }
        })
        .collect();
    let mut view = CameraView::new(SEED);
    let mut total = FloodStats::default();
    let mut worst = 0.0f64;
    let start = Instant::now();
    for camera in &cameras {
        let t = Instant::now();
        let stats = view.flood(&mesh, camera).unwrap();
        worst = worst.max(t.elapsed().as_secs_f64() * 1e3);
        total.reached += stats.reached;
        total.walls += stats.walls;
        total.candidates += stats.candidates;
        total.silhouettes += stats.silhouettes;
    }
    let mean = start.elapsed().as_secs_f64() * 1e3 / cameras.len() as f64;
    let n = cameras.len() as u32;
    println!(
        "{} tets, {n} cameras: {mean:.2} ms per flood (worst {worst:.2} ms); per camera {} tets reached, {} walls, {} candidates, {} silhouettes",
        mesh.tet_count(),
        total.reached / n,
        total.walls / n,
        total.candidates / n,
        total.silhouettes / n
    );
    for camera in cameras.iter().take(2) {
        check(&mesh, &surfaces, &placements, &mut view, camera, 2000, "large scene");
    }
    assert!(mean <= 10.0, "mean flood {mean:.2} ms");

    // The silhouette wedges of the same cameras (T4.2b), and the brute force on the first one.
    let mut wedge = WedgeFlood::new(SEED);
    let (mut wedges, mut beams, mut runs, mut traces, mut pruned) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut time = 0.0;
    for camera in &cameras {
        view.flood(&mesh, camera).unwrap();
        let sils = view.silhouettes().to_vec();
        let t = Instant::now();
        for sil in &sils {
            let stats = wedge.trace(&mesh, camera, &view, sil).unwrap();
            beams += stats.beams as u64;
            runs += stats.runs as u64;
            pruned += stats.pruned as u64;
            traces += wedge.runs().iter().filter(|r| matches!(r.label, Label::Visible(Beyond::Facet(_)))).count() as u64;
        }
        time += t.elapsed().as_secs_f64() * 1e3;
        wedges += sils.len() as u64;
    }
    println!(
        "wedges: {:.2} ms per camera, {:.1} µs per wedge; per wedge {:.1} beams, {:.1} pruned, {:.2} runs; {traces} traces in {wedges} wedges",
        time / n as f64,
        time * 1e3 / wedges as f64,
        beams as f64 / wedges as f64,
        pruned as f64 / wedges as f64,
        runs as f64 / wedges as f64
    );
    let convex = convex_objects(&surfaces, &placements);
    check_wedges(&mesh, &convex, &mut view, &mut wedge, &cameras[0], "large scene");

    // A whole camera view (T4.2c), and the baseline of one walk per pixel on the same cameras.
    let mut parts = PartView::new(SEED);
    let (mut worst, mut total) = (0.0f64, ViewStats::default());
    let start = Instant::now();
    for camera in &cameras {
        let t = Instant::now();
        let s = parts.view(&mesh, camera).unwrap();
        worst = worst.max(t.elapsed().as_secs_f64() * 1e3);
        assert_eq!((s.conflicts, s.unresolved), (0, 0), "{s:?}");
        total.flood.candidates += s.flood.candidates;
        total.visible_facets += s.visible_facets;
        total.traces += s.traces;
        total.cells += s.cells;
        total.links += s.links;
        total.components += s.components;
        total.witnesses += s.witnesses;
    }
    let mean = start.elapsed().as_secs_f64() * 1e3 / n as f64;
    println!(
        "views: {mean:.2} ms per camera (worst {worst:.2} ms); per camera {} candidates, {} visible, {} traces, {} cells, {} links, {} components, {} witness rays; hidden candidates / visible facets = {:.2}",
        total.flood.candidates / n,
        total.visible_facets / n,
        total.traces / n,
        total.cells / n,
        total.links / n,
        total.components / n,
        total.witnesses / n,
        (total.flood.candidates - total.visible_facets) as f64 / total.visible_facets as f64
    );
    // Every component reaches a trace or a silhouette through neighbouring facets (T4.2c2).
    assert_eq!(total.witnesses, 0, "witness rays in the large scene");
    let mut sight = Visibility::new(SEED);
    let mut rng = Rng::new(SEED);
    let (mut rays, mut events) = (0u32, 0u64);
    let start = Instant::now();
    for camera in cameras.iter().take(4) {
        let e = *mesh.position(camera.eye.vertex().unwrap());
        for d in directions(&camera.frustum, 2500, &mut rng) {
            let lambda = (0..3).filter(|&k| d[k] != 0).map(|k| if d[k] > 0 { (S - e[k]) / d[k] } else { e[k] / -d[k] }).min().unwrap();
            let b = [0, 1, 2].map(|k| e[k] + lambda * d[k]);
            events += sight.sight(&mesh, camera.eye, Endpoint::Point(b)).unwrap().events as u64;
            rays += 1;
        }
    }
    let per_ray = start.elapsed().as_secs_f64() / rays as f64;
    println!(
        "per pixel walk: {:.2} µs and {:.1} events per ray over {rays} rays; 1920 x 1080 = {:.1} s per frame, {:.0} times a view",
        per_ray * 1e6,
        events as f64 / rays as f64,
        per_ray * 1920.0 * 1080.0,
        per_ray * 1920.0 * 1080.0 * 1e3 / mean
    );
    for camera in cameras.iter().take(2) {
        check_parts(&mesh, &surfaces, &placements, &mut parts, camera, 10_000, "large scene", &mut PartTally::default());
    }
    // A surface eye looking out of its object, into it and past it (K26), reported apart, each against the oracle.
    for shot in shots(&mesh, &surfaces, &placements).iter().filter(|s| ["surface", "surface-in", "tangent"].contains(&s.kind)) {
        let camera = shot.camera();
        let t = Instant::now();
        let s = parts.view(&mesh, &camera).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let inner = parts.parts().iter().filter(|p| p.seen().1).count();
        println!(
            "surface eye {:>10}: {ms:.2} ms; {} tets reached, {} candidates, {} visible ({inner} from inside), {} silhouettes, {} traces, {} cells, {} witness rays",
            shot.kind, s.flood.reached, s.flood.candidates, s.visible_facets, s.flood.silhouettes, s.traces, s.cells, s.witnesses
        );
        check_parts(&mesh, &surfaces, &placements, &mut parts, &camera, 10_000, &format!("large scene / {}", shot.kind), &mut PartTally::default());
    }
    assert!(mean <= 50.0, "mean view {mean:.2} ms");
}

// ---------------------------------------------------------------------------------------------------------------
// Silhouette wedges (T4.2b).

/// A convex object for the wedge brute force: its index, its facet planes (outward normal, offset, mesh facet) and glb
/// triangles, from the prepared surface (not the mesh).
struct ConvexObject {
    object: u32,
    planes: Vec<([i128; 3], i128, u32)>,
    triangles: Vec<[Point; 3]>,
}

fn convex_objects(surfaces: &[Surface], placements: &[Placement]) -> Vec<ConvexObject> {
    surfaces
        .iter()
        .zip(placements)
        .enumerate()
        .map(|(k, (s, p))| ConvexObject {
            object: k as u32,
            planes: s.facets.iter().enumerate().map(|(k, f)| (f.normal, f.offset, p.facets[k])).collect(),
            triangles: s.triangles.iter().map(|t| t.map(|v| s.vertices[v as usize])).collect(),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Expected {
    Hidden,
    Facet(u32),
    /// Entering through the edge of these two facets (sorted).
    Edge([u32; 2]),
    Open,
    Closed,
}

/// A fraction num / den with den > 0.
#[derive(Clone, Debug)]
struct Frac(Big, Big);

impl Frac {
    fn new(num: Big, den: Big) -> Frac {
        if den.sign() < 0 { Frac(num.negated(), den.negated()) } else { Frac(num, den) }
    }

    fn cmp(&self, other: &Frac) -> std::cmp::Ordering {
        Big::fraction_cmp(&self.0, &self.1, &other.0, &other.1)
    }
}

/// The wedge of silhouette (s1, s2), whose front lies on side `front_side` of the wedge plane, seen from e among
/// disjoint convex objects, by brute force (K26; docs/mimari/kesin-temas.md "8."): runs (from m, to m, label, arrival,
/// front) in the convention of the core's wedge directions (direction n x m). A direction d stands for its flanks, the
/// exact rays K d + n and K d - n (K = 2^200) just above and below the plane: the run is hidden if both are cut before
/// s; beyond s the label follows the flank away from the front.
fn brute_wedge(objects: &[ConvexObject], e: &Point, s1: &Point, s2: &Point, front_side: i32, frustum: &Frustum) -> Vec<BruteRun> {
    let n = cross(&sub(s1, e), &sub(s2, e));
    let nb = bigv(&n);
    let side = |p: &Point| dot(&n, &sub(p, e)).signum();
    let k = (0..3).max_by_key(|&k| (n[k].unsigned_abs(), std::cmp::Reverse(k))).unwrap();
    let mut w = [0i128; 3];
    w[k] = n[k].signum();
    let vertex_m = |p: &Point| cross(&sub(p, e), &w);
    let det = |x: &[i128; 3], y: &[i128; 3]| big_dot(&nb, &big_cross(&bigv(x), &bigv(y))).sign();
    let (u1, u2) = (vertex_m(s1), vertex_m(s2));
    assert!(det(&u1, &u2) > 0);
    // The objects that meet the plane, and the directions where their triangles' sections start or end.
    let meeting: Vec<&ConvexObject> = objects
        .iter()
        .filter(|o| {
            let sides: BTreeSet<i128> = o.triangles.iter().flatten().map(side).collect();
            sides.contains(&0) || sides.len() > 1
        })
        .collect();
    let mut breaks = vec![u1, u2];
    for o in &meeting {
        for t in &o.triangles {
            for j in 0..3 {
                let (a, b) = (&t[j], &t[(j + 1) % 3]);
                let (sa, sb) = (side(a), side(b));
                if sa == 0 && a != e {
                    breaks.push(vertex_m(a));
                }
                if sa * sb < 0 {
                    let (above, below) = if sa > 0 { (a, b) } else { (b, a) };
                    breaks.push(cross(&sub(below, e), &sub(above, e)));
                }
            }
        }
    }
    // The frustum's side planes cross the wedge plane along the directions n x (±n_i).
    for ni in frustum.normals() {
        breaks.push(*ni);
        breaks.push(ni.map(|x| -x));
    }
    let mut inner: Vec<[i128; 3]> = breaks.into_iter().filter(|x| det(&u1, x) > 0 && det(x, &u2) > 0).collect();
    inner.sort_by(|x, y| 0.cmp(&det(x, y)));
    inner.dedup_by(|x, y| det(x, y) == 0);
    let mut cuts = vec![u1];
    cuts.extend(inner);
    cuts.push(u2);

    let forward = |m: &[i128; 3]| big_cross(&nb, &bigv(m));
    // The plane through s perpendicular to the wedge plane gives a ray's parameter at s; q . n = 0.
    let q = bigv(&cross(&sub(s2, s1), &n));
    let huge = Big::from_i128(1 << 100).mul(&Big::from_i128(1 << 100));
    let mut runs: Vec<BruteRun> = Vec::new();
    for pair in cuts.windows(2) {
        let (fx, fy) = (forward(&pair[0]), forward(&pair[1]));
        let d: BigV = [0, 1, 2].map(|i| fx[i].add(&fy[i]));
        if frustum.normals().iter().any(|ni| big_dot(&bigv(ni), &d).sign() <= 0) {
            continue; // outside the frustum: the inside is one interval, so these come at the ends
        }
        // The flanks: K d + n just above the plane and K d - n just below it.
        let flanks: Vec<Flank> = [1i128, -1]
            .iter()
            .map(|&sign| {
                let ds: BigV = [0, 1, 2].map(|i| d[i].mul(&huge).add(&nb[i].mul(&Big::from_i128(sign))));
                let t_s = Frac::new(big_dot(&q, &bigv(&sub(s1, e))), big_dot(&q, &ds));
                assert!(t_s.0.sign() > 0);
                flank(&meeting, e, s1, s2, &ds, t_s)
            })
            .collect();
        let (front, away) = if front_side > 0 { (&flanks[0], &flanks[1]) } else { (&flanks[1], &flanks[0]) };
        let by_facets = |facets: &[u32]| match facets {
            [f] => Expected::Facet(*f),
            [f, g] => Expected::Edge([*f.min(g), *f.max(g)]),
            _ => panic!("a generic ray crosses {facets:?}"),
        };
        let run = if front.region.is_none() && away.region.is_none() {
            (Expected::Hidden, None, None)
        } else {
            let arrival = match (&flanks[0].region, &flanks[1].region) {
                (Some(x), Some(y)) => (x == y).then(|| x.clone()),
                (Some(x), None) | (None, Some(x)) => Some(x.clone()),
                (None, None) => unreachable!(),
            };
            // Beyond s the flank away from the front: it leaves the object it is in, or enters the first one ahead.
            let label = match &away.region {
                None => Expected::Closed,
                Some(_) => match away.slabs.iter().find(|x| x.lo.0.sign() == 0) {
                    Some(x) if x.hi_at_s => Expected::Closed,
                    Some(x) => by_facets(&x.out),
                    None if away.slabs.iter().any(|x| x.lo_at_s) => Expected::Closed,
                    None => match away.slabs.iter().min_by(|x, y| x.lo.cmp(&y.lo)) {
                        None => Expected::Open,
                        Some(x) => by_facets(&x.through),
                    },
                },
            };
            (label, arrival, front.region.clone())
        };
        match runs.last_mut() {
            Some(last) if (&last.2, &last.3, &last.4) == (&run.0, &run.1, &run.2) => last.1 = pair[1],
            _ => runs.push((pair[0], pair[1], run.0, run.1, run.2)),
        }
    }
    runs
}

/// A flank of a direction (docs/mimari/kesin-temas.md "8."): each object's open part of the ray, and the objects it is
/// in when it reaches s, None if it crossed a surface before s (K26: entering an object, not at the eye, or leaving one).
struct Flank {
    slabs: Vec<Slab>,
    region: Option<Vec<u32>>,
}

/// The flank e + t ds (t > 0) among the objects meeting the wedge plane, reaching s at t_s. A crossing through a
/// facet whose plane holds s is at s.
fn flank(meeting: &[&ConvexObject], e: &Point, s1: &Point, s2: &Point, ds: &BigV, t_s: Frac) -> Flank {
    let mut slabs: Vec<Slab> = Vec::new();
    for o in meeting {
        let holds_s = |normal: &[i128; 3], offset: i128| [s1, s2].iter().all(|p| (0..3).map(|i| normal[i] * p[i] as i128).sum::<i128>() == offset);
        let mut lo = Frac::new(Big::zero(), Big::from_i128(1));
        let mut hi: Option<Frac> = None;
        // The facets crossed at lo and at hi, each with whether its plane holds s.
        let mut through: Vec<(u32, bool)> = Vec::new();
        let mut out: Vec<(u32, bool)> = Vec::new();
        let mut empty = false;
        for &(normal, offset, facet) in &o.planes {
            let c0 = (0..3).map(|i| normal[i] * e[i] as i128).sum::<i128>() - offset;
            let c1 = big_dot(&bigv(&normal), ds);
            if c1.sign() == 0 {
                empty |= c0 >= 0;
                continue;
            }
            let at_s = holds_s(&normal, offset);
            let t = Frac::new(Big::from_i128(-c0), c1.clone());
            if c1.sign() < 0 {
                match t.cmp(&lo) {
                    std::cmp::Ordering::Greater => {
                        lo = t;
                        through = vec![(facet, at_s)];
                    }
                    std::cmp::Ordering::Equal => through.push((facet, at_s)),
                    std::cmp::Ordering::Less => {}
                }
            } else {
                match hi.as_ref().map(|h| t.cmp(h)) {
                    None | Some(std::cmp::Ordering::Less) => {
                        hi = Some(t);
                        out = vec![(facet, at_s)];
                    }
                    Some(std::cmp::Ordering::Equal) => out.push((facet, at_s)),
                    Some(std::cmp::Ordering::Greater) => {}
                }
            }
        }
        if !empty && hi.as_ref().is_some_and(|h| lo.cmp(h).is_lt()) {
            let lo_at_s = through.iter().any(|x| x.1);
            let hi_at_s = out.iter().any(|x| x.1);
            let facets = |v: &[(u32, bool)]| v.iter().map(|x| x.0).collect();
            slabs.push(Slab { object: o.object, lo, through: facets(&through), lo_at_s, hi: hi.unwrap(), out: facets(&out), hi_at_s });
        }
    }
    let crossed = slabs.iter().any(|x| x.lo.0.sign() > 0 && !x.lo_at_s && x.lo.cmp(&t_s).is_lt() || !x.hi_at_s && x.hi.cmp(&t_s).is_lt());
    let region = (!crossed).then(|| {
        let mut objects: Vec<u32> = slabs.iter().filter(|x| x.lo.0.sign() == 0).map(|x| x.object).collect();
        objects.sort_unstable();
        objects
    });
    Flank { slabs, region }
}

/// A run of the wedge brute force: from m, to m, the label and, for a visible run, the objects of the arrival region
/// (None if the flanks reach s in two regions, along the eye's own facet) and of the region the flank on the front's
/// side reaches s in (None if it is cut before s).
type BruteRun = ([i128; 3], [i128; 3], Expected, Option<Vec<u32>>, Option<Vec<u32>>);

/// The open part of a ray inside a convex object: entered at lo through `through` (lo = 0 if the eye is inside or on
/// it, going in), left at hi through `out`; at s if a facet it crosses there holds s.
struct Slab {
    object: u32,
    lo: Frac,
    through: Vec<u32>,
    lo_at_s: bool,
    hi: Frac,
    out: Vec<u32>,
    hi_at_s: bool,
}

/// The core's run label in the brute force's terms.
fn expected_of(mesh: &Mesh, label: Label) -> Expected {
    match label {
        Label::Hidden => Expected::Hidden,
        Label::Visible(Beyond::Facet(f)) => {
            let _ = mesh;
            Expected::Facet(f)
        }
        Label::Visible(Beyond::Open) => Expected::Open,
        Label::Visible(Beyond::Closed) => Expected::Closed,
    }
}

/// Every silhouette of a camera: the wedge's runs equal the brute force's. Returns the counts of silhouettes, runs,
/// visible runs, traces and beams.
fn check_wedges(mesh: &Mesh, objects: &[ConvexObject], view: &mut CameraView, wedge: &mut WedgeFlood, camera: &Camera, what: &str) -> [u32; 6] {
    view.flood(mesh, camera).unwrap();
    let e = *mesh.position(camera.eye.vertex().unwrap());
    let mut tally = [0u32; 6];
    for sil in view.silhouettes().to_vec() {
        let stats = wedge.trace(mesh, camera, view, &sil).unwrap();
        let n = bigv(wedge.normal().grid().unwrap());
        let same = |x: &[i128; 3], y: &[i128; 3]| big_dot(&n, &big_cross(&bigv(x), &bigv(y))).sign() == 0;
        let (p1, p2) = (mesh.position(sil.ends[0]), mesh.position(sil.ends[1]));
        // The front's side of the wedge plane: of its vertices off the plane.
        let front_side = mesh.facets[sil.front as usize].triangles.iter().flatten().map(|&v| dot(wedge.normal().grid().unwrap(), &sub(mesh.position(v), &e)).signum() as i32).find(|&x| x != 0).unwrap();
        let expected = brute_wedge(objects, &e, p1, p2, front_side, &camera.frustum);
        // The regions as the objects of their owner sets.
        let objects_of = |r: Option<u32>| r.map(|a| mesh.owner_sets[a as usize].clone());
        type Got<'a> = (&'a Run, Expected, Option<Vec<u32>>, Option<Vec<u32>>);
        let got: Vec<Got> = wedge.runs().iter().map(|r| (r, expected_of(mesh, r.label), objects_of(r.arrival), objects_of(r.front))).collect();
        let shown = || {
            let g: Vec<_> = got.iter().map(|g| (&g.1, &g.2, &g.3)).collect();
            let x: Vec<_> = expected.iter().map(|x| (&x.2, &x.3, &x.4)).collect();
            format!("{what}: segment {} {:?} front {}: got {g:?}, expected {x:?}", sil.segment, sil.ends, sil.front)
        };
        assert_eq!(got.len(), expected.len(), "{}", shown());
        for ((run, label, arrival, front), (from, to, exp, exp_arrival, exp_front)) in got.iter().zip(&expected) {
            assert_eq!((label, arrival, front), (exp, exp_arrival, exp_front), "{}", shown());
            assert!(same(run.from.m.grid().unwrap(), from) && same(run.to.m.grid().unwrap(), to), "{}: run ends differ", shown());
        }
        tally[0] += 1;
        tally[1] += stats.runs;
        tally[2] += wedge.runs().iter().filter(|r| r.label != Label::Hidden).count() as u32;
        tally[3] += wedge.runs().iter().filter(|r| matches!(r.label, Label::Visible(Beyond::Facet(_)))).count() as u32;
        tally[4] += stats.beams;
        tally[5] += stats.pruned;
    }
    tally
}

#[test]
fn wedges_equal_a_brute_force_in_convex_scenes() {
    let mut total = [0u32; 7];
    let mut scenes: Vec<(&str, Vec<ObjectInput>)> = [
        (ObjectKind::Box, 0),
        (ObjectKind::Icosphere, 1),
        (ObjectKind::NearPair, 5),
        (ObjectKind::CylinderFanCap, 0),
        (ObjectKind::RandomConvex, 60),
    ]
    .into_iter()
    .map(|(kind, param)| (kind.name(), object_scene(kind, param, SEED)))
    .collect();
    scenes.push(("three objects", three_objects()));
    for (name, objects) in scenes {
        let (objects, points) = with_points(objects);
        let (mesh, surfaces, placements) = scene(&objects, &points, SEED);
        let convex = convex_objects(&surfaces, &placements);
        let digest = mesh.digest();
        let (mut view, mut wedge, mut full) = (CameraView::new(SEED), WedgeFlood::new(SEED), WedgeFlood::new(SEED));
        full.set_pruning(false);
        for shot in shots(&mesh, &surfaces, &placements) {
            let what = format!("{name} / {} eye {}", shot.kind, shot.eye);
            let t = check_wedges(&mesh, &convex, &mut view, &mut wedge, &shot.camera(), &what);
            let unpruned = check_wedges(&mesh, &convex, &mut view, &mut full, &shot.camera(), &format!("{what} without pruning"));
            assert_eq!((unpruned[1], unpruned[5]), (t[1], 0));
            total[6] += unpruned[4];
            println!("{what:>34}: {} silhouettes, {} runs, {} visible, {} traces, {} beams, {} pruned", t[0], t[1], t[2], t[3], t[4], t[5]);
            for k in 0..6 {
                total[k] += t[k];
            }
        }
        assert_eq!(mesh.digest(), digest);
    }
    println!(
        "convex scenes: {} silhouettes, {} runs, {} visible, {} traces, {} beams, {} pruned; {} beams without pruning",
        total[0], total[1], total[2], total[3], total[4], total[5], total[6]
    );
    assert!(total[0] > 100 && total[3] > 50, "{total:?}");
}

#[test]
fn wedges_of_a_concave_object_tile_their_directions() {
    // The Schönhardt prism is not convex (no brute force here); from inside it its reflex edges are silhouettes.
    let (objects, points) = camera_scene(ObjectKind::Schonhardt, 0);
    let (mesh, surfaces, placements) = scene(&objects, &points, SEED);
    let (mut view, mut wedge) = (CameraView::new(SEED), WedgeFlood::new(SEED));
    let mut labels = BTreeMap::new();
    for shot in shots(&mesh, &surfaces, &placements) {
        let camera = shot.camera();
        view.flood(&mesh, &camera).unwrap();
        for sil in view.silhouettes().to_vec() {
            wedge.trace(&mesh, &camera, &view, &sil).unwrap();
            let first = wedge.runs().to_vec();
            assert!(!first.is_empty());
            wedge.trace(&mesh, &camera, &view, &sil).unwrap();
            assert_eq!(wedge.runs(), &first[..], "deterministic");
            for r in &first {
                *labels.entry(format!("{} {:?}", shot.kind, r.label)).or_insert(0) += 1;
            }
        }
    }
    println!("schonhardt runs: {labels:?}");
    assert!(labels.keys().any(|k| k.starts_with("inside Visible")), "{labels:?}");
}

/// A convex object from positions and faces given as vertex loops; each triangle is turned to face away from the
/// centroid.
fn convex_input(name: &str, positions: Vec<[f64; 3]>, faces: &[&[u32]]) -> ObjectInput {
    let c = [0, 1, 2].map(|k| positions.iter().map(|p| p[k]).sum::<f64>() / positions.len() as f64);
    let mut triangles = Vec::new();
    for f in faces {
        for k in 1..f.len() - 1 {
            let t = [f[0], f[k], f[k + 1]];
            let [a, b, d] = t.map(|v| positions[v as usize]);
            let (u, v, w) = (minus(b, a), minus(d, a), minus(a, c));
            let normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            triangles.push(if normal[0] * w[0] + normal[1] * w[1] + normal[2] * w[2] > 0.0 { t } else { [t[0], t[2], t[1]] });
        }
    }
    ObjectInput { name: name.into(), positions, triangles }
}

fn cuboid(name: &str, lo: [f64; 3], hi: [f64; 3]) -> ObjectInput {
    let corner = |k: u32| [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] });
    let faces: [&[u32]; 6] = [&[0, 2, 6, 4], &[1, 3, 7, 5], &[0, 1, 5, 4], &[2, 3, 7, 6], &[0, 1, 3, 2], &[4, 5, 7, 6]];
    convex_input(name, (0..8).map(corner).collect(), &faces)
}

#[test]
fn wedges_in_degenerate_planes_equal_the_brute_force() {
    // World units; the eye at (-0.5, 0, 0) lies in the plane z = 0 and in the plane y = 0. In z = 0 lie the bottom
    // facet of box A, the top facet of box B and the front edge of prism C: the silhouettes of A and B along z = 0
    // share one wedge plane, their rays run along facets lying in it, and beyond each silhouette the rays just off the
    // plane away from its front (docs/mimari/kesin-temas.md "8.") meet the faces of C at its front edge lying in it. A's
    // facet y = 0 holds the eye too, so the silhouette between A's -x and -y facets has a wedge plane y = 0 with A's
    // facet in it. Every vertex of those facets is a vertex of a wedge plane.
    let a = cuboid("a", [-0.25, 0.0, 0.0], [0.0, 0.5, 0.5]);
    let b = cuboid("b", [0.25, -0.25, -0.5], [0.75, 0.25, 0.0]);
    let prism = vec![[0.875, -0.5, 0.0], [0.875, 0.5, 0.0], [1.0, -0.5, 0.25], [1.0, 0.5, 0.25], [1.0, -0.5, -0.25], [1.0, 0.5, -0.25]];
    let c = convex_input("c", prism, &[&[0, 2, 4], &[1, 3, 5], &[0, 1, 3, 2], &[0, 4, 5, 1], &[2, 3, 5, 4]]);
    let objects = vec![a, b, c];
    let all: Vec<[f64; 3]> = objects.iter().flat_map(|o| o.positions.iter().copied()).collect();
    let eye = tetra::grid::SceneMap::from_points(&all).unwrap().to_grid([-0.5, 0.0, 0.0]).unwrap();
    assert_eq!((eye[1], eye[2]), (S / 2, S / 2));
    let mut points = random_points(300, SEED);
    points.push(eye);
    // Unshifted: the shift (docs/mimari/ic-ice-gecme.md "2.") would move B and C off the planes they share with A.
    let (mesh, surfaces, placements) = scene_unshifted(&objects, &points, SEED);
    let e = (0..mesh.vertices.len() as VertexId).find(|&v| *mesh.position(v) == eye).unwrap();
    let convex = convex_objects(&surfaces, &placements);
    let (mut view, mut wedge) = (CameraView::new(SEED), WedgeFlood::new(SEED));
    let camera = Camera { eye: Eye::Vertex(e), frustum: Frustum::from_view([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.9, 1.2).unwrap() };
    let tally = check_wedges(&mesh, &convex, &mut view, &mut wedge, &camera, "degenerate planes");
    let mut full = WedgeFlood::new(SEED);
    full.set_pruning(false);
    check_wedges(&mesh, &convex, &mut view, &mut full, &camera, "degenerate planes without pruning");
    println!("degenerate planes: {} silhouettes, {} runs, {} visible, {} traces, {} beams", tally[0], tally[1], tally[2], tally[3], tally[4]);
    // The planes z = 0 and y = 0 are wedge planes; along z = 0 the rays beyond the silhouettes meet C's faces at its
    // front edge.
    let prism: BTreeSet<u32> = placements[2].facets.iter().copied().collect();
    let mut in_z = Vec::new();
    let mut in_y = 0;
    for sil in view.silhouettes().to_vec() {
        wedge.trace(&mesh, &camera, &view, &sil).unwrap();
        let n = *wedge.normal().grid().unwrap();
        if n[0] == 0 && n[1] == 0 {
            in_z.push(wedge.runs().iter().map(|r| r.label).collect::<Vec<_>>());
        }
        if n[0] == 0 && n[2] == 0 {
            in_y += 1;
        }
    }
    println!("wedges in z = 0: {in_z:?}");
    assert_eq!(in_z.len(), 2, "A and B share the wedge plane z = 0: {in_z:?}");
    assert!(in_z.iter().all(|labels| labels.iter().any(|l| matches!(l, Label::Visible(Beyond::Facet(f)) if prism.contains(f)))), "{in_z:?}");
    assert!(in_y >= 1, "a wedge plane y = 0");
    let [plain, indexed] = check_index(&mesh, &mut view, &camera, "degenerate planes");
    println!("degenerate planes: {plain} triangles examined without the index, {indexed} with it");
}

/// Every wedge of a camera's view, its setup alone and whole: through the view's index (T1.10b;
/// docs/mimari/kesit-dizini.md "3.") the same wedge and the same sections in the same order as among every candidate
/// triangle, with no more triangles examined. Returns the triangles examined without and with the index.
fn check_index(mesh: &Mesh, view: &mut CameraView, camera: &Camera, what: &str) -> [u64; 2] {
    view.flood(mesh, camera).unwrap();
    let mut index = SectionIndex::default();
    index.build(mesh, view.candidates().iter().copied());
    let (mut plain, mut indexed) = (WedgeFlood::new(SEED), WedgeFlood::new(SEED + 1));
    let mut examined = [0u64; 2];
    for (i, sil) in view.silhouettes().iter().enumerate() {
        for setup_only in [true, false] {
            let a = plain.wedge(mesh, camera, view, sil, None, setup_only).unwrap();
            let b = indexed.wedge(mesh, camera, view, sil, Some(&index), setup_only).unwrap();
            assert_eq!(plain.sections(), indexed.sections(), "{what}: wedge {i} (setup only: {setup_only}): sections");
            assert_eq!((&a.normal, a.hidden, &a.runs), (&b.normal, b.hidden, &b.runs), "{what}: wedge {i} (setup only: {setup_only})");
            assert_eq!(WedgeStats { examined: 0, ..a.stats }, WedgeStats { examined: 0, ..b.stats }, "{what}: wedge {i} (setup only: {setup_only}): sizes");
            assert!(b.stats.examined <= a.stats.examined, "{what}: wedge {i}: {} triangles examined, {} without the index", b.stats.examined, a.stats.examined);
            if !setup_only {
                examined[0] += a.stats.examined as u64;
                examined[1] += b.stats.examined as u64;
            }
        }
    }
    examined
}

#[test]
fn the_index_keeps_every_section() {
    // T1.10b: the scenes of `the_cover_keeps_what_is_seen` with their shots, and in the scene whose constraint segments
    // are split below the grid also eyes below the grid (`deepen`), looking at the first object and at the cube centre.
    let mut scenes: Vec<(&str, Vec<ObjectInput>)> = [
        (ObjectKind::Box, 0),
        (ObjectKind::Icosphere, 1),
        (ObjectKind::NearPair, 5),
        (ObjectKind::Schonhardt, 0),
        (ObjectKind::CylinderFanCap, 0),
        (ObjectKind::RandomConvex, 60),
    ]
    .into_iter()
    .map(|(kind, param)| (kind.name(), object_scene(kind, param, SEED)))
    .collect();
    scenes.push(("three objects", three_objects()));
    scenes.push(("deep near pair", object_scene(ObjectKind::NearPair, 20, SEED)));
    let (mut views, mut examined) = (0u32, [0u64; 2]);
    for (name, objects) in scenes {
        let (objects, points) = with_points(objects);
        let (mut mesh, surfaces, placements) = scene(&objects, &points, SEED);
        let mut cameras: Vec<(String, Camera)> = Vec::new();
        if name.starts_with("deep") {
            let every = (mesh.segments.len() / 6).max(1);
            let deep = deepen(&mut mesh, every, &[1, 9, 41]);
            assert!(deep.len() >= 50);
            let first = centroid(&surfaces[0].vertices);
            let centre = [S as f64 / 2.0; 3];
            for &eye in deep.iter().step_by(deep.len() / 4) {
                let at = mesh.pos(eye).to_f64();
                for (look_name, look) in [("in", minus(first, at)), ("centre", minus(centre, at))] {
                    let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, up_for(look), PI / 2.0, 1.5).unwrap() };
                    cameras.push((format!("{name} / deep eye {eye} looking {look_name}"), camera));
                }
            }
        }
        for shot in shots(&mesh, &surfaces, &placements) {
            cameras.push((format!("{name} / {} eye {}", shot.kind, shot.eye), shot.camera()));
        }
        let mut view = CameraView::new(SEED);
        for (what, camera) in &cameras {
            let counts = check_index(&mesh, &mut view, camera, what);
            println!("{what:>40}: {} triangles examined without the index, {} with it", counts[0], counts[1]);
            views += 1;
            examined[0] += counts[0];
            examined[1] += counts[1];
        }
    }
    println!("{views} views: {} triangles examined without the index, {} with it", examined[0], examined[1]);
    assert!(views >= 50 && examined[1] < examined[0], "{views} views, {examined:?}");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "about a minute unoptimised: run with --release")]
fn the_splits_keep_what_is_seen() {
    // T1.23: a triangle that many traces touch is split into regions before they cut it (`PartView::set_splits`). The
    // standard scene (sunk boxes, envelope w = 0.1) and the sunk city without a gap, whose floor is one large facet,
    // and the small general scene with the envelope, from the cube's corners looking at its centre: the visible parts
    // are those of the view without splits, the corner keys and positions included; the views with splits have fewer
    // cells. Every view is deterministic and leaves the mesh as it is.
    use tetra::scenes::{City, CityLayout, Clutter, city_scene, clutter_scene};
    use tetra::world::{GapEnvelope, World};
    let scenes: [(&str, Vec<ObjectInput>, bool); 3] = [
        ("standard 50", city_scene(&City::boxes(CityLayout::Sunk, 50, 1)), true),
        ("sunk 50 without a gap", city_scene(&City::boxes(CityLayout::Sunk, 50, 1)), false),
        ("general 24", clutter_scene(&Clutter { bodies: 24, large: 2, neighbours: 1.5, seed: 5 }), true),
    ];
    let (mut split, mut cells) = (0u32, [0u64; 2]);
    for (name, objects, envelope) in scenes {
        let mut world = World::new(1);
        if envelope {
            world.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
        }
        assert!(world.add_objects(objects).iter().all(|r| r.is_ok()), "{name}");
        let mesh = world.mesh();
        let before = mesh.digest();
        let centre = [S as f64 / 2.0; 3];
        let (mut on, mut off) = (PartView::new(SEED), PartView::new(SEED));
        off.set_splits(false);
        for eye in 0..8 {
            let look = minus(centre, mesh.pos(eye).to_f64());
            let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, up_for(look), PI / 3.0, 1.78).unwrap() };
            let what = format!("{name}, cube corner {eye}");
            let a = off.view(mesh, &camera).unwrap_or_else(|e| panic!("{what}: {e}"));
            let b = on.view(mesh, &camera).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(on.parts(), off.parts(), "{what}: the visible parts");
            assert_eq!((b.unresolved, b.visible_facets), (a.unresolved, a.visible_facets), "{what}");
            let again = on.view(mesh, &camera).unwrap();
            assert_eq!(again, b, "{what}: deterministic");
            println!("{what:>32}: {} cells without splits, {} with them, {} visible parts", a.cells, b.cells, on.parts().len());
            split += (b.cells < a.cells) as u32;
            cells[0] += a.cells as u64;
            cells[1] += b.cells as u64;
        }
        assert_eq!(world.mesh().digest(), before, "{name}: the views leave the mesh as it is");
    }
    println!("{split} views split: {} cells without splits, {} with them", cells[0], cells[1]);
    assert!(split >= 20 && 2 * cells[1] < cells[0], "{split} views split, {cells:?}");
}

// ---------------------------------------------------------------------------------------------------------------
// Visible parts (T4.2c).

/// Where direction d lies among the cells of a view: None if on the boundary of some cell, else the facets whose
/// visible cells hold it strictly.
#[derive(Default)]
struct PartTally {
    views: u32,
    counted: u32,
    boundary: u32,
    cells: u32,
    witnessed: u32,
    no_witness: u32,
    candidates: u32,
    visible_facets: u32,
    traces: u32,
    components: u32,
    witnesses: u32,
}

/// The seed of a camera's oracle rays: its eye vertex, or a mix of its grid point's coordinates.
fn eye_seed(eye: &Eye) -> u64 {
    match *eye {
        Eye::Vertex(v) => v as u64,
        Eye::Point(p) => (p[0] ^ p[1].rotate_left(21) ^ p[2].rotate_left(42)) as u64,
    }
}

/// The scenes of the visible parts' oracle: six object scenes and three convex objects side by side.
fn part_scenes() -> Vec<(&'static str, Vec<ObjectInput>)> {
    let mut scenes: Vec<(&str, Vec<ObjectInput>)> = [
        (ObjectKind::Box, 0),
        (ObjectKind::Icosphere, 1),
        (ObjectKind::NearPair, 5),
        (ObjectKind::Schonhardt, 0),
        (ObjectKind::CylinderFanCap, 0),
        (ObjectKind::RandomConvex, 60),
    ]
    .into_iter()
    .map(|(kind, param)| (kind.name(), object_scene(kind, param, SEED)))
    .collect();
    scenes.push(("three objects", three_objects()));
    scenes
}

/// One camera's view against the oracle and the witness of every cell.
#[allow(clippy::too_many_arguments)]
fn check_parts(mesh: &Mesh, surfaces: &[Surface], placements: &[Placement], view: &mut PartView, camera: &Camera, rays: usize, what: &str, tally: &mut PartTally) -> ViewStats {
    let stats = view.view(mesh, camera).unwrap();
    assert_eq!((stats.conflicts, stats.unresolved), (0, 0), "{what}: {stats:?}");
    let caster = Caster::at(camera.eye.pos(mesh), surfaces, placements);
    let mut rng = Rng::new(SEED ^ eye_seed(&camera.eye) ^ 0x77);
    for d in directions(&camera.frustum, rays, &mut rng) {
        let expected = match caster.cast(&d) {
            Ray::Boundary => continue,
            Ray::Hit(f) => BTreeSet::from([f]),
            Ray::Nothing => BTreeSet::new(),
        };
        let Some(seen) = seen_in(view, &d) else {
            tally.boundary += 1;
            continue;
        };
        assert_eq!(seen, expected, "{what}: direction {d:?}");
        tally.counted += 1;
    }
    for k in 0..view.cells().len() {
        let cell = view.cells()[k].clone();
        match view.witness(mesh, k).unwrap() {
            Some(v) => {
                assert_eq!(v, cell.visible, "{what}: cell {k} of facet {} labelled by {:?}", cell.facet, cell.source);
                tally.witnessed += 1;
            }
            None => tally.no_witness += 1,
        }
    }
    tally.views += 1;
    tally.cells += stats.cells;
    tally.candidates += stats.flood.candidates;
    tally.visible_facets += stats.visible_facets;
    tally.traces += stats.traces;
    tally.components += stats.components;
    tally.witnesses += stats.witnesses;
    stats
}

#[test]
fn visible_parts_agree_with_the_oracle() {
    let scenes = part_scenes();
    let mut tally = PartTally::default();
    // Witness rays per shot kind; inner parts seen per shot kind.
    let mut witnesses: BTreeMap<&str, u32> = BTreeMap::new();
    let mut inner: BTreeMap<&str, u32> = BTreeMap::new();
    for (name, objects) in scenes {
        let (objects, points) = with_points(objects);
        let (mesh, surfaces, placements) = scene(&objects, &points, SEED);
        let digest = mesh.digest();
        let mut view = PartView::new(SEED);
        for shot in shots(&mesh, &surfaces, &placements) {
            let what = format!("{name} / {} eye {}", shot.kind, shot.eye);
            let camera = shot.camera();
            let stats = check_parts(&mesh, &surfaces, &placements, &mut view, &camera, 10_000, &what, &mut tally);
            let first: Vec<VisiblePart> = view.parts().to_vec();
            assert_eq!(view.view(&mesh, &camera).unwrap(), stats, "{what}: deterministic");
            assert_eq!(view.parts(), &first[..], "{what}: deterministic");
            // A part is seen from inside iff the eye is strictly on the inner side of its plane (K26).
            for part in &first {
                assert_eq!(part.seen().1, mesh.facets[part.facet as usize].side(mesh.position(shot.eye)) < 0, "{what}: seen side of {}", part.facet);
            }
            *witnesses.entry(shot.kind).or_default() += stats.witnesses;
            *inner.entry(shot.kind).or_default() += first.iter().filter(|p| p.seen().1).count() as u32;
            println!(
                "{what:>34}: {} candidates, {} visible, {} traces, {} cells, {} links, {} components, {} witness rays",
                stats.flood.candidates, stats.visible_facets, stats.traces, stats.cells, stats.links, stats.components, stats.witnesses
            );
        }
        assert_eq!(mesh.digest(), digest, "{name}: views do not change the mesh");
    }
    let hidden = tally.candidates - tally.visible_facets;
    println!(
        "{} views: {} directions compared, {} on a boundary; {} cells, {} witnessed, {} without a witness; {} traces, {} components, {} witness rays; hidden candidates / visible facets = {hidden} / {} = {:.2}",
        tally.views,
        tally.counted,
        tally.boundary,
        tally.cells,
        tally.witnessed,
        tally.no_witness,
        tally.traces,
        tally.components,
        tally.witnesses,
        tally.visible_facets,
        hidden as f64 / tally.visible_facets as f64
    );
    println!("witness rays by shot: {witnesses:?}; parts seen from inside by shot: {inner:?}");
    assert!(tally.counted > 400_000);
    // Witness rays only for components tied to no trace and no silhouette, such as the inner faces seen by eyes inside
    // objects without silhouettes (T4.2c2): at most 7 in the shots of T4.2.
    let t42: u32 = T42_SHOTS.iter().map(|k| witnesses.get(k).copied().unwrap_or(0)).sum();
    assert!(t42 <= 7, "{t42} witness rays in the shots of T4.2");
    assert!(inner["surface-in"] > 0 && inner["inside"] > 0, "{inner:?}");
}

#[test]
fn a_surface_eye_sees_past_its_tangent_cone() {
    // B-3: an icosphere of 80 triangles and a box beyond it; the eye is the sphere's top vertex. Its tangent cone (the
    // planes of its own facets) cuts the frustum: below it the rays see the sphere's inner faces, above it the box.
    // The edges of the eye's own facets are silhouettes whose wedges split the box there (K26).
    let mut objects = object_scene(ObjectKind::Icosphere, 1, SEED);
    objects.push(cuboid("box", [3.0, -1.0, -1.0], [5.0, 1.0, 1.0]));
    let (objects, points) = with_points(objects);
    let (mesh, surfaces, placements) = scene(&objects, &points, SEED);
    assert_eq!(surfaces[0].triangles.len(), 80);
    let eye = *placements[0].vertices.iter().max_by_key(|&&v| mesh.position(v)[1]).unwrap();
    let e = world(mesh.position(eye));
    let (sphere, cube) = (centroid(&surfaces[0].vertices), centroid(&surfaces[1].vertices));
    let box_facets = &placements[1].facets;
    let convex = convex_objects(&surfaces, &placements);
    let (mut flood, mut wedge, mut parts) = (CameraView::new(SEED), WedgeFlood::new(SEED), PartView::new(SEED));
    let mut tally = PartTally::default();
    for (look, angle, what) in [(minus(cube, e), 0.8, "B-3 at the box, 0.8 rad"), (minus(cube, e), 1.2, "B-3 at the box, 1.2 rad"), (minus(sphere, e), 0.8, "B-3 at the sphere's centre")] {
        let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, up_for(look), angle, 1.5).unwrap() };
        let (_, visible, counted) = check(&mesh, &surfaces, &placements, &mut flood, &camera, 10_000, what);
        let w = check_wedges(&mesh, &convex, &mut flood, &mut wedge, &camera, what);
        let stats = check_parts(&mesh, &surfaces, &placements, &mut parts, &camera, 10_000, what, &mut tally);
        let inner = parts.parts().iter().filter(|p| p.seen().1).count();
        let seen_box = parts.parts().iter().filter(|p| box_facets.contains(&p.facet)).count();
        println!(
            "{what}: {} candidates, {} silhouettes, {} traces, {} cells, {} visible parts ({inner} from inside, {seen_box} of the box), {} witness rays; {counted} directions",
            stats.flood.candidates, w[0], stats.traces, stats.cells, stats.visible_facets, stats.witnesses
        );
        assert!(counted >= 9_900 && inner > 0, "{what}");
        if what.contains("box") {
            assert!(visible.iter().any(|f| box_facets.contains(f)) && seen_box > 0 && stats.traces > 0, "{what}: the box is split by traces");
        }
    }
    assert_eq!(tally.no_witness, 0);
}

#[test]
fn a_surface_eye_of_a_concave_step() {
    // The eye is the corner (8, -8, 2) of the step's low block (`common::step`, eighths). Its inner side of the low
    // block's back y = 0 and its outer side of the tall block's side x = 0 make their reflex edge a silhouette from both
    // facets: one seen from inside, the other from outside (K26). Looking along the low block's top z = 2, an own facet,
    // the frustum is split by that plane into the inside and the outside.
    let (objects, points) = with_points(vec![step()]);
    let (mesh, surfaces, placements) = scene(&objects, &points, SEED);
    let eye = (0..mesh.vertices.len() as VertexId).find(|&v| *mesh.position(v) == grid([8, -8, 2])).unwrap();
    let e = world(mesh.position(eye));
    let (mut flood, mut wedge, mut parts) = (CameraView::new(SEED), WedgeFlood::new(SEED), PartView::new(SEED));
    let mut tally = PartTally::default();
    for (look, what) in [(minus(world(&grid([0, 0, 0])), e), "step / at the reflex edge"), ([-1.0, 1.0, 0.0], "step / along its own facet")] {
        let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, up_for(look), PI / 2.0, 1.5).unwrap() };
        let (_, _, counted) = check(&mesh, &surfaces, &placements, &mut flood, &camera, 10_000, what);
        let mut twice: BTreeMap<u64, Vec<u32>> = BTreeMap::new();
        for sil in flood.silhouettes() {
            twice.entry(sil.segment).or_default().push(sil.front);
        }
        twice.retain(|_, fronts| fronts.len() == 2);
        for sil in flood.silhouettes().to_vec() {
            wedge.trace(&mesh, &camera, &flood, &sil).unwrap();
        }
        let stats = check_parts(&mesh, &surfaces, &placements, &mut parts, &camera, 10_000, what, &mut tally);
        let inner = parts.parts().iter().filter(|p| p.seen().1).count();
        println!(
            "{what}: {} candidates, {} silhouettes ({} edges from both facets), {} traces, {} cells, {} visible parts ({inner} from inside), {} witness rays; {counted} directions",
            stats.flood.candidates,
            stats.flood.silhouettes,
            twice.len(),
            stats.traces,
            stats.cells,
            stats.visible_facets,
            stats.witnesses
        );
        assert!(counted >= 9_900, "{what}");
        if what.contains("reflex") {
            assert!(!twice.is_empty(), "{what}: an edge is a silhouette from both of its facets");
        } else {
            assert!(inner > 0 && inner < parts.parts().len(), "{what}: parts are seen from inside and from outside");
        }
    }
    assert_eq!(tally.no_witness, 0);
}

#[test]
fn two_meshes_give_the_same_visible_parts() {
    // The parts are geometric: the same objects and points meshed with another seed (another insertion order, other
    // Steiner points) give the same rings, corner keys included, from the same eye position.
    for (kind, param) in [(ObjectKind::Schonhardt, 0), (ObjectKind::CylinderFanCap, 0), (ObjectKind::NearPair, 20), (ObjectKind::Box, 0)] {
        let (objects, points) = camera_scene(kind, param);
        let (m1, s1, p1) = scene(&objects, &points, 1);
        let (m2, _, _) = scene(&objects, &points, 2);
        let (mut v1, mut v2) = (PartView::new(1), PartView::new(2));
        let mut rings = 0;
        for shot in shots(&m1, &s1, &p1) {
            let at = *m1.position(shot.eye);
            let eye2 = (0..m2.vertices.len() as VertexId).find(|&v| *m2.position(v) == at).unwrap();
            let c1 = shot.camera();
            let c2 = Camera { eye: Eye::Vertex(eye2), frustum: c1.frustum };
            v1.view(&m1, &c1).unwrap();
            v2.view(&m2, &c2).unwrap();
            let keys = |v: &PartView| -> Vec<(u32, Vec<Vec<tetra::visibility::CornerKey>>)> {
                v.parts().iter().map(|p| (p.facet, p.rings.iter().map(|r| r.iter().map(|c| c.key).collect()).collect())).collect()
            };
            assert_eq!(keys(&v1), keys(&v2), "{} / {}", kind.name(), shot.kind);
            for (a, b) in v1.parts().iter().zip(v2.parts()) {
                for (ra, rb) in a.rings.iter().zip(&b.rings) {
                    for (ca, cb) in ra.iter().zip(rb) {
                        assert!((0..3).all(|k| (ca.position[k] - cb.position[k]).abs() <= 1e-6 * S as f64), "{:?} {:?}", ca, cb);
                    }
                }
            }
            rings += v1.parts().iter().map(|p| p.rings.len()).sum::<usize>();
        }
        println!("{}: {rings} rings equal across two meshes", kind.name());
        assert!(rings > 0);
    }
}

/// Units done on two threads of the test, each from the last unit back (T1.1): the i-th unit goes to thread i % 2.
fn on_two_threads<T: Send>(count: usize, unit: &(dyn Fn(usize, usize) -> T + Sync)) -> Vec<T> {
    let halves: Vec<Vec<(usize, T)>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..2).map(|k| scope.spawn(move || (0..count).rev().filter(|i| i % 2 == k).map(|i| (i, unit(k, i))).collect())).collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut all: Vec<(usize, T)> = halves.into_iter().flatten().collect();
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, x)| x).collect()
}

/// The work of a view on two threads of the test, the wedges each in a workspace of its thread's own.
struct TwoThreads;

impl ViewWork for TwoThreads {
    fn wedges(&mut self, job: &WedgeJob, _: &mut WedgeFlood) -> Result<Vec<Wedge>, tetra::error::MeshError> {
        let workspaces = [0, 1].map(|k| std::sync::Mutex::new(WedgeFlood::new(SEED + 1 + k)));
        on_two_threads(job.len(), &|k, i| job.trace(&mut workspaces[k].lock().unwrap(), i)).into_iter().collect()
    }

    fn arrangements<'a>(&mut self, job: &ArrangementJob<'a>) -> Vec<Arranged<'a>> {
        on_two_threads(job.len(), &|_, i| job.cut(i))
    }

    fn covers(&mut self, job: &CoverJob, _: &mut CoverScratch) -> Vec<Sorted> {
        let scratches = [0, 1].map(|_| std::sync::Mutex::new(CoverScratch::new()));
        on_two_threads(job.len(), &|k, i| job.sort(&mut scratches[k].lock().unwrap(), i))
    }
}

#[test]
fn units_done_on_other_threads_give_the_same_view() {
    // T1.1 (docs/mimari/paralellik.md P1): a wedge and an arrangement are values. The view's wedges and arrangements
    // done on two threads of the test, from the last unit back and the wedges in workspaces of their own, give the view
    // the calling thread gives: the same sizes, parts, cells and traces.
    let (mut wedges, mut arrangements) = (0, 0);
    for (kind, param) in [(ObjectKind::Schonhardt, 0), (ObjectKind::CylinderFanCap, 0), (ObjectKind::NearPair, 5), (ObjectKind::RandomConvex, 60)] {
        let (objects, points) = with_points(object_scene(kind, param, SEED));
        let (mesh, surfaces, placements) = scene(&objects, &points, SEED);
        let (mut one, mut spread) = (PartView::new(SEED), PartView::new(SEED));
        for shot in shots(&mesh, &surfaces, &placements) {
            let (camera, what) = (shot.camera(), format!("{} / {}", kind.name(), shot.kind));
            let stats = one.view(&mesh, &camera).unwrap();
            assert_eq!(spread.view_with(&mesh, &camera, ViewPhase::Rings, &mut TwoThreads).unwrap(), stats, "{what}");
            assert_eq!(spread.parts(), one.parts(), "{what}");
            assert_eq!(spread.traces(), one.traces(), "{what}");
            assert_eq!(format!("{:?}", spread.cells()), format!("{:?}", one.cells()), "{what}");
            (wedges, arrangements) = (wedges + stats.wedges, arrangements + stats.flood.candidates);
        }
    }
    println!("{wedges} wedges and {arrangements} arrangements done on two threads");
    assert!(wedges > 100 && arrangements > 100);
}

// ---------------------------------------------------------------------------------------------------------------
// Vertices below the grid (T5.17a; docs/mimari/sayisal-model.md "Derin noktalar").

/// Splits every `every`-th constraint segment of the mesh again and again at the half next to one end, the depth
/// unbounded, until the split point lies as many fractional bits below the grid as `bits` asks in turn. Returns the
/// vertices below the grid, ascending.
fn deepen(mesh: &mut Mesh, every: usize, bits: &[u32]) -> Vec<VertexId> {
    let mut ins = Inserter::new(SEED);
    ins.set_unbounded_depth(true);
    let segments: Vec<(VertexId, VertexId)> = mesh.segments.keys().copied().step_by(every).collect();
    for (k, (mut a, b)) in segments.into_iter().enumerate() {
        while mesh.pos(a).exponent() < bits[k % bits.len()] {
            a = ins.split_segment(mesh, a, b, reason::EDGE_RECOVERY).unwrap_or_else(|e| panic!("segment ({a}, {b}): {e}")).0;
        }
    }
    (0..mesh.vertices.len() as VertexId).filter(|&v| mesh.is_deep(v)).collect()
}

/// The parts of a view without what names a plane in one mesh only: each facet with its owners and the corner keys of
/// its rings, and the corners' positions.
type PlainParts = Vec<(u32, Vec<(u32, bool)>, Vec<Vec<(tetra::visibility::CornerKey, [f64; 3])>>)>;

fn plain_parts(parts: &[VisiblePart]) -> PlainParts {
    use tetra::visibility::{CornerKey, PlaneKey};
    let plain = |key: PlaneKey| if let PlaneKey::Other(_) = key { PlaneKey::Other(0) } else { key };
    let corner = |key: CornerKey| match key {
        CornerKey::Planes([a, b]) => CornerKey::Planes([plain(a).min(plain(b)), plain(a).max(plain(b))]),
        k => k,
    };
    parts.iter().map(|p| (p.facet, p.owners.clone(), p.rings.iter().map(|r| r.iter().map(|c| (corner(c.key), c.position)).collect()).collect())).collect()
}

/// Two views of one scene are the same: the same facets, owners and corner keys, and corners at the same places.
fn same_parts(a: &PlainParts, b: &PlainParts, what: &str) -> usize {
    let keys = |x: &PlainParts| -> Vec<_> { x.iter().map(|(f, o, rings)| (*f, o.clone(), rings.iter().map(|r| r.iter().map(|c| c.0).collect::<Vec<_>>()).collect::<Vec<_>>())).collect() };
    assert_eq!(keys(a), keys(b), "{what}");
    let mut rings = 0;
    for ((_, _, ra), (_, _, rb)) in a.iter().zip(b) {
        for (x, y) in ra.iter().flatten().zip(rb.iter().flatten()) {
            assert!((0..3).all(|k| (x.1[k] - y.1[k]).abs() <= 1e-6 * S as f64), "{what}: {x:?} / {y:?}");
        }
        rings += ra.len();
    }
    rings
}

#[test]
fn vertices_below_the_grid_do_not_change_the_views() {
    // The visible parts are those of the surfaces, whatever the mesh: constraint segments of a placed scene are split
    // down to points 1 to 70 bits below the grid (`deepen`), and every shot of the scene sees what it saw before, the
    // corner keys included, agrees with exact ray casting on the surfaces and with the witness of every cell. Then
    // eyes below the grid, on the split segments: their views against ray casting in big integers from the eye's
    // exact place, looking into the first object, out of it and at the cube's centre.
    let mut tally = PartTally::default();
    let (mut rings, mut deep_views, mut deepest) = (0, 0, 0);
    for (kind, param) in [(ObjectKind::Box, 0), (ObjectKind::NearPair, 20), (ObjectKind::Schonhardt, 0), (ObjectKind::Icosphere, 1)] {
        let (objects, points) = camera_scene(kind, param);
        let (mut mesh, surfaces, placements) = scene(&objects, &points, SEED);
        let shots = shots(&mesh, &surfaces, &placements);
        let mut view = PartView::new(SEED);
        let before: Vec<PlainParts> = shots
            .iter()
            .map(|shot| {
                view.view(&mesh, &shot.camera()).unwrap();
                plain_parts(view.parts())
            })
            .collect();
        let started = Instant::now();
        let every = (mesh.segments.len() / 6).max(1);
        let deep = deepen(&mut mesh, every, &[1, 3, 9, 27, 41, 70]);
        let errors: Vec<String> = tetra::audit::errors(&tetra::audit::audit(&mesh, 2)).iter().map(|v| v.text()).collect();
        assert!(errors.is_empty(), "{}: {errors:#?}", kind.name());
        assert!(deep.len() >= 100, "{}: {} vertices below the grid", kind.name(), deep.len());
        deepest = deepest.max(deep.iter().map(|&v| mesh.pos(v).exponent()).max().unwrap());
        for (shot, before) in shots.iter().zip(&before) {
            let what = format!("{} / {} eye {} over deep vertices", kind.name(), shot.kind, shot.eye);
            check_parts(&mesh, &surfaces, &placements, &mut view, &shot.camera(), 3_000, &what, &mut tally);
            rings += same_parts(before, &plain_parts(view.parts()), &what);
        }
        let over = started.elapsed().as_secs_f64();
        let first = centroid(&surfaces[0].vertices);
        let centre = [S as f64 / 2.0; 3];
        for &eye in deep.iter().step_by(deep.len() / 3) {
            let at = mesh.pos(eye).to_f64();
            for (name, look) in [("in", minus(first, at)), ("out", minus(at, first)), ("centre", minus(centre, at))] {
                let what = format!("{} / deep eye {eye} ({} bits) looking {name}", kind.name(), mesh.pos(eye).exponent());
                let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, up_for(look), PI / 2.0, 1.5).unwrap() };
                let stats = check_parts(&mesh, &surfaces, &placements, &mut view, &camera, 300, &what, &mut tally);
                for part in view.parts() {
                    assert_eq!(part.seen().1, mesh.facets[part.facet as usize].side(mesh.pos(eye)) < 0, "{what}: seen side of {}", part.facet);
                }
                assert!(name != "in" || stats.visible_facets > 0, "{what}: {stats:?}");
                deep_views += 1;
            }
        }
        println!("{}: {} vertices below the grid; the shots {over:.1} s, the deep eyes {:.1} s", kind.name(), deep.len(), started.elapsed().as_secs_f64() - over);
    }
    println!(
        "{} views over deep vertices ({deep_views} from eyes below the grid, {deepest} bits at most): {rings} rings as before, {} directions compared, {} on a boundary, {} cells witnessed, {} without a witness",
        tally.views, tally.counted, tally.boundary, tally.witnessed, tally.no_witness
    );
    assert!(deepest >= 70 && deep_views >= 36 && rings > 0 && tally.counted > 60_000, "{deep_views} deep views, {} directions", tally.counted);
}

#[test]
fn a_world_placed_below_the_grid_is_seen_as_its_surfaces() {
    // The cylinder through two boxes (docs/bulgular/B-5.md) in a local world: at the steps that go down to the deep
    // rung (docs/mimari/yerel-guncelleme.md "7.") the sub-scene is placed with Steiner points below the grid, on
    // its segments and inside its facets. After each such step, and after the step that follows it (the
    // objects leave a mesh with deep vertices and are placed again): L2 is clean; every tet's owners are the objects
    // whose representation holds its centroid, the tets with a corner below the grid among them; and the views from
    // an input vertex of each object and from vertices below the grid agree with exact ray casting on the
    // representations and with the witness of every cell.
    let scene = motion_scene(MotionKind::CylinderTwoBoxes, 100);
    let mut w = tetra::world::World::new(scene.seed);
    w.set_mode(tetra::world::UpdateMode::Local);
    for r in w.add_objects(scene.objects.clone()) {
        r.unwrap_or_else(|e| panic!("{e}"));
    }
    w.set_scene(scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap()).unwrap();
    w.build(None).unwrap();
    let mut tally = PartTally::default();
    let mut view = PartView::new(scene.seed);
    let (mut deep_steps, mut deep_tets, mut deep_eyes, mut deepest, mut after_deep) = (Vec::new(), 0, 0, 0, false);
    for (k, step) in scene.steps.iter().enumerate() {
        let what = format!("cylinder step {}", k + 1);
        w.set_poses(step).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(w.unmeshed().is_empty(), "{what}: {:?}", w.unmeshed());
        let deep = w.report().unwrap().path() == "deep";
        if !deep && !std::mem::take(&mut after_deep) {
            continue;
        }
        after_deep = deep;
        let mesh = w.mesh();
        let errors: Vec<String> = tetra::audit::errors(&tetra::audit::audit(mesh, 2)).iter().map(|v| v.text()).collect();
        assert!(errors.is_empty(), "{what}: {errors:#?}");
        common::compare::same_as_oracle(&w, &what);
        let reps: Vec<Surface> = (0..w.objects().len() as u32).map(|o| w.representation(o).clone()).collect();
        common::placed::check_owners(mesh, &reps.iter().collect::<Vec<_>>(), &what);
        let below: Vec<VertexId> = (0..mesh.vertices.len() as VertexId).filter(|&v| mesh.is_deep(v)).collect();
        if deep {
            deep_steps.push(k + 1);
            assert!(!below.is_empty(), "{what}: the deep rung left no vertex below the grid");
            deepest = deepest.max(below.iter().map(|&v| mesh.pos(v).exponent()).max().unwrap());
            deep_tets += mesh.active_tets().filter(|&t| mesh.tet(t).vertices().iter().any(|&v| mesh.is_deep(v))).count();
        }
        // The eyes: input vertex 0 of every object, and three vertices below the grid; each looks at the cylinder.
        let target = centroid(&reps[2].vertices);
        let inputs = (0..w.objects().len() as u32).filter_map(|object| w.vertex_by_key(tetra::world::VertexKey::Input { object, vertex: 0 }));
        let eyes: Vec<VertexId> = inputs.chain(below.iter().copied().step_by((below.len() / 3).max(1))).collect();
        for eye in eyes {
            let look = minus(target, mesh.pos(eye).to_f64());
            let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, up_for(look), PI / 2.0, 1.5).unwrap() };
            let what = format!("{what} / eye {eye} at {}", mesh.pos(eye));
            check_parts(mesh, &reps, w.placements(), &mut view, &camera, 500, &what, &mut tally);
            deep_eyes += mesh.is_deep(eye) as u32;
        }
    }
    println!(
        "the deep rung at steps {deep_steps:?}: {deepest} bits below the grid at most, {deep_tets} tets with a deep corner, {} views ({deep_eyes} from eyes below the grid), {} directions compared, {} cells witnessed",
        tally.views, tally.counted, tally.witnessed
    );
    // The steps follow the mesh's history: 67 and 96 before the perturbation (T6.25a). Without the deep rung the
    // cylinder was out of the mesh at 67, 96 and 98.
    assert_eq!(deep_steps, [67, 95, 96, 98], "the steps of B-5 that go down to the deep rung");
    assert!(deep_tets > 0 && deep_eyes >= 3 && tally.counted > 5_000, "{deep_tets} deep tets, {deep_eyes} deep eyes, {} directions", tally.counted);
}

/// Camera views in overlapping objects against the oracles (T5.2c; docs/mimari/ic-ice-gecme.md "8."): in every state of
/// `common::crossing::overlap_worlds` (300 scene points in the crossing scenes), each of `overlap_shots` floods with
/// candidates and silhouettes equal to the brute force, and its visible parts agree with exact ray casting on the
/// representations (`rays` directions; one on a boundary is not counted) without a label conflict, an unresolved
/// component or a witness that disagrees. Returns the views per shot kind and the tally.
fn overlap_views(rays: usize) -> (BTreeMap<&'static str, u32>, PartTally) {
    let (mut kinds, mut tally) = (BTreeMap::new(), PartTally::default());
    for (name, w) in overlap_worlds(300, SEED) {
        let mesh = w.mesh();
        assert!(w.contacts().is_empty(), "{name}: a contact");
        let reps: Vec<Surface> = (0..w.objects().len() as u32).map(|o| w.representation(o).clone()).collect();
        let placements = w.placements();
        let digest = mesh.digest();
        let (mut flood, mut parts) = (CameraView::new(SEED), PartView::new(SEED));
        for shot in overlap_shots(mesh, &reps, placements) {
            let what = format!("{name} / {} eye {} at {:?}", shot.kind, shot.eye, mesh.position(shot.eye));
            let camera = shot.camera();
            check(mesh, &reps, placements, &mut flood, &camera, rays, &what);
            let stats = check_parts(mesh, &reps, placements, &mut parts, &camera, rays, &what, &mut tally);
            // A part is seen from inside iff the eye is strictly on the inner side of its plane (K26).
            for part in parts.parts() {
                assert_eq!(part.seen().1, mesh.facets[part.facet as usize].side(mesh.position(shot.eye)) < 0, "{what}: seen side of {}", part.facet);
            }
            *kinds.entry(shot.kind).or_default() += 1;
            assert!(stats.visible_facets > 0 || shot.kind == "surface", "{what}: the camera sees something");
        }
        assert_eq!(mesh.digest(), digest, "{name}: views do not change the mesh");
    }
    println!(
        "overlap views {kinds:?}: {} directions compared, {} on a boundary; {} cells, {} witnessed, {} without a witness; {} traces, {} components, {} witness rays",
        tally.counted, tally.boundary, tally.cells, tally.witnessed, tally.no_witness, tally.traces, tally.components, tally.witnesses
    );
    (kinds, tally)
}

#[test]
fn overlapping_objects_are_seen_as_the_oracles_see_them() {
    let (kinds, tally) = overlap_views(300);
    // Every state has the six shots of Faz 4; the three new eyes occur where the state has them.
    assert_eq!(kinds["outside"], 56);
    assert!(kinds["common"] > 10 && kinds["crossing"] > 30 && kinds["covered"] > 30, "{kinds:?}");
    assert!(tally.counted > 100_000, "{} directions", tally.counted);
}

/// The acceptance counts of T5.2c (release, `--ignored`): 10^4 directions per camera.
#[test]
#[ignore]
fn overlapping_objects_at_full_counts() {
    overlap_views(10_000);
}

/// The view time in a large overlapping scene (T5.2c, release, `--ignored`; reported against the threshold of
/// arsiv/gorevler/T5.2.md, 50 ms, and T4.3's 11.5 ms): the two icospheres overlapping by half their radius with 16,000
/// scene points (~10^5 tets), 20 cameras at scene points outside the objects looking at the cube centre, then the three
/// eyes of the overlap (common inside, intersection point, covered surface vertex), each against the oracle.
#[test]
#[ignore = "10^5 tets; run in release with --ignored --nocapture"]
fn views_in_a_large_overlapping_scene() {
    let objects = common::crossing::crossing_scenes().into_iter().find(|(n, _)| n == "icospheres overlapping by 0.5").unwrap().1;
    let w = common::crossing::world_of(&objects, 16_000, SEED);
    let mesh = w.mesh();
    assert!(mesh.tet_count() >= 100_000, "{} tets", mesh.tet_count());
    let reps: Vec<Surface> = (0..2).map(|o| w.representation(o).clone()).collect();
    let placements = w.placements();
    let centre = [S as f64 / 2.0; 3];
    let free = free_points(mesh);
    let eyes: Vec<VertexId> = (0..40).map(|k| free[k * free.len() / 40]).filter(|&v| star_owners(mesh, v).1.is_empty()).take(20).collect();
    assert_eq!(eyes.len(), 20);
    let mut parts = PartView::new(SEED);
    let (mut worst, mut total) = (0.0f64, ViewStats::default());
    let start = Instant::now();
    let cameras: Vec<Camera> = eyes
        .iter()
        .map(|&v| {
            let look = minus(centre, world(mesh.position(v)));
            Camera { eye: Eye::Vertex(v), frustum: Frustum::from_view(look, up_for(look), PI / 3.0, 16.0 / 9.0).unwrap() }
        })
        .collect();
    for camera in &cameras {
        let t = Instant::now();
        let s = parts.view(mesh, camera).unwrap();
        worst = worst.max(t.elapsed().as_secs_f64() * 1e3);
        assert_eq!((s.conflicts, s.unresolved), (0, 0), "{s:?}");
        total.flood.candidates += s.flood.candidates;
        total.visible_facets += s.visible_facets;
        total.traces += s.traces;
        total.cells += s.cells;
        total.witnesses += s.witnesses;
    }
    let mean = start.elapsed().as_secs_f64() * 1e3 / cameras.len() as f64;
    let n = cameras.len() as u32;
    println!(
        "{} tets, {} intersection points: views {mean:.2} ms per camera (worst {worst:.2} ms); per camera {} candidates, {} visible, {} traces, {} cells, {} witness rays",
        mesh.tet_count(),
        w.arrangement().points.len(),
        total.flood.candidates / n,
        total.visible_facets / n,
        total.traces / n,
        total.cells / n,
        total.witnesses / n
    );
    for camera in cameras.iter().take(2) {
        check_parts(mesh, &reps, placements, &mut parts, camera, 10_000, "large overlap", &mut PartTally::default());
    }
    for shot in overlap_shots(mesh, &reps, placements).iter().filter(|s| ["common", "crossing", "covered"].contains(&s.kind)) {
        let camera = shot.camera();
        let t = Instant::now();
        let s = parts.view(mesh, &camera).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1e3;
        println!(
            "{:>8} eye: {ms:.2} ms; {} tets reached, {} candidates, {} visible, {} silhouettes, {} traces, {} cells, {} witness rays",
            shot.kind, s.flood.reached, s.flood.candidates, s.visible_facets, s.flood.silhouettes, s.traces, s.cells, s.witnesses
        );
        check_parts(mesh, &reps, placements, &mut parts, &camera, 10_000, &format!("large overlap / {}", shot.kind), &mut PartTally::default());
    }
    assert!(mean <= 50.0, "mean view {mean:.2} ms");
}

/// The representations of the cone flood that T1.9a compared (docs/mimari/konili-taskin.md "4."), the view's
/// (`Cones::DEFAULT`, T1.9b) among them.
const CONES: [Cones; 5] = [
    Cones { axes: 2, keep: Keep::Tet },
    Cones { axes: 2, keep: Keep::Face },
    Cones { axes: 2, keep: Keep::Most(3) },
    Cones::DEFAULT,
    Cones { axes: 4, keep: Keep::Most(3) },
];

/// The cone flood of one camera against the frustum flood, the oracle's facets and the view (T1.9a): its candidates
/// are the frustum flood's, less some, with the same regions; every facet a ray sees and every facet with a visible
/// part is among them, with the region of its part; its silhouettes are the brute force's over its candidates; a fresh
/// workspace gives the same candidates and silhouettes in the same order; and a view on it gives the same parts.
/// Returns the candidates and silhouettes of the frustum flood and of each representation, and the visible facets.
fn check_cones(mesh: &Mesh, view: &mut PartView, camera: &Camera, seen: &BTreeSet<u32>, what: &str) -> (Vec<[u32; 2]>, u32) {
    // The floods of T1.9, without the cover (T1.11b).
    view.set_cover(false);
    view.set_cones(None);
    view.view(mesh, camera).unwrap();
    let parts = plain_parts(view.parts());
    let flood = view.flood();
    let frustum: BTreeMap<u32, u32> = flood.candidates().iter().map(|&f| (f, flood.region(f).unwrap())).collect();
    let mut sizes = vec![[flood.candidates().len() as u32, flood.silhouettes().len() as u32]];
    let visible: Vec<(u32, u32)> = view.parts().iter().map(|p| (p.facet, flood.region(p.facet).unwrap())).collect();
    for cones in CONES {
        let what = format!("{what} / {}", cones.name());
        let mut cv = CameraView::new(SEED);
        cv.set_cover(false);
        cv.set_cones(Some(cones));
        let stats = cv.flood(mesh, camera).unwrap();
        let candidates: BTreeSet<u32> = cv.candidates().iter().copied().collect();
        assert_eq!(candidates.len(), cv.candidates().len(), "{what}: a facet is a candidate once");
        for &f in &candidates {
            assert_eq!(frustum.get(&f), cv.region(f).as_ref(), "{what}: candidate {f} is one of the frustum flood's, from the same region");
        }
        for &f in seen {
            assert!(candidates.contains(&f), "{what}: the oracle sees facet {f}, which is not a candidate");
        }
        for &(f, region) in &visible {
            assert_eq!(cv.region(f), Some(region), "{what}: facet {f} has a visible part");
        }
        assert_eq!(cv.silhouettes(), brute_silhouettes(mesh, camera, &candidates), "{what}: silhouettes");
        let mut fresh = CameraView::new(SEED);
        fresh.set_cover(false);
        fresh.set_cones(Some(cones));
        assert_eq!(fresh.flood(mesh, camera).unwrap(), stats, "{what}: deterministic");
        assert_eq!((fresh.candidates(), fresh.silhouettes()), (cv.candidates(), cv.silhouettes()), "{what}: deterministic");
        view.set_cones(Some(cones));
        view.view(mesh, camera).unwrap();
        same_parts(&parts, &plain_parts(view.parts()), &format!("{what}: the view on the cone flood"));
        sizes.push([stats.candidates, stats.silhouettes]);
    }
    view.set_cones(Some(Cones::DEFAULT));
    view.set_cover(true);
    (sizes, visible.len() as u32)
}

/// The cover of one shot (T1.11a; docs/mimari/ortme.md "3."): the candidates it keeps are the cone flood's, from the
/// same region, and hold every facet the oracle sees and every facet with a visible part; a facet is seen (a region of
/// positive area) iff it has a visible part; the silhouettes are the brute force's on the kept candidates; a fresh
/// workspace gives the same; the view on the cover gives the same parts. The verdicts counted: seen, thin, hidden,
/// unknown.
fn check_cover(mesh: &Mesh, view: &mut PartView, camera: &Camera, seen: &BTreeSet<u32>, what: &str) -> [u32; 4] {
    view.set_cover(false);
    view.view(mesh, camera).unwrap();
    let parts = plain_parts(view.parts());
    let flood = view.flood();
    let before: BTreeMap<u32, u32> = flood.candidates().iter().map(|&f| (f, flood.region(f).unwrap())).collect();
    let order = flood.candidates().to_vec();
    let visible: BTreeSet<u32> = view.parts().iter().map(|p| p.facet).collect();
    let mut cv = CameraView::new(SEED);
    let stats = cv.flood(mesh, camera).unwrap();
    let (all, verdicts) = cv.cover_verdicts();
    assert_eq!(all, &order[..], "{what}: the cover sorts the cone flood's candidates");
    let mut counts = [0u32; 4];
    // A facet with a point below the grid is not sorted (`Unknown`, kept) and hides nothing: then a facet behind it may be
    // seen without a visible part.
    let all_sorted = !verdicts.contains(&Verdict::Unknown);
    for (&f, &v) in all.iter().zip(verdicts) {
        let part = visible.contains(&f);
        assert!(!part || matches!(v, Verdict::Seen | Verdict::Unknown), "{what}: facet {f} has a visible part but is {v:?}");
        assert!(!all_sorted || (v == Verdict::Seen) == part, "{what}: facet {f} is {v:?} without a visible part");
        counts[match v {
            Verdict::Seen => 0,
            Verdict::Thin => 1,
            Verdict::Hidden => 2,
            Verdict::Unknown => 3,
        }] += 1;
    }
    let candidates: BTreeSet<u32> = cv.candidates().iter().copied().collect();
    for &f in &candidates {
        assert_eq!(before.get(&f), cv.region(f).as_ref(), "{what}: candidate {f} is one of the cone flood's, from the same region");
    }
    for &f in seen {
        assert!(candidates.contains(&f), "{what}: the oracle sees facet {f}, which the cover dropped");
    }
    for &f in &visible {
        assert!(candidates.contains(&f), "{what}: facet {f} has a visible part");
    }
    assert_eq!(cv.silhouettes(), brute_silhouettes(mesh, camera, &candidates), "{what}: silhouettes");
    let mut fresh = CameraView::new(SEED);
    assert_eq!(fresh.flood(mesh, camera).unwrap(), stats, "{what}: deterministic");
    assert_eq!((fresh.candidates(), fresh.silhouettes()), (cv.candidates(), cv.silhouettes()), "{what}: deterministic");
    view.set_cover(true);
    view.view(mesh, camera).unwrap();
    same_parts(&parts, &plain_parts(view.parts()), &format!("{what}: the view on the cover"));
    counts
}

#[test]
fn the_cover_keeps_what_is_seen() {
    // T1.11a (docs/mimari/ortme.md "3."): the scenes of `cone_floods_keep_what_is_seen`, six shots each.
    let mut scenes: Vec<(&str, Vec<ObjectInput>)> = [
        (ObjectKind::Box, 0),
        (ObjectKind::Icosphere, 1),
        (ObjectKind::NearPair, 5),
        (ObjectKind::Schonhardt, 0),
        (ObjectKind::CylinderFanCap, 0),
        (ObjectKind::RandomConvex, 60),
    ]
    .into_iter()
    .map(|(kind, param)| (kind.name(), object_scene(kind, param, SEED)))
    .collect();
    scenes.push(("three objects", three_objects()));
    scenes.push(("deep near pair", object_scene(ObjectKind::NearPair, 20, SEED)));
    let mut totals = [0u32; 4];
    for (name, objects) in scenes {
        let (objects, points) = with_points(objects);
        let (mut mesh, surfaces, placements) = scene(&objects, &points, SEED);
        if name.starts_with("deep") {
            let every = (mesh.segments.len() / 6).max(1);
            assert!(deepen(&mut mesh, every, &[1, 9, 41]).len() >= 50);
        }
        let digest = mesh.digest();
        let mut view = PartView::new(SEED);
        for shot in shots(&mesh, &surfaces, &placements) {
            let what = format!("{name} / {} eye {}", shot.kind, shot.eye);
            let camera = shot.camera();
            let caster = Caster::at(mesh.pos(camera.eye.vertex().unwrap()), &surfaces, &placements);
            let mut rng = Rng::new(SEED ^ camera.eye.vertex().unwrap() as u64 ^ 0x9);
            let seen: BTreeSet<u32> = directions(&camera.frustum, 3_000, &mut rng).iter().filter_map(|d| if let Ray::Hit(f) = caster.cast(d) { Some(f) } else { None }).collect();
            let counts = check_cover(&mesh, &mut view, &camera, &seen, &what);
            println!("{what:>34}: seen, thin, hidden, unknown {counts:?}");
            for (t, c) in totals.iter_mut().zip(counts) {
                *t += c;
            }
        }
        assert_eq!(mesh.digest(), digest, "{name}: the cover does not change the mesh");
    }
    println!("seen, thin, hidden, unknown: {totals:?}");
    assert!(totals[2] > 0, "the cover hides some candidates");
}

#[test]
fn cone_floods_keep_what_is_seen() {
    // T1.9a (docs/mimari/konili-taskin.md "5."): the scenes and shots of the oracle's test, three objects, and a scene
    // whose constraint segments are split below the grid (its faces leave the cones whole).
    let mut scenes: Vec<(&str, Vec<ObjectInput>)> = [
        (ObjectKind::Box, 0),
        (ObjectKind::Icosphere, 1),
        (ObjectKind::NearPair, 5),
        (ObjectKind::Schonhardt, 0),
        (ObjectKind::CylinderFanCap, 0),
        (ObjectKind::RandomConvex, 60),
    ]
    .into_iter()
    .map(|(kind, param)| (kind.name(), object_scene(kind, param, SEED)))
    .collect();
    scenes.push(("three objects", three_objects()));
    scenes.push(("deep near pair", object_scene(ObjectKind::NearPair, 20, SEED)));
    let mut totals = vec![[0u32; 2]; 1 + CONES.len()];
    let mut visible_total = 0;
    for (name, objects) in scenes {
        let (objects, points) = with_points(objects);
        let (mut mesh, surfaces, placements) = scene(&objects, &points, SEED);
        if name.starts_with("deep") {
            let every = (mesh.segments.len() / 6).max(1);
            assert!(deepen(&mut mesh, every, &[1, 9, 41]).len() >= 50);
        }
        let digest = mesh.digest();
        let mut view = PartView::new(SEED);
        for shot in shots(&mesh, &surfaces, &placements) {
            let what = format!("{name} / {} eye {}", shot.kind, shot.eye);
            let camera = shot.camera();
            let caster = Caster::at(mesh.pos(camera.eye.vertex().unwrap()), &surfaces, &placements);
            let mut rng = Rng::new(SEED ^ camera.eye.vertex().unwrap() as u64 ^ 0x9);
            let seen: BTreeSet<u32> = directions(&camera.frustum, 3_000, &mut rng).iter().filter_map(|d| if let Ray::Hit(f) = caster.cast(d) { Some(f) } else { None }).collect();
            let (sizes, visible) = check_cones(&mesh, &mut view, &camera, &seen, &what);
            println!("{what:>34}: {visible:>3} visible; candidates, silhouettes: frustum {:?}, cones {:?}", sizes[0], &sizes[1..]);
            for (t, s) in totals.iter_mut().zip(&sizes) {
                t[0] += s[0];
                t[1] += s[1];
            }
            visible_total += visible;
        }
        assert_eq!(mesh.digest(), digest, "{name}: cone floods do not change the mesh");
    }
    let names: Vec<String> = CONES.iter().map(|c| c.name()).collect();
    println!("{visible_total} visible facets; candidates and silhouettes: frustum {:?}; {names:?} {:?}", totals[0], &totals[1..]);
    assert!(totals[1..].iter().all(|t| t[0] <= totals[0][0] && t[0] >= visible_total));
}

// ---------------------------------------------------------------------------------------------------------------
// Free eyes (T1.32a; docs/mimari/gezer-kamera.md "3."; K57): an eye at a grid point that is not added to the mesh.

/// A camera at free eye p looking at the cube centre (along +x from the centre itself).
fn free_camera(p: Point) -> Camera {
    let c = S as f64 / 2.0;
    let look = [0, 1, 2].map(|k| c - p[k] as f64);
    let look = if look.iter().all(|&x| x.abs() < 1.0) { [1.0, 0.0, 0.0] } else { look };
    Camera { eye: Eye::Point(p), frustum: Frustum::from_view(look, up_for(look), PI / 2.0, 1.5).unwrap() }
}

/// A visible part named independently of the mesh: its facet, its owners with their sides, its rings' corner keys.
type PartKeys = (u32, Vec<(u32, bool)>, Vec<Vec<tetra::visibility::CornerKey>>);

fn part_keys(view: &PartView) -> Vec<PartKeys> {
    view.parts().iter().map(|p| (p.facet, p.owners.clone(), p.rings.iter().map(|r| r.iter().map(|c| c.key).collect()).collect())).collect()
}

/// The corners of two views whose keys are the same lie within 10^-6 S of each other.
fn same_corners(a: &PartView, b: &PartView, what: &str) {
    for (x, y) in a.parts().iter().zip(b.parts()) {
        for (rx, ry) in x.rings.iter().zip(&y.rings) {
            for (cx, cy) in rx.iter().zip(ry) {
                assert!((0..3).all(|k| (cx.position[k] - cy.position[k]).abs() <= 1e-6 * S as f64), "{what}: {cx:?} {cy:?}");
            }
        }
    }
}

/// Whether grid point p lies in the inside of an object: the owner set of a tet that holds it.
fn in_an_object(mesh: &Mesh, p: &Point) -> bool {
    let start = mesh.active_tets().next().unwrap();
    let at = tetra::walk::locate(mesh, tetra::predicates::deep::Pos::Grid(p), start, &mut Rng::new(SEED)).unwrap();
    !mesh.owner_sets[mesh.tet(at.tet).owner() as usize].is_empty()
}

/// Free eyes for the added vertex's oracle: n grid points drawn in the cube, n points strictly inside unmarked faces
/// of tets (weights 1/4, 1/4, 1/2 of their vertices) and n strictly inside edges of tets (their midpoints).
fn free_eyes(mesh: &Mesh, n: usize, rng: &mut Rng) -> Vec<(&'static str, Point)> {
    let mut out: Vec<(&str, Point)> = (0..n).map(|_| ("drawn", [0; 3].map(|_| rng.range(1, S - 1)))).collect();
    let tets: Vec<_> = mesh.active_tets().collect();
    let (mut faces, mut edges) = (0, 0);
    for _ in 0..1000 * n {
        if faces >= n && edges >= n {
            break;
        }
        let r = mesh.tet(tets[rng.below(tets.len() as u64) as usize]);
        let i = rng.below(4) as usize;
        let f = r.face(i);
        if f.iter().any(|&v| mesh.is_deep(v)) {
            continue;
        }
        let p = f.map(|v| *mesh.position(v));
        let face = [0, 1, 2].map(|k| p[0][k] + p[1][k] + 2 * p[2][k]);
        if faces < n && r.mark(i) < 0 && face.iter().all(|c| c % 4 == 0) {
            out.push(("face", face.map(|c| c / 4)));
            faces += 1;
            continue;
        }
        let edge = [0, 1, 2].map(|k| p[0][k] + p[1][k]);
        if edges < n && edge.iter().all(|c| c % 2 == 0) {
            out.push(("edge", edge.map(|c| c / 2)));
            edges += 1;
        }
    }
    out
}

#[test]
fn a_free_eye_on_a_vertex_is_that_vertex() {
    // A free eye at a vertex's grid point takes that vertex's view bit for bit: the flood, the wedges, the cells, the
    // traces and the parts; the flood names the vertex as its eye. The scenes of the cover's test (`part_scenes` and a
    // near pair with vertices below the grid); a vertex below the grid has no grid point.
    let (mut eyes, mut deep) = (0, 0);
    let mut scenes = part_scenes();
    scenes.push(("deep near pair", object_scene(ObjectKind::NearPair, 20, SEED)));
    for (name, objects) in scenes {
        let (objects, points) = with_points(objects);
        let (mesh, surfaces, placements) = scene(&objects, &points, SEED);
        let (mut at_vertex, mut free) = (PartView::new(SEED), PartView::new(SEED));
        for shot in shots(&mesh, &surfaces, &placements) {
            let what = format!("{name} / {} eye {}", shot.kind, shot.eye);
            if mesh.is_deep(shot.eye) {
                deep += 1;
                continue;
            }
            let camera = shot.camera();
            let point = Camera { eye: Eye::Point(*mesh.position(shot.eye)), frustum: camera.frustum };
            let stats = at_vertex.view(&mesh, &camera).unwrap();
            assert_eq!(free.view(&mesh, &point).unwrap(), stats, "{what}");
            assert_eq!(free.flood().eye(), &Eye::Vertex(shot.eye), "{what}");
            assert_eq!(free.flood().candidates(), at_vertex.flood().candidates(), "{what}");
            assert_eq!(free.flood().silhouettes(), at_vertex.flood().silhouettes(), "{what}");
            assert_eq!(free.parts(), at_vertex.parts(), "{what}");
            assert_eq!(free.traces(), at_vertex.traces(), "{what}");
            assert_eq!(format!("{:?}", free.cells()), format!("{:?}", at_vertex.cells()), "{what}");
            eyes += 1;
        }
    }
    println!("{eyes} free eyes on vertices, {deep} eyes below the grid left out");
    assert!(eyes >= 45);
}

#[test]
fn a_free_eye_outside_the_cube_is_refused() {
    let (objects, points) = camera_scene(ObjectKind::Box, 0);
    let (mesh, _, _) = scene(&objects, &points, SEED);
    let mut view = PartView::new(SEED);
    for p in [[-1, S / 2, S / 2], [S / 2, S + 1, S / 2], [S / 3, S / 2, -S]] {
        assert!(view.view(&mesh, &free_camera(p)).is_err_and(|e| e.rule == "kamera-gecersiz"), "{p:?}");
    }
    // The cube's boundary is in the closed cube: a point of a cube face is a free eye, a cube corner is its vertex.
    let stats = view.view(&mesh, &free_camera([S / 3, 0, S / 2 + 7])).unwrap();
    assert!(stats.visible_facets > 0 && stats.unresolved == 0, "{stats:?}");
    view.view(&mesh, &free_camera(*mesh.position(0))).unwrap();
    assert_eq!(view.flood().eye(), &Eye::Vertex(0));
}

#[test]
fn a_free_eye_sees_what_a_vertex_added_there_sees() {
    // The parts are geometric (`two_meshes_give_the_same_visible_parts`): a free eye sees what the vertex sees that a
    // copy of the mesh gets at its point. Points the insertion refuses (on a marked face or a protected segment) are
    // left to the ray oracle (`free_eyes_on_surfaces_agree_with_the_oracle`).
    let mut rng = Rng::new(SEED ^ 0xf4ee);
    let mut kinds: BTreeMap<String, u32> = BTreeMap::new();
    for (name, objects) in part_scenes() {
        let (objects, points) = with_points(objects);
        let (mesh, _, _) = scene(&objects, &points, SEED);
        let digest = mesh.digest();
        let (mut free, mut added) = (PartView::new(SEED), PartView::new(SEED));
        for (kind, p) in free_eyes(&mesh, 4, &mut rng) {
            let what = format!("{name} / {kind} eye {p:?}");
            let mut with = mesh.clone();
            let v = match Inserter::new(SEED).insert_point(&mut with, p, None, VertexKind::VolumeSteiner.flags(), -1, reason::SKELETON) {
                Ok((v, _)) => v,
                Err(e) if e.rule == "kisit-ustu" || e.rule == "ayni-konum" => continue,
                Err(e) => panic!("{what}: {e}"),
            };
            let camera = free_camera(p);
            let a = free.view(&mesh, &camera).unwrap_or_else(|e| panic!("{what}: {e}"));
            let b = added.view(&with, &Camera { eye: Eye::Vertex(v), frustum: camera.frustum }).unwrap();
            assert_eq!((a.conflicts, a.unresolved, b.conflicts, b.unresolved), (0, 0, 0, 0), "{what}");
            assert_eq!(free.flood().eye(), &Eye::Point(p), "{what}");
            assert_eq!(part_keys(&free), part_keys(&added), "{what}");
            same_corners(&free, &added, &what);
            let inside = if in_an_object(&mesh, &p) { ", inside" } else { "" };
            *kinds.entry(format!("{kind}{inside}")).or_default() += 1;
        }
        assert_eq!(mesh.digest(), digest, "{name}: views do not change the mesh");
    }
    println!("free eyes against added vertices: {kinds:?}");
    let total: u32 = kinds.values().sum();
    let has = |k: &str| kinds.keys().any(|x| x.contains(k));
    assert!(total >= 40 && has("face") && has("edge") && has("drawn") && has("inside"), "{kinds:?}");
}

#[test]
fn free_eyes_on_surfaces_agree_with_the_oracle() {
    // Free eyes the added vertex's oracle cannot take: strictly inside a marked face (it looks into both regions),
    // on a constraint segment, and inside objects. The ray oracle sees what the view sees, every cell's witness ray
    // agrees with its label, and the view is the same with its units done on two threads.
    let mut rng = Rng::new(SEED ^ 0x5eaf);
    let mut tally = PartTally::default();
    let mut kinds: BTreeMap<&str, u32> = BTreeMap::new();
    for (name, objects) in part_scenes() {
        let (objects, points) = with_points(objects);
        let (mesh, surfaces, placements) = scene(&objects, &points, SEED);
        let digest = mesh.digest();
        let mut eyes: Vec<(&str, Point)> = Vec::new();
        // Inside a marked face: a point of a facet triangle with weights 1/4, 1/4, 1/2.
        'facets: for f in mesh.facets.iter().filter(|f| f.marked) {
            for t in &f.triangles {
                if t.iter().any(|&v| mesh.is_deep(v)) {
                    continue;
                }
                let p = t.map(|v| *mesh.position(v));
                for (a, b, c) in [(0, 1, 2), (1, 2, 0), (2, 0, 1)] {
                    let q = [0, 1, 2].map(|k| p[a][k] + p[b][k] + 2 * p[c][k]);
                    if q.iter().all(|x| x % 4 == 0) {
                        eyes.push(("marked face", q.map(|x| x / 4)));
                        if eyes.len() >= 3 {
                            break 'facets;
                        }
                        continue 'facets;
                    }
                }
            }
        }
        // On a constraint segment: its midpoint.
        let mut on_segments = 0;
        for &(a, b) in mesh.segments.keys() {
            if on_segments == 3 || mesh.is_deep(a) || mesh.is_deep(b) {
                continue;
            }
            let q = [0, 1, 2].map(|k| mesh.position(a)[k] + mesh.position(b)[k]);
            if q.iter().all(|x| x % 2 == 0) {
                eyes.push(("segment", q.map(|x| x / 2)));
                on_segments += 1;
            }
        }
        // Inside an object: drawn grid points that an object holds.
        let mut inside = 0;
        for _ in 0..2000 {
            let q = [0; 3].map(|_| rng.range(1, S - 1));
            if inside < 3 && in_an_object(&mesh, &q) {
                eyes.push(("inside", q));
                inside += 1;
            }
        }
        let (mut view, mut spread) = (PartView::new(SEED), PartView::new(SEED));
        for (kind, p) in eyes {
            let camera = free_camera(p);
            let what = format!("{name} / {kind} eye {p:?}");
            let stats = check_parts(&mesh, &surfaces, &placements, &mut view, &camera, 4_000, &what, &mut tally);
            assert_eq!(spread.view_with(&mesh, &camera, ViewPhase::Rings, &mut TwoThreads).unwrap(), stats, "{what}");
            assert_eq!(spread.parts(), view.parts(), "{what}");
            assert_eq!(format!("{:?}", spread.cells()), format!("{:?}", view.cells()), "{what}");
            *kinds.entry(kind).or_default() += 1;
        }
        assert_eq!(mesh.digest(), digest, "{name}: views do not change the mesh");
    }
    println!("free eyes against the ray oracle: {kinds:?}; {} directions, {} cells witnessed", tally.counted, tally.witnessed);
    assert!(kinds.values().sum::<u32>() >= 20 && kinds.len() == 3, "{kinds:?}");
    assert_eq!(tally.no_witness, 0);
}

#[test]
fn a_free_eye_stops_before_a_surface() {
    // T1.32c (docs/mimari/gezer-kamera.md "5."): random steps of free eyes in the scenes of the cover's test. Where the
    // step ends the sight from where the eye was reaches; a step whose sight is clear ends at its target, a step that
    // meets a surface ends elsewhere, before it. From random grid points: half the steps 10^-3 to 10^-1 of the cube long
    // in a random direction, half towards an object's vertex, from half to one and a half times the way there.
    let mut rng = Rng::new(SEED ^ 0x57e9);
    let mut scenes = part_scenes();
    scenes.push(("deep near pair", object_scene(ObjectKind::NearPair, 20, SEED)));
    let (mut steps, mut cut, mut moved) = (0, 0, 0);
    for (name, objects) in scenes {
        let (objects, points) = with_points(objects);
        let (mesh, _, placements) = scene(&objects, &points, SEED);
        let targets: Vec<Point> = placements.iter().flat_map(|p| &p.vertices).filter(|&&v| !mesh.is_deep(v)).map(|&v| *mesh.position(v)).collect();
        let mut sight = Visibility::new(SEED);
        for i in 0..60 {
            let a: Point = [0; 3].map(|_| rng.range(S / 8, S - S / 8));
            let b: Point = if i % 2 == 0 {
                let length = S as f64 * 10f64.powf(-3.0 + 2.0 * rng.unit_f64());
                let d = [0; 3].map(|_| rng.unit_f64() - 0.5);
                let l = d.iter().map(|x| x * x).sum::<f64>().sqrt();
                [0, 1, 2].map(|k| a[k] + (length * d[k] / l) as i64)
            } else {
                let t = targets[rng.below(targets.len() as u64) as usize];
                let f = 0.5 + rng.unit_f64();
                [0, 1, 2].map(|k| (a[k] + (f * (t[k] - a[k]) as f64) as i64).clamp(0, S))
            };
            let what = format!("{name}: {a:?} -> {b:?}");
            let step = sight.step_eye(&mesh, a, b).unwrap_or_else(|e| panic!("{what}: {e}"));
            // The way it went: to where it stopped, then along the wall.
            let reaches = |sight: &mut Visibility, p: Point, q: Point| sight.sight(&mesh, Endpoint::Point(p), Endpoint::Point(q)).unwrap().blocker.is_none();
            assert!(reaches(&mut sight, a, step.stop) && reaches(&mut sight, step.stop, step.at), "{what}: the eye goes where the sight reaches: {step:?}");
            let clear = sight.sight(&mesh, Endpoint::Point(a), Endpoint::Point(b)).unwrap().blocker.is_none();
            assert_eq!((clear, step.stopped), (!step.stopped, !clear), "{what}: {step:?}");
            if clear {
                assert_eq!(step.at, b, "{what}");
            } else {
                assert_ne!(step.at, b, "{what}");
                cut += 1;
                moved += (step.at != a) as u32;
            }
            steps += 1;
        }
    }
    println!("{steps} steps of free eyes, {cut} met a surface, {moved} of those moved");
    assert!(cut >= 100 && moved >= 50, "{cut} {moved}");
}

#[test]
fn a_free_eye_slides_along_a_wall_and_sees_it() {
    // T1.32c: an eye beside the box's +x face walks into it at a slant: it stops EYE_GAP off the face and slides along
    // it by the rest of the step; from there it sees the face. Into the box's edge it stops outside, and a step out of
    // the wall's way is free.
    let (objects, points) = camera_scene(ObjectKind::Box, 0);
    let (mesh, _, placements) = scene(&objects, &points, SEED);
    let corners: Vec<Point> = placements[0].vertices.iter().map(|&v| *mesh.position(v)).collect();
    let (lo, hi) = ([0, 1, 2].map(|k| corners.iter().map(|p| p[k]).min().unwrap()), [0, 1, 2].map(|k| corners.iter().map(|p| p[k]).max().unwrap()));
    let mid = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2);
    let mut sight = Visibility::new(SEED);
    let a = [hi[0] + S / 100, mid[1], mid[2]];
    let b = [a[0] - S / 20, a[1] + S / 50, a[2]];
    let step = sight.step_eye(&mesh, a, b).unwrap();
    assert!(step.stopped, "{step:?}");
    assert!((step.at[0] - hi[0] - EYE_GAP).abs() <= 2, "EYE_GAP off the face: {step:?}, the face at x = {}", hi[0]);
    assert!((step.at[1] - b[1]).abs() <= 2 && step.at[2] == a[2], "slid along the face to the step's end: {step:?}");
    // From there, looking at the face, the box's +x face is seen.
    let mut view = PartView::new(SEED);
    let camera = Camera { eye: Eye::Point(step.at), frustum: Frustum::from_view([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], PI / 2.0, 1.0).unwrap() };
    view.view(&mesh, &camera).unwrap();
    let plus_x = |f: u32| mesh.facets[f as usize].triangles.iter().all(|t| t.iter().all(|&v| mesh.position(v)[0] == hi[0]));
    assert!(view.parts().iter().any(|p| plus_x(p.facet) && p.owners.iter().any(|&(o, _)| o == 0)), "the face it stopped before is seen");
    // Into the box's edge between its +x and +y faces: it stops outside the box.
    let e = [hi[0] + S / 200, hi[1] + S / 200, mid[2]];
    let edge = sight.step_eye(&mesh, e, [e[0] - S / 10, e[1] - S / 10, e[2]]).unwrap();
    assert!(edge.stopped && (edge.at[0] > hi[0] || edge.at[1] > hi[1]), "{edge:?}");
    // Away from the wall the way is free.
    let away = sight.step_eye(&mesh, step.at, [step.at[0] + S / 50, step.at[1], step.at[2]]).unwrap();
    let there = [step.at[0] + S / 50, step.at[1], step.at[2]];
    assert_eq!(away, EyeStep { at: there, stop: there, stopped: false });
}
