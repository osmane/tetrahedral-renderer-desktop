//! The triangulation of a cluster on the rounded points (T5.10a3a; docs/mimari/kesin-temas.md "4. Kesişim katmanı",
//! "Üçgenin bölünmesi genelleşir"): the constrained Delaunay triangulation of its planar graph and the members that
//! cover each triangle.
//!
//! 1. Projection. The nodes are projected along the dropped axis of the first member's normal (`PlaneFrame`), so that
//!    counterclockwise is counterclockwise seen from the tip of that normal. Two nodes at one projected place fail.
//! 2. The nodes are triangulated in lexicographic order: the first node off the line of the first ones is joined to
//!    them, every later node to the hull edges it sees strictly.
//! 3. Each edge of the graph is inserted by flipping the edges that cross it, found by a walk from one of its ends; a
//!    crossing edge is flipped when its quadrilateral is strictly convex and queued again otherwise. A node in the open
//!    inside of the edge or a crossing constraint fails.
//! 4. Lawson flips, as in `split`: an edge that is no constraint flips while the opposite node lies strictly inside
//!    the circle (exact incircle), the quadrilateral is strictly convex and both new triangles face the cluster's way
//!    in 3D (item 2 of the audit). The result is the constrained Delaunay triangulation of the nodes and constraints.
//! 5. Members. A member covers the triangles reached from the sides of its boundary edges without crossing them. A
//!    member that leaks across its boundary or reaches the hull fails. Triangles no member covers lie outside the
//!    cluster and are dropped; every kept triangle must face the cluster's way in 3D.
//!
//! Every decision is an exact orientation or incircle of projected grid points. A failure is a failure of the audit on
//! this grid (docs/mimari/ic-ice-gecme.md "5."), never a guess.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::Scene;
use super::cluster::{Cluster, Node};
use super::split::{incircle, orient};
use crate::grid::Point;
use crate::predicates::{I256, PlaneFrame, triangle_normal};

/// A cluster's triangulation on one grid (T5.10a3a).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tiling {
    /// The position of each node of the cluster on the grid: vertices where they are, other points rounded.
    pub positions: Vec<Point>,
    /// The triangles on the cluster's nodes, counterclockwise seen from the tip of the first member's outward normal;
    /// each starts at its least node, and they are ascending.
    pub triangles: Vec<[u32; 3]>,
    /// The members that cover each triangle (indices into `Cluster::members`), ascending, never empty.
    pub covers: Vec<Vec<u32>>,
}

/// A triangulation of projected points: its counterclockwise triangles and the triangle of each directed edge.
struct Cdt<'a> {
    p: &'a [[i64; 2]],
    tris: Vec<[u32; 3]>,
    at: BTreeMap<(u32, u32), usize>,
}

fn third(t: [u32; 3], a: u32, b: u32) -> u32 {
    t.into_iter().find(|&v| v != a && v != b).expect("a triangle has a third corner")
}

impl<'a> Cdt<'a> {
    fn pt(&self, v: u32) -> [i64; 2] {
        self.p[v as usize]
    }

    fn add(&mut self, t: [u32; 3]) {
        let i = self.tris.len();
        self.tris.push(t);
        for k in 0..3 {
            let old = self.at.insert((t[k], t[(k + 1) % 3]), i);
            debug_assert!(old.is_none(), "a directed edge in two triangles");
        }
    }

    /// Step 2: the nodes joined in lexicographic order.
    fn sweep(p: &'a [[i64; 2]]) -> Result<Self, String> {
        let n = p.len();
        let mut order: Vec<u32> = (0..n as u32).collect();
        order.sort_by_key(|&i| (p[i as usize], i));
        if order.windows(2).any(|w| p[w[0] as usize] == p[w[1] as usize]) {
            return Err("two nodes are at one place in the projection".into());
        }
        let mut cdt = Cdt { p, tris: Vec::new(), at: BTreeMap::new() };
        let mut m = 2;
        while m < n && orient(p[order[0] as usize], p[order[1] as usize], p[order[m] as usize]) == 0 {
            m += 1;
        }
        if m >= n {
            return Err("the nodes are collinear".into());
        }
        let apex = order[m];
        let left = orient(p[order[0] as usize], p[order[1] as usize], p[apex as usize]) > 0;
        for w in order[..m].windows(2) {
            cdt.add(if left { [w[0], w[1], apex] } else { [w[1], w[0], apex] });
        }
        // The hull counterclockwise; it may hold collinear nodes.
        let mut hull: Vec<u32> = order[..m].to_vec();
        if !left {
            hull.reverse();
        }
        hull.push(apex);
        for &q in &order[m + 1..] {
            let h = hull.len();
            let sees = |i: usize| orient(p[hull[i % h] as usize], p[hull[(i + 1) % h] as usize], p[q as usize]) < 0;
            // The lexicographically last node lies outside the hull and sees one run of its edges.
            let first = (0..h).find(|&i| sees(i) && !sees(i + h - 1)).ok_or("a node sees no hull edge")?;
            let mut r = 0;
            while r < h && sees(first + r) {
                cdt.add([hull[(first + r + 1) % h], hull[(first + r) % h], q]);
                r += 1;
            }
            if r == h {
                return Err("a node sees every hull edge".into());
            }
            hull.rotate_left(first);
            hull.splice(1..r, [q]);
        }
        Ok(cdt)
    }

    /// Flips the edge a-b of the triangles (a, b, c) and (b, a, d) to (a, d, c), (d, b, c).
    fn flip(&mut self, a: u32, b: u32) {
        let (t, s) = (self.at[&(a, b)], self.at[&(b, a)]);
        let (c, d) = (third(self.tris[t], a, b), third(self.tris[s], b, a));
        for e in [(a, b), (b, c), (c, a), (b, a), (a, d), (d, b)] {
            self.at.remove(&e);
        }
        self.tris[t] = [a, d, c];
        self.tris[s] = [d, b, c];
        for (i, tri) in [(t, [a, d, c]), (s, [d, b, c])] {
            for k in 0..3 {
                self.at.insert((tri[k], tri[(k + 1) % 3]), i);
            }
        }
    }

    /// The quadrilateral of the edge a-b is strictly convex: the flip is valid.
    fn flippable(&self, a: u32, b: u32) -> Option<(u32, u32)> {
        let (c, d) = (third(self.tris[self.at[&(a, b)]], a, b), third(self.tris[*self.at.get(&(b, a))?], b, a));
        (orient(self.pt(a), self.pt(d), self.pt(c)) > 0 && orient(self.pt(d), self.pt(b), self.pt(c)) > 0).then_some((c, d))
    }

    /// The edges that cross the segment a-b in order from a, each with its end right of a -> b first; fails if a node
    /// lies in the segment's open inside.
    fn crossings(&self, a: u32, b: u32) -> Result<Vec<(u32, u32)>, String> {
        let (pa, pb) = (self.pt(a), self.pt(b));
        let side = |v: u32| orient(pa, pb, self.pt(v));
        let ahead = |v: u32| {
            let (q, w) = (self.pt(v), pb);
            (q[0] - pa[0]) as i128 * (w[0] - pa[0]) as i128 + (q[1] - pa[1]) as i128 * (w[1] - pa[1]) as i128 > 0
        };
        let on_segment = || Err::<Vec<(u32, u32)>, String>("a node lies inside a constraint".into());
        let mut start = None;
        for (&(_, x), &t) in self.at.range((a, 0)..=(a, u32::MAX)) {
            let y = third(self.tris[t], a, x);
            if side(x) == 0 && ahead(x) {
                return on_segment();
            }
            if side(x) < 0 && side(y) > 0 {
                start = Some((x, y));
                break;
            }
        }
        let (mut x, mut y) = start.ok_or("a constraint leaves its end outside the triangulation")?;
        let mut out = vec![(x, y)];
        loop {
            let t = *self.at.get(&(y, x)).ok_or("a constraint leaves the triangulation")?;
            let z = third(self.tris[t], y, x);
            if z == b {
                return Ok(out);
            }
            match side(z) {
                0 => return on_segment(),
                s if s < 0 => x = z,
                _ => y = z,
            }
            out.push((x, y));
        }
    }

    /// Step 3: the constraint a-b by flips; `fixed` are the constraints inserted before.
    fn insert(&mut self, a: u32, b: u32, fixed: &BTreeSet<(u32, u32)>) -> Result<(), String> {
        if self.at.contains_key(&(a, b)) || self.at.contains_key(&(b, a)) {
            return Ok(());
        }
        let (pa, pb) = (self.pt(a), self.pt(b));
        let crosses = |c: [i64; 2], d: [i64; 2]| orient(pa, pb, c) * orient(pa, pb, d) < 0 && orient(c, d, pa) * orient(c, d, pb) < 0;
        let mut queue: VecDeque<(u32, u32)> = self.crossings(a, b)?.into();
        let mut idle = 0;
        while let Some((u, v)) = queue.pop_front() {
            if fixed.contains(&(u.min(v), u.max(v))) {
                return Err("two constraints cross".into());
            }
            match self.flippable(u, v) {
                Some((c, d)) => {
                    self.flip(u, v);
                    idle = 0;
                    if crosses(self.pt(c), self.pt(d)) {
                        queue.push_back((c, d));
                    }
                }
                None => {
                    queue.push_back((u, v));
                    idle += 1;
                    if idle > queue.len() {
                        return Err("no crossing edge of a constraint flips".into());
                    }
                }
            }
        }
        if self.at.contains_key(&(a, b)) || self.at.contains_key(&(b, a)) { Ok(()) } else { Err("a constraint is not an edge after its flips".into()) }
    }

    /// Step 4: Lawson flips of the edges that are no constraint while `ok` holds for both new triangles.
    fn lawson(&mut self, fixed: &BTreeSet<(u32, u32)>, ok: &dyn Fn([u32; 3]) -> bool) {
        let mut stack: Vec<(u32, u32)> = self.at.keys().filter(|&&(a, b)| a < b).copied().collect();
        stack.reverse();
        while let Some((a, b)) = stack.pop() {
            if fixed.contains(&(a, b)) || !self.at.contains_key(&(a, b)) {
                continue;
            }
            let Some((c, d)) = self.flippable(a, b) else { continue };
            if incircle(self.pt(a), self.pt(b), self.pt(c), self.pt(d)) <= 0 || !ok([a, d, c]) || !ok([d, b, c]) {
                continue;
            }
            self.flip(a, b);
            for (u, v) in [(a, d), (d, b), (b, c), (c, a)] {
                stack.push((u.min(v), u.max(v)));
            }
        }
    }
}

/// The triangulation of one cluster with its points at `points` (one position per point id), or why it fails.
pub(super) fn tile(scene: &Scene, cluster: &Cluster, points: &[Point]) -> Result<Tiling, String> {
    let (o, f) = cluster.members[0];
    let normal = scene.plane((o, scene.surfaces[o as usize].facets[f as usize].triangles[0])).normal;
    let frame = PlaneFrame::from_normal(normal).expect("a facet is not degenerate");
    let positions: Vec<Point> = cluster
        .nodes
        .iter()
        .map(|n| match *n {
            Node::Point(p) => points[p as usize],
            Node::Own { object, vertex } => scene.surfaces[object as usize].vertices[vertex as usize],
        })
        .collect();
    let p: Vec<[i64; 2]> = positions.iter().map(|x| frame.project(x)).collect();
    let mut cdt = Cdt::sweep(&p)?;
    let mut fixed = BTreeSet::new();
    for e in &cluster.edges {
        let [a, b] = e.ends;
        cdt.insert(a, b, &fixed)?;
        fixed.insert((a, b));
    }
    let faces_way = |t: [u32; 3]| {
        let [a, b, c] = t.map(|v| positions[v as usize]);
        let n = triangle_normal(&a, &b, &c);
        (0..3).fold(I256::ZERO, |acc, i| acc + I256::mul_i128(n[i], normal[i])).signum() > 0
    };
    cdt.lawson(&fixed, &faces_way);
    // Step 5: the members' boundaries and the directed edges whose triangles lie on their sides.
    let m = cluster.members.len();
    let mut bound: Vec<BTreeSet<(u32, u32)>> = vec![BTreeSet::new(); m];
    let mut seeds: Vec<Vec<(u32, u32)>> = vec![Vec::new(); m];
    for e in &cluster.edges {
        let [x, y] = e.ends;
        for &(mi, left) in &e.bounds {
            bound[mi as usize].insert((x, y));
            seeds[mi as usize].push(if left { (x, y) } else { (y, x) });
        }
    }
    let mut covers: Vec<Vec<u32>> = vec![Vec::new(); cdt.tris.len()];
    for mi in 0..m {
        let mut seen = vec![false; cdt.tris.len()];
        let mut stack: Vec<usize> = Vec::new();
        for d in &seeds[mi] {
            stack.push(*cdt.at.get(d).ok_or("a member lies outside the triangulation")?);
        }
        while let Some(t) = stack.pop() {
            if seen[t] {
                continue;
            }
            seen[t] = true;
            covers[t].push(mi as u32);
            let tri = cdt.tris[t];
            for k in 0..3 {
                let (u, v) = (tri[k], tri[(k + 1) % 3]);
                if bound[mi].contains(&(u.min(v), u.max(v))) {
                    continue;
                }
                match cdt.at.get(&(v, u)) {
                    Some(&w) => stack.push(w),
                    None => return Err("a member reaches the hull across no boundary of its own".into()),
                }
            }
        }
        if seeds[mi].iter().any(|&(x, y)| cdt.at.get(&(y, x)).is_some_and(|&w| seen[w])) {
            return Err("a member covers both sides of its boundary".into());
        }
    }
    let mut kept: Vec<([u32; 3], Vec<u32>)> = Vec::new();
    for (t, c) in cdt.tris.iter().zip(covers) {
        if c.is_empty() {
            continue;
        }
        if !faces_way(*t) {
            return Err("a triangle is degenerate or turned in 3D".into());
        }
        let r = (0..3).min_by_key(|&k| t[k]).unwrap();
        kept.push(([t[r], t[(r + 1) % 3], t[(r + 2) % 3]], c));
    }
    kept.sort();
    let (triangles, covers) = kept.into_iter().unzip();
    Ok(Tiling { positions, triangles, covers })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area2(p: &[[i64; 2]], t: &[u32; 3]) -> i128 {
        let [a, b, c] = t.map(|v| p[v as usize]);
        (b[0] - a[0]) as i128 * (c[1] - a[1]) as i128 - (b[1] - a[1]) as i128 * (c[0] - a[0]) as i128
    }

    /// A valid triangulation: positive triangles, each directed edge once, covering the hull's area.
    fn check(cdt: &Cdt, hull_area2: i128) {
        assert!(cdt.tris.iter().all(|t| area2(cdt.p, t) > 0));
        assert_eq!(cdt.at.len(), 3 * cdt.tris.len());
        assert_eq!(cdt.tris.iter().map(|t| area2(cdt.p, t)).sum::<i128>(), hull_area2);
    }

    #[test]
    fn the_sweep_triangulates_collinear_runs_and_flat_hulls() {
        // A collinear run first, then nodes on the extension of hull edges.
        let p = [[0, 0], [0, 2], [0, 4], [3, 1], [6, 0], [6, 4], [9, 2]];
        let cdt = Cdt::sweep(&p).unwrap();
        // The hull (0,0), (6,0), (9,2), (6,4), (0,4): twice its area by the shoelace.
        check(&cdt, 2 * 30);
        assert!(Cdt::sweep(&[[0, 0], [1, 1], [2, 2]]).is_err());
        assert!(Cdt::sweep(&[[0, 0], [1, 1], [0, 0], [3, 0]]).is_err());
    }

    #[test]
    fn constraints_are_inserted_by_flips() {
        // A square grid of nodes; the constraint from one corner to the opposite runs through a node and fails, a
        // knight's move does not.
        let mut p = Vec::new();
        for x in 0..4 {
            for y in 0..4 {
                p.push([x * 10, y * 10 + x]);
            }
        }
        let mut cdt = Cdt::sweep(&p).unwrap();
        let fixed = BTreeSet::new();
        cdt.insert(0, 9, &fixed).unwrap();
        assert!(cdt.at.contains_key(&(0, 9)) || cdt.at.contains_key(&(9, 0)));
        cdt.insert(3, 13, &BTreeSet::from([(0, 9)])).unwrap();
        // A constraint crossing an inserted one fails.
        assert!(cdt.insert(1, 4, &BTreeSet::from([(0, 9), (3, 13)])).is_err());
        let total: i128 = cdt.tris.iter().map(|t| area2(&p, t)).sum();
        assert!(cdt.tris.iter().all(|t| area2(&p, t) > 0) && total > 0);
        // Collinear nodes: (0,0), (10,10), (20,20) with others around.
        let q = [[0, 0], [10, 10], [20, 20], [0, 20], [20, 0]];
        let mut cdt = Cdt::sweep(&q).unwrap();
        assert!(cdt.insert(0, 2, &BTreeSet::new()).is_err(), "a node inside the constraint");
    }

    #[test]
    fn lawson_reaches_the_delaunay_triangulation() {
        // Four nodes of a thin rhombus: the short diagonal is Delaunay.
        let p = [[0, 0], [10, -1], [20, 0], [10, 1]];
        let mut cdt = Cdt::sweep(&p).unwrap();
        cdt.lawson(&BTreeSet::new(), &|_| true);
        assert!(cdt.at.contains_key(&(1, 3)) || cdt.at.contains_key(&(3, 1)));
        // Fixed, the long diagonal stays.
        let mut cdt = Cdt::sweep(&p).unwrap();
        cdt.insert(0, 2, &BTreeSet::new()).unwrap();
        cdt.lawson(&BTreeSet::from([(0, 2)]), &|_| true);
        assert!(cdt.at.contains_key(&(0, 2)) || cdt.at.contains_key(&(2, 0)));
        check(&cdt, 2 * 20);
    }
}
