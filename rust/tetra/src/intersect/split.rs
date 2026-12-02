//! The sub-polygons of a cut triangle and their triangulation (docs/mimari/ic-ice-gecme.md "4. Bükülen üçgenler").
//!
//! The planar graph inside a cut triangle T is combinatorial: T's corners, the intersection points on its edges in
//! order, and the pieces of the crossing segments in T. The cyclic order of the edges at each point follows from the
//! arrangement: at a point of T's edge the curve goes inward between the two edge pieces; at a triple point the two
//! segments cross, d_b = n_T x n_b turning to d_c = n_T x n_c counterclockwise around n_T iff det(n_T, n_b, n_c) > 0.
//! Tracing the faces (each on the left of its half-edges) gives the sub-polygons as cycles; nothing here depends on
//! the intersection grid.
//!
//! The triangulation does (`Cut::triangulate`, T5.9): on the rounded points, projected along the dropped axis of T's
//! normal (`PlaneFrame::project`), a closed curve inside T (a component that does not touch T's edges) is a hole in
//! the smallest face that holds it, joined to that face's boundary by a bridge edge, and every face is cut into ears;
//! the ears are then flipped to the constrained Delaunay triangulation of the sub-polygons (Lawson; exact incircle in
//! 256 bits): the edges of the faces (T's edge pieces and the curve pieces) stay, the chords and bridges may flip. All
//! decisions are exact integer orientations. A rounded configuration that does not allow this is a failure for the
//! audit (`docs/mimari/ic-ice-gecme.md` "5."), never a guess.

use std::collections::{BTreeMap, BTreeSet};

use super::curves::Combinatorics;
use super::{Scene, TriKey};
use crate::grid::Point;
use crate::predicates::{I256, PlaneFrame, plane_det, triangle_normal};

/// A vertex of a cut triangle's graph: a vertex of its object or an intersection point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Vtx {
    Own(u32),
    Point(u32),
}

/// The combinatorial sub-polygons of a cut triangle.
#[derive(Clone, Debug)]
pub struct Cut {
    pub tri: TriKey,
    /// Local vertices; 0, 1 and 2 are T's corners in its order.
    pub verts: Vec<Vtx>,
    /// Every face cycle but T's exterior, and the connected component of each.
    cycles: Vec<Vec<u32>>,
    component: Vec<u32>,
    /// The component of T's boundary.
    boundary: u32,
}

impl Cut {
    pub fn new(scene: &Scene, comb: &Combinatorics, tri: TriKey) -> Self {
        let (o, _) = tri;
        let corners = scene.surfaces[o as usize].triangles[tri.1 as usize];
        let mut verts: Vec<Vtx> = corners.iter().map(|&v| Vtx::Own(v)).collect();
        let mut local: BTreeMap<Vtx, u32> = verts.iter().enumerate().map(|(i, v)| (*v, i as u32)).collect();
        let mut id = |v: Vtx, verts: &mut Vec<Vtx>| {
            *local.entry(v).or_insert_with(|| {
                verts.push(v);
                (verts.len() - 1) as u32
            })
        };
        // The boundary counterclockwise: each corner, then the points of the edge to the next corner.
        let mut boundary = Vec::new();
        for k in 0..3 {
            let (a, b) = (corners[k], corners[(k + 1) % 3]);
            boundary.push(k as u32);
            if let Some(list) = comb.on_edge.get(&(o, [a.min(b), a.max(b)])) {
                let mut list = list.clone();
                if a > b {
                    list.reverse();
                }
                boundary.extend(list.into_iter().map(|p| id(Vtx::Point(p), &mut verts)));
            }
        }
        // The pieces of the crossing segments in T, and at each triple point the forward and backward neighbours of
        // the two segments along d = n_T x n_other.
        let n_t = scene.plane(tri).normal;
        let mut curve: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        // (forward and backward neighbour, the other triangle's normal) of each segment through a triple point.
        type Arm = ([u32; 2], [i128; 3]);
        let mut crossing: BTreeMap<u32, Vec<Arm>> = BTreeMap::new();
        for &s in &comb.by_triangle[&tri] {
            let seg = &comb.segments[s as usize];
            let chain: Vec<u32> = seg.chain.iter().map(|&p| id(Vtx::Point(p), &mut verts)).collect();
            let other = if seg.tris[0] == tri { seg.tris[1] } else { seg.tris[0] };
            let forward = seg.along == (seg.tris[0] == tri);
            for (i, w) in chain.windows(2).enumerate() {
                curve.entry(w[0]).or_default().push(w[1]);
                curve.entry(w[1]).or_default().push(w[0]);
                if i + 2 < chain.len() {
                    let (prev, at, next) = (w[0], w[1], chain[i + 2]);
                    let fb = if forward { [next, prev] } else { [prev, next] };
                    crossing.entry(at).or_default().push((fb, scene.plane(other).normal));
                }
            }
        }
        let n = verts.len();
        let mut rot: Vec<Vec<u32>> = vec![Vec::new(); n];
        let m = boundary.len();
        for i in 0..m {
            let (v, next, prev) = (boundary[i], boundary[(i + 1) % m], boundary[(i + m - 1) % m]);
            rot[v as usize] = if v < 3 {
                vec![next, prev]
            } else {
                let inward = &curve[&v];
                debug_assert_eq!(inward.len(), 1, "one curve leaves each point of T's edges");
                vec![next, inward[0], prev]
            };
        }
        for (&v, nbrs) in &curve {
            if v < 3 || !rot[v as usize].is_empty() {
                continue;
            }
            rot[v as usize] = match crossing.get(&v).map(|c| &c[..]) {
                None => nbrs.clone(),
                Some([(b, nb), (c, nc)]) => {
                    let ccw = plane_det(&n_t, nb, nc) > 0;
                    if ccw { vec![b[0], c[0], b[1], c[1]] } else { vec![b[0], c[1], b[1], c[0]] }
                }
                Some(other) => unreachable!("a triple point crosses two segments, not {}", other.len()),
            };
        }
        // Faces: the next half-edge after u -> v is v -> w with w the neighbour before u around v (clockwise).
        let mut visited: Vec<Vec<bool>> = rot.iter().map(|r| vec![false; r.len()]).collect();
        let mut cycles = Vec::new();
        let exterior_start = (boundary[1], 0u32);
        let mut exterior = None;
        for u in 0..n as u32 {
            for i in 0..rot[u as usize].len() {
                if visited[u as usize][i] {
                    continue;
                }
                let mut cycle = Vec::new();
                let (mut a, mut k) = (u, i);
                let mut is_exterior = false;
                while !visited[a as usize][k] {
                    visited[a as usize][k] = true;
                    let b = rot[a as usize][k];
                    is_exterior |= (a, b) == exterior_start;
                    cycle.push(a);
                    let r = &rot[b as usize];
                    let j = r.iter().position(|&x| x == a).expect("mutual neighbours");
                    (a, k) = (b, (j + r.len() - 1) % r.len());
                }
                if is_exterior {
                    exterior = Some(cycle);
                } else {
                    cycles.push(cycle);
                }
            }
        }
        debug_assert!(exterior.is_some());
        // Components by union-find over the edges.
        let mut parent: Vec<u32> = (0..n as u32).collect();
        fn root(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                parent[x as usize] = parent[parent[x as usize] as usize];
                x = parent[x as usize];
            }
            x
        }
        for (u, r) in rot.iter().enumerate() {
            for &v in r {
                let (a, b) = (root(&mut parent, u as u32), root(&mut parent, v));
                if a != b {
                    parent[a.max(b) as usize] = a.min(b);
                }
            }
        }
        let component = cycles.iter().map(|c| root(&mut parent, c[0])).collect();
        let boundary = root(&mut parent, 0);
        Self { tri, verts, cycles, component, boundary }
    }

    /// The constrained Delaunay triangles of the sub-polygons on the given positions of the local vertices
    /// (counterclockwise seen from outside; `normal` is T's), or None when the rounded sub-polygons are not simple,
    /// nested as they should be or triangulable.
    pub fn triangulate(&self, frame: &PlaneFrame, positions: &[Point], normal: &[i128; 3]) -> Option<Vec<[u32; 3]>> {
        let p2: Vec<[i64; 2]> = positions.iter().map(|p| frame.project(p)).collect();
        let area: Vec<i128> = self.cycles.iter().map(|c| area2(c, &p2)).collect();
        // Each island has exactly one cycle of negative area, its outer boundary; every other cycle is a face.
        let mut islands: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        let mut faces = Vec::new();
        for (i, &c) in self.component.iter().enumerate() {
            if area[i] < 0 && c != self.boundary {
                islands.entry(c).or_default().push(i);
            } else if area[i] > 0 {
                faces.push(i);
            } else {
                return None;
            }
        }
        let components: std::collections::BTreeSet<u32> = self.component.iter().copied().filter(|&c| c != self.boundary).collect();
        if components.iter().any(|c| islands.get(c).map(|v| v.len()) != Some(1)) {
            return None;
        }
        // Each hole goes into the smallest face of another component that holds its first vertex.
        let mut holes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (&comp, outer) in &islands {
            let h = &self.cycles[outer[0]];
            let at = p2[h[0] as usize];
            let mut best: Option<usize> = None;
            for &f in &faces {
                if self.component[f] == comp {
                    continue;
                }
                match winding(&self.cycles[f], &p2, at) {
                    None => return None,
                    Some(0) => {}
                    Some(_) => {
                        if best.is_none_or(|b| area[f] < area[b]) {
                            best = Some(f);
                        }
                    }
                }
            }
            holes.entry(best?).or_default().push(outer[0]);
        }
        let mut out = Vec::new();
        for &f in &faces {
            let mut poly = self.cycles[f].clone();
            if let Some(hs) = holes.get(&f) {
                let mut hs: Vec<&Vec<u32>> = hs.iter().map(|&h| &self.cycles[h]).collect();
                // Rightmost holes first (the classic order), then by their first vertex.
                hs.sort_by_key(|h| (std::cmp::Reverse(h.iter().map(|&v| p2[v as usize]).max().unwrap()), h[0]));
                for i in 0..hs.len() {
                    if !bridge(&mut poly, hs[i], &hs[i + 1..], &p2) {
                        return None;
                    }
                }
            }
            ear_clip(poly, &p2, &mut out)?;
        }
        let fixed: BTreeSet<(u32, u32)> = self.cycles.iter().flat_map(|c| (0..c.len()).map(|i| (c[i].min(c[(i + 1) % c.len()]), c[i].max(c[(i + 1) % c.len()])))).collect();
        lawson(&mut out, &fixed, &p2, positions, normal);
        Some(out)
    }

}

/// Sign of the incircle determinant of a, b, c (counterclockwise) and d: +1 if d lies strictly inside their circle.
/// Exact: the coordinates are below 2^41 after translation, the lifted terms below 2^83 and their products below 2^166.
pub(super) fn incircle(a: [i64; 2], b: [i64; 2], c: [i64; 2], d: [i64; 2]) -> i32 {
    let rel = |p: [i64; 2]| [(p[0] - d[0]) as i128, (p[1] - d[1]) as i128];
    let (a, b, c) = (rel(a), rel(b), rel(c));
    let lift = |p: [i128; 2]| p[0] * p[0] + p[1] * p[1];
    let minor = |p: [i128; 2], q: [i128; 2]| p[0] * q[1] - p[1] * q[0];
    (I256::mul_i128(lift(a), minor(b, c)) - I256::mul_i128(lift(b), minor(a, c)) + I256::mul_i128(lift(c), minor(a, b))).signum()
}

/// Lawson flips to the constrained Delaunay triangulation in the projection: an edge not in `fixed` with triangles
/// (a, b, c) and (b, a, d) is flipped to (a, d, c), (d, b, c) while d lies strictly inside the circle of (a, b, c),
/// the quadrilateral is strictly convex and both new triangles face T's way and are not degenerate in 3D (item 2 of
/// the audit). Each flip makes the triangulation strictly more Delaunay, so the flips end.
pub(super) fn lawson(tris: &mut [[u32; 3]], fixed: &BTreeSet<(u32, u32)>, p: &[[i64; 2]], positions: &[Point], normal: &[i128; 3]) {
    let faces_way = |t: [u32; 3]| {
        let [a, b, c] = t.map(|v| positions[v as usize]);
        let n = triangle_normal(&a, &b, &c);
        n != [0; 3] && (0..3).fold(I256::ZERO, |acc, i| acc + I256::mul_i128(n[i], normal[i])).signum() > 0
    };
    loop {
        let mut by_edge: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for (i, t) in tris.iter().enumerate() {
            for k in 0..3 {
                by_edge.insert((t[k], t[(k + 1) % 3]), i);
            }
        }
        let mut flipped = false;
        'edges: for (&(a, b), &i) in &by_edge {
            if a > b || fixed.contains(&(a, b)) {
                continue;
            }
            let Some(&j) = by_edge.get(&(b, a)) else { continue };
            let c = tris[i].into_iter().find(|&v| v != a && v != b).unwrap();
            let d = tris[j].into_iter().find(|&v| v != a && v != b).unwrap();
            let (pa, pb, pc, pd) = (p[a as usize], p[b as usize], p[c as usize], p[d as usize]);
            if incircle(pa, pb, pc, pd) <= 0 || orient(pa, pd, pc) <= 0 || orient(pd, pb, pc) <= 0 {
                continue;
            }
            let (s, t) = ([a, d, c], [d, b, c]);
            if !faces_way(s) || !faces_way(t) {
                continue 'edges;
            }
            tris[i] = s;
            tris[j] = t;
            flipped = true;
            break;
        }
        if !flipped {
            return;
        }
    }
}

fn cross(o: [i64; 2], a: [i64; 2], b: [i64; 2]) -> i128 {
    (a[0] - o[0]) as i128 * (b[1] - o[1]) as i128 - (a[1] - o[1]) as i128 * (b[0] - o[0]) as i128
}

pub(super) fn orient(o: [i64; 2], a: [i64; 2], b: [i64; 2]) -> i32 {
    cross(o, a, b).signum() as i32
}

/// Twice the signed area of a cycle (shoelace, exact).
pub(super) fn area2(cycle: &[u32], p: &[[i64; 2]]) -> i128 {
    let n = cycle.len();
    (0..n).map(|i| cross([0, 0], p[cycle[i] as usize], p[cycle[(i + 1) % n] as usize])).sum()
}

fn on_closed_segment(a: [i64; 2], b: [i64; 2], x: [i64; 2]) -> bool {
    orient(a, b, x) == 0 && (0..2).all(|k| a[k].min(b[k]) <= x[k] && x[k] <= a[k].max(b[k]))
}

/// The winding number of a cycle around x, or None when x lies on it.
pub(super) fn winding(cycle: &[u32], p: &[[i64; 2]], x: [i64; 2]) -> Option<i32> {
    let n = cycle.len();
    let mut w = 0;
    for i in 0..n {
        let (a, b) = (p[cycle[i] as usize], p[cycle[(i + 1) % n] as usize]);
        if on_closed_segment(a, b, x) {
            return None;
        }
        if a[1] <= x[1] && x[1] < b[1] && orient(a, b, x) > 0 {
            w += 1;
        } else if b[1] <= x[1] && x[1] < a[1] && orient(a, b, x) < 0 {
            w -= 1;
        }
    }
    Some(w)
}

/// The closed segments meet.
pub(super) fn segments_meet(a: [i64; 2], b: [i64; 2], c: [i64; 2], d: [i64; 2]) -> bool {
    let (o1, o2, o3, o4) = (orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b));
    if o1 * o2 > 0 || o3 * o4 > 0 {
        return false;
    }
    if o1 == 0 && o2 == 0 {
        return on_closed_segment(a, b, c) || on_closed_segment(a, b, d) || on_closed_segment(c, d, a) || on_closed_segment(c, d, b);
    }
    true
}

/// Direction w from v lies strictly inside the angle of a cycle with its face on the left: the counterclockwise sweep
/// from v -> next to v -> prev.
fn locally_inside(v: [i64; 2], prev: [i64; 2], next: [i64; 2], w: [i64; 2]) -> bool {
    let turn = orient(v, next, prev);
    let (a, b) = (orient(v, next, w), orient(v, w, prev));
    if turn > 0 {
        a > 0 && b > 0
    } else if turn < 0 {
        a > 0 || b > 0
    } else if (next[0] - v[0]) as i128 * (prev[0] - v[0]) as i128 + (next[1] - v[1]) as i128 * (prev[1] - v[1]) as i128 > 0 {
        // A spike (next and prev in one direction): every other direction.
        !(a == 0 && (next[0] - v[0]) as i128 * (w[0] - v[0]) as i128 + (next[1] - v[1]) as i128 * (w[1] - v[1]) as i128 > 0)
    } else {
        a > 0
    }
}

/// The segment from x to y meets no edge of the polygons except at points equal to x or y, and does not run along an
/// edge from one of them.
fn clear(x: [i64; 2], y: [i64; 2], polys: &[&[u32]], p: &[[i64; 2]]) -> bool {
    for poly in polys {
        let n = poly.len();
        for i in 0..n {
            let (a, b) = (p[poly[i] as usize], p[poly[(i + 1) % n] as usize]);
            let ends = [a == x || a == y, b == x || b == y];
            match ends {
                [false, false] => {
                    if segments_meet(x, y, a, b) {
                        return false;
                    }
                }
                [true, true] => {}
                _ => {
                    // One end shared: the edge must not overlap the segment along its line.
                    let (shared, other) = if ends[0] { (a, b) } else { (b, a) };
                    let far = if shared == x { y } else { x };
                    if orient(x, y, other) == 0 && (other[0] - shared[0]) as i128 * (far[0] - shared[0]) as i128 + (other[1] - shared[1]) as i128 * (far[1] - shared[1]) as i128 > 0 {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// Joins a hole (a cycle with the face on its left) to the polygon by a bridge from one of its vertices to a polygon
/// vertex that sees it; `rest` are the holes not joined yet.
pub(super) fn bridge(poly: &mut Vec<u32>, hole: &[u32], rest: &[&Vec<u32>], p: &[[i64; 2]]) -> bool {
    let mut from: Vec<usize> = (0..hole.len()).collect();
    from.sort_by_key(|&i| (std::cmp::Reverse(p[hole[i] as usize]), i));
    for &hi in &from {
        let m = p[hole[hi] as usize];
        let hn = hole.len();
        let (hprev, hnext) = (p[hole[(hi + hn - 1) % hn] as usize], p[hole[(hi + 1) % hn] as usize]);
        let mut to: Vec<usize> = (0..poly.len()).collect();
        let d2 = |q: [i64; 2]| ((q[0] - m[0]) as i128).pow(2) + ((q[1] - m[1]) as i128).pow(2);
        to.sort_by_key(|&i| (d2(p[poly[i] as usize]), i));
        for &pi in &to {
            let q = p[poly[pi] as usize];
            if q == m {
                continue;
            }
            let n = poly.len();
            let (prev, next) = (p[poly[(pi + n - 1) % n] as usize], p[poly[(pi + 1) % n] as usize]);
            if !locally_inside(q, prev, next, m) || !locally_inside(m, hprev, hnext, q) {
                continue;
            }
            let mut polys: Vec<&[u32]> = vec![&poly[..], hole];
            polys.extend(rest.iter().map(|h| h.as_slice()));
            if !clear(q, m, &polys, p) {
                continue;
            }
            let mut joined = poly[..=pi].to_vec();
            joined.extend(hole[hi..].iter().chain(&hole[..=hi]));
            joined.push(poly[pi]);
            joined.extend(&poly[pi + 1..]);
            *poly = joined;
            return true;
        }
    }
    false
}

/// Ear clipping of a (weakly) simple counterclockwise polygon: an ear is a strictly convex corner whose closed
/// triangle holds no other vertex (other than copies of its corners) and whose diagonal meets no other edge.
pub(super) fn ear_clip(mut poly: Vec<u32>, p: &[[i64; 2]], out: &mut Vec<[u32; 3]>) -> Option<()> {
    while poly.len() > 3 {
        let n = poly.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
            let (pa, pb, pc) = (p[a as usize], p[b as usize], p[c as usize]);
            if orient(pa, pb, pc) <= 0 {
                return false;
            }
            let inside = poly.iter().any(|&r| {
                let pr = p[r as usize];
                pr != pa && pr != pb && pr != pc && orient(pa, pb, pr) >= 0 && orient(pb, pc, pr) >= 0 && orient(pc, pa, pr) >= 0
            });
            if inside {
                return false;
            }
            (0..n).all(|j| {
                let (r, s) = (p[poly[j] as usize], p[poly[(j + 1) % n] as usize]);
                [pa, pb, pc].contains(&r) || [pa, pb, pc].contains(&s) || !segments_meet(pa, pc, r, s)
            })
        })?;
        out.push([poly[(ear + n - 1) % n], poly[ear], poly[(ear + 1) % n]]);
        poly.remove(ear);
    }
    let [a, b, c] = [poly[0], poly[1], poly[2]];
    if orient(p[a as usize], p[b as usize], p[c as usize]) <= 0 {
        return None;
    }
    out.push([a, b, c]);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_with_a_hole_is_bridged_and_clipped() {
        // Outer square counterclockwise (0..4), a hole clockwise (4..8).
        let p = vec![[0, 0], [10, 0], [10, 10], [0, 10], [3, 3], [3, 6], [6, 6], [6, 3]];
        let mut poly = vec![0, 1, 2, 3];
        assert!(bridge(&mut poly, &[4, 5, 6, 7], &[], &p));
        let mut out = Vec::new();
        ear_clip(poly, &p, &mut out).unwrap();
        assert_eq!(out.len(), 8);
        let total: i128 = out.iter().map(|t| cross(p[t[0] as usize], p[t[1] as usize], p[t[2] as usize])).sum();
        assert_eq!(total, 2 * (100 - 9));
        assert!(out.iter().all(|t| orient(p[t[0] as usize], p[t[1] as usize], p[t[2] as usize]) > 0));
    }

    #[test]
    fn collinear_runs_are_clipped_without_flat_triangles() {
        let p = vec![[0, 0], [2, 0], [4, 0], [6, 0], [3, 5]];
        let mut out = Vec::new();
        ear_clip(vec![0, 1, 2, 3, 4], &p, &mut out).unwrap();
        assert_eq!(out.len(), 3);
        assert!(out.iter().all(|t| orient(p[t[0] as usize], p[t[1] as usize], p[t[2] as usize]) > 0));
        // A self-crossing bow tie has no ears to the end.
        let bow = vec![[0, 0], [4, 4], [4, 0], [0, 4]];
        assert!(ear_clip(vec![0, 1, 2, 3], &bow, &mut Vec::new()).is_none());
    }

    #[test]
    fn incircle_and_lawson_flips() {
        assert_eq!(incircle([0, 0], [10, 0], [0, 10], [9, 9]), 1);
        assert_eq!(incircle([0, 0], [10, 0], [0, 10], [11, 11]), -1);
        assert_eq!(incircle([0, 0], [10, 0], [0, 10], [10, 10]), 0);
        // Exact near the limits of the grid: a huge circle and a point one unit inside or outside it.
        let s = 1i64 << 40;
        assert_eq!(incircle([0, 0], [s, 0], [s, s], [0, s - 1]), 1);
        assert_eq!(incircle([0, 0], [s, 0], [s, s], [-1, s]), -1);
        // a, b with a flat c above and d below inside the circle of a, b, c: the edge ab flips to cd unless it is fixed.
        let p = [[0, 0], [10, 0], [5, 1], [5, -1]];
        let positions: Vec<Point> = p.iter().map(|q| [q[0], q[1], 0]).collect();
        let frame = PlaneFrame::from_normal([0, 0, 1]).unwrap();
        assert!(positions.iter().zip(&p).all(|(x, q)| frame.project(x) == *q));
        let mut tris = [[0, 1, 2], [1, 0, 3]];
        lawson(&mut tris, &BTreeSet::new(), &p, &positions, &[0, 0, 1]);
        assert_eq!(tris, [[0, 3, 2], [3, 1, 2]]);
        let mut kept = [[0, 1, 2], [1, 0, 3]];
        lawson(&mut kept, &BTreeSet::from([(0, 1)]), &p, &positions, &[0, 0, 1]);
        assert_eq!(kept, [[0, 1, 2], [1, 0, 3]]);
    }

    #[test]
    fn winding_numbers() {
        let p = vec![[0, 0], [10, 0], [10, 10], [0, 10]];
        assert_eq!(winding(&[0, 1, 2, 3], &p, [5, 5]), Some(1));
        assert_eq!(winding(&[3, 2, 1, 0], &p, [5, 5]), Some(-1));
        assert_eq!(winding(&[0, 1, 2, 3], &p, [15, 5]), Some(0));
        assert_eq!(winding(&[0, 1, 2, 3], &p, [10, 5]), None);
        assert_eq!(area2(&[0, 1, 2, 3], &p), 200);
    }
}
