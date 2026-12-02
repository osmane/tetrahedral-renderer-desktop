//! The envelope boundary of a gap (T6.22a, K67; docs/mimari/yarik-zarfi.md): the object keeps clear of the envelope
//! of its walls, E = ∪ (T ⊕ C_w) over the walls' triangles T, C_w the axis-aligned cube of half side w. Its output is
//! a `Gapped`, as the cell boundary's (`intersect::gapped`), and a pure function of the surfaces and of the settings.
//!
//! - *The cut* (the paper's way (b), "4."): a triangle that meets E is cut into the cells of its midpoint lattice at a
//!   level at which a cell is no larger than w (`Envelope::finer` levels more), and the cells that meet E are left
//!   out. They are found by rows (T6.23b, "14.1", "14.2"): the separating axes of a cell and a wall piece (a wall
//!   triangle, or the whole convex facet it lies in: `Piece`) are linear forms in the lattice coordinates (`Facing`),
//!   and in a row the cells that meet a piece are one run. The cell search of T6.22b (the cells split down from the
//!   triangle, each tested with `within`) is the rows' oracle (`enveloped_by_cells`). Only the boundary of the kept
//!   cells goes out: their inner corners do not.
//! - *Chords* (`Envelope::chords`): between two corners of the cut on the triangle's edges, the cut runs straight
//!   from a corner to the farthest later one whose path lies on the chord's right (the kept part on its left), at
//!   most a cell deep, and whose chord and pocket meet no other part of the boundary. A chord only takes kept area
//!   away, so the kept part stays a union of cells clear of E.
//! - *The triangulation* ("5."): the kept part of a triangle is triangulated from its boundary (ears, holes joined by
//!   bridges, Lawson flips to the constrained Delaunay triangulation; `split`). With `Envelope::per_facet` (the
//!   default since T6.23c, K72) the kept part of a whole facet is (the input triangle (b)): the cut takes no corner on
//!   a facet's inner edges, and a kept triangle names the input triangle that holds its centroid; for drawing the kept
//!   triangles are clipped by the input triangles (`intersect::drawn`). Without it each input triangle's kept part is
//!   triangulated alone (a; T6.22b).
//!
//! Every vertex is a point of a triangle's lattice: a grid point in the triangle's plane (the posed vertices are
//! multiples of 2^16 and the level is at most 16). Nothing bends, nothing is rounded. "Meets E" is exact (`within`),
//! so every kept triangle is clear of E: farther than w from every wall in L∞, and touching none.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use super::bvh::{Aabb, Bvh};
use super::gap::{Gapped, Tri, assemble, between, corners};
use super::split::{area2, bridge, ear_clip, lawson, orient, segments_meet, winding};
use crate::grid::{MAX_DEPTH, Point};
use crate::predicates::PlaneFrame;
use crate::surface::{OUTLINE_CORNERS, Surface, convex_outline};

/// The settings of the envelope boundary (docs/mimari/yarik-zarfi.md "4.", "5.", "9.").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Envelope {
    /// w: half the side of the cube swept along the walls, in grid units (at least 1).
    pub width: i64,
    /// Levels of a cut triangle's lattice beyond the coarsest one whose cells are no larger than w (L∞).
    pub finer: u32,
    /// The cut runs in chords between its corners.
    pub chords: bool,
    /// The kept part of a facet is triangulated as a whole (the input triangle (b); the default, K72), not each input
    /// triangle's (a).
    pub per_facet: bool,
}

impl Envelope {
    /// The settings of the gap mode at a width (K72): chords, one triangulation per facet.
    pub fn new(width: i64) -> Self {
        Envelope { width: width.max(1), finer: 0, chords: true, per_facet: true }
    }
}

/// The phases of `enveloped`, in order (the profile of T6.23a; docs/mimari/yarik-zarfi-olcum.md): `enveloped_until`
/// stops after one of them, and the caller times a run to each (the core reads no clock).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EnvelopePhase {
    /// The walls' triangles in a box tree, and the convexity of their facets (`Near::of`).
    Walls,
    /// The triangles that meet the envelope, and the cells of each that do.
    Search,
    /// The boundary of each cut triangle's kept part: its unit steps chained into cycles, the straight runs merged.
    Boundary,
    /// The chords of each cut triangle's cycles.
    Chords,
    /// The neighbours' corners on the edges, and the kept parts triangulated.
    Triangulation,
    /// The surface assembled: the whole build.
    Assembly,
}

/// What a build looked at (T6.23a): the walls' triangles; the cut triangles; the wall triangles within w of a cut
/// triangle, summed over them; the cells looked at and the cell tests for them (the cell search), or the rows looked
/// at (a row of a near wall and a kind of cell) and the cells tested whole at the ends of their runs (the rows,
/// T6.23b); the corners of the cut triangles' cycles after the chords.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnvelopeCounts {
    pub walls: u64,
    pub cut: u64,
    pub near: u64,
    pub cells: u64,
    pub tests: u64,
    pub corners: u64,
}

/// Whether the closed triangles c and t come within L∞ distance w (w ≥ 1): c meets t ⊕ [-w, w]^3. Exact: the
/// separating axes of the Minkowski difference c − t (its face normals and edge directions) against the cube's; the
/// coordinates are grid coordinates below 2^41, the axes below 2^82 and the projections below 2^124. The axes are
/// exact (i128); the projections go through an f64 filter whose error bound is three times the worst case, and an
/// axis the filter cannot decide is projected again in i128 (T6.22b).
pub fn within(c: &Tri, t: &Tri, w: i64) -> bool {
    within_by(c, t, w, true)
}

/// `within` with the f64 filter or without it (`filtered`): the same answer, the test's oracle.
fn within_by(c: &Tri, t: &Tri, w: i64, filtered: bool) -> bool {
    for k in 0..3 {
        let (clo, chi) = (c.iter().map(|p| p[k]).min().unwrap(), c.iter().map(|p| p[k]).max().unwrap());
        let (tlo, thi) = (t.iter().map(|p| p[k]).min().unwrap(), t.iter().map(|p| p[k]).max().unwrap());
        if clo > thi + w || tlo > chi + w {
            return false;
        }
    }
    // Differences of grid points are below 2^41: exact in i64 and in f64.
    let sub = |a: Point, b: Point| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let d: [[i64; 3]; 9] = std::array::from_fn(|k| sub(c[k / 3], t[k % 3]));
    let ec = [sub(c[1], c[0]), sub(c[2], c[1]), sub(c[0], c[2])];
    let et = [sub(t[1], t[0]), sub(t[2], t[1]), sub(t[0], t[2])];
    let exact = |x: [i64; 3], y: [i64; 3]| {
        let (x, y) = (x.map(|v| v as i128), y.map(|v| v as i128));
        let a = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
        if a == [0; 3] {
            return false;
        }
        let r = w as i128 * (a[0].abs() + a[1].abs() + a[2].abs());
        let (mut lo, mut hi) = (i128::MAX, i128::MIN);
        for p in &d {
            let s = a[0] * p[0] as i128 + a[1] * p[1] as i128 + a[2] * p[2] as i128;
            lo = lo.min(s);
            hi = hi.max(s);
        }
        lo > r || hi < -r
    };
    // The filter: the axis a = x × y and the projections in f64. With A_k = |x_i y_j| + |x_j y_i| and D_k the largest
    // |d_k|, an axis component is off by at most 3u A_k, a projection by 7u Σ A_k D_k, the radius by 3u w Σ A_k + 4u r,
    // and lo − r adds u (|lo| + r): below 13u Σ A_k (D_k + w); the bound is 16ε = 32u times it. An axis that rounds to
    // zero, and one the bound cannot decide, is computed again in i128.
    let df: [[f64; 3]; 9] = d.map(|p| p.map(|v| v as f64));
    let most: [f64; 3] = std::array::from_fn(|k| df.iter().map(|p| p[k].abs()).fold(0.0, f64::max));
    let wf = w as f64;
    let apart = |x: [i64; 3], y: [i64; 3]| {
        if !filtered {
            return exact(x, y);
        }
        let (xf, yf) = (x.map(|v| v as f64), y.map(|v| v as f64));
        let p = [xf[1] * yf[2], xf[2] * yf[0], xf[0] * yf[1]];
        let q = [xf[2] * yf[1], xf[0] * yf[2], xf[1] * yf[0]];
        let a = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
        if a == [0.0; 3] {
            return exact(x, y);
        }
        let r = wf * (a[0].abs() + a[1].abs() + a[2].abs());
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for e in &df {
            let s = a[0] * e[0] + a[1] * e[1] + a[2] * e[2];
            lo = lo.min(s);
            hi = hi.max(s);
        }
        let big: f64 = (0..3).map(|k| (p[k].abs() + q[k].abs()) * (most[k] + wf)).sum();
        let bound = 16.0 * f64::EPSILON * big;
        if lo - r > bound || hi + r < -bound {
            true
        } else if lo - r < -bound && hi + r > bound {
            false
        } else {
            exact(x, y)
        }
    };
    if apart(ec[0], ec[1]) || apart(et[0], et[1]) {
        return false;
    }
    if ec.iter().any(|&e| et.iter().any(|&f| apart(e, f))) {
        return false;
    }
    let axes = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];
    !ec.iter().chain(&et).any(|&e| axes.iter().any(|&a| apart(a, e)))
}

/// The walls' triangles in a box tree, and the width of their envelope.
struct Near {
    triangles: Vec<Tri>,
    /// The convex facet of the walls each triangle lies in (numbered across the walls), or `u32::MAX`.
    convex: Vec<u32>,
    tree: Bvh,
    w: i64,
}

impl Near {
    fn of(surfaces: &[&Surface], w: i64) -> Self {
        let triangles: Vec<Tri> = surfaces.iter().flat_map(|s| (0..s.triangles.len()).map(move |t| corners(s, t))).collect();
        let mut convex_of = Vec::with_capacity(triangles.len());
        let mut next = 0u32;
        for s in surfaces {
            let group: Vec<u32> = (0..s.facets.len()).map(|f| if convex_outline(s, f).is_some() { next += 1; next - 1 } else { u32::MAX }).collect();
            convex_of.extend(s.facet_of.iter().map(|&f| group[f as usize]));
        }
        let tree = Bvh::new(triangles.iter().map(|t| Aabb::of(t)).collect());
        Near { triangles, convex: convex_of, tree, w }
    }

    /// Whether the closed triangle meets the envelope.
    fn meets(&self, c: &Tri, found: &mut Vec<u32>) -> bool {
        found.clear();
        let mut b = Aabb::of(c);
        for k in 0..3 {
            b.lo[k] -= self.w;
            b.hi[k] += self.w;
        }
        self.tree.query(&b, found);
        found.iter().any(|&u| within(c, &self.triangles[u as usize], self.w))
    }
}

/// A cut triangle's lattice at level m: point (i, j) is a + i (b − a) / 2^m + j (c − a) / 2^m.
struct Lattice {
    a: Point,
    du: [i64; 3],
    dv: [i64; 3],
    n: i64,
}

impl Lattice {
    fn point(&self, p: [i64; 2]) -> Point {
        [0, 1, 2].map(|k| self.a[k] + p[0] * self.du[k] + p[1] * self.dv[k])
    }

    /// On an edge of the triangle: 0 from a to b, 1 from b to c, 2 from c to a; the place along it.
    fn side(&self, p: [i64; 2]) -> Option<(usize, i64)> {
        if p[1] == 0 {
            Some((0, p[0]))
        } else if p[0] + p[1] == self.n {
            Some((1, p[1]))
        } else if p[0] == 0 {
            Some((2, self.n - p[1]))
        } else {
            None
        }
    }
}

/// The level of a cut triangle's lattice: the coarsest at which its cells are no larger than w in L∞, `finer` more,
/// below no grid point (the triangle's corners are multiples of 2^16).
fn level(tri: &Tri, w: i64, finer: u32) -> u32 {
    let longest = (0..3).flat_map(|e| (0..3).map(move |k| (tri[e][k] - tri[(e + 1) % 3][k]).abs())).max().unwrap();
    let mut m = 0;
    while m < MAX_DEPTH && (longest >> m) > w {
        m += 1;
    }
    let grid = tri.iter().flat_map(|p| p.iter()).map(|&x| x.trailing_zeros()).min().unwrap().min(MAX_DEPTH);
    (m + finer).min(grid)
}

/// The cyclic order of directions at a vertex: whether d1 comes before d2 turning clockwise from r (exact).
fn clockwise_before(r: [i64; 2], d1: [i64; 2], d2: [i64; 2]) -> bool {
    let cross = |a: [i64; 2], b: [i64; 2]| a[0] as i128 * b[1] as i128 - a[1] as i128 * b[0] as i128;
    let dot = |a: [i64; 2], b: [i64; 2]| a[0] as i128 * b[0] as i128 + a[1] as i128 * b[1] as i128;
    // The clockwise angle from r: (0, π), π, (π, 2π), 2π.
    let bucket = |d: [i64; 2]| match (cross(r, d).signum(), dot(r, d) > 0) {
        (-1, _) => 0,
        (0, false) => 1,
        (1, _) => 2,
        _ => 3,
    };
    let (b1, b2) = (bucket(d1), bucket(d2));
    b1 < b2 || (b1 == b2 && cross(d1, d2) < 0)
}

/// The directed edges (the region on their left) chained into cycles: at a vertex with more than one way on, the
/// first clockwise from the way back, so that a region that touches itself at a vertex is traced as one weakly simple
/// cycle per side. Every edge is used once.
fn chain(edges: &[(usize, usize)], p: &[[i64; 2]]) -> Vec<Vec<usize>> {
    // The ways on from each vertex, in the order of the edges: `next[start[v]..start[v] + left[v]]`; a way taken is
    // swapped with the last one left.
    let mut start = vec![0usize; p.len() + 1];
    for &(a, _) in edges {
        start[a + 1] += 1;
    }
    for v in 0..p.len() {
        start[v + 1] += start[v];
    }
    let mut left = vec![0usize; p.len()];
    let mut next = vec![0usize; edges.len()];
    for &(a, b) in edges {
        next[start[a] + left[a]] = b;
        left[a] += 1;
    }
    fn take(next: &mut [usize], start: &[usize], left: &mut [usize], v: usize, k: usize) -> usize {
        let (s, l) = (start[v], left[v]);
        let w = next[s + k];
        next[s + k] = next[s + l - 1];
        left[v] -= 1;
        w
    }
    let mut cycles = Vec::new();
    for &(a, b) in edges {
        let Some(at) = next[start[a]..start[a] + left[a]].iter().position(|&x| x == b) else { continue };
        take(&mut next, &start, &mut left, a, at);
        let mut cycle = vec![a];
        let (mut u, mut v) = (a, b);
        while v != a {
            cycle.push(v);
            assert!(left[v] > 0, "a boundary is closed");
            let list = &next[start[v]..start[v] + left[v]];
            let back = [p[u][0] - p[v][0], p[u][1] - p[v][1]];
            let way = |x: usize| [p[x][0] - p[v][0], p[x][1] - p[v][1]];
            let mut best = 0;
            for k in 1..list.len() {
                if clockwise_before(back, way(list[k]), way(list[best])) {
                    best = k;
                }
            }
            let w = take(&mut next, &start, &mut left, v, best);
            (u, v) = (v, w);
        }
        cycles.push(cycle);
    }
    cycles
}

/// The vertices of a cycle without those strictly inside a straight run, but for the `keep` ones (all at once: a run's
/// ends are corners).
fn straighten(cycle: &mut Vec<usize>, p: &[[i64; 2]], keep: &dyn Fn(usize) -> bool) {
    let n = cycle.len();
    if n <= 3 {
        return;
    }
    let straight = |i: usize| {
        let (a, b, c) = (p[cycle[(i + n - 1) % n]], p[cycle[i]], p[cycle[(i + 1) % n]]);
        orient(a, b, c) == 0 && (b[0] - a[0]) as i128 * (c[0] - b[0]) as i128 + (b[1] - a[1]) as i128 * (c[1] - b[1]) as i128 > 0
    };
    let gone: Vec<bool> = (0..n).map(|i| !keep(cycle[i]) && straight(i)).collect();
    if gone.iter().filter(|&&g| !g).count() >= 3 {
        let mut k = 0;
        cycle.retain(|_| {
            k += 1;
            !gone[k - 1]
        });
    }
}

/// The chords of the cycles (see the module): `fixed` vertices stay; `depth` is how far (L∞, in the coordinates of
/// `p`) a chord may cut into the kept part.
fn chords(cycles: &mut [Vec<usize>], p: &[[i64; 2]], fixed: &dyn Fn(usize) -> bool, depth: i64) {
    for c in 0..cycles.len() {
        let n = cycles[c].len();
        if n <= 3 {
            continue;
        }
        // Start at a fixed vertex, or at the lowest one.
        let start = (0..n).find(|&i| fixed(cycles[c][i])).unwrap_or_else(|| (0..n).min_by_key(|&i| (p[cycles[c][i]], i)).unwrap());
        let order: Vec<usize> = (0..n).map(|k| cycles[c][(start + k) % n]).collect();
        let mut kept = vec![order[0]];
        let mut i = 0;
        while i < n {
            // The farthest valid end, scanning on while the last valid one is near.
            // A fixed vertex may end a chord, never lie inside one.
            let mut best = i + 1;
            let mut j = i + 2;
            while j <= n && j - best <= 8 && !fixed(order[j - 1]) {
                if valid(&order, i, j % n, cycles, c, p, depth) {
                    best = j;
                }
                j += 1;
            }
            if best >= n {
                break;
            }
            kept.push(order[best]);
            i = best;
        }
        if kept.len() >= 3 {
            cycles[c] = kept;
        }
    }
}

/// Whether the chord from order[i] to order[j] (j after i, j = 0 for the start again) is valid (`chords`).
fn valid(order: &[usize], i: usize, j: usize, cycles: &[Vec<usize>], c: usize, p: &[[i64; 2]], depth: i64) -> bool {
    let n = order.len();
    let end = if j == 0 { n } else { j };
    if end <= i + 1 {
        return true;
    }
    let (u, v) = (p[order[i]], p[order[j]]);
    if u == v {
        return false;
    }
    let d = [v[0] - u[0], v[1] - u[1]];
    let span = d[0].abs().max(d[1].abs()) as i128;
    let path = &order[i..end];
    // The path between lies on the chord's right or on it (then strictly between its ends), at most `depth` deep.
    for &x in &path[1..] {
        let e = [p[x][0] - u[0], p[x][1] - u[1]];
        let cross = d[0] as i128 * e[1] as i128 - d[1] as i128 * e[0] as i128;
        if cross > 0 || -cross > depth as i128 * span {
            return false;
        }
        if cross == 0 {
            let along = d[0] as i128 * e[0] as i128 + d[1] as i128 * e[1] as i128;
            if along <= 0 || along >= d[0] as i128 * d[0] as i128 + d[1] as i128 * d[1] as i128 {
                return false;
            }
        }
    }
    let on_path: BTreeSet<usize> = path.iter().copied().chain([order[j]]).collect();
    let pocket: Vec<u32> = path.iter().chain([&order[j]]).map(|&x| x as u32).collect();
    let (lo, hi) = pocket.iter().fold(([i64::MAX; 2], [i64::MIN; 2]), |(lo, hi), &x| {
        let q = p[x as usize];
        ([lo[0].min(q[0]), lo[1].min(q[1])], [hi[0].max(q[0]), hi[1].max(q[1])])
    });
    for (k, cycle) in cycles.iter().enumerate() {
        let m = cycle.len();
        for a in 0..m {
            let (x, y) = (cycle[a], cycle[(a + 1) % m]);
            let ours = k == c && on_path.contains(&x) && on_path.contains(&y) && path_edge(order, i, end, x, y);
            if ours {
                continue;
            }
            // Another edge: it meets the chord only at a shared end, and does not run along it from there.
            let (px, py) = (p[x], p[y]);
            let shared = [px == u || px == v, py == u || py == v];
            match shared {
                [false, false] => {
                    if segments_meet(u, v, px, py) {
                        return false;
                    }
                }
                [true, true] => return false,
                _ => {
                    let (s, o) = if shared[0] { (px, py) } else { (py, px) };
                    let far = if s == u { v } else { u };
                    if orient(u, v, o) == 0 && (o[0] - s[0]) as i128 * (far[0] - s[0]) as i128 + (o[1] - s[1]) as i128 * (far[1] - s[1]) as i128 > 0 {
                        return false;
                    }
                }
            }
            // No other corner in the closed pocket.
            if !(k == c && on_path.contains(&x)) {
                let q = p[x];
                if (0..2).all(|t| lo[t] <= q[t] && q[t] <= hi[t]) && winding(&pocket, p, q) != Some(0) {
                    return false;
                }
            }
        }
    }
    true
}

/// Whether x -> y is an edge of the path order[i..=end] (end = n for the start again).
fn path_edge(order: &[usize], i: usize, end: usize, x: usize, y: usize) -> bool {
    let n = order.len();
    (i..end).any(|k| order[k] == x && order[(k + 1) % n] == y)
}

/// Triangles of the cycles (index lists into `p`, the kept part on their left): outer cycles with the holes they hold
/// joined by bridges, cut into ears, then flipped to the constrained Delaunay triangulation. None if the cycles do not
/// make polygons.
fn triangulate(cycles: &[Vec<usize>], p: &[[i64; 2]], positions: &[Point], normal: &[i128; 3]) -> Option<Vec<[u32; 3]>> {
    let cycles: Vec<Vec<u32>> = cycles.iter().map(|c| c.iter().map(|&x| x as u32).collect()).collect();
    let area: Vec<i128> = cycles.iter().map(|c| area2(c, p)).collect();
    let outer: Vec<usize> = (0..cycles.len()).filter(|&k| area[k] > 0).collect();
    let mut holes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for h in (0..cycles.len()).filter(|&k| area[k] <= 0) {
        if area[h] == 0 {
            return None;
        }
        // The smallest outer cycle around a vertex of the hole that lies on no outer cycle.
        let mut best: Option<usize> = None;
        let at = cycles[h].iter().map(|&x| p[x as usize]).find(|&q| outer.iter().all(|&o| winding(&cycles[o], p, q).is_some()))?;
        for &o in &outer {
            if winding(&cycles[o], p, at).is_some_and(|w| w != 0) && best.is_none_or(|b| area[o] < area[b]) {
                best = Some(o);
            }
        }
        holes.entry(best?).or_default().push(h);
    }
    let mut out = Vec::new();
    for &o in &outer {
        let mut poly = cycles[o].clone();
        if let Some(hs) = holes.get(&o) {
            let mut hs: Vec<&Vec<u32>> = hs.iter().map(|&h| &cycles[h]).collect();
            hs.sort_by_key(|h| (std::cmp::Reverse(h.iter().map(|&v| p[v as usize]).max().unwrap()), h[0]));
            for i in 0..hs.len() {
                if !bridge(&mut poly, hs[i], &hs[i + 1..], p) {
                    return None;
                }
            }
        }
        ear_clip(poly, p, &mut out)?;
    }
    let fixed: BTreeSet<(u32, u32)> = cycles.iter().flat_map(|c| (0..c.len()).map(|i| (c[i].min(c[(i + 1) % c.len()]), c[i].max(c[(i + 1) % c.len()])))).collect();
    lawson(&mut out, &fixed, p, positions, normal);
    Some(out)
}

/// A unit step of a lattice, from a point to the next one.
type Step = ([i64; 2], [i64; 2]);

/// The place of a lattice point along side s of the triangle (0 from a to b, 1 from b to c, 2 from c to a).
fn place(n: i64, s: usize, q: [i64; 2]) -> i64 {
    match s {
        0 => q[0],
        1 => q[1],
        _ => n - q[1],
    }
}

/// Whether the segment from a to b lies along side s of the triangle.
fn along(n: i64, s: usize, a: [i64; 2], b: [i64; 2]) -> bool {
    match s {
        0 => a[1] == 0 && b[1] == 0,
        1 => a[0] + a[1] == n && b[0] + b[1] == n,
        _ => a[0] == 0 && b[0] == 0,
    }
}

/// The cells of a cut triangle's lattice at level m that meet the envelope, by the cell search of T6.22b: the cells are
/// split from the triangle down, a cell that meets no near wall is kept, one inside the envelope of a convex wall facet
/// is left out unsplit, each cell tested with `within`. The near walls are `near`'s triangles `ids`. Returns the cells
/// left out, at their levels, counterclockwise.
fn cell_search(l: &Lattice, m: u32, ids: &[u32], near: &Near, counts: &mut EnvelopeCounts) -> Vec<[[i64; 2]; 3]> {
    let w = near.w;
    let walls: Vec<Tri> = ids.iter().map(|&u| near.triangles[u as usize]).collect();
    let tests = Cell::new(0u64);
    // Whether the closed cell (its lattice corners) meets the envelope of near wall k.
    let test = |k: usize, c: &[[i64; 2]; 3]| {
        tests.set(tests.get() + 1);
        within(&c.map(|q| l.point(q)), &walls[k], w)
    };
    let meets = |c: &[[i64; 2]; 3]| (0..walls.len()).any(|k| test(k, c));
    // A cell inside the envelope of one convex wall facet (its corners are: the envelope of a convex facet is convex)
    // is left out without being split.
    let mut groups: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (k, &u) in ids.iter().enumerate() {
        if near.convex[u as usize] != u32::MAX {
            groups.entry(near.convex[u as usize]).or_default().push(k);
        }
    }
    let holds = |c: &[[i64; 2]; 3]| groups.values().any(|g| c.iter().all(|q| g.iter().any(|&k| test(k, &[*q; 3]))));
    let n = l.n;
    let mut removed: Vec<[[i64; 2]; 3]> = Vec::new();
    let mut stack: Vec<([[i64; 2]; 3], u32)> = vec![([[0, 0], [n, 0], [0, n]], 0)];
    while let Some((c, depth)) = stack.pop() {
        counts.cells += 1;
        if depth > 0 && !meets(&c) {
            continue;
        }
        if depth == m || holds(&c) {
            removed.push(c);
            continue;
        }
        let mid = |a: [i64; 2], b: [i64; 2]| [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
        let h = [mid(c[0], c[1]), mid(c[1], c[2]), mid(c[2], c[0])];
        stack.extend([[c[0], h[0], h[2]], [h[0], c[1], h[1]], [h[2], h[1], c[2]], h].map(|x| (x, depth + 1)));
    }
    counts.tests += tests.get();
    removed
}

/// The boundary of the cells left out by the cell search: the edges of the cells reversed and cut into unit steps, but
/// those two cells share (they come both ways) and those on the triangle's sides, sorted; and the intervals of the
/// sides that the cells hold, by side (as `place`).
fn cell_steps(removed: &[[[i64; 2]; 3]], n: i64) -> (Vec<Step>, [Vec<(i64, i64)>; 3]) {
    let mut steps: BTreeSet<Step> = BTreeSet::new();
    let mut gone: [Vec<(i64, i64)>; 3] = Default::default();
    for c in removed {
        for k in 0..3 {
            let (a, b) = (c[k], c[(k + 1) % 3]);
            if let Some(s) = (0..3).find(|&s| along(n, s, a, b)) {
                let (x, y) = (place(n, s, a), place(n, s, b));
                gone[s].push((x.min(y), x.max(y)));
                continue;
            }
            let len = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
            let dir = [(a[0] - b[0]) / len, (a[1] - b[1]) / len];
            for i in 0..len {
                let from = [b[0] + dir[0] * i, b[1] + dir[1] * i];
                let to = [from[0] + dir[0], from[1] + dir[1]];
                if !steps.remove(&(to, from)) {
                    steps.insert((from, to));
                }
            }
        }
    }
    (steps.into_iter().collect(), gone)
}

/// The two kinds of a lattice's cells at base (i, j): upright, with corners (i, j), (i + 1, j), (i, j + 1), and
/// inverted, with corners (i + 1, j), (i + 1, j + 1), (i, j + 1) (docs/mimari/yarik-zarfi.md "14.1"). A row j holds
/// the upright cells i = 0..n − j and the inverted ones i = 0..n − j − 1.
const UPRIGHT: usize = 0;
const INVERTED: usize = 1;

/// The corners of a cell of a kind at base (i, j), counterclockwise.
fn cell(kind: usize, i: i64, j: i64) -> [[i64; 2]; 3] {
    if kind == UPRIGHT { [[i, j], [i + 1, j], [i, j + 1]] } else { [[i + 1, j], [i + 1, j + 1], [i, j + 1]] }
}

/// The most axes of a facing: the wall piece's normal, the cube's three, and the cross products of the cube's axes
/// with the piece's edges, of the cell's edge directions with the piece's edges and of the cube's axes with the cell's
/// edge directions.
const AXES: usize = 4 + 6 * CORNERS + 9;

/// The separating axes of a cut triangle's lattice cells against one wall piece (a triangle or a convex polygon), as
/// linear forms in the lattice coordinates (docs/mimari/yarik-zarfi.md "14.1"). On axis a the lattice point (i, j)
/// projects to γ + i α + j β; a cell meets the piece's envelope on the axis when the largest of its corners' i α + j β is
/// at least lo = min a·t − r − γ and the smallest at most hi = max a·t + r − γ (r = w ‖a‖₁). For a triangle the axes are
/// `within`'s for every cell of the lattice (their directions are the cells' edge directions, whatever the cell's
/// size), for a polygon the same with its edges: a cell meets the envelope when no axis separates it, and for a
/// triangle the answer is `within`'s. The cell's own normal is constant on the triangle and is tested once.
/// Exact: α, β, lo and hi are i128 (axes below 2^82, projections below 2^125); their f64 copies are a filter for lattice
/// coordinates up to n, and an axis the filter cannot decide is compared in i128.
struct Facing {
    len: usize,
    alpha: [i128; AXES],
    beta: [i128; AXES],
    lo: [i128; AXES],
    hi: [i128; AXES],
    fa: [f64; AXES],
    fb: [f64; AXES],
    /// lo and hi in f64 moved out (`_out`) and in (`_in`) by the filter's error bound.
    lo_out: [f64; AXES],
    lo_in: [f64; AXES],
    hi_in: [f64; AXES],
    hi_out: [f64; AXES],
}

impl Facing {
    /// The facing of the cells of `l` and wall piece t (a triangle, or the corners of a convex polygon in order) at
    /// width w; None if the triangle's plane is apart from the piece's envelope (then no cell meets it).
    fn new(l: &Lattice, t: &[Point], w: i64) -> Option<Self> {
        let sub = |a: [i64; 3], b: [i64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let cross = |x: [i64; 3], y: [i64; 3]| {
            let (x, y) = (x.map(i128::from), y.map(i128::from));
            [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]]
        };
        let dot = |a: &[i128; 3], p: [i64; 3]| a[0] * p[0] as i128 + a[1] * p[1] as i128 + a[2] * p[2] as i128;
        let radius = |a: &[i128; 3]| w as i128 * (a[0].abs() + a[1].abs() + a[2].abs());
        let support = |a: &[i128; 3]| t.iter().map(|&p| dot(a, p)).fold((i128::MAX, i128::MIN), |(lo, hi), s| (lo.min(s), hi.max(s)));
        // The cell's normal: every point of the triangle projects to the same value.
        let normal = cross(l.du, l.dv);
        let ((tlo, thi), g, r) = (support(&normal), dot(&normal, l.a), radius(&normal));
        if g < tlo - r || g > thi + r {
            return None;
        }
        let et: Vec<[i64; 3]> = (0..t.len()).map(|k| sub(t[(k + 1) % t.len()], t[k])).collect();
        let ec = [l.du, l.dv, sub(l.dv, l.du)];
        let unit = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];
        // The likeliest to separate first: the wall's normal, then the box's axes.
        let mut axes: Vec<[i128; 3]> = Vec::with_capacity(AXES);
        axes.push(cross(et[0], et[1]));
        axes.extend(unit.map(|e: [i64; 3]| e.map(i128::from)));
        for x in [unit, ec] {
            for a in x {
                axes.extend(et.iter().map(|&b| cross(a, b)));
            }
        }
        for e in unit {
            axes.extend(ec.map(|c| cross(e, c)));
        }
        let mut f = Facing {
            len: 0,
            alpha: [0; AXES],
            beta: [0; AXES],
            lo: [0; AXES],
            hi: [0; AXES],
            fa: [0.0; AXES],
            fb: [0.0; AXES],
            lo_out: [0.0; AXES],
            lo_in: [0.0; AXES],
            hi_in: [0.0; AXES],
            hi_out: [0.0; AXES],
        };
        let n = l.n as f64;
        for a in axes.iter().filter(|a| **a != [0; 3]) {
            let k = f.len;
            let ((tlo, thi), g, r) = (support(a), dot(a, l.a), radius(a));
            (f.alpha[k], f.beta[k], f.lo[k], f.hi[k]) = (dot(a, l.du), dot(a, l.dv), tlo - r - g, thi + r - g);
            let (fa, fb, flo, fhi) = (f.alpha[k] as f64, f.beta[k] as f64, f.lo[k] as f64, f.hi[k] as f64);
            // A projection i fa + j fb at |i|, |j| ≤ n is off by at most 3.01 u n (|α| + |β|) and lo by u |lo| (u = ε / 2);
            // the bound is twice that, and covers the roundings of the comparison.
            let err = 4.0 * f64::EPSILON * (n * (fa.abs() + fb.abs()) + flo.abs() + fhi.abs());
            (f.fa[k], f.fb[k]) = (fa, fb);
            (f.lo_out[k], f.lo_in[k], f.hi_in[k], f.hi_out[k]) = (flo - err, flo + err, fhi - err, fhi + err);
            f.len += 1;
        }
        Some(f)
    }

    /// Whether the closed cell with lattice corners q (coordinates in 0..=n) meets the wall's envelope: `within` of the
    /// cell's points and the wall triangle, exact. `filtered` decides an axis in f64 where the error bound allows.
    fn meets(&self, q: &[[i64; 2]; 3], filtered: bool) -> bool {
        let qf = q.map(|p| p.map(|x| x as f64));
        for k in 0..self.len {
            if filtered {
                let v = qf.map(|p| p[0] * self.fa[k] + p[1] * self.fb[k]);
                let (lo, hi) = (v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2]));
                if hi < self.lo_out[k] || lo > self.hi_out[k] {
                    return false;
                }
                if hi >= self.lo_in[k] && lo <= self.hi_in[k] {
                    continue;
                }
            }
            let v = q.map(|p| p[0] as i128 * self.alpha[k] + p[1] as i128 * self.beta[k]);
            if v[0].max(v[1]).max(v[2]) < self.lo[k] || v[0].min(v[1]).min(v[2]) > self.hi[k] {
                return false;
            }
        }
        true
    }

    /// The cells of one kind that meet the wall's envelope, row by row (docs/mimari/yarik-zarfi.md "14.2"), appended as
    /// runs (j, kind, first i, last i). On an axis the cell at base (i, j) meets when L ≤ i α + j β ≤ H, L and H moved
    /// by the kind's corner offsets; in a row each axis bounds i from both sides, and the run is the largest lower bound
    /// to the smallest upper one. An axis without α bounds the rows, one without β every row alike (exact, once). The
    /// others are bounds p − j q in f64 with an error bound δ < 1/4 (an axis with a larger one is divided exactly in
    /// each row): the integers between the bounds moved in by δ are in the run, those outside the bounds moved out by δ
    /// are not, and the at most one integer left at each end is tested whole (`meets`). Exact; the work is the rows the
    /// exact bounds leave, times the axes.
    fn rows(&self, n: i64, kind: usize, counts: &mut EnvelopeCounts, out: &mut Vec<Run>) {
        let last = n - 1 - kind as i64;
        if last < 0 {
            return;
        }
        let (mut js, mut is) = ((0, last), (0, last));
        // (p of the lower bound, p of the upper one, q, δ) of the axes bounding i along the rows.
        let mut moving = [(0.0, 0.0, 0.0, 0.0); AXES];
        let mut count = 0;
        let mut coarse: Vec<[i128; 4]> = Vec::new();
        for k in 0..self.len {
            let (a, b) = (self.alpha[k], self.beta[k]);
            let (least, most) = if kind == UPRIGHT { (a.min(b).min(0), a.max(b).max(0)) } else { (a.min(b).min(a + b), a.max(b).max(a + b)) };
            let (lo, hi) = (self.lo[k] - most, self.hi[k] - least);
            if a == 0 && b == 0 {
                if lo > 0 || hi < 0 {
                    return;
                }
            } else if a == 0 {
                js = narrow(js, lo, hi, b);
            } else if b == 0 {
                is = narrow(is, lo, hi, a);
            } else {
                let fa = a as f64;
                let (pl, ph) = if a > 0 { (lo as f64 / fa, hi as f64 / fa) } else { (hi as f64 / fa, lo as f64 / fa) };
                let q = b as f64 / fa;
                // p and q are off by at most 3.01 u |p| and 3.01 u |q|, p − j q by 4.01 u |p| + 5.01 u j |q|.
                let delta = 4.0 * f64::EPSILON * (pl.abs().max(ph.abs()) + n as f64 * q.abs());
                if delta < 0.25 {
                    moving[count] = (pl, ph, q, delta);
                    count += 1;
                } else {
                    coarse.push([a, b, lo, hi]);
                }
            }
            if js.0 > js.1 || is.0 > is.1 {
                return;
            }
        }
        for j in js.0..=js.1 {
            counts.cells += 1;
            let (mut a, mut b) = (is.0, is.1.min(last - j));
            for &[al, be, lo, hi] in &coarse {
                (a, b) = narrow((a, b), lo - j as i128 * be, hi - j as i128 * be, al);
            }
            if a > b {
                continue;
            }
            let (af, bf, jf) = (a as f64, b as f64, j as f64);
            // The run lies between lower and upper bounds known to ±δ: lm ≤ first ≤ ..., ... ≤ last ≤ hp, and every
            // integer between lp and hm is in it.
            let (mut lm, mut lp, mut hm, mut hp) = (f64::NEG_INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::INFINITY);
            for &(pl, ph, q, d) in &moving[..count] {
                let (x, y) = (pl - jf * q, ph - jf * q);
                (lm, lp, hm, hp) = (lm.max(x - d), lp.max(x + d), hm.min(y - d), hp.min(y + d));
                if lm > bf || hp < af {
                    break;
                }
            }
            let up = |x: f64| x.ceil().clamp(af - 1.0, bf + 1.0) as i64;
            let down = |x: f64| x.floor().clamp(af - 1.0, bf + 1.0) as i64;
            let (pa, pb) = (a.max(up(lm)), b.min(down(hp)));
            if pa > pb {
                continue;
            }
            let (sa, sb) = (a.max(up(lp)), b.min(down(hm)));
            let mut test = |i: i64| {
                counts.tests += 1;
                self.meets(&cell(kind, i, j), true)
            };
            let run = if sa <= sb {
                (if pa < sa && test(pa) { pa } else { sa }, if pb > sb && test(pb) { pb } else { sb })
            } else {
                let kept: Vec<i64> = (pa..=pb).filter(|&i| test(i)).collect();
                let (Some(&first), Some(&end)) = (kept.first(), kept.last()) else { continue };
                (first, end)
            };
            out.push((j, kind, run.0, run.1));
        }
    }
}

/// A run of cells of a lattice: row j, kind, first i, last i.
type Run = (i64, usize, i64, i64);

/// ⌊a / b⌋ (b ≠ 0), exact: an f64 estimate checked by multiplication in i128. A quotient beyond ±10^15 is given as
/// ±2^50 (beyond every lattice).
fn floor_div(a: i128, b: i128) -> i64 {
    let e = a as f64 / b as f64;
    if e >= 1e15 {
        return 1 << 50;
    }
    if e <= -1e15 {
        return -(1 << 50);
    }
    // The estimate is within 1/2 of the quotient: q b stays below 2^127.
    let (a, b) = if b < 0 { (-a, -b) } else { (a, b) };
    let mut q = e.floor() as i128;
    while q * b > a {
        q -= 1;
    }
    while (q + 1) * b <= a {
        q += 1;
    }
    q as i64
}

/// ⌈a / b⌉ (b ≠ 0), as `floor_div`.
fn ceil_div(a: i128, b: i128) -> i64 {
    -floor_div(-a, b)
}

/// The integers x of r with lo ≤ x c ≤ hi (c ≠ 0).
fn narrow(r: (i64, i64), lo: i128, hi: i128, c: i128) -> (i64, i64) {
    let (a, b) = if c > 0 { (ceil_div(lo, c), floor_div(hi, c)) } else { (ceil_div(hi, c), floor_div(lo, c)) };
    (r.0.max(a), r.1.min(b))
}

/// The cells of a cut triangle's lattice that meet the envelope of its near wall pieces, by rows
/// (docs/mimari/yarik-zarfi.md "14.2"; `Facing::rows`), the runs of the pieces joined: sorted, the runs of a row and kind
/// apart and not adjacent.
fn row_search(l: &Lattice, near: &[Piece], w: i64, counts: &mut EnvelopeCounts) -> Vec<Run> {
    let mut runs = Vec::new();
    for t in near {
        if let Some(f) = Facing::new(l, t.corners(), w) {
            for kind in [UPRIGHT, INVERTED] {
                f.rows(l.n, kind, counts, &mut runs);
            }
        }
    }
    runs.sort_unstable();
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for r in runs {
        match out.last_mut() {
            Some(x) if x.0 == r.0 && x.1 == r.1 && r.2 <= x.3 + 1 => x.3 = x.3.max(r.3),
            _ => out.push(r),
        }
    }
    out
}

/// Calls f for each integer of the intervals a (sorted, apart) that is in none of the intervals b (sorted, apart).
fn minus(a: &[(i64, i64)], b: &[(i64, i64)], mut f: impl FnMut(i64)) {
    let mut k = 0;
    for &(lo, hi) in a {
        let mut x = lo;
        while x <= hi {
            while k < b.len() && b[k].1 < x {
                k += 1;
            }
            if k < b.len() && b[k].0 <= x {
                x = b[k].1 + 1;
                continue;
            }
            let end = if k < b.len() { hi.min(b[k].0 - 1) } else { hi };
            (x..=end).for_each(&mut f);
            x = end + 1;
        }
    }
}

/// The intervals a cut to [lo, hi], into `out`.
fn clip(a: &[(i64, i64)], lo: i64, hi: i64, out: &mut Vec<(i64, i64)>) {
    out.clear();
    out.extend(a.iter().map(|&(x, y)| (x.max(lo), y.min(hi))).filter(|&(x, y)| x <= y));
}

/// The horizontal steps at height h, between the upright cells `up` of row h and the inverted ones `down` of row h − 1.
fn horizontal(h: i64, up: &[(i64, i64)], down: &[(i64, i64)], steps: &mut Vec<Step>) {
    minus(up, down, |i| steps.push(([i + 1, h], [i, h])));
    minus(down, up, |i| steps.push(([i, h], [i + 1, h])));
}

/// The boundary of the cells left out, read from their runs (docs/mimari/yarik-zarfi.md "14.2"): the steps and the
/// side intervals of `cell_steps`, without unit steps of the cells inside. In row j the upright cell i borders the
/// inverted cell i − 1 on its left (a vertical step) and the inverted cell i on its right (a diagonal one); at height j
/// the upright cells of row j border the inverted ones of row j − 1 (horizontal steps). A step lies between a cell left
/// out and a kept one, the kept one on its left. Costs the runs and the steps; the rows allocate nothing (T1.18a of this
/// repository): their intervals are kept in buffers used again row after row.
fn row_steps(runs: &[Run], n: i64) -> (Vec<Step>, [Vec<(i64, i64)>; 3]) {
    let mut steps = Vec::new();
    let mut gone: [Vec<(i64, i64)>; 3] = Default::default();
    // A row's upright and inverted runs, the inverted runs of the last row seen (row `last`), and the intervals the
    // steps of a row are read from.
    let [mut up, mut down, mut below, mut left, mut right, mut inner]: [Vec<(i64, i64)>; 6] = Default::default();
    let mut last = -2;
    let mut k = 0;
    while k < runs.len() {
        let j = runs[k].0;
        let end = k + runs[k..].iter().take_while(|r| r.0 == j).count();
        up.clear();
        up.extend(runs[k..end].iter().filter(|r| r.1 == UPRIGHT).map(|r| (r.2, r.3)));
        down.clear();
        down.extend(runs[k..end].iter().filter(|r| r.1 == INVERTED).map(|r| (r.2, r.3)));
        k = end;
        if last + 1 < j {
            horizontal(last + 1, &[], &below, &mut steps);
        }
        if j >= 1 {
            horizontal(j, &up, if last == j - 1 { &below } else { &[] }, &mut steps);
        }
        // Vertical steps at i = 1..n − j: upright cell i, inverted cell i − 1.
        clip(&up, 1, n - 1 - j, &mut left);
        right.clear();
        right.extend(down.iter().map(|&(x, y)| (x + 1, y + 1)));
        minus(&left, &right, |i| steps.push(([i, j], [i, j + 1])));
        minus(&right, &left, |i| steps.push(([i, j + 1], [i, j])));
        // Diagonal steps at i = 0..n − j − 1: upright cell i, inverted cell i.
        clip(&up, 0, n - 2 - j, &mut inner);
        minus(&inner, &down, |i| steps.push(([i, j + 1], [i + 1, j])));
        minus(&down, &inner, |i| steps.push(([i + 1, j], [i, j + 1])));
        // The sides: the bottom of row 0, the last upright cell's diagonal, the first one's left edge.
        if j == 0 {
            gone[0].extend(up.iter().map(|&(x, y)| (x, y + 1)));
        }
        if up.last().is_some_and(|&(_, y)| y == n - 1 - j) {
            gone[1].push((j, j + 1));
        }
        if up.first().is_some_and(|&(x, _)| x == 0) {
            gone[2].push((n - j - 1, n - j));
        }
        last = j;
        std::mem::swap(&mut below, &mut down);
    }
    horizontal(last + 1, &[], &below, &mut steps);
    (sorted_steps(&steps, n), gone)
}

/// Steps of the lattice [0, n]^2 in the order `sort_unstable` gives them (T1.18a of this repository): by column, a
/// count, then each column sorted; the cost is the steps and n.
fn sorted_steps(steps: &[Step], n: i64) -> Vec<Step> {
    // Where each column's steps start, then where the next one goes.
    let mut columns = vec![0u32; n as usize + 2];
    for s in steps {
        columns[s.0[0] as usize + 1] += 1;
    }
    for i in 0..=n as usize {
        columns[i + 1] += columns[i];
    }
    let mut sorted: Vec<Step> = vec![([0; 2], [0; 2]); steps.len()];
    for s in steps {
        let at = &mut columns[s.0[0] as usize];
        sorted[*at as usize] = *s;
        *at += 1;
    }
    // Each column's steps are now sorted[columns[i − 1]..columns[i]].
    let mut from = 0;
    for &to in &columns[..=n as usize] {
        sorted[from..to as usize].sort_unstable();
        from = to as usize;
    }
    sorted
}

/// The kept runs of the triangle's sides of the lattice [0, n]^2 (side s from corner s to corner s + 1, the corners
/// (0, 0), (n, 0), (0, n)), split where a step ends on them: the edges that close the steps into the boundary. `gone`
/// gives each side's intervals left out (`row_steps`).
fn sides(steps: &[Step], gone: [Vec<(i64, i64)>; 3], n: i64) -> Vec<Step> {
    let mut ends: [Vec<i64>; 3] = Default::default();
    for &(a, b) in steps {
        for q in [a, b] {
            for s in (0..3).filter(|&s| along(n, s, q, q)) {
                ends[s].push(place(n, s, q));
            }
        }
    }
    let mut sides: Vec<Step> = Vec::new();
    let corner = [[0, 0], [n, 0], [0, n]];
    let on_side = |s: usize, k: i64| -> [i64; 2] {
        let (a, b) = (corner[s], corner[(s + 1) % 3]);
        [a[0] + (b[0] - a[0]) / n * k, a[1] + (b[1] - a[1]) / n * k]
    };
    for (s, mut gone) in gone.into_iter().enumerate() {
        gone.sort_unstable();
        ends[s].sort_unstable();
        ends[s].dedup();
        let mut from = 0;
        let mut runs = Vec::new();
        for &(lo, hi) in gone.iter().chain([(n, n)].iter()) {
            if lo > from {
                runs.push((from, lo));
            }
            from = from.max(hi);
        }
        for (x0, x1) in runs {
            let mut x = x0;
            for y in ends[s].iter().copied().filter(|&y| y > x0 && y < x1).chain([x1]) {
                sides.push((on_side(s, x), on_side(s, y)));
                x = y;
            }
        }
    }
    sides
}

/// The buffers of `number`, used again triangle after triangle.
#[derive(Default)]
struct Numbering {
    /// By height: the ends counted, then where each height's ends go.
    heights: Vec<u32>,
    /// The ends by height: their i and their place among the ends.
    order: Vec<(i64, u32)>,
    /// The number of each end's vertex.
    of: Vec<u32>,
}

/// The vertices of a boundary in the lattice [0, n]^2 numbered (T1.18a of this repository): `local` gets their
/// positions by number, `edges` the steps and then the sides by the numbers of their ends. The ends go by height
/// (a count) and within a height by i, so the cost is the ends and n, without a sort of all of them or a search for
/// each. A number names a vertex and nothing else: the cycles are traced in the order of the edges (`chain`) and their
/// corners are decided by their positions, so the shell does not depend on the numbering.
fn number(steps: &[Step], sides: &[Step], n: i64, b: &mut Numbering, local: &mut Vec<[i64; 2]>, edges: &mut Vec<(usize, usize)>) {
    let ends = || steps.iter().chain(sides).flat_map(|&(p, q)| [p, q]);
    b.heights.clear();
    b.heights.resize(n as usize + 2, 0);
    for q in ends() {
        b.heights[q[1] as usize + 1] += 1;
    }
    for h in 0..=n as usize {
        b.heights[h + 1] += b.heights[h];
    }
    let m = 2 * (steps.len() + sides.len());
    b.order.clear();
    b.order.resize(m, (0, 0));
    for (k, q) in ends().enumerate() {
        let at = &mut b.heights[q[1] as usize];
        b.order[*at as usize] = (q[0], k as u32);
        *at += 1;
    }
    // Each height's ends are now order[heights[h − 1]..heights[h]].
    b.of.clear();
    b.of.resize(m, 0);
    local.clear();
    let mut from = 0;
    for h in 0..=n as usize {
        let to = b.heights[h] as usize;
        let ends = &mut b.order[from..to];
        ends.sort_unstable();
        for (k, &(i, end)) in ends.iter().enumerate() {
            if k == 0 || ends[k - 1].0 != i {
                local.push([i, h as i64]);
            }
            b.of[end as usize] = (local.len() - 1) as u32;
        }
        from = to;
    }
    edges.clear();
    edges.extend(b.of.as_chunks::<2>().0.iter().map(|&[a, z]| (a as usize, z as usize)));
}

/// The kept part of each triangle: cycles on the vertices of `positions` (grown as needed), the kept part on their
/// left; None for a triangle kept whole.
struct Parts {
    positions: Vec<Point>,
    vertex: BTreeMap<Point, u32>,
    cycles: Vec<Option<Vec<Vec<u32>>>>,
    /// The lattice cell size (L∞) of each cut triangle.
    cell: Vec<i64>,
}

impl Parts {
    fn id(&mut self, p: Point) -> u32 {
        let positions = &mut self.positions;
        *self.vertex.entry(p).or_insert_with(|| {
            positions.push(p);
            (positions.len() - 1) as u32
        })
    }
}

/// How a build finds the cells of a cut triangle's lattice that meet the envelope (docs/mimari/yarik-zarfi.md "14.2").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Search {
    /// By rows (T6.23b): the runs of each row from the linear forms of the axes (`Facing::rows`).
    Rows,
    /// The cell search of T6.22b, the rows' oracle: cells split down from the triangle, each tested with `within`.
    Cells,
}

/// The surface of an object with a gap along `walls`, the surfaces it keeps clear of: clear of their envelope at the
/// width and with the settings of `e` (see the module). A pure function of the surfaces and `e`. Costs the object's
/// triangles, a query of each wall's box tree for each (the trees are kept with the walls, `Surface::tree`), and for a
/// cut triangle the rows of its lattice that its near walls cross, times their axes (`Facing::rows`), and the square
/// of the corners of its kept part (the chords).
pub fn enveloped(whole: &Surface, walls: &[&Surface], e: &Envelope) -> Gapped {
    enveloped_until(whole, walls, e, EnvelopePhase::Assembly, &mut EnvelopeCounts::default()).expect("the whole build gives a surface")
}

/// `enveloped` up to and with phase `last`: the surface after the last phase, None before it. `counts` gets what the
/// build looked at. For a profile (T6.23a): the caller times a run to each phase; the differences are the phases.
pub fn enveloped_until(whole: &Surface, walls: &[&Surface], e: &Envelope, last: EnvelopePhase, counts: &mut EnvelopeCounts) -> Option<Gapped> {
    build(whole, walls, e, last, counts, Search::Rows)
}

/// `enveloped` by the cell search of T6.22b (the oracle of the rows; docs/mimari/yarik-zarfi.md "14.2"): the same
/// surface, at the cost of every cell looked at and of the walls' triangles gathered again.
pub fn enveloped_by_cells(whole: &Surface, walls: &[&Surface], e: &Envelope) -> Gapped {
    enveloped_by_cells_until(whole, walls, e, EnvelopePhase::Assembly, &mut EnvelopeCounts::default()).expect("the whole build gives a surface")
}

/// `enveloped_by_cells` up to and with phase `last`, as `enveloped_until` (the measurement before T6.23b).
pub fn enveloped_by_cells_until(whole: &Surface, walls: &[&Surface], e: &Envelope, last: EnvelopePhase, counts: &mut EnvelopeCounts) -> Option<Gapped> {
    build(whole, walls, e, last, counts, Search::Cells)
}

/// The walls of a build with what they keep (their box trees and the outlines of their convex facets, kept with the
/// posed surfaces: docs/mimari/yarik-zarfi.md "14.3").
struct Posed<'a> {
    walls: &'a [&'a Surface],
    w: i64,
}

/// The most corners of a wall piece.
const CORNERS: usize = OUTLINE_CORNERS;

/// A convex piece of a wall near a cut triangle (`Posed::near`): a wall triangle, or the whole convex facet it lies in
/// (`Surface::outline`). A cell meets the envelope of a convex facet if and only if it meets the envelope of one of the
/// facet's triangles, and that triangle is within w of the cut triangle too: the cells left out are the same either
/// way, and a fine flat wall is one piece, not its triangles.
#[derive(Clone, Copy, Debug)]
struct Piece {
    corners: [Point; CORNERS],
    len: usize,
}

impl Piece {
    fn of(points: &[Point]) -> Self {
        let mut corners = [[0; 3]; CORNERS];
        corners[..points.len()].copy_from_slice(points);
        Piece { corners, len: points.len() }
    }

    fn corners(&self) -> &[Point] {
        &self.corners[..self.len]
    }
}

impl Posed<'_> {
    /// The wall pieces within w of the closed triangle, into `out`: each wall triangle within w, or once the whole
    /// convex facet it lies in. Costs a query of each wall's box tree and a test of the triangles it finds but those of
    /// a facet taken whole.
    fn near(&self, c: &Tri, found: &mut Vec<u32>, out: &mut Vec<Piece>) {
        out.clear();
        let mut b = Aabb::of(c);
        for k in 0..3 {
            b.lo[k] -= self.w;
            b.hi[k] += self.w;
        }
        let mut whole: Vec<(usize, u32)> = Vec::new();
        for (k, s) in self.walls.iter().enumerate() {
            found.clear();
            s.tree().query(&b, found);
            for &u in found.iter() {
                let f = s.facet_of[u as usize];
                if whole.contains(&(k, f)) {
                    continue;
                }
                let t = corners(s, u as usize);
                if !within(c, &t, self.w) {
                    continue;
                }
                match s.outline(f as usize) {
                    Some(outline) => {
                        whole.push((k, f));
                        out.push(Piece::of(outline));
                    }
                    None => out.push(Piece::of(&t)),
                }
            }
        }
    }
}

fn build(whole: &Surface, walls: &[&Surface], e: &Envelope, last: EnvelopePhase, counts: &mut EnvelopeCounts, search: Search) -> Option<Gapped> {
    let w = e.width.max(1);
    let posed = Posed { walls, w };
    // The cell search gathers the walls' triangles and the convexity of their facets again; the rows use the trees the
    // walls keep (built here at their first use).
    let cells = (search == Search::Cells).then(|| Near::of(walls, w));
    if cells.is_none() {
        for s in walls {
            s.tree();
        }
    }
    counts.walls += walls.iter().map(|s| s.triangles.len() as u64).sum::<u64>();
    if last == EnvelopePhase::Walls {
        return None;
    }
    let mut found = Vec::new();
    let (mut pieces, mut near_ids): (Vec<Piece>, Vec<u32>) = (Vec::new(), Vec::new());
    let own = whole.vertices.len() as u32;
    let nt = whole.triangles.len();
    let mut parts = Parts {
        positions: whole.vertices.clone(),
        vertex: whole.vertices.iter().enumerate().map(|(v, p)| (*p, v as u32)).collect(),
        cycles: vec![None; nt],
        cell: vec![0; nt],
    };
    let mut cut = Vec::new();
    let mut numbering = Numbering::default();
    for t in 0..nt {
        let tri = corners(whole, t);
        // The walls within w of the triangle are the only ones its cells can meet.
        let near_count = match &cells {
            Some(near) => {
                if !near.meets(&tri, &mut found) {
                    continue;
                }
                near_ids.clear();
                near_ids.extend(found.iter().copied().filter(|&u| within(&tri, &near.triangles[u as usize], w)));
                near_ids.len()
            }
            None => {
                posed.near(&tri, &mut found, &mut pieces);
                if pieces.is_empty() {
                    continue;
                }
                pieces.len()
            }
        };
        cut.push(t as u32);
        let m = level(&tri, w, e.finer);
        let n = 1i64 << m;
        let lattice = Lattice {
            a: tri[0],
            du: [0, 1, 2].map(|k| (tri[1][k] - tri[0][k]) >> m),
            dv: [0, 1, 2].map(|k| (tri[2][k] - tri[0][k]) >> m),
            n,
        };
        parts.cell[t] = (0..3).map(|k| lattice.du[k].abs().max(lattice.dv[k].abs()).max((lattice.du[k] - lattice.dv[k]).abs())).max().unwrap();
        (counts.cut, counts.near) = (counts.cut + 1, counts.near + near_count as u64);
        // The boundary of the kept part, the kept part on the left: the unit steps between a cell left out and a kept
        // one, then the kept runs of the triangle's edges, split where a step ends on them.
        let (steps, gone) = match &cells {
            Some(near) => {
                let removed = cell_search(&lattice, m, &near_ids, near, counts);
                if last == EnvelopePhase::Search {
                    continue;
                }
                cell_steps(&removed, n)
            }
            None => {
                let runs = row_search(&lattice, &pieces, w, counts);
                if last == EnvelopePhase::Search {
                    continue;
                }
                row_steps(&runs, n)
            }
        };
        let sides = sides(&steps, gone, n);
        // The boundary's vertices, numbered; its edges, the steps and then the kept runs of the sides.
        let (mut local, mut edges) = (Vec::new(), Vec::new());
        number(&steps, &sides, n, &mut numbering, &mut local, &mut edges);
        let mut cycles = chain(&edges, &local);
        let mut uses = vec![0u32; local.len()];
        for &x in cycles.iter().flatten() {
            uses[x] += 1;
        }
        let fixed = |x: usize| lattice.side(local[x]).is_some() || uses[x] > 1;
        for c in cycles.iter_mut() {
            straighten(c, &local, &fixed);
        }
        if last == EnvelopePhase::Boundary {
            continue;
        }
        if e.chords {
            chords(&mut cycles, &local, &fixed, 1);
        }
        counts.corners += cycles.iter().map(|c| c.len() as u64).sum::<u64>();
        let ids: Vec<Vec<u32>> = cycles.iter().map(|c| c.iter().map(|&x| parts.id(lattice.point(local[x]))).collect()).collect();
        parts.cycles[t] = Some(ids);
    }
    if last <= EnvelopePhase::Chords {
        return None;
    }
    // The corners each triangle holds on its edges (a whole triangle its own), for its neighbours' edges.
    let on_edges: Vec<Vec<u32>> = (0..nt)
        .map(|t| match &parts.cycles[t] {
            None => whole.triangles[t].to_vec(),
            Some(cycles) => {
                let tri = corners(whole, t);
                let mut out: Vec<u32> = cycles.iter().flatten().copied().filter(|&v| (0..3).any(|k| v < own && whole.triangles[t][k] == v || between(&tri[k], &tri[(k + 1) % 3], &parts.positions[v as usize]).is_some())).collect();
                out.sort_unstable();
                out.dedup();
                out
            }
        })
        .collect();
    // Each triangle's cycles with the corners of its neighbours inside their edges.
    let mut polygons: Vec<Vec<Vec<u32>>> = Vec::with_capacity(nt);
    let mut touched = vec![false; nt];
    for t in 0..nt {
        let cycles = parts.cycles[t].clone().unwrap_or_else(|| vec![whole.triangles[t].to_vec()]);
        let mut near: Vec<u32> = on_edges[t].clone();
        for &u in whole.neighbors[t].iter().filter(|&&u| u != u32::MAX) {
            near.extend(&on_edges[u as usize]);
        }
        near.sort_unstable();
        near.dedup();
        let mut out = Vec::with_capacity(cycles.len());
        for cycle in cycles {
            let mut poly = Vec::with_capacity(cycle.len());
            for k in 0..cycle.len() {
                let (a, b) = (cycle[k], cycle[(k + 1) % cycle.len()]);
                poly.push(a);
                let (pa, pb) = (parts.positions[a as usize], parts.positions[b as usize]);
                let mut on: Vec<(i128, u32)> = near.iter().filter(|&&v| v != a && v != b).filter_map(|&v| between(&pa, &pb, &parts.positions[v as usize]).map(|x| (x, v))).collect();
                on.sort_unstable();
                touched[t] |= !on.is_empty();
                poly.extend(on.into_iter().map(|(_, v)| v));
            }
            out.push(poly);
        }
        polygons.push(out);
    }
    let (mut triangles, mut from) = (Vec::new(), Vec::new());
    // A triangle's (or a facet's) cycles on local indices, triangulated in the plane of its facet.
    let emit = |cycles: &[Vec<u32>], f: u32, triangles: &mut Vec<[u32; 3]>, from: &mut Vec<u32>, source: &dyn Fn(&[Point; 3]) -> u32, depth: Option<i64>, positions: &[Point], fixed: &dyn Fn(u32) -> bool| -> bool {
        let facet = &whole.facets[f as usize];
        let frame = PlaneFrame::from_normal(facet.normal).expect("a facet has a normal");
        let mut local: Vec<u32> = cycles.iter().flatten().copied().collect();
        local.sort_unstable();
        local.dedup();
        let index: BTreeMap<u32, usize> = local.iter().enumerate().map(|(i, &v)| (v, i)).collect();
        let pos: Vec<Point> = local.iter().map(|&v| positions[v as usize]).collect();
        let p: Vec<[i64; 2]> = pos.iter().map(|q| frame.project(q)).collect();
        let mut cycles: Vec<Vec<usize>> = cycles.iter().map(|c| c.iter().map(|v| index[v]).collect()).collect();
        if let Some(depth) = depth {
            for c in cycles.iter_mut() {
                straighten(c, &p, &|x| fixed(local[x]));
            }
            chords(&mut cycles, &p, &|x| fixed(local[x]), depth);
        }
        let Some(tris) = triangulate(&cycles, &p, &pos, &facet.normal) else { return false };
        for tri in tris {
            let ids = tri.map(|x| local[x as usize]);
            from.push(source(&ids.map(|v| positions[v as usize])));
            triangles.push(ids);
        }
        true
    };
    if e.per_facet {
        // Facets with a cut triangle or a corner inserted are triangulated as a whole: the edges of their triangles'
        // cycles that run both ways cancel, the rest are chained again.
        let mut facets_of: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for t in 0..nt {
            facets_of.entry(whole.facet_of[t]).or_default().push(t);
        }
        // The facets that use each vertex: a vertex used by two facets stays.
        let mut users: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for (polygon, &f) in polygons.iter().zip(&whole.facet_of) {
            for &v in polygon.iter().flatten() {
                users.entry(v).or_default().insert(f);
            }
        }
        for (&f, ts) in &facets_of {
            let whole_facet = ts.iter().all(|&t| parts.cycles[t].is_none() && !touched[t]);
            if whole_facet {
                for &t in ts {
                    triangles.push(whole.triangles[t]);
                    from.push(t as u32);
                }
                continue;
            }
            let mut directed: BTreeSet<(u32, u32)> = BTreeSet::new();
            for &t in ts {
                for c in &polygons[t] {
                    for k in 0..c.len() {
                        let (a, b) = (c[k], c[(k + 1) % c.len()]);
                        if !directed.remove(&(b, a)) {
                            directed.insert((a, b));
                        }
                    }
                }
            }
            let facet = &whole.facets[f as usize];
            let frame = PlaneFrame::from_normal(facet.normal).expect("a facet has a normal");
            let mut local: Vec<u32> = directed.iter().flat_map(|&(a, b)| [a, b]).collect();
            local.sort_unstable();
            local.dedup();
            let index: BTreeMap<u32, usize> = local.iter().enumerate().map(|(i, &v)| (v, i)).collect();
            let p: Vec<[i64; 2]> = local.iter().map(|&v| frame.project(&parts.positions[v as usize])).collect();
            let edges: Vec<(usize, usize)> = directed.iter().map(|&(a, b)| (index[&a], index[&b])).collect();
            let cycles: Vec<Vec<u32>> = chain(&edges, &p).into_iter().map(|c| c.into_iter().map(|x| local[x]).collect()).collect();
            let depth = ts.iter().map(|&t| parts.cell[t]).max().unwrap_or(0);
            let fixed = |v: u32| v < own || users.get(&v).is_some_and(|u| u.len() > 1);
            let inside = |q: &[Point; 3], t: usize| {
                let [a, b, c] = corners(whole, t).map(|x| frame.project(&x).map(|y| 3 * y as i128));
                let g = [0, 1].map(|k| q.iter().map(|x| frame.project(x)[k] as i128).sum::<i128>());
                let side = |s: [i128; 2], r: [i128; 2]| (r[0] - s[0]) * (g[1] - s[1]) - (r[1] - s[1]) * (g[0] - s[0]) >= 0;
                side(a, b) && side(b, c) && side(c, a)
            };
            let source = |q: &[Point; 3]| ts.iter().copied().find(|&t| inside(q, t)).unwrap_or(ts[0]) as u32;
            let positions = parts.positions.clone();
            let ok = emit(&cycles, f, &mut triangles, &mut from, &source, e.chords.then_some(depth), &positions, &fixed);
            if !ok {
                // Back to one triangulation per input triangle.
                for &t in ts {
                    let done = emit(&polygons[t], f, &mut triangles, &mut from, &|_| t as u32, None, &positions, &|_| true);
                    debug_assert!(done, "the kept part of triangle {t} is not a polygon");
                }
            }
        }
    } else {
        let positions = parts.positions.clone();
        for t in 0..nt {
            if parts.cycles[t].is_none() && !touched[t] {
                triangles.push(whole.triangles[t]);
                from.push(t as u32);
                continue;
            }
            let done = emit(&polygons[t], whole.facet_of[t], &mut triangles, &mut from, &|_| t as u32, None, &positions, &|_| true);
            debug_assert!(done, "the kept part of triangle {t} is not a polygon");
        }
    }
    if last == EnvelopePhase::Triangulation {
        return None;
    }
    let g = assemble(whole, &parts.positions, own, triangles, from, cut);
    debug_assert!(
        (0..g.surface.triangles.len()).all(|t| {
            posed.near(&corners(&g.surface, t), &mut found, &mut pieces);
            pieces.is_empty()
        }),
        "a kept triangle meets the envelope"
    );
    Some(g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{Q, SceneMap};
    use crate::intersect::gapped;
    use crate::predicates::triangle_normal;
    use crate::rng::Rng;
    use crate::scenes::{ObjectKind, object_scene};
    use crate::surface::{ObjectInput, prepare};

    /// An axis-aligned box from `lo` to `hi` in world units, prepared with a mapping of [-8, 8]^3.
    fn cuboid(lo: [f64; 3], hi: [f64; 3]) -> Surface {
        let map = SceneMap::from_points(&[[-8.0; 3], [8.0; 3]]).unwrap();
        let positions = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] })).collect();
        let quads = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
        let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        let prepared = prepare(&map, &ObjectInput { name: "box".into(), positions, triangles });
        std::sync::Arc::unwrap_or_clone(prepared.surface.expect("a box is a valid surface"))
    }

    fn area2_of(s: &Surface) -> f64 {
        (0..s.triangles.len())
            .map(|t| {
                let [a, b, c] = corners(s, t);
                let n = triangle_normal(&a, &b, &c).map(|x| x as f64);
                (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
            })
            .sum()
    }

    #[test]
    fn within_is_exact_against_touching_and_offsets() {
        let mut rng = Rng::new(7);
        let mut point = |r: i64| [0, 1, 2].map(|_| rng.range(0, r));
        let mut counted = 0;
        for _ in 0..4000 {
            let (c, t): (Tri, Tri) = ([point(12), point(12), point(12)], [point(12), point(12), point(12)]);
            let flat = |x: &Tri| triangle_normal(&x[0], &x[1], &x[2]) == [0; 3];
            if flat(&c) || flat(&t) {
                continue;
            }
            // w = 0 is a plain meeting of the closed triangles where they are not coplanar.
            let nc = triangle_normal(&c[0], &c[1], &c[2]);
            let coplanar = t.iter().all(|p| crate::predicates::orient3d(&c[0], &c[1], &c[2], p) == 0) && nc != [0; 3];
            if !coplanar {
                assert_eq!(within(&c, &t, 0), super::super::gap::touch(&c, &t), "{c:?} {t:?}");
                counted += 1;
            }
            for w in [1, 2, 5] {
                assert_eq!(within(&c, &t, w), within(&t, &c, w), "symmetric: {c:?} {t:?} {w}");
                assert!(!within(&c, &t, w) || within(&c, &t, w + 1), "monotone: {c:?} {t:?} {w}");
                // A sampled lower bound: a pair of points within w means within.
                let sample = |x: &Tri, a: i64, b: i64| [0, 1, 2].map(|k| ((40 - a - b) * x[0][k] + a * x[1][k] + b * x[2][k]) as f64 / 40.0);
                let mut near = false;
                for a in (0..=40).step_by(4) {
                    for b in (0..=40 - a).step_by(4) {
                        let pc = sample(&c, a, b);
                        for x in (0..=40).step_by(4) {
                            for y in (0..=40 - x).step_by(4) {
                                let pt = sample(&t, x, y);
                                near |= (0..3).all(|k| (pc[k] - pt[k]).abs() <= w as f64 - 1e-9);
                            }
                        }
                    }
                }
                assert!(!near || within(&c, &t, w), "a sampled pair is within {w}: {c:?} {t:?}");
            }
        }
        assert!(counted > 3000);
        // A flat triangle and its copy lifted by s: within w exactly when w ≥ s.
        let c: Tri = [[0, 0, 0], [100, 0, 0], [0, 100, 0]];
        for s in [1, 7, 64] {
            let t = c.map(|p| [p[0], p[1], p[2] + s]);
            assert!(within(&c, &t, s) && !within(&c, &t, s - 1));
        }
    }

    #[test]
    fn the_filter_agrees_with_the_exact_test() {
        // Grid-scale coordinates up to the cube's side, and copies lifted by exactly w or w + 1: the decisions next
        // to a tie go to the exact projections.
        let mut rng = Rng::new(11);
        let top = (1i64 << 40) - 1;
        let flat = |x: &Tri| triangle_normal(&x[0], &x[1], &x[2]) == [0; 3];
        let mut ties = 0;
        for k in 0..20000 {
            let scale = [1i64 << 10, 1 << 30, top][k % 3];
            let mut p = || [0, 1, 2].map(|_| rng.range(1, scale));
            let (c, t): (Tri, Tri) = ([p(), p(), p()], [p(), p(), p()]);
            if flat(&c) || flat(&t) {
                continue;
            }
            let w = rng.range(1, scale / 8 + 1);
            assert_eq!(within(&c, &t, w), within_by(&c, &t, w, false), "{c:?} {t:?} {w}");
            let s = rng.range(0, 1);
            let lifted = c.map(|q| [q[0], q[1], (q[2] + w + s).min(top)]);
            let (filtered, exact) = (within(&c, &lifted, w), within_by(&c, &lifted, w, false));
            assert_eq!(filtered, exact, "{c:?} {lifted:?} {w}");
            ties += exact as u32;
        }
        assert!(ties > 1000);
    }

    #[test]
    fn the_envelope_keeps_clear_of_the_walls_by_its_width() {
        // A box sunk into the top of another: its four sides are cut along the top's plane.
        let wall = cuboid([-2.0; 3], [2.0; 3]);
        let whole = cuboid([-1.0, -1.0, 1.0], [1.0, 1.0, 4.0]);
        let edge = (whole.vertices.iter().map(|p| p[2]).max().unwrap() - whole.vertices.iter().map(|p| p[2]).min().unwrap()).abs();
        let mut found = Vec::new();
        for d in [2, 4, 6] {
            for (chords, per_facet) in [(true, false), (false, false), (true, true)] {
                let e = Envelope { width: edge >> d, finer: 0, chords, per_facet };
                let what = format!("width edge / 2^{d}, {e:?}");
                let g = enveloped(&whole, &[&wall], &e);
                let s = &g.surface;
                assert_eq!(g.cut.len(), 8, "{what}");
                // Clear of the envelope, so of the wall; every vertex on the grid and in its triangle's plane.
                let near = Near::of(&[&wall], e.width);
                assert!((0..s.triangles.len()).all(|t| !near.meets(&corners(s, t), &mut found)), "{what}");
                assert!(s.vertices.iter().all(|p| p.iter().all(|&c| c % (Q >> 16) == 0)));
                for (t, tri) in s.triangles.iter().enumerate() {
                    let f = &s.facets[s.facet_of[t] as usize];
                    assert!(tri.iter().all(|&v| (0..3).map(|i| f.normal[i] * s.vertices[v as usize][i] as i128).sum::<i128>() == f.offset), "{what}");
                }
                // Edges pair up but on the open boundary.
                let mut uses: BTreeMap<(u32, u32), u32> = BTreeMap::new();
                for tri in &s.triangles {
                    for k in 0..3 {
                        *uses.entry((tri[k], tri[(k + 1) % 3])).or_default() += 1;
                    }
                }
                assert!(uses.values().all(|&n| n == 1), "{what}");
                let open: BTreeSet<[u32; 2]> = s.segments.iter().filter(|g| g.is_open()).map(|g| g.vertices).collect();
                assert_eq!(open.len() as u32, g.open, "{what}");
                for &(a, b) in uses.keys() {
                    assert_eq!(uses.contains_key(&(b, a)), !open.contains(&[a.min(b), a.max(b)]), "{what}: edge ({a}, {b})");
                }
                // Two cuts round the box (above and below the top's plane); on straight sides the chords make each a
                // ring of 4 corners (8 with a corner on each side's diagonal). At width edge / 4 the strip below the
                // plane reaches the bottom: the bottom face's edges are open.
                let added = s.source.iter().filter(|&&x| x == u32::MAX).count();
                if chords && d > 2 {
                    let expected = if per_facet { 8 } else { 16 };
                    assert_eq!((added, g.open as usize), (expected, expected), "{what}");
                }
                assert!(area2_of(s) < area2_of(&whole), "{what}");
                assert_eq!(g, enveloped(&whole, &[&wall], &e), "{what}: a pure function");
            }
        }
        // Without walls the surface comes back whole.
        let free = enveloped(&whole, &[], &Envelope::new(1 << 30));
        assert!(free.cut.is_empty() && free.open == 0 && free.surface.triangles.len() == whole.triangles.len());
        // Fewer corners than the cells at the same level.
        let cells = gapped(&whole, &[&wall], 4);
        let env = enveloped(&whole, &[&wall], &Envelope::new(edge >> 4));
        assert!(env.surface.vertices.len() < cells.surface.vertices.len() && env.open < cells.open);
    }

    #[test]
    fn a_turned_wall_and_a_hole_are_kept_clear_of() {
        // A thin turned box pokes through the middle of a large square's facet: the kept part has a hole, and the
        // cut follows the turned sides with chords.
        let map = SceneMap::from_points(&[[-8.0; 3], [8.0; 3]]).unwrap();
        let mut spike = ObjectInput { name: "spike".into(), positions: Vec::new(), triangles: Vec::new() };
        let (a, b) = (0.35f64, 0.2f64);
        let (cs, sn) = (0.6f64.cos(), 0.6f64.sin());
        for k in 0..8 {
            let (x, y, z) = (if k & 1 == 1 { a } else { -a }, if k & 2 == 2 { b } else { -b }, if k & 4 == 4 { 3.0 } else { -3.0 });
            spike.positions.push([x * cs - y * sn, x * sn + y * cs, z]);
        }
        let quads = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
        spike.triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        let spike = std::sync::Arc::unwrap_or_clone(prepare(&map, &spike).surface.unwrap());
        let slab = cuboid([-4.0, -4.0, -0.5], [4.0, 4.0, 0.5]);
        let mut found = Vec::new();
        for e in [Envelope::new(1 << 33), Envelope { finer: 1, ..Envelope::new(1 << 32) }, Envelope { per_facet: false, ..Envelope::new(1 << 33) }, Envelope { chords: false, ..Envelope::new(1 << 33) }] {
            let g = enveloped(&slab, &[&spike], &e);
            let s = &g.surface;
            let near = Near::of(&[&spike], e.width);
            assert!((0..s.triangles.len()).all(|t| !near.meets(&corners(s, t), &mut found)), "{e:?}");
            assert!(g.open > 0 && !g.cut.is_empty(), "{e:?}");
            let mut uses: BTreeSet<(u32, u32)> = BTreeSet::new();
            for tri in &s.triangles {
                for k in 0..3 {
                    assert!(uses.insert((tri[k], tri[(k + 1) % 3])), "{e:?}");
                }
            }
            // The slab keeps most of its area: only the holes round the spike go.
            assert!(area2_of(s) > 0.97 * area2_of(&slab), "{e:?}");
        }
    }

    /// A random lattice of level m near the cube's centre: b − a and c − a are 2^m times vectors with coordinates up to
    /// `size` / 2^m (at least 1); None for a flat triangle.
    fn random_lattice(rng: &mut Rng, m: u32, size: i64) -> Option<(Tri, Lattice)> {
        let a: Point = [0; 3].map(|_| (1i64 << 39) + rng.range(-size, size));
        let r = (size >> m).max(1);
        let du: [i64; 3] = [0; 3].map(|_| rng.range(-r, r));
        let dv: [i64; 3] = [0; 3].map(|_| rng.range(-r, r));
        let tri = [a, [0, 1, 2].map(|k| a[k] + (du[k] << m)), [0, 1, 2].map(|k| a[k] + (dv[k] << m))];
        (triangle_normal(&tri[0], &tri[1], &tri[2]) != [0; 3]).then_some((tri, Lattice { a, du, dv, n: 1 << m }))
    }

    /// A wall triangle for a lattice: the triangle moved by w or w + 1 along an axis (`kind` 0: a tie at every cell),
    /// three points of its plane around it (1: walls in the plane), or three points off it by up to 2 w (2).
    fn random_wall(rng: &mut Rng, tri: &Tri, l: &Lattice, w: i64, kind: u32) -> Tri {
        let n = l.n;
        match kind {
            0 => {
                let (axis, s) = (rng.below(3) as usize, rng.range(0, 1));
                tri.map(|p| {
                    let mut q = p;
                    q[axis] += w + s;
                    q
                })
            }
            1 => [0; 3].map(|_| l.point([rng.range(-n, 2 * n), rng.range(-n, 2 * n)])),
            _ => [0; 3].map(|_| l.point([rng.range(-n, 2 * n), rng.range(-n, 2 * n)]).map(|x| x + rng.range(-2 * w, 2 * w))),
        }
    }

    /// A convex polygon of 4 to 6 corners for a lattice, in order: a rounded circle in the plane of two vectors (the
    /// lattice's own, a wall in its plane, or random ones) about a point near the triangle; None if the rounding is not
    /// strictly convex. A cell meets its envelope if it meets the envelope of a triangle of its fan.
    fn random_polygon(rng: &mut Rng, l: &Lattice, size: i64, m: u32) -> Option<Vec<Point>> {
        let r = (size >> m).max(1);
        let (u, v): ([i64; 3], [i64; 3]) = if rng.below(2) == 0 { (l.du, l.dv) } else { ([0; 3].map(|_| rng.range(-r, r)), [0; 3].map(|_| rng.range(-r, r))) };
        let n = l.n;
        let o = l.point([rng.range(0, n), rng.range(0, n)]);
        let k = rng.range(4, CORNERS as i64);
        let (radius, turn) = (1 + rng.range(0, 2 * n), rng.unit_f64() * 6.3);
        let flat: Vec<[i64; 2]> = (0..k)
            .map(|i| {
                let a = turn + i as f64 * std::f64::consts::TAU / k as f64;
                [(radius as f64 * a.cos()).round() as i64, (radius as f64 * a.sin()).round() as i64]
            })
            .collect();
        let convex = (0..k as usize).all(|i| orient(flat[i], flat[(i + 1) % k as usize], flat[(i + 2) % k as usize]) > 0);
        let corners: Vec<Point> = flat.iter().map(|q| [0, 1, 2].map(|c| o[c] + q[0] * u[c] + q[1] * v[c])).collect();
        (convex && triangle_normal(&corners[0], &corners[1], &corners[2]) != [0; 3]).then_some(corners)
    }

    /// Whether a cell of a lattice meets the envelope of a piece: of one of its fan's triangles (`within`).
    fn fan_within(cell: &[[i64; 2]; 3], l: &Lattice, piece: &[Point], w: i64) -> bool {
        (1..piece.len() - 1).any(|i| within(&cell.map(|q| l.point(q)), &[piece[0], piece[i], piece[i + 1]], w))
    }

    #[test]
    fn the_linear_test_is_within() {
        // T6.23b ("14.1"): a cell of a lattice (of one or more lattice steps, upright or inverted) or a lattice point
        // against a wall triangle or a convex polygon: the linear forms give `within`'s answer (of a triangle of the
        // polygon's fan), with the filter and without; at small coordinates (exact ties everywhere), at grid scale, and
        // next to ties (the triangle moved by w or w + 1).
        let mut rng = Rng::new(17);
        let (mut met, mut apart, mut flat, mut polygons) = (0u32, 0u32, 0u32, 0u32);
        for k in 0..4000 {
            let m = rng.range(0, 4) as u32;
            let size = [6i64 << m, 1 << 22, 1 << 37][k % 3];
            let Some((tri, l)) = random_lattice(&mut rng, m, size) else { continue };
            let w = rng.range(1, ((size >> m) / 2).max(1));
            // A triangle, or a convex polygon one time in four.
            let wall: Vec<Point> = if k % 4 == 1 {
                let Some(p) = random_polygon(&mut rng, &l, size, m) else { continue };
                p
            } else {
                random_wall(&mut rng, &tri, &l, w, (k / 3 % 3) as u32).to_vec()
            };
            if triangle_normal(&wall[0], &wall[1], &wall[2]) == [0; 3] {
                continue;
            }
            let facing = Facing::new(&l, &wall, w);
            (flat, polygons) = (flat + facing.is_none() as u32, polygons + (wall.len() > 3) as u32);
            let n = l.n;
            for _ in 0..24 {
                let s = 1i64 << rng.range(0, m as i64);
                let kind = rng.below(3);
                let c: [[i64; 2]; 3] = match kind {
                    0 => {
                        let j = rng.range(0, n - s);
                        let i = rng.range(0, n - s - j);
                        [[i, j], [i + s, j], [i, j + s]]
                    }
                    1 if n >= 2 * s => {
                        let j = rng.range(0, n - 2 * s);
                        let i = rng.range(0, n - 2 * s - j);
                        [[i + s, j], [i + s, j + s], [i, j + s]]
                    }
                    _ => {
                        let j = rng.range(0, n);
                        [[rng.range(0, n - j), j]; 3]
                    }
                };
                let expected = fan_within(&c, &l, &wall, w);
                match &facing {
                    None => assert!(!expected, "{tri:?} {wall:?} {w} {c:?}"),
                    Some(f) => {
                        assert_eq!(f.meets(&c, true), expected, "filtered: {tri:?} {wall:?} {w} {c:?}");
                        assert_eq!(f.meets(&c, false), expected, "exact: {tri:?} {wall:?} {w} {c:?}");
                    }
                }
                (met, apart) = (met + expected as u32, apart + !expected as u32);
            }
        }
        assert!(met > 10000 && apart > 10000 && polygons > 300, "{met} {apart} {flat} {polygons}");
    }

    #[test]
    fn the_rows_are_the_cells_that_meet() {
        // T6.23b ("14.2"): the runs of `row_search` are the cells of the lattice that meet the envelope of the near wall
        // pieces (`within`, cell by cell, of the triangles of a polygon's fan), and `row_steps` reads from them the
        // boundary of `cell_steps`: random lattices up to level 5 among one to three wall triangles and a convex polygon,
        // at small coordinates (exact ties at the ends of the runs), at grid scale, with walls in the triangle's plane
        // and the triangle moved by w.
        let mut rng = Rng::new(23);
        let (mut cells, mut tested, mut polygons) = (0usize, 0u64, 0usize);
        let (mut numbering, mut traced_cycles) = (Numbering::default(), 0);
        for k in 0..1500 {
            let m = rng.range(0, 5) as u32;
            let size = [4i64 << m, 1 << 24, 1 << 37][k % 3];
            let Some((tri, l)) = random_lattice(&mut rng, m, size) else { continue };
            let w = rng.range(1, ((size >> m) / 2).max(1));
            let count = rng.range(1, 3);
            let walls: Vec<Tri> = (0..count)
                .map(|_| {
                    let kind = rng.below(3) as u32;
                    random_wall(&mut rng, &tri, &l, w, kind)
                })
                .collect();
            let mut near: Vec<Vec<Point>> = walls.into_iter().filter(|t| triangle_normal(&t[0], &t[1], &t[2]) != [0; 3]).map(|t| t.to_vec()).collect();
            if k % 3 != 2 {
                near.extend(random_polygon(&mut rng, &l, size, m));
            }
            near.retain(|p| fan_within(&[[0, 0], [l.n, 0], [0, l.n]], &l, p, w));
            if near.is_empty() {
                continue;
            }
            let mut counts = EnvelopeCounts::default();
            let pieces: Vec<Piece> = near.iter().map(|t| Piece::of(t)).collect();
            let runs = row_search(&l, &pieces, w, &mut counts);
            tested += counts.tests;
            let n = l.n;
            let mut expected: Vec<Run> = Vec::new();
            let mut removed = Vec::new();
            for j in 0..n {
                for kind in [UPRIGHT, INVERTED] {
                    for i in 0..n - j - kind as i64 {
                        if !near.iter().any(|p| fan_within(&cell(kind, i, j), &l, p, w)) {
                            continue;
                        }
                        removed.push(cell(kind, i, j));
                        match expected.last_mut() {
                            Some(r) if (r.0, r.1, r.3 + 1) == (j, kind, i) => r.3 = i,
                            _ => expected.push((j, kind, i, i)),
                        }
                    }
                }
            }
            cells += removed.len();
            polygons += near.iter().filter(|p| p.len() > 3).count();
            assert_eq!(runs, expected, "{tri:?} {near:?} {w}");
            let (steps, gone) = row_steps(&runs, n);
            let (oracle, oracle_gone) = cell_steps(&removed, n);
            assert_eq!(steps, oracle, "{tri:?} {near:?} {w}");
            // T1.18a: the vertices numbered by height name each end once, and the cycles traced on them are those of
            // the vertices sorted and searched (the numbering before it), position by position.
            let sides = sides(&steps, gone.clone(), n);
            let (mut local, mut edges) = (Vec::new(), Vec::new());
            number(&steps, &sides, n, &mut numbering, &mut local, &mut edges);
            let all: Vec<Step> = steps.iter().chain(&sides).copied().collect();
            let mut sorted: Vec<[i64; 2]> = all.iter().flat_map(|&(a, b)| [a, b]).collect();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(local.len(), sorted.len());
            assert!(edges.iter().zip(&all).all(|(&(a, b), s)| (local[a], local[b]) == *s));
            let at = |q: [i64; 2]| sorted.binary_search(&q).unwrap();
            let before: Vec<(usize, usize)> = all.iter().map(|&(a, b)| (at(a), at(b))).collect();
            let traced = |edges: &[(usize, usize)], p: &[[i64; 2]]| chain(edges, p).into_iter().map(|c| c.into_iter().map(|x| p[x]).collect::<Vec<_>>()).collect::<Vec<_>>();
            let cycles = traced(&edges, &local);
            assert_eq!(cycles, traced(&before, &sorted), "{tri:?} {near:?} {w}");
            traced_cycles += cycles.len();
            // The sides' intervals cover the same parts.
            let covered = |g: &[Vec<(i64, i64)>; 3]| {
                g.clone().map(|mut v| {
                    v.sort_unstable();
                    let mut out: Vec<(i64, i64)> = Vec::new();
                    for (a, b) in v {
                        match out.last_mut() {
                            Some(x) if a <= x.1 => x.1 = x.1.max(b),
                            _ => out.push((a, b)),
                        }
                    }
                    out
                })
            };
            assert_eq!(covered(&gone), covered(&oracle_gone), "{tri:?} {near:?} {w}");
        }
        assert!(cells > 20000 && polygons > 300 && traced_cycles > 300, "{cells} cells, {tested} tested whole, {polygons} polygons, {traced_cycles} cycles");
    }

    /// An object of `kind` turned by `tilt` about x and by `turn` about z, moved by `by`, prepared with a mapping of
    /// [-8, 8]^3.
    fn posed(kind: ObjectKind, turn: f64, tilt: f64, by: [f64; 3]) -> Surface {
        let map = SceneMap::from_points(&[[-8.0; 3], [8.0; 3]]).unwrap();
        let mut o = object_scene(kind, 0, 3).remove(0);
        let (c, s, ct, st) = (turn.cos(), turn.sin(), tilt.cos(), tilt.sin());
        for p in o.positions.iter_mut() {
            let (x, y, z) = (p[0], p[1] * ct - p[2] * st, p[1] * st + p[2] * ct);
            *p = [x * c - y * s + by[0], x * s + y * c + by[1], z + by[2]];
        }
        std::sync::Arc::unwrap_or_clone(prepare(&map, &o).surface.expect("a valid surface"))
    }

    #[test]
    fn the_rows_build_the_surface_of_the_cells() {
        // T6.23b: the surface built by rows is the cell search's, bit for bit: boxes, cylinders, spheres, needles and
        // slabs turned into a box or two, at widths edge / 2^d, with the settings of T6.22a (chords or not, per facet or
        // not, a level finer).
        let mut rng = Rng::new(29);
        let kinds = [ObjectKind::Box, ObjectKind::CylinderCentredCap, ObjectKind::Icosphere, ObjectKind::Needle, ObjectKind::Slab];
        let mut cut = 0;
        for k in 0..20 {
            let (turn, tilt) = (rng.unit_f64() * 6.3, rng.unit_f64() * 6.3);
            let whole = posed(kinds[k % kinds.len()], turn, tilt, [0.0; 3]);
            let walls: Vec<Surface> = (0..1 + k % 2)
                .map(|_| {
                    let by = [0, 1, 2].map(|_| rng.unit_f64() * 3.0 - 1.5);
                    let tilt = if k % 3 == 0 { 0.0 } else { rng.unit_f64() };
                    posed(ObjectKind::Box, rng.unit_f64() * 6.3, tilt, by)
                })
                .collect();
            let walls: Vec<&Surface> = walls.iter().collect();
            let edge = (0..whole.triangles.len())
                .flat_map(|t| {
                    let c = corners(&whole, t);
                    (0..3).flat_map(move |e| (0..3).map(move |i| (c[e][i] - c[(e + 1) % 3][i]).abs()))
                })
                .max()
                .unwrap();
            for d in [2u32, 4, 5] {
                let settings = [(0, true, false), (0, false, false), (0, true, true), (1, true, false)];
                let (finer, chords, per_facet) = settings[(k + d as usize) % settings.len()];
                let e = Envelope { width: edge >> d, finer, chords, per_facet };
                let rows = enveloped(&whole, &walls, &e);
                assert_eq!(rows, enveloped_by_cells(&whole, &walls, &e), "case {k}, {e:?}");
                cut += rows.cut.len();
            }
        }
        assert!(cut > 200, "{cut} cut triangles");
    }
}
