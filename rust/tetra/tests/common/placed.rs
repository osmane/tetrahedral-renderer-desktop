//! The checks of a placed scene (T5.2b1, T5.10b; docs/mimari/ic-ice-gecme.md "10.", docs/mimari/kesin-temas.md "13."):
//! the records after placement and the owner sets against exact ray parity on the representations, independent of the
//! mesh's marks; the overlaps and their events by brute force on the surfaces (T5.2b2).

use tetra::audit;
use tetra::grid::Point;
use tetra::mesh::{Mesh, Neighbor};
use tetra::ops::Inserter;
use tetra::predicates::deep::{self, Place, Pos};
use tetra::predicates::{I256, PlaneFrame, orient3d};
use tetra::scenes::{SceneKind, scene_points};
use tetra::surface::Surface;
use tetra::walk::{edge_ring, find_edge};
use tetra::world::{Overlap, OverlapChange, Relation};

/// Inserts `count` random scene points (`SceneKind::Random`) into a placed mesh as the world does: a point on a vertex
/// or a constraint is skipped. Returns the number skipped.
pub fn add_scene_points(mesh: &mut Mesh, count: u32, seed: u64) -> u32 {
    let mut ins = Inserter::new(seed);
    let mut skipped = 0;
    for p in scene_points(SceneKind::Random, count, 0, seed).unwrap() {
        match ins.insert_point(mesh, p, None, 0, -1, -1) {
            Ok(_) => {}
            Err(e) if e.rule == "ayni-konum" || e.rule == "kisit-ustu" => skipped += 1,
            Err(e) => panic!("scene point {p:?}: {e}"),
        }
    }
    skipped
}

/// L2 has no error; every facet is marked and every segment protected; the marked faces around every segment are its
/// wings. Without contacts, around every subsegment of an intersection curve four wings alternate between its two
/// objects (a contact's wings need not: two boxes edge to edge have A, A, B, B). Returns the number of segments with
/// more than two wings.
pub fn check_placed(mesh: &Mesh, what: &str, contacts: bool) -> u32 {
    let violations = audit::audit(mesh, 2);
    let errors = audit::errors(&violations);
    assert!(errors.is_empty(), "{what}: {errors:#?}");
    assert!(mesh.facets.iter().all(|f| f.marked), "{what}: an unmarked facet");
    let mut shared = 0;
    for (&(a, b), s) in &mesh.segments {
        assert!(s.protected, "{what}: segment ({a}, {b}) is not protected");
        let ring = edge_ring(mesh, find_edge(mesh, a, b).unwrap(), a, b);
        // The marks of the faces between consecutive tets of the ring, in ring order.
        let mut wings = Vec::new();
        for (j, &t) in ring.iter().enumerate() {
            let next = ring[(j + 1) % ring.len()];
            let r = mesh.tet(t);
            let i = (0..4).find(|&i| r.neighbor(i) == Neighbor::Tet(next) && ![a, b].contains(&r.vertex(i))).unwrap();
            if r.mark(i) >= 0 {
                wings.push(r.mark(i) as u32);
            }
        }
        let mut facets: Vec<u32> = s.wings.clone();
        let mut around = wings.clone();
        facets.sort_unstable();
        around.sort_unstable();
        assert_eq!(around, facets, "{what}: the marked wings of ({a}, {b}) are its facets");
        if s.wings.len() > 2 {
            let objects: Vec<u32> = wings.iter().map(|&f| mesh.facets[f as usize].object()).collect();
            let alternate = objects.len() == 4 && objects[0] == objects[2] && objects[1] == objects[3] && objects[0] != objects[1];
            assert!(contacts || alternate, "{what}: wings {objects:?}");
            shared += 1;
        }
    }
    shared
}

/// Exact ray parity: the objects whose representation holds point p / 4 (p in units of a quarter), by a ray along an
/// axis that meets no edge or vertex of a representation, or else along one of the oblique directions `OBLIQUE`
/// (`oblique_holders`); None if every one does.
pub fn holders(p: &Point, surfaces: &[&Surface]) -> Option<Vec<u32>> {
    'axis: for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut inside = Vec::new();
        for (o, s) in surfaces.iter().enumerate() {
            let mut crossings = 0;
            for t in &s.triangles {
                let [a, b, c] = t.map(|k| s.vertices[k as usize].map(|x| 4 * x));
                let (lo_u, hi_u) = (a[u].min(b[u]).min(c[u]), a[u].max(b[u]).max(c[u]));
                let (lo_v, hi_v) = (a[v].min(b[v]).min(c[v]), a[v].max(b[v]).max(c[v]));
                if p[u] < lo_u || p[u] > hi_u || p[v] < lo_v || p[v] > hi_v {
                    continue;
                }
                let side = |x: &Point, y: &Point| (y[u] - x[u]) as i128 * (p[v] - x[v]) as i128 - (y[v] - x[v]) as i128 * (p[u] - x[u]) as i128;
                let s3 = [side(&a, &b), side(&b, &c), side(&c, &a)].map(|x| x.signum());
                if s3.iter().all(|&x| x > 0) || s3.iter().all(|&x| x < 0) {
                    // The plane n . (q - a) = 0 is crossed at p + t e_axis with t = -f(p) / n_axis.
                    let d = |x: &Point, y: &Point| [0, 1, 2].map(|k| (y[k] - x[k]) as i128 / 4);
                    let (e1, e2) = (d(&a, &b), d(&a, &c));
                    let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                    let f = (0..3).fold(I256::ZERO, |acc, k| acc + I256::mul_i128(n[k], (p[k] - a[k]) as i128));
                    assert!(f.signum() != 0, "a centroid on a surface");
                    if f.signum() * (n[axis].signum() as i32) < 0 {
                        crossings += 1;
                    }
                } else if s3.iter().all(|&x| x >= 0) || s3.iter().all(|&x| x <= 0) {
                    // On the projection of an edge or a vertex (or a triangle parallel to the axis): another axis.
                    continue 'axis;
                }
            }
            if crossings % 2 == 1 {
                inside.push(o as u32);
            }
        }
        return Some(inside);
    }
    OBLIQUE.iter().find_map(|d| oblique_holders(p, d, surfaces))
}

/// Ray directions with no axis or face diagonal among them: scenes of boxes on the grid line up their edges with the
/// axes, so that from some centroids every axis ray meets an edge's projection.
const OBLIQUE: [[i128; 3]; 4] = [[3, 5, 7], [-5, 7, 11], [7, -11, 13], [11, 13, -17]];

/// Ray parity along direction d from p / 4: a triangle (a, b, c) is crossed iff the triple products of (a - p, b - p,
/// d), (b - p, c - p, d) and (c - p, a - p, d) have one strict sign and its plane is ahead (n . (a - p) and n . d agree).
/// None if the ray's line meets an edge or a vertex of a representation, or lies in a triangle's plane.
fn oblique_holders(p: &Point, d: &[i128; 3], surfaces: &[&Surface]) -> Option<Vec<u32>> {
    let cross = |u: [i128; 3], v: [i128; 3]| [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let dot = |u: [i128; 3], v: &[i128; 3]| (0..3).map(|k| u[k] * v[k]).sum::<i128>();
    let mut inside = Vec::new();
    for (o, s) in surfaces.iter().enumerate() {
        let mut crossings = 0;
        for t in &s.triangles {
            let [a, b, c] = t.map(|k| s.vertices[k as usize]);
            // From p in quarters: differences below 2^43, cross products below 2^87, triple products below 2^92.
            let r = |x: &Point| [0, 1, 2].map(|k| (4 * x[k] - p[k]) as i128);
            let (ra, rb, rc) = (r(&a), r(&b), r(&c));
            let s3 = [dot(cross(ra, rb), d), dot(cross(rb, rc), d), dot(cross(rc, ra), d)].map(i128::signum);
            if s3.iter().all(|&x| x > 0) || s3.iter().all(|&x| x < 0) {
                let e = |x: &Point, y: &Point| [0, 1, 2].map(|k| (y[k] - x[k]) as i128);
                let n = cross(e(&a, &b), e(&a, &c));
                let ahead = (0..3).fold(I256::ZERO, |acc, k| acc + I256::mul_i128(n[k], ra[k])).signum();
                assert!(ahead != 0, "a centroid on a surface");
                if ahead == dot(n, d).signum() as i32 {
                    crossings += 1;
                }
            } else if s3.iter().all(|&x| x >= 0) || s3.iter().all(|&x| x <= 0) {
                return None;
            }
        }
        if crossings % 2 == 1 {
            inside.push(o as u32);
        }
    }
    Some(inside)
}

/// What two surfaces do to each other (`meeting`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Meeting {
    /// They have no point in common.
    Apart,
    /// An edge of one passes through the open inside of a triangle of the other.
    Crossing,
    /// They meet, but no edge passes through the open inside of a triangle (an exact contact).
    Touching,
}

/// Whether segment pq meets triangle t: through its open inside (strict signs), on its closure only, or not.
fn edge_meets(p: &Point, q: &Point, t: &[Point; 3]) -> Meeting {
    let [a, b, c] = t;
    let (sp, sq) = (orient3d(a, b, c, p), orient3d(a, b, c, q));
    if sp == sq && sp != 0 {
        return Meeting::Apart;
    }
    if sp == 0 && sq == 0 {
        // In the plane of the triangle (never between the objects of the sequences): undecided, as a touch.
        return Meeting::Touching;
    }
    if sp == 0 || sq == 0 {
        let x = if sp == 0 { p } else { q };
        return if in_closed_triangle(x, t) { Meeting::Touching } else { Meeting::Apart };
    }
    let e = [orient3d(p, q, a, b), orient3d(p, q, b, c), orient3d(p, q, c, a)];
    if e.iter().all(|&s| s > 0) || e.iter().all(|&s| s < 0) {
        Meeting::Crossing
    } else if e.iter().all(|&s| s >= 0) || e.iter().all(|&s| s <= 0) {
        Meeting::Touching
    } else {
        Meeting::Apart
    }
}

/// Whether x, in the plane of triangle t, lies in its closure: projected along the dominant axis of its normal, the
/// three edge sides agree with the normal or are zero (differences below 2^41, products below 2^83).
fn in_closed_triangle(x: &Point, t: &[Point; 3]) -> bool {
    let d = |p: &Point, q: &Point| [0, 1, 2].map(|k| (q[k] - p[k]) as i128);
    let (e1, e2) = (d(&t[0], &t[1]), d(&t[0], &t[2]));
    let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
    let axis = (0..3).max_by_key(|&k| n[k].unsigned_abs()).unwrap();
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let side = |p: &Point, q: &Point| {
        let (pq, px) = (d(p, q), d(p, x));
        (pq[u] * px[v] - pq[v] * px[u]).signum() * n[axis].signum()
    };
    [side(&t[0], &t[1]), side(&t[1], &t[2]), side(&t[2], &t[0])].iter().all(|&s| s >= 0)
}

/// What two surfaces do to each other by brute force over their triangle pairs with meeting boxes: they cross if an
/// edge of either passes through the open inside of a triangle of the other (a transversal crossing has such an edge
/// unless every point of its curves is degenerate, and then the surfaces touch too).
pub fn meeting(a: &Surface, b: &Surface) -> Meeting {
    let boxes = |s: &Surface| -> Vec<(Point, Point)> {
        s.triangles
            .iter()
            .map(|t| {
                let p = t.map(|k| s.vertices[k as usize]);
                ([0, 1, 2].map(|k| p.iter().map(|x| x[k]).min().unwrap()), [0, 1, 2].map(|k| p.iter().map(|x| x[k]).max().unwrap()))
            })
            .collect()
    };
    let (boxes_a, boxes_b) = (boxes(a), boxes(b));
    let mut touching = false;
    for (ta, (lo_a, hi_a)) in a.triangles.iter().zip(&boxes_a) {
        let pa = ta.map(|k| a.vertices[k as usize]);
        for (tb, (lo_b, hi_b)) in b.triangles.iter().zip(&boxes_b) {
            if (0..3).any(|k| hi_a[k] < lo_b[k] || hi_b[k] < lo_a[k]) {
                continue;
            }
            let pb = tb.map(|k| b.vertices[k as usize]);
            for (edges, tri) in [(&pa, &pb), (&pb, &pa)] {
                for j in 0..3 {
                    match edge_meets(&edges[j], &edges[(j + 1) % 3], tri) {
                        Meeting::Crossing => return Meeting::Crossing,
                        Meeting::Touching => touching = true,
                        Meeting::Apart => {}
                    }
                }
            }
        }
    }
    if touching { Meeting::Touching } else { Meeting::Apart }
}

/// The overlaps of objects by brute force on their surfaces (T5.2b2; docs/mimari/ic-ice-gecme.md "7."), independent of
/// the arrangement, the placements and the mesh: a crossing pair (`meeting`) overlaps crossing; a pair apart overlaps
/// containing, the outer first, if a vertex of one is inside the other by exact ray parity (closed surfaces apart are
/// nested or disjoint). Sorted by pair as `World::overlaps`. None if some pair touches without crossing: a contact,
/// which this oracle does not decide.
pub fn oracle_overlaps(surfaces: &[&Surface]) -> Option<Vec<Overlap>> {
    let inside = |p: &Point, s: &Surface| holders(&p.map(|x| 4 * x), &[s]).expect("a clean ray") == [0];
    let mut overlaps = Vec::new();
    for b in 0..surfaces.len() {
        for a in 0..b {
            let (sa, sb) = (surfaces[a], surfaces[b]);
            let objects = match meeting(sa, sb) {
                Meeting::Touching => return None,
                Meeting::Crossing => {
                    overlaps.push(Overlap { objects: [a as u32, b as u32], relation: Relation::Crossing });
                    continue;
                }
                Meeting::Apart if inside(&sb.vertices[0], sa) => [a as u32, b as u32],
                Meeting::Apart if inside(&sa.vertices[0], sb) => [b as u32, a as u32],
                Meeting::Apart => continue,
            };
            overlaps.push(Overlap { objects, relation: Relation::Containing });
        }
    }
    overlaps.sort_by_key(|o| o.pair());
    Some(overlaps)
}

/// The events between the overlaps of two steps by pair (docs/mimari/ic-ice-gecme.md "7."), as the oracle expects them:
/// a pair that overlaps only after started with its new relation, one that overlapped only before ended with its old
/// one; a change of relation is no event. Sorted by pair, then change.
pub fn expected_events(before: &[Overlap], after: &[Overlap]) -> Vec<(OverlapChange, Overlap)> {
    let missing = |list: &[Overlap], o: &Overlap| !list.iter().any(|x| x.pair() == o.pair());
    let mut events: Vec<(OverlapChange, Overlap)> = before.iter().filter(|o| missing(after, o)).map(|&o| (OverlapChange::Ended, o)).collect();
    events.extend(after.iter().filter(|o| missing(before, o)).map(|&o| (OverlapChange::Started, o)));
    events.sort_by_key(|(change, o)| (o.pair(), *change));
    events
}

/// `holders` for a position (a point below the grid among them), by the predicates on positions: the ray along an axis
/// crosses a triangle iff the point's projection lies strictly inside the triangle's and the triangle's plane is
/// ahead. None if every axis ray meets an edge or a vertex of a representation.
pub fn holders_at(p: Pos, surfaces: &[&Surface]) -> Option<Vec<u32>> {
    'axis: for axis in 0..3 {
        let mut unit = [0i128; 3];
        unit[axis] = 1;
        let frame = PlaneFrame::from_normal(unit).unwrap();
        let mut inside = Vec::new();
        for (o, s) in surfaces.iter().enumerate() {
            let mut crossings = 0;
            for t in &s.triangles {
                let [a, b, c] = t.map(|k| s.vertices[k as usize]);
                let s3 = [(&a, &b), (&b, &c), (&c, &a)].map(|(x, y)| deep::orient2d_in_plane(&frame, x, y, p));
                if s3.iter().all(|&x| x > 0) || s3.iter().all(|&x| x < 0) {
                    // The plane n . (q - a) = 0 is crossed at p + t e_axis with t = -f(p) / n_axis.
                    let f = deep::orient3d(&a, &b, &c, p);
                    assert!(f != 0, "a centroid on a surface");
                    let n = tetra::predicates::triangle_normal(&a, &b, &c);
                    if f * (n[axis].signum() as i32) < 0 {
                        crossings += 1;
                    }
                } else if s3.iter().all(|&x| x >= 0) || s3.iter().all(|&x| x <= 0) {
                    continue 'axis;
                }
            }
            if crossings % 2 == 1 {
                inside.push(o as u32);
            }
        }
        return Some(inside);
    }
    None
}

/// Every tet's owner set equals the objects whose representation holds its centroid. Returns the number of tets. A
/// tet with a vertex below the grid has its centroid there too: it is asked by the predicates on positions
/// (`holders_at`), and a tet whose centroid has no clean axis ray is not counted.
pub fn check_owners(mesh: &Mesh, surfaces: &[&Surface], what: &str) -> usize {
    let mut tets = 0;
    for t in mesh.active_tets() {
        let corners = mesh.tet(t).vertices();
        if corners.iter().any(|&k| mesh.is_deep(k)) {
            let [a, b, c, d] = corners.map(|k| mesh.pos(k));
            let centroid: Place = deep::midpoint(&deep::midpoint(a, b), &deep::midpoint(c, d));
            if let Some(expected) = holders_at(centroid.pos(), surfaces) {
                assert_eq!(mesh.owner_sets[mesh.tet(t).owner() as usize], expected, "{what}: owners of tet {t} (deep)");
                tets += 1;
            }
            continue;
        }
        let v = corners.map(|k| *mesh.position(k));
        let p = [0, 1, 2].map(|k| v.iter().map(|q| q[k]).sum::<i64>());
        let expected = holders(&p, surfaces).unwrap_or_else(|| panic!("{what}: no clean axis from tet {t}"));
        assert_eq!(mesh.owner_sets[mesh.tet(t).owner() as usize], expected, "{what}: owners of tet {t}");
        tets += 1;
    }
    tets
}
