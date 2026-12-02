//! The move in place of a shell (T1.27 of this repository; docs/mimari/yerinde-tasima-tasarim.md). T1.27b1: a box sunk
//! in a floor (it has a gap) takes a small step on a copy of the world's mesh: a slide and a turn about the vertical,
//! as `measured_step`. Its shell keeps its structure, its vertices and Steiner points go to their affine places
//! (`inplace::shell_moves`) and the move passes (`inplace::move_in_place`): the mesh passes L2, every facet of the shell
//! in the mesh has the new shell's plane and area and its vertices the new shell's points; the journal takes the move
//! back bit for bit. A vertex sent through the box (to its mirror point across the box's centre) turns tets over: the
//! star refuses the move, which writes nothing. In the standard scene's small size (25 sunk boxes, y up, w = 0.1) every
//! box takes the same small step on its own copy of the mesh: the shells with Steiner points move too, with the same
//! checks.
//!
//! T1.27b2: the world moves its shells in place (`World::set_in_place`). The standard scene's small size with small
//! steps of several boxes (they move in place) and with boxes passing their neighbours (most do not), and the small
//! clutter's walk: after the load and every step the representations (the shells among them), the objects with a gap
//! and those out of the mesh are those of the world that never moves in place; the mesh passes L2; some shells moved.
//!
//! T1.27b3, a measurement (`--ignored --nocapture`, release, ~1 s): the standard scene's middle box takes the 40 steps
//! of `measured_step`; the quality q = 6 sqrt(2) V / l_max^3 of the tets of the mesh after the chain (the least, and how
//! many are below 0.02), with the move in place on and off (docs/mimari/yerinde-tasima.md "5.3", "2.5").

use tetra::audit;
use tetra::inplace::{move_in_place, same_structure, shell_moves};
use tetra::intersect::{enveloped, object_box};
use tetra::mesh::Mesh;
use tetra::scenes::{City, CityLayout, Clutter, ObjectKind, city_scene, clutter_scene, clutter_walk, object_scene};
use tetra::surface::{ObjectInput, Surface};
use tetra::world::{GapEnvelope, InPlaceCounts, Pose, World};

/// The axis-aligned box from `lo` to `hi`, with the triangles of `ObjectKind::Box` (outward).
fn cuboid(name: &str, lo: [f64; 3], hi: [f64; 3]) -> ObjectInput {
    let mut o = object_scene(ObjectKind::Box, 0, 0).remove(0);
    o.positions = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] })).collect();
    o.name = name.into();
    o
}

/// Twice the area of a triangle (exact; the largest coordinate of the cross product).
fn twice(p: [[i64; 3]; 3]) -> i128 {
    let [a, b, c] = p;
    let (u, w) = ([0, 1, 2].map(|k| (b[k] - a[k]) as i128), [0, 1, 2].map(|k| (c[k] - a[k]) as i128));
    [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]].iter().map(|x| x.abs()).max().unwrap()
}

/// A world with the floor and the sunk box, the box's pose after a step, and what the move needs.
fn world() -> World {
    let mut w = World::new(7);
    w.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    let objects = vec![cuboid("floor", [-3.0, -3.0, -1.0], [3.0, 3.0, 0.0]), cuboid("box", [-0.5, -0.5, -0.5], [0.5, 0.5, 1.0])];
    assert!(w.add_objects(objects).iter().all(|r| r.is_ok()));
    assert_eq!(w.gapped(), [1], "the box has a gap");
    w
}

/// The box's posed surface and shell at `pose`.
fn posed(w: &World, pose: Pose) -> (Surface, Surface) {
    let whole = (*w.posed_surfaces(&[(1, pose)]).unwrap()[1]).clone();
    let floor = w.prepared()[0].surface.clone().unwrap();
    let shell = enveloped(&whole, &[&*floor], &w.shell_envelope(1).unwrap()).surface;
    (whole, shell)
}

fn audited(mesh: &Mesh, what: &str) {
    let errors: Vec<String> = audit::errors(&audit::audit(mesh, 2)).iter().map(|v| v.text()).collect();
    assert!(errors.is_empty(), "{what}: {errors:#?}");
}

#[test]
fn a_small_step_moves_the_shell_in_place() {
    let w = world();
    let (old_whole, old) = (w.prepared()[1].surface.clone().unwrap(), w.representation(1).clone());
    let p = w.placements()[1].clone();
    let turn = 0.005f64;
    let pose = Pose { q: [0.0, 0.0, (turn / 2.0).sin(), (turn / 2.0).cos()], t: [0.02, 0.0, 0.0] };
    let (new_whole, new) = posed(&w, pose);
    assert!(same_structure(&old_whole, &new_whole), "a turn about the vertical keeps the box's structure");
    assert!(same_structure(&old, &new), "and its shell's");
    let moved = shell_moves(w.mesh(), &p, &old_whole, &new_whole, &old, &new).expect("every point of the shell has an image on the grid");
    assert!(moved.vertices.len() >= p.vertices.len(), "the shell's vertices move, and its Steiner points");
    let mut mesh = w.mesh().clone();
    mesh.journal_begin();
    move_in_place(&mut mesh, 1, &moved).expect("a small step keeps the star positive");
    audited(&mesh, "after the move");
    for (k, &v) in p.vertices.iter().enumerate() {
        assert_eq!(*mesh.position(v), new.vertices[k], "vertex {k} is the new shell's");
    }
    for (g, &f) in p.facets.iter().enumerate() {
        let facet = &mesh.facets[f as usize];
        assert_eq!((facet.normal, facet.offset), (new.facets[g].normal, new.facets[g].offset), "facet {g} has the new plane");
        let area: i128 = facet.triangles.iter().map(|t| twice(t.map(|v| *mesh.position(v)))).sum();
        let shell: i128 = new.facets[g].triangles.iter().map(|&t| twice(new.triangles[t as usize].map(|v| new.vertices[v as usize]))).sum();
        assert_eq!(area, shell, "facet {g} covers the new shell's facet");
    }
    eprintln!("moved {} vertices ({} of the shell), {} facets", moved.vertices.len(), p.vertices.len(), moved.planes.len());
    mesh.journal_undo();
    assert!(mesh == *w.mesh(), "the journal takes the move back bit for bit");
}

#[test]
fn a_vertex_through_the_box_is_refused_by_the_star() {
    let w = world();
    let (old_whole, old) = (w.prepared()[1].surface.clone().unwrap(), w.representation(1).clone());
    let p = w.placements()[1].clone();
    let (new_whole, new) = posed(&w, Pose { q: Pose::REST.q, t: [0.02, 0.0, 0.0] });
    let mut moved = shell_moves(w.mesh(), &p, &old_whole, &new_whole, &old, &new).expect("a slide moves the shell");
    // The box's centre, and the first moved vertex sent to its mirror point across it.
    let (lo, hi) = (0..3).fold(([i64::MAX; 3], [i64::MIN; 3]), |(lo, hi), k| {
        let c = |f: fn(i64, i64) -> i64, init: i64| old_whole.vertices.iter().map(|q| q[k]).fold(init, f);
        let (mut lo, mut hi) = (lo, hi);
        lo[k] = c(i64::min, i64::MAX);
        hi[k] = c(i64::max, i64::MIN);
        (lo, hi)
    });
    let q = moved.vertices[0].1;
    moved.vertices[0].1 = [0, 1, 2].map(|k| lo[k] + hi[k] - q[k]);
    let mut mesh = w.mesh().clone();
    let digest = mesh.digest();
    let e = move_in_place(&mut mesh, 1, &moved).expect_err("a vertex through the box turns tets over");
    assert_eq!(e.rule, "yerinde-yildiz");
    assert_eq!(mesh.digest(), digest, "a refused move writes nothing");
}

/// The checks of a shell moved in place in `mesh`: L2, the new shell's points and planes and areas.
fn check_moved(what: &str, mesh: &Mesh, p: &tetra::recover::Placement, new: &Surface) {
    audited(mesh, what);
    for (k, &v) in p.vertices.iter().enumerate() {
        assert_eq!(*mesh.position(v), new.vertices[k], "{what}: vertex {k}");
    }
    for (g, &f) in p.facets.iter().enumerate() {
        let facet = &mesh.facets[f as usize];
        assert_eq!((facet.normal, facet.offset), (new.facets[g].normal, new.facets[g].offset), "{what}: facet {g}'s plane");
        let area: i128 = facet.triangles.iter().map(|t| twice(t.map(|v| *mesh.position(v)))).sum();
        let shell: i128 = new.facets[g].triangles.iter().map(|&t| twice(new.triangles[t as usize].map(|v| new.vertices[v as usize]))).sum();
        assert_eq!(area, shell, "{what}: facet {g}'s area");
    }
}

#[test]
fn the_boxes_of_the_standard_scene_move_in_place() {
    let mut objects = city_scene(&City::boxes(CityLayout::Sunk, 25, 1));
    for p in objects.iter_mut().flat_map(|o| &mut o.positions) {
        *p = [p[0], p[2], -p[1]];
    }
    let mut w = World::new(1);
    w.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    assert!(w.add_objects(objects).iter().all(|r| r.is_ok()));
    let held = w.gapped();
    // A slide along x and a turn about the vertical (y), as `measured_step`'s.
    let turn = 0.005f64;
    let pose = Pose { q: [0.0, (turn / 2.0).sin(), 0.0, (turn / 2.0).cos()], t: [0.02, 0.0, 0.0] };
    let (mut moved_boxes, mut with_steiner) = (0, 0);
    for &x in &held {
        let whole = |o: u32| w.prepared()[o as usize].surface.clone().unwrap();
        let new_whole = (*w.posed_surfaces(&[(x, pose)]).unwrap()[x as usize]).clone();
        // The walls of the shell: the objects whose boxes meet the box's, in the mesh (no gap) or with a gap before it.
        let bx = object_box(&new_whole).unwrap();
        let walls: Vec<std::sync::Arc<Surface>> = (0..w.prepared().len() as u32)
            .filter(|&o| o != x && (!held.contains(&o) || o < x))
            .filter(|&o| object_box(&whole(o)).is_some_and(|b| b.meets(&bx)))
            .map(whole)
            .collect();
        let walls: Vec<&Surface> = walls.iter().map(|s| &**s).collect();
        let new = enveloped(&new_whole, &walls, &w.shell_envelope(x).unwrap()).surface;
        let p = w.placements()[x as usize].clone();
        let Some(moved) = shell_moves(w.mesh(), &p, &whole(x), &new_whole, w.representation(x), &new) else { continue };
        let mut mesh = w.mesh().clone();
        if move_in_place(&mut mesh, x, &moved).is_err() {
            continue;
        }
        check_moved(&format!("box {x}"), &mesh, &p, &new);
        moved_boxes += 1;
        with_steiner += (moved.vertices.len() > p.vertices.len()) as u32;
    }
    eprintln!("the standard scene's small size: {moved_boxes} of {} boxes moved in place, {with_steiner} with Steiner points", held.len());
    assert!(moved_boxes * 2 > held.len() as u32, "most boxes move in place");
    assert!(with_steiner > 0, "some shells have Steiner points that move");
}

/// What a world shows after a change: every representation (a shell for an object with a gap), the objects with a gap,
/// those out of the mesh and those with facets in the mesh.
type Shown = (Vec<Surface>, Vec<u32>, Vec<(u32, String)>, Vec<u32>);

fn shown(w: &World) -> Shown {
    let representations = (0..w.prepared().len() as u32).map(|o| w.representation(o).clone()).collect();
    let out = w.unmeshed().iter().map(|u| (u.object, format!("{}: {}", u.error.rule, u.error.message))).collect();
    // The objects with facets in the mesh: a shell is in it, not only in the world's records.
    let mut owners: Vec<u32> = w.mesh().facets.iter().filter(|f| !f.is_free()).flat_map(|f| f.owners.iter().map(|o| o.0)).collect();
    owners.sort_unstable();
    owners.dedup();
    (representations, w.gapped(), out, owners)
}

/// Objects loaded with the envelope at w = 0.1 (the standard scene's mode), the move in place on or off, then stepped:
/// what the world shows after the load and each step, and its counts. With the move on the mesh passes L2 every step.
fn stepped(objects: &[ObjectInput], steps: &[Vec<(u32, Pose)>], in_place: bool) -> (Vec<Shown>, InPlaceCounts) {
    let mut w = World::new(1);
    w.set_in_place(in_place);
    w.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    assert!(w.add_objects(objects.to_vec()).iter().all(|r| r.is_ok()));
    let mut seen = vec![shown(&w)];
    for (k, poses) in steps.iter().enumerate() {
        w.set_poses(poses).unwrap_or_else(|e| panic!("step {k}: {e}"));
        seen.push(shown(&w));
        if in_place {
            audited(w.mesh(), &format!("step {k}"));
        }
    }
    (seen, w.in_place_counts())
}

/// The small clutter of tests/clutter.rs.
const SMALL: Clutter = Clutter { bodies: 24, large: 2, neighbours: 1.5, seed: 5 };

/// A scene of the test: its name, its objects and its steps.
type Scene = (&'static str, Vec<ObjectInput>, Vec<Vec<(u32, Pose)>>);

#[test]
fn the_world_moves_shells_in_place_as_it_would_place_them() {
    let mut city = city_scene(&City::boxes(CityLayout::Sunk, 25, 1));
    for p in city.iter_mut().flat_map(|o| &mut o.positions) {
        *p = [p[0], p[2], -p[1]];
    }
    // Small steps of every fifth box, `measured_step`'s slide and turn growing with the step; and boxes passing on
    // along x into their neighbours.
    let small = |k: u32| {
        let turn = 0.005 * k as f64;
        (5..city.len() as u32).step_by(5).map(|o| (o, Pose { q: [0.0, (turn / 2.0).sin(), 0.0, (turn / 2.0).cos()], t: [0.02 * k as f64, 0.0, 0.0] })).collect::<Vec<_>>()
    };
    let passing = |k: u32| (1..city.len() as u32).filter(|o| o % 4 == 0).map(|o| (o, Pose { q: [0.0, 0.004 * k as f64, 0.0, 1.0], t: [1.25 * k as f64, 0.0, 0.0] })).collect::<Vec<_>>();
    let scenes: [Scene; 3] = [
        ("small steps", city.clone(), (1..=8).map(small).collect()),
        ("passing boxes", city.clone(), (1..=6).map(passing).collect()),
        ("the small clutter", clutter_scene(&SMALL), clutter_walk(&SMALL, 8, 4)),
    ];
    for (name, objects, steps) in &scenes {
        let (whole, none) = stepped(objects, steps, false);
        assert_eq!(none, InPlaceCounts::default(), "{name}: nothing is tried with the move off");
        let (moved, counts) = stepped(objects, steps, true);
        for (k, (a, b)) in moved.iter().zip(&whole).enumerate() {
            assert!(a == b, "{name}: after step {k} the world moving in place shows what the other shows");
        }
        eprintln!("{name}: {counts:?}");
        if *name == "small steps" {
            assert!(counts.moved > 0, "{name}: some shells moved in place: {counts:?}");
        }
    }
}

/// The least quality of the tets of a mesh and how many are below 0.02: q = 6 sqrt(2) V / l_max^3 (1 for the regular
/// tet), in f64, a measure only.
fn quality(mesh: &Mesh) -> (f64, usize, usize) {
    let (mut least, mut low, mut all) = (f64::INFINITY, 0, 0);
    for t in mesh.tets.iter().filter(|t| t.is_active()) {
        let p = t.vertices().map(|v| mesh.near(v).map(|c| c as f64));
        let d = |a: [f64; 3], b: [f64; 3]| [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let (u, v, w) = (d(p[0], p[1]), d(p[0], p[2]), d(p[0], p[3]));
        let volume = (u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0]) + u[2] * (v[0] * w[1] - v[1] * w[0])).abs() / 6.0;
        let mut longest: f64 = 0.0;
        for i in 0..4 {
            for j in i + 1..4 {
                let e = d(p[i], p[j]);
                longest = longest.max((e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt());
            }
        }
        let q = 6.0 * 2f64.sqrt() * volume / longest.powi(3);
        least = least.min(q);
        low += (q < 0.02) as usize;
        all += 1;
    }
    (least, low, all)
}

#[test]
#[ignore]
fn the_quality_after_a_chain_of_moves_in_place() {
    let city = City::boxes(CityLayout::Sunk, 200, 1);
    let mut objects = city_scene(&city);
    for p in objects.iter_mut().flat_map(|o| &mut o.positions) {
        *p = [p[0], p[2], -p[1]];
    }
    let suffix = format!("-{}", city.middle());
    let middle = (0..objects.len()).rev().find(|&o| objects[o].name.starts_with("box-") && objects[o].name.ends_with(&suffix)).expect("a middle box") as u32;
    for on in [false, true] {
        let mut w = World::new(city.seed);
        w.set_in_place(on);
        w.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
        assert!(w.add_objects(objects.clone()).iter().all(|r| r.is_ok()));
        for k in 1..=40u32 {
            w.set_poses(&[(middle, Pose { q: [0.0, k as f64 / 400.0, 0.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] })]).unwrap();
        }
        audited(w.mesh(), "after the chain");
        let (least, low, all) = quality(w.mesh());
        eprintln!("the move in place {}: {:?}; {all} tets, q < 0.02: {low}, least q {least:.2e}", if on { "on" } else { "off" }, w.in_place_counts());
    }
}
