//! Flips and edge removal on random Delaunay meshes (T1.5; docs/test-ve-dogrulama.md "Çevirmeler").

use std::collections::BTreeMap;

use tetra::audit::audit_global;
use tetra::inspect::edge_degrees;
use tetra::mesh::{Mesh, OpKind, TetId, VertexId};
use tetra::ops::{Inserter, brio_order, flip23, flip32, remove_edge};
use tetra::rng::Rng;
use tetra::scenes::{SceneKind, random_flips, scene_points};

fn random_mesh(n: u32, seed: u64) -> Mesh {
    let points = brio_order(&scene_points(SceneKind::Random, n, 0, seed).unwrap(), seed);
    let mut mesh = Mesh::new_cube(seed);
    mesh.check_level = 1;
    Inserter::new(seed).insert_points(&mut mesh, &points, 0).unwrap();
    mesh
}

/// The tets as sorted vertex quadruples: the mesh's shape without slot ids, generations and counters.
fn tet_set(mesh: &Mesh) -> Vec<[VertexId; 4]> {
    let mut set: Vec<[VertexId; 4]> = mesh
        .active_tets()
        .map(|t| {
            let mut v = mesh.tet(t).vertices();
            v.sort_unstable();
            v
        })
        .collect();
    set.sort_unstable();
    set
}

fn only_delaunay_warnings(mesh: &Mesh, what: &str) {
    let rules: Vec<&str> = audit_global(mesh).iter().map(|v| v.rule).filter(|&r| r != "kisitli-delaunay").collect();
    assert!(rules.is_empty(), "{what}: {rules:?}");
}

fn tet_with(mesh: &Mesh, a: VertexId, b: VertexId) -> Option<TetId> {
    mesh.active_tets().find(|&t| mesh.tet(t).index_of(a).is_some() && mesh.tet(t).index_of(b).is_some())
}

#[test]
fn ten_thousand_random_flips_keep_the_mesh_valid() {
    let mut mesh = random_mesh(1_000, 21);
    let first_flip = mesh.log.len();
    let done = random_flips(&mut mesh, &mut Rng::new(5), 10_000).unwrap();
    assert_eq!(done, 10_000);
    only_delaunay_warnings(&mesh, "after 10^4 flips");
    let mut kinds: BTreeMap<&str, u32> = BTreeMap::new();
    for line in &mesh.log[first_flip..] {
        *kinds.entry(line.kind.name()).or_default() += 1;
    }
    println!("10^4 random flips on 1,000 points: {kinds:?}");
    assert!(kinds.len() >= 4, "2-3, 3-2, 4-4 and larger removals all occur: {kinds:?}");
}

/// Removes interior edges with rings of 3..=10 tets, checks the result, then rebuilds the edge with one 2-3 flip and
/// 3-2 flips over the triangulation's diagonals and compares the tets with the original.
#[test]
fn edge_removal_for_rings_of_three_to_ten_and_its_inverse() {
    let mesh0 = random_mesh(1_500, 22);
    let degrees = edge_degrees(&mesh0);
    let mut tested: BTreeMap<u32, u32> = BTreeMap::new();
    let mut rejected: BTreeMap<u32, u32> = BTreeMap::new();
    // A rejected removal leaves the mesh untouched, so the copy is renewed only after a successful one.
    let original = tet_set(&mesh0);
    let mut mesh = mesh0.clone();
    for (&(a, b), &n) in &degrees {
        if !(3..=10).contains(&n) || a < 8 || tested.get(&n).copied().unwrap_or(0) >= 4 {
            continue;
        }
        if mesh.op_seq != mesh0.op_seq {
            mesh = mesh0.clone();
        }
        let t = tet_with(&mesh, a, b).unwrap();
        let summary = match remove_edge(&mut mesh, t, a, b) {
            Ok(s) => s,
            Err(e) if e.rule == "cevirme-gecersiz" => {
                *rejected.entry(n).or_default() += 1;
                continue;
            }
            Err(e) => panic!("ring {n}: {e}"),
        };
        assert_eq!(summary.created.len() as u32, 2 * n - 4, "ring {n}");
        let expected_kind = match n {
            3 => OpKind::Flip32,
            4 => OpKind::Flip44,
            _ => OpKind::EdgeRemoval,
        };
        assert_eq!(mesh.log.last().unwrap().kind, expected_kind);
        assert!(tet_with(&mesh, a, b).is_none(), "the edge is gone");
        only_delaunay_warnings(&mesh, &format!("ring {n} removed"));

        // Inverse: the faces opposite a in the new tets are the triangles of the polygon triangulation.
        let triangles: Vec<[VertexId; 3]> = summary
            .created
            .iter()
            .filter_map(|&c| {
                mesh.tet(c).index_of(a).map(|i| {
                    let mut f = mesh.tet(c).face(i);
                    f.sort_unstable();
                    f
                })
            })
            .collect();
        let mut edge_uses: BTreeMap<(VertexId, VertexId), u32> = BTreeMap::new();
        for f in &triangles {
            for (x, y) in [(f[0], f[1]), (f[0], f[2]), (f[1], f[2])] {
                *edge_uses.entry((x, y)).or_default() += 1;
            }
        }
        let diagonals: Vec<(VertexId, VertexId)> = edge_uses.iter().filter(|&(_, &u)| u == 2).map(|(&e, _)| e).collect();
        let created = summary.created.clone();
        let restored_first = created.iter().any(|&c| {
            mesh.tet(c).is_active() && mesh.tet(c).index_of(a).is_some_and(|i| flip23(&mut mesh, c, i).is_ok())
        });
        assert!(restored_first, "ring {n}: one triangle is crossed by the removed edge");
        let mut pending = diagonals;
        while !pending.is_empty() {
            let before = pending.len();
            pending.retain(|&(x, y)| match tet_with(&mesh, x, y) {
                Some(t) => flip32(&mut mesh, t, x, y).is_err(),
                None => false,
            });
            assert!(pending.len() < before, "ring {n}: stuck with diagonals {pending:?}");
        }
        assert_eq!(tet_set(&mesh), original, "ring {n}: the inverse flips restore the tets");
        *tested.entry(n).or_default() += 1;
    }
    println!("edge removals tested per ring size: {tested:?}; rejected (no valid triangulation): {rejected:?}");
    // In a Delaunay mesh, edges with large rings are short and usually cannot be removed; constructed rings below
    // cover every size.
    assert!((3..=8).all(|n| tested.contains_key(&n)), "ring sizes 3..=8 were tested: {tested:?}");
}

/// Constructed rings of 3..=10: a polygon in a plane with d below and e above it, far away, so the Delaunay mesh holds
/// the polygon triangulated with tets to d and e. 2-3 and 3-2 flips build the edge de with the whole polygon as its
/// ring; removing de must then succeed with 2n - 4 positive tets.
#[test]
fn constructed_rings_of_three_to_ten_are_removed() {
    use tetra::grid::{Q, S};
    for n in 3..=10u32 {
        let centre = [S / 2 + S / 37, S / 2 - S / 53, S / 2 + S / 41];
        let (radius, height) = ((S / 8) as f64, S / 4);
        let polygon: Vec<[i64; 3]> = (0..n)
            .map(|k| {
                let angle = 2.0 * std::f64::consts::PI * (k as f64 + 0.1) / n as f64;
                let snap = |x: f64| (x / Q as f64).round() as i64 * Q;
                [centre[0] + snap(radius * angle.cos()), centre[1] + snap(radius * angle.sin()), centre[2]]
            })
            .collect();
        let d = [centre[0], centre[1], centre[2] - height];
        let e = [centre[0] + Q, centre[1] - Q, centre[2] + height];
        let mut mesh = Mesh::new_cube(1);
        mesh.check_level = 1;
        let mut ins = Inserter::new(1);
        let (dv, _) = ins.insert_point(&mut mesh, d, None, 0, -1, -1).unwrap();
        let (ev, _) = ins.insert_point(&mut mesh, e, None, 0, -1, -1).unwrap();
        let ring: Vec<VertexId> = polygon.iter().map(|p| ins.insert_point(&mut mesh, *p, None, 0, -1, -1).unwrap().0).collect();
        let in_polygon = |f: [VertexId; 3]| f.iter().all(|v| ring.contains(v));
        // The polygon's triangles: faces opposite d whose vertices are all polygon vertices.
        let triangles: Vec<[VertexId; 3]> = mesh
            .active_tets()
            .filter_map(|t| mesh.tet(t).index_of(dv).map(|i| mesh.tet(t).face(i)))
            .filter(|&f| in_polygon(f))
            .map(|mut f| {
                f.sort_unstable();
                f
            })
            .collect();
        assert_eq!(triangles.len() as u32, n - 2, "n = {n}: the polygon is triangulated between d and e");
        let mut uses: BTreeMap<(VertexId, VertexId), u32> = BTreeMap::new();
        for f in &triangles {
            for (x, y) in [(f[0], f[1]), (f[0], f[2]), (f[1], f[2])] {
                *uses.entry((x, y)).or_default() += 1;
            }
        }
        let first = mesh.active_tets().find(|&t| {
            mesh.tet(t).index_of(dv).is_some_and(|i| in_polygon(mesh.tet(t).face(i)))
                && { let i = mesh.tet(t).index_of(dv).unwrap(); flip23(&mut mesh.clone(), t, i).is_ok() }
        });
        let t = first.expect("de crosses one triangle");
        let i = mesh.tet(t).index_of(dv).unwrap();
        flip23(&mut mesh, t, i).unwrap();
        let mut pending: Vec<(VertexId, VertexId)> = uses.iter().filter(|&(_, &u)| u == 2).map(|(&e, _)| e).collect();
        while !pending.is_empty() {
            let before = pending.len();
            pending.retain(|&(x, y)| match tet_with(&mesh, x, y) {
                Some(t) => flip32(&mut mesh, t, x, y).is_err(),
                None => false,
            });
            assert!(pending.len() < before, "n = {n}: stuck with {pending:?}");
        }
        let t = tet_with(&mesh, dv, ev).expect("edge de exists");
        assert_eq!(tetra::walk::edge_ring(&mesh, t, dv, ev).len() as u32, n);
        let summary = remove_edge(&mut mesh, t, dv, ev).unwrap();
        assert_eq!(summary.created.len() as u32, 2 * n - 4, "n = {n}");
        only_delaunay_warnings(&mesh, &format!("constructed ring {n}"));
    }
}

#[test]
fn rings_larger_than_ten_are_not_tried() {
    let mesh0 = random_mesh(3_000, 23);
    let (&(a, b), &n) = edge_degrees(&mesh0).iter().find(|&(&(a, _), &n)| n > 10 && a >= 8).expect("some ring above 10");
    let mut mesh = mesh0.clone();
    let t = tet_with(&mesh, a, b).unwrap();
    assert_eq!(remove_edge(&mut mesh, t, a, b).unwrap_err().rule, "halka-boyu", "ring {n}");
    assert_eq!(mesh, mesh0);
}
