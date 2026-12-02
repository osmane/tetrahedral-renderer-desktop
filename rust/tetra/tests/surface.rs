//! Object preparation on the object scenes (T3.1; docs/test-ve-dogrulama.md "Yüzey", "Ret"): counts of vertices,
//! facets and constraint edges, the vertex table, the rejected surfaces and the turned inward one.

use std::sync::Arc;
use tetra::grid::S;
use tetra::predicates::orient3d;
use tetra::scenes::{ObjectKind, object_scene};
use tetra::surface::{Prepared, Surface, prepare_scene};

fn prepare(kind: ObjectKind, param: u32) -> Vec<Prepared> {
    prepare_scene(&object_scene(kind, param, 1)).unwrap().1
}

fn accepted(kind: ObjectKind, param: u32) -> Surface {
    let mut all = prepare(kind, param);
    assert_eq!(all.len(), 1);
    let p = all.pop().unwrap();
    assert_eq!(p.report.rejected, None, "{kind:?}");
    assert!(!p.report.flipped, "{kind:?} is generated outward");
    check_table(p.surface.as_ref().unwrap());
    Arc::unwrap_or_clone(p.surface.unwrap())
}

/// (vertices, triangles, facets, constraint edges)
fn counts(s: &Surface) -> (usize, usize, usize, usize) {
    (s.vertices.len(), s.triangles.len(), s.facets.len(), s.segments.len())
}

/// The surface is a closed 2-manifold of genus 0 with a consistent vertex table, every vertex strictly inside the
/// cube, and every constraint edge between two different facets.
fn check_table(s: &Surface) {
    let (v, f) = (s.vertices.len() as i64, s.triangles.len() as i64);
    assert_eq!(v - s.edge_count() as i64 + f, 2, "Euler characteristic");
    assert!(s.vertices.iter().all(|p| p.iter().all(|&c| 0 < c && c < S)));
    for (t, tri) in s.triangles.iter().enumerate() {
        for k in 0..3 {
            let u = s.neighbors[t][k] as usize;
            let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
            let j = (0..3).find(|&j| s.neighbors[u][j] == t as u32).unwrap();
            assert_eq!(s.opposite[u][j], tri[k]);
            assert!(s.triangles[u].contains(&a) && s.triangles[u].contains(&b));
        }
    }
    let mut seen = 0;
    for x in 0..s.vertices.len() as u32 {
        let umbrella = s.umbrella(x);
        seen += umbrella.len();
        for (i, &t) in umbrella.iter().enumerate() {
            assert!(s.triangles[t as usize].contains(&x));
            let next = umbrella[(i + 1) % umbrella.len()];
            let shared = s.triangles[t as usize].iter().filter(|y| s.triangles[next as usize].contains(y)).count();
            assert_eq!(shared, 2);
        }
    }
    assert_eq!(seen, 3 * s.triangles.len());
    for seg in &s.segments {
        assert_ne!(seg.facets[0], seg.facets[1]);
    }
    // Every facet's triangles are on its plane.
    for f in &s.facets {
        for &t in &f.triangles {
            for &x in &s.triangles[t as usize] {
                let p = s.vertices[x as usize];
                assert_eq!((0..3).map(|i| f.normal[i] * p[i] as i128).sum::<i128>(), f.offset);
            }
        }
    }
}

#[test]
fn box_cylinders_and_icosphere_have_the_expected_facets() {
    assert_eq!(counts(&accepted(ObjectKind::Box, 0)), (8, 12, 6, 12));
    // 16 side quads and two caps: 18 facets; 16 vertical edges and two rims of 16: 48 constraint edges.
    assert_eq!(counts(&accepted(ObjectKind::CylinderCentredCap, 16)), (34, 64, 18, 48));
    assert_eq!(counts(&accepted(ObjectKind::CylinderFanCap, 16)), (32, 60, 18, 48));
    // No two icosphere triangles are coplanar: every triangle is a facet and every edge a constraint edge.
    assert_eq!(counts(&accepted(ObjectKind::Icosphere, 2)), (162, 320, 320, 480));
}

#[test]
fn the_other_accepted_shapes() {
    assert_eq!(counts(&accepted(ObjectKind::Slab, 0)), (8, 12, 6, 12));
    assert_eq!(counts(&accepted(ObjectKind::Needle, 0)), (8, 12, 12, 18));
    let s = accepted(ObjectKind::Schonhardt, 0);
    assert_eq!(counts(&s), (6, 8, 8, 12));
    // The three side diagonals are reflex: the far vertex of the neighbour is on the outer side.
    let reflex = (0..s.triangles.len())
        .flat_map(|t| (0..3).map(move |k| (t, k)))
        .filter(|&(t, k)| {
            let p = s.triangles[t].map(|x| s.vertices[x as usize]);
            orient3d(&p[0], &p[1], &p[2], &s.vertices[s.opposite[t][k] as usize]) > 0
        })
        .count();
    assert_eq!(reflex, 2 * 3, "three reflex edges, seen from both sides");
    let hull = accepted(ObjectKind::RandomConvex, 200);
    println!("random convex hull of 200 points: {:?}", counts(&hull));
    // About half of the points end up inside; random points give no coplanar neighbours.
    assert!(hull.vertices.len() > 50 && hull.facets.len() == hull.triangles.len());
    let pair = prepare(ObjectKind::NearPair, 5);
    assert_eq!(pair.len(), 2);
    for p in &pair {
        assert_eq!(p.report.rejected, None);
        assert_eq!(p.surface.as_ref().unwrap().facets.len(), 320);
    }
}

#[test]
fn broken_surfaces_are_rejected_by_their_rule_and_the_inward_one_is_turned() {
    for (kind, rule) in [
        (ObjectKind::EdgeSharingBoxes, "manifold-olmayan-kenar"),
        (ObjectKind::CornerSharingBoxes, "sikismis-kose"),
        (ObjectKind::MixedBox, "karisik-yon"),
    ] {
        let p = prepare(kind, 0).pop().unwrap();
        let e = p.report.rejected.unwrap_or_else(|| panic!("{kind:?} must be rejected"));
        assert_eq!(e.rule, rule, "{kind:?}: {}", e.message);
        assert!(e.message.starts_with(kind.name()), "{}", e.message);
        assert!(p.surface.is_none());
    }
    let p = prepare(ObjectKind::InwardBox, 0).pop().unwrap();
    assert!(p.report.flipped && p.report.rejected.is_none());
    assert_eq!(counts(p.surface.as_ref().unwrap()), (8, 12, 6, 12));
}

#[test]
fn open_surfaces_are_accepted_with_their_open_boundary() {
    // K66 (T6.21c): the open box, the plane and the holed plane are prepared as open surfaces, not turned, and so is
    // the ground of the boxes on a plane; the Euler characteristic is that of a disc (1) or of an annulus (0).
    for (kind, open, euler) in [(ObjectKind::OpenBox, 3, 1), (ObjectKind::Plane, 4, 1), (ObjectKind::HoledPlane, 8, 0)] {
        let p = prepare(kind, 0).pop().unwrap();
        assert_eq!((p.report.rejected.clone(), p.report.open, p.report.flipped), (None, open, false), "{kind:?}");
        let s = p.surface.unwrap();
        assert!(s.is_open() && s.segments.iter().filter(|g| g.is_open()).count() == open as usize, "{kind:?}");
        let (v, f) = (s.vertices.len() as i64, s.triangles.len() as i64);
        assert_eq!(v - s.edge_count() as i64 + f, euler, "{kind:?}");
    }
    assert_eq!(prepare(ObjectKind::BoxesOnPlane, 0).iter().map(|p| p.report.open).collect::<Vec<_>>(), [4, 0, 0, 0]);
}

#[test]
fn preparation_is_deterministic() {
    for kind in ObjectKind::ALL {
        assert_eq!(prepare(kind, 0), prepare(kind, 0), "{kind:?}");
    }
}
