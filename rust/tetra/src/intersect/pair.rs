//! Triangle pairs on grid points (docs/mimari/ic-ice-gecme.md "3. Üçgen çifti", "5. Denetim"): the transversal
//! intersection of two triangles of different objects and its degenerate contacts, and the check that two triangles
//! meet only at their shared corners and edges. Every decision is an orient3d of input points or an in-plane
//! orientation of points in that plane; no coordinate is built.

use crate::grid::Point;
use crate::predicates::{PlaneFrame, orient2d_in_plane, orient3d, triangle_normal};

/// An end of the common segment of two crossing triangles: edge k (corners k, k + 1) of the first or the second
/// triangle pierces the open inside of the other one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct End {
    pub first: bool,
    pub edge: usize,
}

/// A degenerate contact of two triangles (docs/mimari/ic-ice-gecme.md "1. Kapsam").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contact {
    /// Corner `vertex` of the first (or second) triangle lies on the other closed triangle.
    VertexOn { first: bool, vertex: usize },
    /// An edge of one meets an edge of the other (an edge lying in the other's plane included).
    Edges,
    /// The triangles are coplanar and overlap.
    Coplanar,
}

/// The intersection of two closed triangles: None if they are disjoint, the two ends of their common segment if they
/// cross transversally (each end an edge of one triangle in the open inside of the other), a contact otherwise.
pub fn classify(t: &[Point; 3], u: &[Point; 3]) -> Result<Option<[End; 2]>, Contact> {
    let su = u.map(|p| orient3d(&t[0], &t[1], &t[2], &p));
    let st = t.map(|p| orient3d(&u[0], &u[1], &u[2], &p));
    let one_side = |s: &[i32; 3]| s.iter().all(|&x| x > 0) || s.iter().all(|&x| x < 0);
    if one_side(&su) || one_side(&st) {
        return Ok(None);
    }
    let frame_t = PlaneFrame::from_normal(triangle_normal(&t[0], &t[1], &t[2])).expect("non-degenerate triangle");
    if su == [0; 3] {
        return if triangles_meet_2d(&frame_t, t, u) { Err(Contact::Coplanar) } else { Ok(None) };
    }
    let frame_u = PlaneFrame::from_normal(triangle_normal(&u[0], &u[1], &u[2])).expect("non-degenerate triangle");
    // A corner on the other's plane, inside the other closed triangle.
    for (first, s, a, b, frame) in [(false, &su, u, t, &frame_t), (true, &st, t, u, &frame_u)] {
        for k in 0..3 {
            if s[k] == 0 && in_closed_triangle(frame, b, &a[k]) {
                return Err(Contact::VertexOn { first, vertex: k });
            }
        }
        // An edge lying in the other's plane and meeting the other closed triangle.
        for k in 0..3 {
            if s[k] == 0 && s[(k + 1) % 3] == 0 && segment_meets_triangle_2d(frame, &a[k], &a[(k + 1) % 3], b) {
                return Err(Contact::Edges);
            }
        }
    }
    let mut ends = Vec::with_capacity(2);
    for (first, s, a, b) in [(true, &st, t, u), (false, &su, u, t)] {
        for k in 0..3 {
            let (p, q) = (&a[k], &a[(k + 1) % 3]);
            if s[k] * s[(k + 1) % 3] >= 0 {
                continue;
            }
            let o = [0, 1, 2].map(|i| orient3d(p, q, &b[i], &b[(i + 1) % 3]));
            if o.iter().all(|&x| x > 0) || o.iter().all(|&x| x < 0) {
                ends.push(End { first, edge: k });
            } else if !(o.iter().any(|&x| x > 0) && o.iter().any(|&x| x < 0)) {
                // The crossing point lies on an edge or a corner of the other triangle.
                return Err(Contact::Edges);
            }
        }
    }
    match ends.len() {
        0 => Ok(None),
        2 => Ok(Some([ends[0], ends[1]])),
        // Two closed convex sets meeting transversally have a segment with two ends: anything else is a contact that
        // the cases above missed, which they do not.
        n => unreachable!("{n} ends of a transversal crossing"),
    }
}

/// p lies in the closed triangle; p must lie in its plane (the frame is any frame of that plane).
fn in_closed_triangle(frame: &PlaneFrame, tri: &[Point; 3], p: &Point) -> bool {
    let s = orient2d_in_plane(frame, &tri[0], &tri[1], &tri[2]);
    (0..3).all(|k| orient2d_in_plane(frame, &tri[k], &tri[(k + 1) % 3], p) * s >= 0)
}

/// Collinear p lies on the closed segment (a, b).
fn on_segment(a: &Point, b: &Point, p: &Point) -> bool {
    (0..3).all(|k| a[k].min(b[k]) <= p[k] && p[k] <= a[k].max(b[k]))
}

/// The closed segments (a, b) and (c, d) of one plane meet.
fn segments_meet_2d(frame: &PlaneFrame, a: &Point, b: &Point, c: &Point, d: &Point) -> bool {
    let o1 = orient2d_in_plane(frame, a, b, c);
    let o2 = orient2d_in_plane(frame, a, b, d);
    let o3 = orient2d_in_plane(frame, c, d, a);
    let o4 = orient2d_in_plane(frame, c, d, b);
    if o1 * o2 > 0 || o3 * o4 > 0 {
        return false;
    }
    if o1 == 0 && o2 == 0 {
        // Collinear: one of the four ends lies on the other segment.
        return on_segment(a, b, c) || on_segment(a, b, d) || on_segment(c, d, a) || on_segment(c, d, b);
    }
    true
}

/// The closed segment (a, b) of the triangle's plane meets the closed triangle.
fn segment_meets_triangle_2d(frame: &PlaneFrame, a: &Point, b: &Point, tri: &[Point; 3]) -> bool {
    in_closed_triangle(frame, tri, a) || (0..3).any(|k| segments_meet_2d(frame, a, b, &tri[k], &tri[(k + 1) % 3]))
}

/// Two closed coplanar triangles meet.
fn triangles_meet_2d(frame: &PlaneFrame, t: &[Point; 3], u: &[Point; 3]) -> bool {
    (0..3).any(|k| segment_meets_triangle_2d(frame, &t[k], &t[(k + 1) % 3], u)) || u.iter().any(|p| in_closed_triangle(frame, t, p))
}

/// The closed segment (p, q) meets the closed triangle.
pub fn segment_meets_triangle(p: &Point, q: &Point, tri: &[Point; 3]) -> bool {
    let (sp, sq) = (orient3d(&tri[0], &tri[1], &tri[2], p), orient3d(&tri[0], &tri[1], &tri[2], q));
    if sp * sq > 0 {
        return false;
    }
    if sp == 0 && sq == 0 {
        let frame = PlaneFrame::from_normal(triangle_normal(&tri[0], &tri[1], &tri[2])).expect("non-degenerate triangle");
        return segment_meets_triangle_2d(&frame, p, q, tri);
    }
    let o = [0, 1, 2].map(|i| orient3d(p, q, &tri[i], &tri[(i + 1) % 3]));
    !(o.iter().any(|&x| x > 0) && o.iter().any(|&x| x < 0))
}

/// The segment from corner v of the triangle to w meets the triangle somewhere other than at v: w lies in the
/// triangle's plane inside the closed angle of its corner v.
fn leaves_corner_into(tri: &[Point; 3], corner: usize, w: &Point) -> bool {
    if orient3d(&tri[0], &tri[1], &tri[2], w) != 0 {
        return false;
    }
    let frame = PlaneFrame::from_normal(triangle_normal(&tri[0], &tri[1], &tri[2])).expect("non-degenerate triangle");
    let (v, a, b) = (&tri[corner], &tri[(corner + 1) % 3], &tri[(corner + 2) % 3]);
    orient2d_in_plane(&frame, v, a, w) >= 0 && orient2d_in_plane(&frame, v, w, b) >= 0
}

/// Two non-degenerate triangles meet only at their shared corners and edges (docs/mimari/ic-ice-gecme.md "5." item 3).
/// Corners are shared when their points are equal; the caller makes sure that distinct vertices have distinct points.
pub fn meet_properly(p: &[Point; 3], q: &[Point; 3]) -> bool {
    let shared: Vec<(usize, usize)> = (0..3).flat_map(|i| (0..3).map(move |j| (i, j))).filter(|&(i, j)| p[i] == q[j]).collect();
    match shared[..] {
        [] => {
            let one_side = |t: &[Point; 3], r: &[Point; 3]| {
                let s = r.map(|x| orient3d(&t[0], &t[1], &t[2], &x));
                s.iter().all(|&x| x > 0) || s.iter().all(|&x| x < 0)
            };
            one_side(p, q)
                || one_side(q, p)
                || !(0..3).any(|k| segment_meets_triangle(&p[k], &p[(k + 1) % 3], q) || segment_meets_triangle(&q[k], &q[(k + 1) % 3], p))
        }
        [(i, j)] => {
            let (p1, p2) = (&p[(i + 1) % 3], &p[(i + 2) % 3]);
            let (q1, q2) = (&q[(j + 1) % 3], &q[(j + 2) % 3]);
            !(segment_meets_triangle(q1, q2, p)
                || segment_meets_triangle(p1, p2, q)
                || leaves_corner_into(p, i, q1)
                || leaves_corner_into(p, i, q2)
                || leaves_corner_into(q, j, p1)
                || leaves_corner_into(q, j, p2))
        }
        [(i1, _), (i2, j2)] => {
            let (pi, qj) = (3 - i1 - i2, 3 - shared[0].1 - j2);
            let (e0, e1) = (&p[i1], &p[i2]);
            if orient3d(e0, e1, &p[pi], &q[qj]) != 0 {
                return true;
            }
            let frame = PlaneFrame::from_normal(triangle_normal(&p[0], &p[1], &p[2])).expect("non-degenerate triangle");
            orient2d_in_plane(&frame, e0, e1, &p[pi]) * orient2d_in_plane(&frame, e0, e1, &q[qj]) < 0
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test triangles move by 1000 on every axis into the predicates' domain.
    fn m(t: [[i64; 3]; 3]) -> [Point; 3] {
        t.map(|p| p.map(|c| c + 1000))
    }

    const T0: [[i64; 3]; 3] = [[0, 0, 0], [100, 0, 0], [0, 100, 0]];

    #[test]
    fn a_crossing_has_two_ends() {
        // A triangle in the plane y = 20: its edge 0 pierces T at (20, 20, 0), T's edge 1 pierces it at (80, 20, 0).
        let u = m([[20, 20, -50], [20, 20, 50], [200, 20, 0]]);
        let ends = classify(&m(T0), &u).unwrap().unwrap();
        assert_eq!(ends.len(), 2);
        assert!(ends.contains(&End { first: false, edge: 0 }), "{ends:?}");
        // Far apart and above.
        assert_eq!(classify(&m(T0), &m([[0, 0, 1], [1, 0, 2], [0, 1, 3]])).unwrap(), None);
        // On T's plane but outside it.
        assert_eq!(classify(&m(T0), &m([[200, 200, 0], [300, 200, 5], [200, 300, -5]])).unwrap(), None);
    }

    #[test]
    fn contacts_are_named() {
        assert_eq!(classify(&m(T0), &m([[10, 10, 0], [10, 10, 50], [60, 10, 30]])), Err(Contact::VertexOn { first: false, vertex: 0 }));
        // An edge of U crossing T's edge y = 0 at (50, 0, 0).
        assert_eq!(classify(&m(T0), &m([[50, -10, -10], [50, 10, 10], [80, -50, 40]])), Err(Contact::Edges));
        assert_eq!(classify(&m(T0), &m([[10, 10, 0], [200, 10, 0], [10, 200, 0]])), Err(Contact::Coplanar));
        assert_eq!(classify(&m(T0), &m([[200, 0, 0], [300, 0, 0], [200, 100, 0]])).unwrap(), None);
        // T's corner on U's open inside (U lies in the plane z = y).
        assert_eq!(classify(&m(T0), &m([[-10, -10, -10], [10, -10, -10], [0, 20, 20]])).unwrap_err(), Contact::VertexOn { first: true, vertex: 0 });
    }

    #[test]
    fn proper_meetings() {
        // Sharing an edge, folded or flat on opposite sides: proper; flat on the same side: overlapping.
        assert!(meet_properly(&m(T0), &m([[100, 0, 0], [0, 0, 0], [50, -50, 30]])));
        assert!(meet_properly(&m(T0), &m([[100, 0, 0], [0, 0, 0], [50, -50, 0]])));
        assert!(!meet_properly(&m(T0), &m([[100, 0, 0], [0, 0, 0], [10, 10, 0]])));
        // Sharing a corner: apart, or folding into T's angle in its plane.
        assert!(meet_properly(&m(T0), &m([[0, 0, 0], [-50, 0, 10], [0, -50, 10]])));
        assert!(!meet_properly(&m(T0), &m([[0, 0, 0], [30, 30, 0], [-50, 20, 40]])));
        assert!(!meet_properly(&m(T0), &m([[0, 0, 0], [50, 50, -10], [50, 50, 10]])));
        // No shared corner: piercing or apart.
        assert!(!meet_properly(&m(T0), &m([[20, 20, -50], [20, 20, 50], [200, 20, 0]])));
        assert!(meet_properly(&m(T0), &m([[20, 20, 1], [20, 30, 50], [200, 20, 3]])));
        assert!(!meet_properly(&m(T0), &m(T0)));
    }
}
