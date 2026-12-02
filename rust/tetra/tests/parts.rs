//! The shell's update by facet (T1.26b of this repository; docs/mimari/yerinde-tasima.md "3."). T1.26b2b: on a copy of
//! a world's mesh a box's shell is placed again with only the facets of the parts that changed (`unplace_facets`,
//! `place_open_part`): one of the two walls that cut it leaves (it went through the middle of a face or across an
//! edge), or it slides along the face, so that the new cut has corners of its own. The
//! mesh passes L2, the placement names the new shell (its vertices, their records, its facets with their triangles'
//! area), the facets that did not change keep their records, and nothing of the shell before is left; the same new
//! shell placed whole on another copy has the same facets.
//!
//! T1.26b2c: the world places the shells beside its steps by their parts (`World::set_shell_parts`). The standard
//! scene's small size (25 sunk boxes, w = 0.1) with boxes passing their neighbours and the small clutter walking: after
//! the load and every step the representations (the shells among them), the objects with a gap and those out of the
//! mesh are those of the world that places every shell whole; the mesh passes L2; some shells were placed by their
//! parts (the test does not pass empty).
//!
//! T1.26b2e: a floating box (no gap) enters a face of a box sunk in a floor (it has a gap) and slides along it; its
//! component is forced to fail the first rung at every step (`World::fail_next_step`) in both worlds. The sunk box's
//! shell, partly in the mesh, leaves whole and the rung is tried again (it fails again, as forced, and the extended
//! rung places the box). The same oracle; the sunk box's shell fell back to a whole placement at every step.

use std::collections::BTreeSet;

use tetra::audit;
use tetra::intersect::{enveloped, shell_parts};
use tetra::mesh::{Mesh, MeshRead, MeshWrite, VertexId, VertexKind};
use tetra::ops::{Inserter, Remover};
use tetra::recover::{Kept, Lifter, Placement, place_open, place_open_part};
use tetra::scenes::{City, CityLayout, Clutter, ObjectKind, city_scene, clutter_scene, clutter_walk, object_scene};
use tetra::surface::{ObjectInput, Surface};
use tetra::unplace::{unplace, unplace_facets};
use tetra::world::{GapEnvelope, Pose, ShellPartCounts, World};

/// The axis-aligned box from `lo` to `hi`, with the triangles of `ObjectKind::Box` (outward).
fn cuboid(name: &str, lo: [f64; 3], hi: [f64; 3]) -> ObjectInput {
    let mut o = object_scene(ObjectKind::Box, 0, 0).remove(0);
    // The unit box's corner k has the signs of bits (x, y, z) of k.
    o.positions = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] })).collect();
    o.name = name.into();
    o
}

/// Twice the area of a facet of the mesh, summed over its triangles (exact).
fn area2(mesh: &Mesh, f: u32) -> i128 {
    mesh.facets[f as usize]
        .triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|v| *mesh.point(v));
            let (u, w) = ([0, 1, 2].map(|k| (b[k] - a[k]) as i128), [0, 1, 2].map(|k| (c[k] - a[k]) as i128));
            let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
            n.iter().map(|x| x.abs()).max().unwrap()
        })
        .sum()
}

/// Twice the area of a facet of a surface, as `area2` takes it.
fn surface_area2(s: &Surface, f: usize) -> i128 {
    s.facets[f]
        .triangles
        .iter()
        .map(|&t| {
            let [a, b, c] = s.triangles[t as usize].map(|v| s.vertices[v as usize]);
            let (u, w) = ([0, 1, 2].map(|k| (b[k] - a[k]) as i128), [0, 1, 2].map(|k| (c[k] - a[k]) as i128));
            let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
            n.iter().map(|x| x.abs()).max().unwrap()
        })
        .sum()
}

/// Surface `s` moved by `d` grid units (multiples of 2^16 keep the posed vertices' lattice): its points and the offsets
/// of its facets' planes.
fn shifted(s: &Surface, d: [i64; 3]) -> Surface {
    let mut out = s.clone();
    for p in &mut out.vertices {
        for k in 0..3 {
            p[k] += d[k];
        }
    }
    for f in &mut out.facets {
        f.offset += (0..3).map(|k| f.normal[k] * d[k] as i128).sum::<i128>();
    }
    out
}

/// The checks of a placement of shell `shell` of object x in `mesh`.
fn check_placed(what: &str, mesh: &Mesh, x: u32, shell: &Surface, p: &Placement) {
    let errors: Vec<String> = audit::errors(&audit::audit(mesh, 2)).iter().map(|v| v.text()).collect();
    assert!(errors.is_empty(), "{what}: {errors:#?}");
    assert_eq!(p.vertices.len(), shell.vertices.len(), "{what}");
    for (k, &v) in p.vertices.iter().enumerate() {
        assert_eq!(*mesh.point(v), shell.vertices[k], "{what}: vertex {k}");
        let r = mesh.vertex(v);
        assert_eq!((r.kind(), r.source(), r.source_index()), (VertexKind::Input as i32, x as i32, k as i32), "{what}: the record of vertex {k}");
    }
    assert_eq!(p.facets.len(), shell.facets.len(), "{what}");
    for (f, &id) in p.facets.iter().enumerate() {
        let facet = &mesh.facets[id as usize];
        assert!(!facet.is_free() && facet.owns(x), "{what}: facet {f}");
        assert_eq!(area2(mesh, id), surface_area2(shell, f), "{what}: the area of facet {f}");
    }
    // Nothing else of the object: its input vertices are the placement's, its facets too.
    let own: BTreeSet<VertexId> = (0..mesh.vertices.len() as u32).filter(|&v| {
        let r = mesh.vertex(v);
        !r.is_free() && r.kind() == VertexKind::Input as i32 && r.source() == x as i32
    }).collect();
    assert_eq!(own, p.vertices.iter().copied().collect(), "{what}: the object's vertices");
    let facets: BTreeSet<u32> = (0..mesh.facets.len() as u32).filter(|&f| !mesh.facets[f as usize].is_free() && mesh.facets[f as usize].owns(x)).collect();
    assert_eq!(facets, p.facets.iter().copied().collect(), "{what}: the object's facets");
}

#[test]
fn a_shell_is_placed_again_by_its_parts() {
    // The box x is cut by two walls before it in the order, each through a face of it (or the second across an edge);
    // the second wall leaves (in the copies of the mesh), and the shell against the first alone is placed by its parts.
    let x_box = cuboid("x", [-1.0; 3], [1.0; 3]);
    let first = cuboid("first", [0.7, -0.3, -0.3], [1.3, 0.3, 0.3]);
    for (name, second, parts, slide) in [
        ("through a face", cuboid("second", [-1.3, -0.3, -0.3], [-0.7, 0.3, 0.3]), 1, None),
        ("across an edge", cuboid("second", [-1.3, 0.7, -0.3], [-0.7, 1.3, 0.3]), 2, None),
        ("sliding along a face", cuboid("second", [-1.3, -0.3, -0.3], [-0.7, 0.3, 0.3]), 1, Some(0.25)),
    ] {
        let mut w = World::new(7);
        w.set_gap_mode(Some(2), Some(GapEnvelope::new(0.1))).unwrap();
        for r in w.add_objects(vec![first.clone(), second, x_box.clone()]) {
            r.unwrap();
        }
        assert_eq!(w.gapped(), [2], "{name}: the box has a gap");
        let whole = |o: usize| w.prepared()[o].surface.clone().expect("a surface");
        let old = w.representation(2).clone();
        // The walls of the new shell: the first, and the second slid along y (or none).
        let slid = slide.map(|by: f64| {
            let d = ((by * w.map().expect("a mapping").scale) as i64) >> 16 << 16;
            shifted(&whole(1), [0, d, 0])
        });
        let wall = whole(0);
        let walls: Vec<&Surface> = [&*wall].into_iter().chain(slid.as_ref()).collect();
        let new = enveloped(&whole(2), &walls, &w.shell_envelope(2).expect("the envelope")).surface;
        let diff = shell_parts(&whole(2), &old, &new);
        assert!(!diff.all_kept() && !diff.none_kept(), "{name}: {diff:?}");
        let changed: BTreeSet<u32> = diff.gone.iter().map(|&f| old.facets[f as usize].triangles[0]).map(|t| old.input_triangle[t as usize]).collect();
        assert!(changed.len() >= parts, "{name}: the triangles of the parts that changed {changed:?}");
        // The second wall out of the copy.
        let mut base = w.mesh().clone();
        let p1 = w.placements()[1].clone();
        unplace(&mut base, &mut Remover::new(w.seed()), &[(1, &p1.facets, &p1.vertices)], &|_| false).unwrap();
        let p = w.placements()[2].clone();

        // By its parts.
        let mut mesh = base.clone();
        let gone: Vec<u32> = diff.gone.iter().map(|&f| p.facets[f as usize]).collect();
        let stay: Vec<u32> = diff.stay.iter().map(|&f| p.facets[f as usize]).collect();
        unplace_facets(&mut mesh, &mut Remover::new(w.seed()), 2, &gone, &stay, &|_| false).unwrap();
        assert!(mesh.is_open(2), "{name}: the object stays open");
        let vertices: Vec<Option<VertexId>> = diff.vertices.iter().map(|v| v.map(|v| p.vertices[v as usize])).collect();
        let facets: Vec<Option<u32>> = diff.kept.iter().map(|f| f.map(|f| p.facets[f as usize])).collect();
        let mut ins = Inserter::new(w.seed());
        let mut lifter = Lifter::new(w.seed());
        mesh.journal_begin();
        let parted = place_open_part(&mut mesh, &mut ins, 2, &new, &Kept { vertices: &vertices, facets: &facets }, &mut lifter, &mut None)
            .unwrap_or_else(|e| panic!("{name}: by its parts: {e}"));
        mesh.journal_end();
        check_placed(&format!("{name}, by its parts"), &mesh, 2, &new, &parted);
        let renamed = diff.vertices.iter().enumerate().filter(|&(k, v)| v.is_some_and(|v| v as usize != k)).count();
        if slide.is_some() {
            assert!(parted.stats.vertices > 0, "{name}: the new cut has corners of its own");
        }
        eprintln!("{name}: old facets {} gone {} stay {}; new facets {} kept {}; vertices kept {} renamed {renamed}; seams shared {}, placed vertices {}", old.facets.len(), diff.gone.len(), diff.stay.len(), new.facets.len(), diff.kept.iter().filter(|k| k.is_some()).count(), diff.vertices.iter().filter(|v| v.is_some()).count(), parted.stats.shared_segments, parted.stats.vertices);
        for (f, kept) in facets.iter().enumerate() {
            if let Some(id) = kept {
                assert_eq!(parted.facets[f], *id, "{name}: kept facet {f} keeps its record");
            }
        }

        // Whole, as the world places it today.
        let mut whole_mesh = base.clone();
        unplace(&mut whole_mesh, &mut Remover::new(w.seed()), &[(2, &p.facets, &p.vertices)], &|_| false).unwrap();
        whole_mesh.set_open(2, false);
        let mut ins = Inserter::new(w.seed());
        let mut lifter = Lifter::new(w.seed());
        whole_mesh.journal_begin();
        whole_mesh.set_open(2, true);
        let placed = place_open(&mut whole_mesh, &mut ins, 2, &new, &mut lifter, &mut None).unwrap_or_else(|e| panic!("{name}: whole: {e}"));
        whole_mesh.journal_end();
        check_placed(&format!("{name}, whole"), &whole_mesh, 2, &new, &placed);
    }
}

/// What a world shows after a change: the representation of every object (an object with a gap: its shell), the
/// objects with a gap, those out of the mesh and those with facets in the mesh.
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

/// Objects loaded with the envelope at w = 0.1 (the standard scene's mode) by their parts or whole, then stepped: what
/// the world shows after the load and each step, and its counts of the shells placed by their parts. With `audit` the
/// mesh passes L2 after every step. With `force` that object fails its component's first rung at every step.
fn stepped(objects: &[ObjectInput], steps: &[Vec<(u32, Pose)>], parts: bool, audit: bool, force: Option<u32>) -> (Vec<Shown>, ShellPartCounts) {
    let mut w = World::new(1);
    w.set_shell_parts(parts);
    w.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    assert!(w.add_objects(objects.to_vec()).iter().all(|r| r.is_ok()));
    let mut seen = vec![shown(&w)];
    for (k, poses) in steps.iter().enumerate() {
        if let Some(o) = force {
            w.fail_next_step(o, true, false);
        }
        w.set_poses(poses).unwrap_or_else(|e| panic!("step {k}: {e}"));
        seen.push(shown(&w));
        if audit {
            let errors: Vec<String> = audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect();
            assert!(errors.is_empty(), "step {k}: {errors:#?}");
        }
    }
    (seen, w.shell_part_counts())
}

/// A scene of the test: its name, its objects and its steps.
type Scene = (&'static str, Vec<ObjectInput>, Vec<Vec<(u32, Pose)>>);

/// The small clutter of tests/clutter.rs.
const SMALL: Clutter = Clutter { bodies: 24, large: 2, neighbours: 1.5, seed: 5 };

#[test]
fn the_shells_beside_a_step_by_their_parts_are_those_placed_whole() {
    let city = {
        let mut objects = city_scene(&City::boxes(CityLayout::Sunk, 25, 1));
        for p in objects.iter_mut().flat_map(|o| &mut o.positions) {
            *p = [p[0], p[2], -p[1]];
        }
        objects
    };
    // Every fourth box slides on along x into its neighbours (the parcels are 10 apart, the boxes 1 to 7), turning a little.
    let passing = |k: u32| (1..city.len() as u32).filter(|o| o % 4 == 0).map(|o| (o, Pose { q: [0.0, 0.004 * k as f64, 0.0, 1.0], t: [1.25 * k as f64, 0.0, 0.0] })).collect::<Vec<_>>();
    let scenes: [Scene; 2] = [("the standard scene's small size", city.clone(), (1..=6).map(passing).collect()), ("the small clutter", clutter_scene(&SMALL), clutter_walk(&SMALL, 8, 4))];
    for (name, objects, steps) in &scenes {
        let (whole, none) = stepped(objects, steps, false, false, None);
        assert_eq!(none, ShellPartCounts::default(), "{name}: no shell by its parts when they are off");
        let (parted, counts) = stepped(objects, steps, true, true, None);
        for (k, (a, b)) in parted.iter().zip(&whole).enumerate() {
            assert!(a == b, "{name}: after step {k} the world by parts shows what the whole one shows");
        }
        eprintln!("{name}: {counts:?}");
        assert!(counts.placed > 0, "{name}: some shells were placed by their parts: {counts:?}");
        assert_eq!(counts.lifted, counts.placed + counts.whole, "{name}: every shell partly out is placed again");
    }
}

#[test]
fn a_failed_first_rung_takes_the_shells_partly_in_the_mesh_out() {
    // The floor (0); the floating box (1), before the sunk one in the order: it has no gap and is placed by the local
    // update; the sunk box (2) crosses the floor and the floating box, its shell keeps clear of both.
    let objects = vec![
        cuboid("floor", [-3.0, -3.0, -1.0], [3.0, 3.0, 0.0]),
        cuboid("floating", [0.4, -0.2, 0.3], [1.0, 0.2, 0.6]),
        cuboid("sunk", [-0.5, -0.5, -0.5], [0.5, 0.5, 1.0]),
    ];
    let steps: Vec<Vec<(u32, Pose)>> = (1..=4).map(|k| vec![(1, Pose { q: Pose::REST.q, t: [0.0, 0.05 * k as f64, 0.0] })]).collect();
    let (whole, _) = stepped(&objects, &steps, false, false, Some(1));
    let (parted, counts) = stepped(&objects, &steps, true, true, Some(1));
    assert_eq!(parted[0].1, [2], "the sunk box has a gap");
    for (k, (a, b)) in parted.iter().zip(&whole).enumerate() {
        assert!(a == b, "after step {k} the world by parts shows what the whole one shows");
    }
    eprintln!("the floating box, forced: {counts:?}");
    assert_eq!(counts, ShellPartCounts { lifted: 4, placed: 0, whole: 4 }, "the sunk box's shell left whole at every step");
}
