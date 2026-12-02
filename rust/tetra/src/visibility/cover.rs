//! The cover (T1.11; docs/mimari/ortme.md "3."): it sorts the candidate facets of a flood by what the nearer candidates
//! leave of them in the open frustum. The flood of a single mesh takes it unless its workspace turns it off
//! (`CameraView::set_cover`; T1.11b).
//!
//! A candidate facet is cut into convex units: its in-plane triangles merged while the union stays strictly convex
//! ("3." Birimler). A unit g is the closed cone of directions from the eye to it, cut to the frustum: a convex polygon
//! of the image whose sides are planes through the eye. The open cone of every unit nearer than g (a plane separating
//! the two has the eye strictly on its side) is taken from it. A region of positive area left is seen
//! (`Verdict::Seen`). What is left otherwise lies on lines and points: on the sides and corners of the nearer units. A
//! ray along such a line or through such a point is cut only where it crosses a surface at a nearer edge or vertex:
//! where the edge lies inside its facet, or the region just beyond the edge or vertex, along the ray, is not the region
//! the facet is seen from. A part of a line or a point that no crossing cuts is a point seen under the closed rule
//! (`Verdict::Thin`, with its witness); with nothing left the facet is hidden (`Verdict::Hidden`).
//!
//! The setup (the planes, the units, their bins) is made once per flood on the calling thread; then every candidate is
//! a unit of work that only reads it (`CoverJob`), so a caller may sort the candidates on threads of its own, each with
//! a scratch of its own (`CoverScratch`), in any order. The flood takes the verdicts back in the order of the
//! candidates (T1.11b). The candidates may come from several meshes (`CoverSource`: the cells of a view through the
//! membranes, T1.11c): a unit is made of its facet in its own mesh, the crossings at its edges and vertices are found
//! there, and regions are compared by the numbers the caller gives them.
//!
//! Every decision is a sign: of `plane_det` on normals of planes through the eye (below 2^82), of i128 dot products,
//! of `orient3d` on grid points, of an orientation in a facet's plane on grid coordinates. A point below the grid is not
//! sorted: its facet is kept (`Verdict::Unknown`) and its units hide nothing. The bins that pair the units are widened
//! f64 boxes of the image: they only choose which pairs are tested.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use super::camera::Frustum;
use crate::grid::Point;
use crate::mesh::{Facet, Mesh, TetId, VertexId};
use crate::predicates::deep::Pos;
use crate::predicates::{orient3d, plane_det, plane_det_f64};
use crate::walk::{Walker, edge_ring_into};

type V3 = [i128; 3];

fn sub(a: &V3, b: &V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: &V3, b: &V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: &V3, b: &V3) -> i128 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn wide(p: &Point) -> V3 {
    p.map(|x| x as i128)
}

/// True if two normals of planes through the eye (components below 2^82) are parallel: every component of their cross
/// product, e_k . (a x b), is 0 (`plane_det`; the product itself does not fit i128).
fn parallel(a: &V3, b: &V3) -> bool {
    [[1, 0, 0], [0, 1, 0], [0, 0, 1]].iter().all(|e| plane_det(e, a, b) == 0)
}

/// What the cover finds of a candidate facet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// Every direction to it in the open frustum is cut by a nearer candidate.
    Hidden,
    /// Only lines or points of it are left uncovered, and a part of them crosses no surface on the way: a visible point
    /// under the closed rule, of zero area.
    Thin,
    /// Not sorted (a point below the grid, too many pieces): kept.
    Unknown,
    /// A region of positive area of it, in the open frustum, is covered by no nearer candidate.
    Seen,
}

/// Sizes of the cover of a flood.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoverStats {
    pub seen: u32,
    pub thin: u32,
    pub hidden: u32,
    pub unknown: u32,
    /// The convex units the candidates were cut into, and their triangles.
    pub units: u32,
    pub triangles: u32,
    /// Pairs of units the bins gave, and of them those whose first is nearer.
    pub pairs: u64,
    pub nearer: u64,
    /// Pieces the subtractions left (summed over the steps), and the residues the lines and points were sorted for.
    pub pieces: u64,
    pub residues: u32,
    /// Units seen by a sample direction, without subtractions (T1.25c).
    pub sampled: u32,
}

/// A direction from the eye: s (a x b), a and b the normals of two planes through the eye (components below 2^82).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ray {
    pub a: [i128; 3],
    pub b: [i128; 3],
    pub s: i8,
}

impl Ray {
    /// True if direction d (components below 2^82) points along the ray.
    fn holds(&self, d: &V3) -> bool {
        dot(&self.a, d) == 0 && dot(&self.b, d) == 0 && plane_det(d, &self.a, &self.b) == self.s as i32
    }

    /// The side of the ray of the plane through the eye with normal m.
    fn side(&self, m: &V3) -> i32 {
        self.s as i32 * plane_det(m, &self.a, &self.b)
    }

    /// Of a and b, a plane through the ray other than `plane`.
    fn across(&self, plane: &V3) -> &V3 {
        if parallel(&self.a, plane) { &self.b } else { &self.a }
    }

    /// The ray as f64, scaled to its largest component (for descriptions alone).
    fn approx(&self) -> [f64; 3] {
        let f = |n: &V3| n.map(|x| x as f64);
        let (a, b) = (f(&self.a), f(&self.b));
        let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let m = c.iter().fold(0.0f64, |m, x| m.max(x.abs())) * self.s as f64;
        c.map(|x| x / m)
    }
}

/// What the cover leaves of a thin facet (T1.11b; docs/mimari/ortme.md "3." Tanık): directions from the eye along which
/// the facet is seen under the closed rule, of zero area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Witness {
    /// One direction.
    Point(Ray),
    /// The directions on a plane through the eye (normal `plane`) from one end to the other, the shorter way.
    Segment { plane: [i128; 3], ends: [Ray; 2] },
}

impl Witness {
    /// True if direction d from the eye (components below 2^82) is one of the witness's.
    pub fn holds(&self, d: &[i128; 3]) -> bool {
        match self {
            Witness::Point(r) => r.holds(d),
            Witness::Segment { plane, ends: [u, w] } => {
                if dot(plane, d) != 0 {
                    return false;
                }
                // On the other end's side of the plane through each end across `plane`, or along that end.
                let within = |end: &Ray, other: &Ray| {
                    let m = end.across(plane);
                    match dot(m, d).signum() {
                        0 => end.holds(d),
                        s => s as i32 == other.side(m),
                    }
                };
                within(u, w) && within(w, u)
            }
        }
    }
}

impl fmt::Display for Witness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let show = |v: [f64; 3]| format!("[{:.4}, {:.4}, {:.4}]", v[0], v[1], v[2]);
        match self {
            Witness::Point(r) => write!(f, "point {}", show(r.approx())),
            Witness::Segment { plane, ends: [u, w] } => write!(f, "segment {} .. {} on plane {plane:?}", show(u.approx()), show(w.approx())),
        }
    }
}

/// A mesh the candidates of a cover come from (a single mesh, or a cell's mesh in a view through the membranes), with
/// the numbers of its owner sets as the candidates' regions are numbered (None: the owner set itself).
#[derive(Clone, Copy)]
pub(crate) struct CoverSource<'a> {
    pub(crate) mesh: &'a Mesh,
    pub(crate) regions: Option<&'a [u32]>,
}

impl CoverSource<'_> {
    fn region(&self, set: u32) -> u32 {
        self.regions.map_or(set, |r| r[set as usize])
    }
}

/// A candidate of a cover: its source, its facet there, and the number of the region it is seen through.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CoverItem {
    pub(crate) source: u32,
    pub(crate) facet: u32,
    pub(crate) region: u32,
}

/// The most pieces a unit's remainder may have; past it the facet is kept (`Verdict::Unknown`).
const MAX_PIECES: usize = 4096;

/// The bins per side of the image.
const BINS: usize = 32;

/// A unit whose box covers more bins than this is not put into them but onto the list of large units, which every unit
/// is paired with; such a unit is paired with every unit.
const LARGE: usize = 64;

/// A direction of the image: s (P[a] x P[b]), pointing ahead (f . d > 0); the side of the polygon from it to the next
/// vertex lies in plane `next`.
#[derive(Clone, Copy, Debug)]
struct Vtx {
    a: u32,
    b: u32,
    s: i8,
    next: u32,
}

/// A closed convex piece of the image: a polygon of positive area, a segment on plane `line` (two vertices) or a
/// point; its vertices are `start..start + len` of an arena.
#[derive(Clone, Copy, Debug)]
struct Piece {
    start: u32,
    len: u32,
    area: bool,
    line: u32,
}

/// The planes through the eye that pieces are made of (inward normals: the inside is n . d ≥ 0), and f, the mean
/// direction of the frustum; each also as f64 for `plane_det_f64`.
#[derive(Default)]
struct Geo {
    p: Vec<V3>,
    pf: Vec<[f64; 3]>,
    f: V3,
    ff: [f64; 3],
}

impl Geo {
    fn plane(&mut self, n: V3) -> u32 {
        self.p.push(n);
        self.pf.push(n.map(|x| x as f64));
        (self.p.len() - 1) as u32
    }

    /// A plane and its opposite.
    fn planes(&mut self, n: V3) -> (u32, u32) {
        let f = n.map(|x| x as f64);
        self.p.extend([n, n.map(|x| -x)]);
        self.pf.extend([f, f.map(|x| -x)]);
        ((self.p.len() - 2) as u32, (self.p.len() - 1) as u32)
    }

    fn clear(&mut self, f: V3) {
        self.p.clear();
        self.pf.clear();
        self.f = f;
        self.ff = f.map(|x| x as f64);
    }

    /// det(m, a, b) of three planes (`plane_det`).
    #[inline]
    fn det(&self, m: u32, a: u32, b: u32) -> i32 {
        let (m, a, b) = (m as usize, a as usize, b as usize);
        plane_det_f64(&self.pf[m], &self.pf[a], &self.pf[b], &self.p[m], &self.p[a], &self.p[b])
    }

    /// The side of direction v of plane m.
    #[inline]
    fn side(&self, v: &Vtx, m: u32) -> i32 {
        v.s as i32 * self.det(m, v.a, v.b)
    }

    /// The direction ahead on planes a and b (their line is not at right angles to f).
    fn meet(&self, a: u32, b: u32) -> Vtx {
        let (ia, ib) = (a as usize, b as usize);
        let s = plane_det_f64(&self.ff, &self.pf[ia], &self.pf[ib], &self.f, &self.p[ia], &self.p[ib]);
        debug_assert!(s != 0, "two planes meeting ahead");
        Vtx { a, b, s: s as i8, next: b }
    }

    /// True if two directions are one.
    fn same(&self, u: &Vtx, w: &Vtx) -> bool {
        self.side(w, u.a) == 0 && self.side(w, u.b) == 0
    }

    /// A direction as a ray by its planes' normals.
    fn ray(&self, v: &Vtx) -> Ray {
        Ray { a: self.p[v.a as usize], b: self.p[v.b as usize], s: v.s }
    }

    /// The piece `src` clipped to the closed half-space of plane m, appended to `out`: its area flag and line, None if
    /// empty.
    fn clip(&self, src: &[Vtx], area: bool, line: u32, m: u32, out: &mut Vec<Vtx>) -> Option<(bool, u32)> {
        let n = src.len();
        if n == 1 {
            return (self.side(&src[0], m) >= 0).then(|| {
                out.push(src[0]);
                (false, line)
            });
        }
        if !area {
            let (s0, s1) = (self.side(&src[0], m), self.side(&src[1], m));
            match (s0, s1) {
                (a, b) if a >= 0 && b >= 0 => out.extend_from_slice(src),
                (a, b) if a < 0 && b < 0 => return None,
                (a, _) if a > 0 => {
                    out.push(src[0]);
                    out.push(self.meet(line, m));
                }
                (0, _) => out.push(src[0]),
                (_, b) if b > 0 => {
                    out.push(self.meet(line, m));
                    out.push(src[1]);
                }
                _ => out.push(src[1]),
            }
            return Some((false, line));
        }
        let mut buf = [0i8; 48];
        let mut heap = Vec::new();
        let sd: &mut [i8] = if n <= buf.len() {
            &mut buf[..n]
        } else {
            heap.resize(n, 0);
            &mut heap
        };
        for (k, v) in src.iter().enumerate() {
            sd[k] = self.side(v, m) as i8;
        }
        if sd.iter().all(|&s| s <= 0) {
            if sd.iter().all(|&s| s < 0) {
                return None;
            }
            // The polygon touches the plane along a vertex or a side: the run of vertices in it.
            let k0 = (0..n).find(|&k| sd[k] == 0 && sd[(k + n - 1) % n] < 0).unwrap_or_else(|| (0..n).find(|&k| sd[k] == 0).unwrap());
            let mut k1 = k0;
            while sd[(k1 + 1) % n] == 0 && (k1 + 1) % n != k0 {
                k1 = (k1 + 1) % n;
            }
            out.push(src[k0]);
            if k1 != k0 && !self.same(&src[k0], &src[k1]) {
                out.push(src[k1]);
            }
            return Some((false, m));
        }
        for k in 0..n {
            let cur = src[k];
            let (sc, sn) = (sd[k], sd[(k + 1) % n]);
            if sc >= 0 {
                let mut v = cur;
                if sc == 0 && sn < 0 {
                    v.next = m;
                }
                out.push(v);
                if sc > 0 && sn < 0 {
                    let mut w = self.meet(cur.next, m);
                    w.next = m;
                    out.push(w);
                }
            } else if sn > 0 {
                let mut w = self.meet(cur.next, m);
                w.next = cur.next;
                out.push(w);
            }
        }
        Some((true, line))
    }
}

/// A convex unit of a candidate's facet: its corners are `start..start + len` of the setup's arenas (`verts`, `dirs`,
/// `sides`, `negs`, `inner`; side k joins corners k and k + 1, its plane through the eye has the unit on its inner
/// side). Its normal in the directions from the eye, its facet's plane (the normal's first nonzero component positive:
/// coplanar units share it) and its image box. Unusable if a corner lies below the grid.
#[derive(Clone)]
struct Unit {
    /// The candidate it is a unit of, and that candidate's source.
    item: u32,
    source: u32,
    start: u32,
    len: u32,
    normal: V3,
    plane: (V3, i128),
    bbox: [f64; 4],
    /// The bins its box covers; None if it misses the image (it is paired with nothing).
    cells: Option<[usize; 4]>,
    usable: bool,
}

/// A corner of a piece of a facet: its vertex, its grid point projected onto the facet's plane along the normal's
/// largest component, and whether the side from it to the next corner is an inner edge of the facet's in-plane
/// triangulation.
#[derive(Clone, Copy, Debug)]
struct Corner {
    v: VertexId,
    at: [i64; 2],
    inner: bool,
}

/// Scratch of the merging of a facet's triangles into convex units: the triangles' edges by key (with the triangle and
/// the side), the union-find parents and the cycles of corners of the roots.
#[derive(Default)]
struct Merge {
    edges: Vec<(VertexId, VertexId, u32, u8)>,
    parent: Vec<usize>,
    cycles: Vec<Vec<Corner>>,
    spare: Vec<Corner>,
}

fn root(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

impl Merge {
    /// Merges the in-plane triangles of facet f (outward order, every vertex on the grid) into strictly convex polygons
    /// (docs/mimari/ortme.md "3." Birimler): across each inner edge in the order of the edge keys, two pieces join if
    /// the union turns strictly the same way at both ends of the edge (an orientation in the facet's plane, projected
    /// along the normal's largest component). Two strictly convex pieces share one edge at most, so the union of the
    /// two is the one polygon. The cycles of the roots are the units.
    fn run(&mut self, mesh: &Mesh, f: &Facet) {
        let n = f.triangles.len();
        self.parent.clear();
        self.parent.extend(0..n);
        if self.cycles.len() < n {
            self.cycles.resize_with(n, Vec::new);
        }
        let k = (0..3).max_by_key(|&k| (f.normal[k].unsigned_abs(), std::cmp::Reverse(k))).unwrap();
        let sign = f.normal[k].signum() as i32;
        self.edges.clear();
        for (t, tri) in f.triangles.iter().enumerate() {
            let c = &mut self.cycles[t];
            c.clear();
            for (i, &v) in tri.iter().enumerate() {
                let p = mesh.pos(v).grid().expect("a grid point");
                c.push(Corner { v, at: [p[(k + 1) % 3], p[(k + 2) % 3]], inner: false });
                let w = tri[(i + 1) % 3];
                self.edges.push((v.min(w), v.max(w), t as u32, i as u8));
            }
        }
        self.edges.sort_unstable();
        // Strictly left of the facet's outward normal at v from u to w.
        let convex = |u: &Corner, v: &Corner, w: &Corner| {
            let (a, b, c) = (u.at.map(|x| x as i128), v.at.map(|x| x as i128), w.at.map(|x| x as i128));
            sign * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).signum() as i32 > 0
        };
        let Self { edges, parent, cycles, spare } = self;
        for run in edges.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
            if let &[(_, _, t1, i1), (_, _, t2, i2)] = run {
                cycles[t1 as usize][i1 as usize].inner = true;
                cycles[t2 as usize][i2 as usize].inner = true;
            }
        }
        for run in edges.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
            let &[(lo, hi, t1, _), (_, _, t2, _)] = run else { continue };
            let (p1, p2) = (root(parent, t1 as usize), root(parent, t2 as usize));
            if p1 == p2 {
                continue;
            }
            let at_edge = |c: &[Corner], a: VertexId, b: VertexId| (0..c.len()).find(|&i| c[i].v == a && c[(i + 1) % c.len()].v == b);
            // P holds the edge as a to b, Q as b to a.
            let (p, q, ia, ib) = match (at_edge(&cycles[p1], lo, hi), at_edge(&cycles[p2], hi, lo)) {
                (Some(ia), Some(ib)) => (p1, p2, ia, ib),
                _ => match (at_edge(&cycles[p2], lo, hi), at_edge(&cycles[p1], hi, lo)) {
                    (Some(ia), Some(ib)) => (p2, p1, ia, ib),
                    _ => continue,
                },
            };
            let (pc, qc) = (&cycles[p], &cycles[q]);
            let (pm, qm) = (pc.len(), qc.len());
            let (a, b) = (&pc[ia], &pc[(ia + 1) % pm]);
            if !convex(&pc[(ia + pm - 1) % pm], a, &qc[(ib + 2) % qm]) || !convex(&qc[(ib + qm - 1) % qm], b, &pc[(ia + 2) % pm]) {
                continue;
            }
            // b round P to before a, a with Q's side from it, then Q after a to before b.
            let mut u = std::mem::take(spare);
            u.clear();
            u.extend((0..pm - 1).map(|s| pc[(ia + 1 + s) % pm]));
            u.push(Corner { inner: qc[(ib + 1) % qm].inner, ..*a });
            u.extend((2..qm).map(|s| qc[(ib + s) % qm]));
            *spare = std::mem::replace(&mut cycles[p], u);
            cycles[q].clear();
            parent[q] = p;
        }
    }
}

/// The setup of a cover, which its units of work share (`CoverJob`): the planes through the eye, the candidate facets
/// cut into convex units, their bins on the image, and the image's frame. Made once per flood on the calling thread
/// (`begin`); the units of work only read it.
#[derive(Default)]
pub(crate) struct CoverSetup {
    geo: Geo,
    e: Point,
    units: Vec<Unit>,
    /// Per candidate, its units.
    ranges: Vec<(u32, u32)>,
    /// Per candidate, the bin cells its units cover (a hint of its cost).
    weights: Vec<u32>,
    verts: Vec<VertexId>,
    dirs: Vec<V3>,
    sides: Vec<u32>,
    negs: Vec<u32>,
    /// Per side: whether it is an inner edge of its facet's in-plane triangulation (not always an edge of the mesh): a
    /// ray through it crosses the facet.
    inner: Vec<bool>,
    bins: Vec<Vec<u32>>,
    /// The usable units whose boxes cover more than `LARGE` bins.
    large: Vec<u32>,
    rect: [f64; 4],
    right: V3,
    up: V3,
    /// Unique to the setup: a scratch made for another clears its caches (`CoverScratch::ready`).
    generation: u64,
    /// The candidates.
    items: usize,
    merge: Merge,
    triangles: u32,
}

/// The setups made so far (`CoverSetup::generation`).
static GENERATIONS: AtomicU64 = AtomicU64::new(1);

impl CoverSetup {
    /// Sets the cover up for the candidates of a flood from e, each a facet of one of the sources: false if e lies below
    /// the grid (nothing is sorted).
    pub(crate) fn begin(&mut self, sources: &[CoverSource], frustum: &Frustum, e: Pos, items: &[CoverItem]) -> bool {
        self.generation = GENERATIONS.fetch_add(1, Ordering::Relaxed);
        self.items = items.len();
        self.units.clear();
        self.ranges.clear();
        self.weights.clear();
        self.triangles = 0;
        let Some(e) = e.grid().copied() else {
            return false;
        };
        self.e = e;
        let c = frustum.corners().map(|c| c.map(|x| x as i128));
        let sum = |s: [i128; 4]| [0, 1, 2].map(|k| (0..4).map(|i| s[i] * c[i][k]).sum::<i128>());
        (self.right, self.up) = (sum([-1, -1, 1, 1]), sum([-1, 1, 1, -1]));
        self.geo.clear(sum([1, 1, 1, 1]));
        for n in frustum.normals() {
            self.geo.plane(*n);
        }
        let mut rect = [f64::MAX, f64::MIN, f64::MAX, f64::MIN];
        for d in &c {
            let (u, v) = self.image(d).expect("a frustum corner lies ahead");
            rect = [rect[0].min(u), rect[1].max(u), rect[2].min(v), rect[3].max(v)];
        }
        let (wu, wv) = (rect[1] - rect[0], rect[3] - rect[2]);
        self.rect = [rect[0] - 1e-6 * wu, rect[1] + 1e-6 * wu, rect[2] - 1e-6 * wv, rect[3] + 1e-6 * wv];

        let ew = wide(&e);
        self.verts.clear();
        self.dirs.clear();
        self.sides.clear();
        self.negs.clear();
        self.inner.clear();
        for (i, item) in items.iter().enumerate() {
            let from = self.units.len() as u32;
            self.units_of(sources[item.source as usize].mesh, i as u32, item, &ew);
            self.ranges.push((from, self.units.len() as u32));
        }
        if self.bins.len() != BINS * BINS {
            self.bins = vec![Vec::new(); BINS * BINS];
        }
        self.bins.iter_mut().for_each(Vec::clear);
        self.large.clear();
        for &(from, to) in &self.ranges {
            let mut weight = 0;
            for k in from..to {
                let t = &mut self.units[k as usize];
                if !t.usable {
                    continue;
                }
                t.cells = cells(&self.rect, &t.bbox);
                if let Some([u0, u1, v0, v1]) = t.cells {
                    let covered = (u1 - u0 + 1) * (v1 - v0 + 1);
                    weight += covered as u32;
                    if covered > LARGE {
                        self.large.push(k);
                        continue;
                    }
                    for v in v0..=v1 {
                        for u in u0..=u1 {
                            self.bins[v * BINS + u].push(k);
                        }
                    }
                }
            }
            self.weights.push(weight);
        }
        true
    }

    /// The convex units of candidate i, a facet of `mesh`; one unusable unit if a vertex of it lies below the grid.
    fn units_of(&mut self, mesh: &Mesh, i: u32, item: &CoverItem, e: &V3) {
        let f = &mesh.facets[item.facet as usize];
        let flip = f.normal.iter().find(|&&x| x != 0).is_some_and(|&x| x < 0);
        let plane = if flip { (f.normal.map(|x| -x), -f.offset) } else { (f.normal, f.offset) };
        self.triangles += f.triangles.len() as u32;
        if f.triangles.iter().flatten().any(|&v| mesh.pos(v).grid().is_none()) {
            let start = self.verts.len() as u32;
            self.units.push(Unit { item: i, source: item.source, start, len: 0, normal: [0; 3], plane, bbox: self.rect, cells: None, usable: false });
            return;
        }
        let mut merge = std::mem::take(&mut self.merge);
        merge.run(mesh, f);
        for t in 0..f.triangles.len() {
            if merge.parent[t] == t {
                self.unit_of(mesh, (i, item.source), plane, &merge.cycles[t], e);
            }
        }
        self.merge = merge;
    }

    /// A unit of a facet from its corners in outward order (a strictly convex polygon), with its planes and box.
    fn unit_of(&mut self, mesh: &Mesh, (item, source): (u32, u32), plane: (V3, i128), corners: &[Corner], e: &V3) {
        let n = corners.len();
        let start = self.verts.len() as u32;
        let mut unit = Unit { item, source, start, len: n as u32, normal: [0; 3], plane, bbox: self.rect, cells: None, usable: false };
        for c in corners {
            self.verts.push(c.v);
            self.dirs.push(sub(&wide(mesh.pos(c.v).grid().expect("a grid point")), e));
            self.inner.push(c.inner);
        }
        let d = &self.dirs[start as usize..];
        // The eye's side of the unit's plane: every corner off a side lies on one side of it.
        let s = dot(&cross(&d[0], &d[1]), &d[2]).signum();
        for k in 0..n {
            let mut m = cross(&d[k], &d[(k + 1) % n]);
            if s < 0 {
                m = m.map(|x| -x);
            }
            let (side, neg) = self.geo.planes(m);
            self.sides.push(side);
            self.negs.push(neg);
        }
        if s != 0 {
            unit.normal = cross(&sub(&d[1], &d[0]), &sub(&d[2], &d[0]));
            unit.usable = true;
            let mut b = [f64::MAX, f64::MIN, f64::MAX, f64::MIN];
            let mut ahead = true;
            for d in d {
                let Some((u, v)) = self.image(d) else {
                    ahead = false;
                    break;
                };
                b = [b[0].min(u), b[1].max(u), b[2].min(v), b[3].max(v)];
            }
            if ahead {
                let (su, sv) = (1e-7 * (self.rect[1] - self.rect[0]), 1e-7 * (self.rect[3] - self.rect[2]));
                unit.bbox = [b[0] - su, b[1] + su, b[2] - sv, b[3] + sv];
            }
        }
        self.units.push(unit);
    }

    /// The image of a direction ahead: its coordinates along the image's axes (f64, for the bins alone).
    fn image(&self, d: &V3) -> Option<(f64, f64)> {
        let fd = dot(&self.geo.f, d);
        (fd > 0).then(|| (dot(&self.right, d) as f64 / fd as f64, dot(&self.up, d) as f64 / fd as f64))
    }

    /// The sizes of the setup: the units and the triangles of the candidates.
    pub(crate) fn sizes(&self) -> (u32, u32) {
        (self.units.len() as u32, self.triangles)
    }

    fn corners(&self, t: &Unit) -> std::ops::Range<usize> {
        t.start as usize..(t.start + t.len) as usize
    }
}

/// Reusable scratch of the arenas of the subtractions: two arenas of pieces and two of vertices for the chains of clips.
#[derive(Default)]
struct Arenas {
    va: Vec<Vtx>,
    pa: Vec<Piece>,
    vb: Vec<Vtx>,
    pb: Vec<Piece>,
    t1: Vec<Vtx>,
    t2: Vec<Vtx>,
}

/// A thread's scratch for sorting the candidates of a cover (`CoverJob::sort`): the stamps and the nearer units of the
/// unit at hand, the arenas of the subtractions, a walker, and the regions beyond edges and vertices along the rays from
/// the eye, kept for one setup.
#[derive(Default)]
pub struct CoverScratch {
    generation: u64,
    stamps: Vec<u32>,
    /// By candidate: stamped when its plane shows that none of its units lies in front of the unit at hand.
    behind: Vec<u32>,
    stamp: u32,
    near: Vec<u32>,
    arenas: Arenas,
    walker: Option<Walker>,
    ring: Vec<TetId>,
    /// By source and edge or vertex: the regions beyond it along the rays from the eye.
    edge_far: HashMap<(u32, VertexId, VertexId), Vec<u32>>,
    vertex_far: HashMap<(u32, VertexId), Vec<u32>>,
}

impl CoverScratch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ready for a setup: the caches of another setup are dropped.
    fn ready(&mut self, setup: &CoverSetup) {
        if self.generation != setup.generation {
            self.generation = setup.generation;
            self.edge_far.clear();
            self.vertex_far.clear();
        }
        if self.stamps.len() < setup.units.len() {
            self.stamps.resize(setup.units.len(), 0);
        }
        if self.behind.len() < setup.items {
            self.behind.resize(setup.items, 0);
        }
    }
}

/// The cover's verdict on one candidate (`CoverJob::sort`): what is left of it if it is thin, and the sizes of its
/// sorting.
#[derive(Clone, Debug)]
pub struct Sorted {
    pub verdict: Verdict,
    pub witness: Option<Witness>,
    pairs: u64,
    nearer: u64,
    pieces: u64,
    residues: u32,
    sampled: u32,
}

impl Sorted {
    /// Adds its sizes and verdict to a cover's.
    pub(crate) fn count(&self, stats: &mut CoverStats) {
        match self.verdict {
            Verdict::Seen => stats.seen += 1,
            Verdict::Thin => stats.thin += 1,
            Verdict::Hidden => stats.hidden += 1,
            Verdict::Unknown => stats.unknown += 1,
        }
        stats.pairs += self.pairs;
        stats.nearer += self.nearer;
        stats.pieces += self.pieces;
        stats.residues += self.residues;
        stats.sampled += self.sampled;
    }
}

/// The cover of a flood's candidates (T1.11b; docs/mimari/ortme.md "3."): a unit of work per candidate. A unit only
/// reads the mesh and the setup, and its result is a value (`Sorted`), so a caller may sort the candidates on threads of
/// its own, each with a scratch of its own, in any order; the flood takes the verdicts back in the order of the
/// candidates. The core starts no thread.
pub struct CoverJob<'a> {
    pub(crate) sources: &'a [CoverSource<'a>],
    pub(crate) setup: &'a CoverSetup,
    pub(crate) items: &'a [CoverItem],
}

/// The closed pieces of `src` outside the open convex region {planes > 0} (`negs` their opposites), appended to `out`:
/// src ∩ {negs[i] ≥ 0} ∩ {planes[j] ≥ 0, j < i}. `dirs` are the generators of the region when it is a unit's cone.
#[allow(clippy::too_many_arguments)]
fn subtract(geo: &Geo, src: &[Vtx], piece: Piece, planes: &[u32], negs: &[u32], dirs: Option<&[V3]>, out_v: &mut Vec<Vtx>, out_p: &mut Vec<Piece>, t1: &mut Vec<Vtx>, t2: &mut Vec<Vtx>) {
    let keep = |out_v: &mut Vec<Vtx>, out_p: &mut Vec<Piece>| {
        let start = out_v.len() as u32;
        out_v.extend_from_slice(src);
        out_p.push(Piece { start, ..piece });
    };
    // Apart: a plane of the region with the whole piece on its closed outer side, or (for a polygon and a unit) a side
    // of the piece with the whole unit on its closed outer side; a segment whose line the open region misses.
    if planes.iter().any(|&h| src.iter().all(|v| geo.side(v, h) <= 0)) {
        return keep(out_v, out_p);
    }
    if let Some(d) = dirs {
        if piece.area {
            if src.iter().any(|v| d.iter().all(|d| dot(&geo.p[v.next as usize], d) <= 0)) {
                return keep(out_v, out_p);
            }
        } else if src.len() == 2 {
            let l = &geo.p[piece.line as usize];
            let (mut pos, mut neg) = (false, false);
            for d in d {
                match dot(l, d).signum() {
                    1 => pos = true,
                    -1 => neg = true,
                    _ => {}
                }
            }
            if !(pos && neg) {
                return keep(out_v, out_p);
            }
        }
    }
    for i in 0..planes.len() {
        t1.clear();
        let Some((mut area, mut line)) = geo.clip(src, piece.area, piece.line, negs[i], t1) else { continue };
        let mut empty = false;
        for &h in &planes[..i] {
            t2.clear();
            match geo.clip(t1, area, line, h, t2) {
                Some((a, l)) => {
                    (area, line) = (a, l);
                    std::mem::swap(t1, t2);
                }
                None => {
                    empty = true;
                    break;
                }
            }
        }
        if !empty {
            let start = out_v.len() as u32;
            out_v.extend_from_slice(t1);
            out_p.push(Piece { start, len: t1.len() as u32, area, line });
        }
    }
}

/// A unit with at least this many nearer units is first tried with sample directions (`free_direction`; T1.25c): a
/// count, not a time (K4); it decides only how a verdict of `Seen` is found, never the verdict.
const SAMPLED: usize = 16;

/// Is there a sample direction strictly inside the convex cone `poly` (a unit's cone in the frustum, positive inside
/// the plane of each of its edges) and strictly outside the closed cone of every unit of `near` (T1.25c;
/// docs/mimari/gorus-evreleri.md "6.2")? The samples lie between the cone's middle and its corners and edges; each is
/// an integer direction near an f64 one, checked exactly. A sample is tried first against the nearer unit that held
/// the last one: the units are ordered by size, and a covered sample is mostly dropped by one of the first.
fn free_direction(setup: &CoverSetup, poly: &[Vtx], near: &[u32]) -> bool {
    let geo = &setup.geo;
    let rays: Vec<[f64; 3]> = poly
        .iter()
        .map(|v| {
            let (a, b) = (geo.pf[v.a as usize], geo.pf[v.b as usize]);
            let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]].map(|x| x * v.s as f64);
            let m = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
            c.map(|x| x / m)
        })
        .collect();
    if rays.len() < 3 || rays.iter().flatten().any(|x| !x.is_finite()) {
        return false;
    }
    let k = rays.len();
    let centre = [0, 1, 2].map(|j| rays.iter().map(|r| r[j]).sum::<f64>() / k as f64);
    let mut samples = vec![centre];
    for t in [0.2, 0.4, 0.6, 0.8, 0.95] {
        for i in 0..k {
            for u in [0.0, 0.25, 0.5, 0.75] {
                let x = [0, 1, 2].map(|j| rays[i][j] + u * (rays[(i + 1) % k][j] - rays[i][j]));
                samples.push([0, 1, 2].map(|j| centre[j] + t * (x[j] - centre[j])));
            }
        }
    }
    // The planes' components are below 2^82 (`Ray`): a direction of 2^38 keeps every dot product within i128.
    let holds = |h: u32, d: &V3| {
        let ht = &setup.units[h as usize];
        setup.sides[setup.corners(ht)].iter().all(|&m| dot(&geo.p[m as usize], d) >= 0)
    };
    let mut last = 0;
    'samples: for x in samples {
        let m = x.iter().fold(0.0f64, |m, y| m.max(y.abs()));
        let d: V3 = x.map(|y| (y / m * (1u64 << 38) as f64).round() as i128);
        if !poly.iter().all(|v| dot(&geo.p[v.next as usize], &d) > 0) {
            continue;
        }
        if holds(near[last], &d) {
            continue;
        }
        for (i, &h) in near.iter().enumerate() {
            if i != last && holds(h, &d) {
                last = i;
                continue 'samples;
            }
        }
        return true;
    }
    false
}

/// The decision of one axis n with h's and g's ranges along it and the eye at 0 (`nearer`): Some(true) if h is nearer,
/// Some(false) if it is not, None if the axis does not separate them or holds the eye on its separating plane.
fn decide((hmin, hmax): (i128, i128), (gmin, gmax): (i128, i128)) -> Option<bool> {
    if hmin == hmax && gmin == gmax && hmin == gmin {
        return None;
    }
    if hmax <= gmin {
        if 0 <= hmax && 0 < gmin {
            return Some(true);
        }
        if 0 > hmax {
            return Some(false);
        }
    } else if gmax <= hmin {
        if 0 >= hmin && 0 > gmax {
            return Some(true);
        }
        if 0 < hmin {
            return Some(false);
        }
    }
    None
}

/// The range of n . p over the points p of t.
fn range(n: &V3, t: &[V3]) -> (i128, i128) {
    let mut r = (i128::MAX, i128::MIN);
    for p in t {
        let v = dot(n, p);
        r = (r.0.min(v), r.1.max(v));
    }
    r
}

/// Is convex polygon h nearer than convex polygon g from the eye along every ray that meets both (docs/mimari/ortme.md
/// "3.")? Both are given by the directions from the eye to their corners (the eye at the origin) and their normals;
/// `parallel` if their planes are (their facets' reduced normals are one). True if a plane separating them, among the
/// planes of the two and those spanned by a side of each (the separating axes of two convex polygons), has the eye
/// strictly on h's side and the eye is not between them (`decide`). Coplanar pairs and pairs with the eye on every such
/// plane are not. The axes are tried in that order and the cross products made as they are needed; the caller tries the
/// axis of h's plane first (`CoverJob::unit`), this the rest. Sizes: directions up to 2^40, sides up to 2^41, normals
/// and axes below 2^84, the dot products below 2^125.
fn nearer_across(h: &[V3], g: &[V3], gn: &V3, parallel: bool) -> bool {
    if let Some(d) = decide(range(gn, h), range(gn, g)) {
        return d;
    }
    if parallel {
        // Parallel planes that do not separate: one plane.
        return false;
    }
    let (hl, gl) = (h.len(), g.len());
    for i in 0..hl {
        let a = sub(&h[(i + 1) % hl], &h[i]);
        for j in 0..gl {
            let n = cross(&a, &sub(&g[(j + 1) % gl], &g[j]));
            if n == [0; 3] {
                continue;
            }
            if let Some(d) = decide(range(&n, h), range(&n, g)) {
                return d;
            }
        }
    }
    false
}

/// The bins of image rectangle r that a box meets, as ranges [u0, u1] x [v0, v1]; None if it misses the image.
fn cells(r: &[f64; 4], b: &[f64; 4]) -> Option<[usize; 4]> {
    if b[1] < r[0] || b[0] > r[1] || b[3] < r[2] || b[2] > r[3] {
        return None;
    }
    let at = |x: f64, lo: f64, hi: f64| (((x - lo) / (hi - lo) * BINS as f64).floor().max(0.0) as usize).min(BINS - 1);
    Some([at(b[0], r[0], r[1]), at(b[1], r[0], r[1]), at(b[2], r[2], r[3]), at(b[3], r[2], r[3])])
}

impl CoverJob<'_> {
    /// The number of units of work: the candidates.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The bin cells the units of candidate i cover: a hint of its cost, for a caller that sorts the largest first.
    pub fn weight(&self, i: usize) -> usize {
        self.setup.weights[i] as usize
    }

    /// Every candidate in order on the calling thread.
    pub fn sort_all(&self, scratch: &mut CoverScratch) -> Vec<Sorted> {
        (0..self.len()).map(|i| self.sort(scratch, i)).collect()
    }

    /// The verdict on candidate i, sorted in a scratch of the calling thread: the best of its units' (`Seen` ends it),
    /// `Unknown` if a unit is unusable.
    pub fn sort(&self, s: &mut CoverScratch, i: usize) -> Sorted {
        super::tell(super::ViewPart::Cover);
        s.ready(self.setup);
        let r0 = self.items[i].region;
        let (from, to) = self.setup.ranges[i];
        let mut out = Sorted { verdict: Verdict::Unknown, witness: None, pairs: 0, nearer: 0, pieces: 0, residues: 0, sampled: 0 };
        if (from..to).any(|t| !self.setup.units[t as usize].usable) {
            return out;
        }
        let mut best = Verdict::Hidden;
        for t in from..to {
            best = best.max(self.unit(s, t as usize, r0, &mut out));
            if best == Verdict::Seen {
                break;
            }
        }
        out.verdict = best;
        if best != Verdict::Thin {
            out.witness = None;
        }
        out
    }

    /// The verdict of unit g, seen from region r0.
    fn unit(&self, s: &mut CoverScratch, g: usize, r0: u32, out: &mut Sorted) -> Verdict {
        let setup = self.setup;
        let geo = &setup.geo;
        let gt = &setup.units[g];
        let gc = setup.corners(gt);
        // Its cone in the frustum.
        let Arenas { va, pa, vb, pb, t1, t2 } = &mut s.arenas;
        va.clear();
        pa.clear();
        t1.clear();
        for i in 0..4u32 {
            let mut v = geo.meet((i + 3) % 4, i);
            v.next = i;
            t1.push(v);
        }
        let (mut area, mut line) = (true, 0);
        for &m in &setup.sides[gc.clone()] {
            t2.clear();
            match geo.clip(t1, area, line, m, t2) {
                Some((a, l)) => {
                    (area, line) = (a, l);
                    std::mem::swap(t1, t2);
                }
                None => return Verdict::Hidden,
            }
        }
        if !area {
            // Not in the open frustum.
            return Verdict::Hidden;
        }
        va.extend_from_slice(t1);
        pa.push(Piece { start: 0, len: t1.len() as u32, area, line });

        // The nearer units: those in its bins and the large ones, or every unit in the image for a large unit.
        s.stamp = s.stamp.wrapping_add(1);
        if s.stamp == 0 {
            s.stamps.iter_mut().for_each(|x| *x = 0);
            s.behind.iter_mut().for_each(|x| *x = 0);
            s.stamp = 1;
        }
        s.near.clear();
        let gp = &setup.dirs[gc];
        let (stamps, behind, stamp, near) = (&mut s.stamps, &mut s.behind, s.stamp, &mut s.near);
        let mut pair = |h: u32| {
            let hu = h as usize;
            if stamps[hu] == stamp {
                return;
            }
            stamps[hu] = stamp;
            let ht = &setup.units[hu];
            let (a, b) = (&ht.bbox, &gt.bbox);
            if behind[ht.item as usize] == stamp
                || ht.cells.is_none()
                || ht.item == gt.item
                || ht.plane == gt.plane
                || a[1] < b[0]
                || a[0] > b[1]
                || a[3] < b[2]
                || a[2] > b[3]
            {
                return;
            }
            out.pairs += 1;
            // Directions from the eye: the eye is the origin. The axis of h's plane decides alike for every unit of its
            // facet (they share the plane and the orientation of the normal): if it says h is not nearer, none is.
            let hd = &setup.dirs[setup.corners(ht)];
            let is_nearer = match decide(range(&ht.normal, hd), range(&ht.normal, gp)) {
                Some(false) => {
                    behind[ht.item as usize] = stamp;
                    false
                }
                Some(true) => true,
                None => nearer_across(hd, gp, &gt.normal, ht.plane.0 == gt.plane.0),
            };
            if is_nearer {
                near.push(h);
            }
        };
        if let Some([u0, u1, v0, v1]) = gt.cells {
            if (u1 - u0 + 1) * (v1 - v0 + 1) > LARGE {
                for h in 0..setup.units.len() as u32 {
                    pair(h);
                }
            } else {
                for v in v0..=v1 {
                    for u in u0..=u1 {
                        for &h in &setup.bins[v * BINS + u] {
                            pair(h);
                        }
                    }
                }
                for &h in &setup.large {
                    pair(h);
                }
            }
        }
        out.nearer += s.near.len() as u64;
        let area_of = |t: &Unit| (t.bbox[1] - t.bbox[0]) * (t.bbox[3] - t.bbox[2]);
        let units = &setup.units;
        s.near.sort_by(|&x, &y| area_of(&units[y as usize]).total_cmp(&area_of(&units[x as usize])).then(x.cmp(&y)));
        // A direction strictly inside the cone and strictly outside the closed cone of every nearer unit keeps an area
        // around it that no subtraction takes away: the unit is seen (T1.25c; docs/mimari/gorus-evreleri.md "6.2").
        if s.near.len() >= SAMPLED && free_direction(setup, va, &s.near) {
            out.sampled += 1;
            return Verdict::Seen;
        }

        // Their open cones taken away.
        for &h in &s.near {
            let ht = &setup.units[h as usize];
            let hc = setup.corners(ht);
            vb.clear();
            pb.clear();
            for piece in pa.iter() {
                let src = &va[piece.start as usize..(piece.start + piece.len) as usize];
                subtract(geo, src, *piece, &setup.sides[hc.clone()], &setup.negs[hc.clone()], Some(&setup.dirs[hc.clone()]), vb, pb, t1, t2);
            }
            std::mem::swap(va, vb);
            std::mem::swap(pa, pb);
            out.pieces += pa.len() as u64;
            if pa.is_empty() {
                return Verdict::Hidden;
            }
            if pa.len() > MAX_PIECES {
                return Verdict::Unknown;
            }
        }
        if pa.iter().any(|p| p.area) {
            return Verdict::Seen;
        }
        out.residues += 1;
        match self.residue(s, r0) {
            Some(w) => {
                out.witness.get_or_insert(w);
                Verdict::Thin
            }
            None => Verdict::Hidden,
        }
    }

    /// A piece of the residue (lines and points, in arena a) that holds a point in the open frustum that no crossing at
    /// a nearer edge or vertex cuts, as a witness; None if there is none.
    fn residue(&self, s: &mut CoverScratch, r0: u32) -> Option<Witness> {
        let setup = self.setup;
        let geo = &setup.geo;
        let pieces = std::mem::take(&mut s.arenas.pa);
        let verts = std::mem::take(&mut s.arenas.va);
        let near = std::mem::take(&mut s.near);
        let mut found = None;
        'pieces: for piece in &pieces {
            let src = &verts[piece.start as usize..(piece.start + piece.len) as usize];
            if self.on_frustum(src) {
                continue;
            }
            if src.len() == 1 {
                if self.point_open(s, &near, &src[0], r0) {
                    found = Some(Witness::Point(geo.ray(&src[0])));
                    break;
                }
                continue;
            }
            // A segment: the crossing edges along its line are taken away.
            let line = piece.line;
            let mut sv: Vec<Vtx> = src.to_vec();
            let mut sp: Vec<Piece> = vec![Piece { start: 0, ..*piece }];
            for &h in &near {
                let ht = &setup.units[h as usize];
                let n = ht.len as usize;
                let at = ht.start as usize;
                for k in 0..n {
                    let (k1, kp) = ((k + 1) % n, (k + n - 1) % n);
                    let l = &geo.p[line as usize];
                    if dot(l, &setup.dirs[at + k]) != 0 || dot(l, &setup.dirs[at + k1]) != 0 {
                        continue;
                    }
                    if !self.crossing_edge(s, ht.source, setup.verts[at + k], setup.verts[at + k1], setup.inner[at + k], r0) {
                        continue;
                    }
                    // The open inside of the side: strictly within the unit's two sides beside it.
                    let (pl, ng) = ([setup.sides[at + k1], setup.sides[at + kp]], [setup.negs[at + k1], setup.negs[at + kp]]);
                    let (mut ov, mut op) = (Vec::new(), Vec::new());
                    let Arenas { t1, t2, .. } = &mut s.arenas;
                    for p in &sp {
                        let src = &sv[p.start as usize..(p.start + p.len) as usize];
                        subtract(geo, src, *p, &pl, &ng, None, &mut ov, &mut op, t1, t2);
                    }
                    (sv, sp) = (ov, op);
                }
            }
            for p in &sp {
                let src = &sv[p.start as usize..(p.start + p.len) as usize];
                if self.on_frustum(src) {
                    continue;
                }
                if src.len() == 2 && !geo.same(&src[0], &src[1]) {
                    found = Some(Witness::Segment { plane: geo.p[line as usize], ends: [geo.ray(&src[0]), geo.ray(&src[1])] });
                    break 'pieces;
                }
                if self.point_open(s, &near, &src[0], r0) {
                    found = Some(Witness::Point(geo.ray(&src[0])));
                    break 'pieces;
                }
            }
        }
        s.arenas.pa = pieces;
        s.arenas.va = verts;
        s.near = near;
        found
    }

    /// True if a residue piece lies in a side plane of the frustum, outside the open frustum.
    fn on_frustum(&self, src: &[Vtx]) -> bool {
        let geo = &self.setup.geo;
        (0..4u32).any(|i| src.iter().all(|v| geo.side(v, i) == 0))
    }

    /// True if no crossing at a corner or side of a nearer unit cuts the ray to direction x.
    fn point_open(&self, s: &mut CoverScratch, near: &[u32], x: &Vtx, r0: u32) -> bool {
        let setup = self.setup;
        let geo = &setup.geo;
        for &h in near {
            let ht = &setup.units[h as usize];
            let (n, at) = (ht.len as usize, ht.start as usize);
            for k in 0..n {
                let d = &setup.dirs[at + k];
                let along = dot(&geo.p[x.a as usize], d) == 0 && dot(&geo.p[x.b as usize], d) == 0 && dot(&geo.f, d) > 0;
                if along && self.crossing_vertex(s, ht.source, setup.verts[at + k], r0) {
                    return false;
                }
                let (k1, kp) = ((k + 1) % n, (k + n - 1) % n);
                let inside = geo.side(x, setup.sides[at + k]) == 0 && geo.side(x, setup.sides[at + k1]) > 0 && geo.side(x, setup.sides[at + kp]) > 0;
                if inside && self.crossing_edge(s, ht.source, setup.verts[at + k], setup.verts[at + k1], setup.inner[at + k], r0) {
                    return false;
                }
            }
        }
        true
    }

    /// Does a ray from the eye through the inside of edge (p, q) cross a surface there? Through an inner edge of a
    /// facet's in-plane triangulation it does. Otherwise: is the region just beyond the edge, in the plane of the eye
    /// and the edge, other than r0? The half-plane beyond is the one opposite the eye's: a ring tet holds it if the
    /// point p + (p - e) lies in its closed wedge at the edge, and orient3d(p, q, w, p + (p - e)) = -orient3d(p, q, w,
    /// e). A half-plane on a ring face lies in two tets; it crosses if neither is in r0. Unknown edges (not found, a
    /// point below the grid) do not cross.
    fn crossing_edge(&self, s: &mut CoverScratch, src: u32, p: VertexId, q: VertexId, inner: bool, r0: u32) -> bool {
        if inner {
            return true;
        }
        let (source, e) = (&self.sources[src as usize], &self.setup.e);
        let mesh = source.mesh;
        let key = (src, p.min(q), p.max(q));
        if !s.edge_far.contains_key(&key) {
            let mut far = Vec::new();
            let walker = s.walker.get_or_insert_with(|| Walker::new(0));
            if let (Some(t), Some(pp), Some(qp)) = (walker.find_edge(mesh, p, q), mesh.pos(p).grid(), mesh.pos(q).grid()) {
                edge_ring_into(mesh, t, p, q, &mut s.ring);
                for &u in &s.ring {
                    let r = mesh.tet(u);
                    let mut w = r.vertices().into_iter().filter(|&v| v != p && v != q);
                    let (Some(w1), Some(w2)) = (w.next(), w.next()) else { continue };
                    let (Some(a), Some(b)) = (mesh.pos(w1).grid(), mesh.pos(w2).grid()) else {
                        far.clear();
                        break;
                    };
                    let holds = |x: &Point, y: &Point| {
                        let ray = -orient3d(pp, qp, x, e);
                        ray == 0 || ray == orient3d(pp, qp, x, y)
                    };
                    if holds(a, b) && holds(b, a) {
                        far.push(source.region(r.owner()));
                    }
                }
            }
            s.edge_far.insert(key, far);
        }
        let far = &s.edge_far[&key];
        !far.is_empty() && !far.contains(&r0)
    }

    /// Does a ray from the eye through vertex v cross a surface there: is the region just beyond v along the ray other
    /// than r0? A star tet holds the ray beyond v if v + (v - e) lies in its closed cone at v, and for a face through v,
    /// orient3d(face, v + (v - e)) = -orient3d(face, e).
    fn crossing_vertex(&self, s: &mut CoverScratch, src: u32, v: VertexId, r0: u32) -> bool {
        let (source, e) = (&self.sources[src as usize], &self.setup.e);
        let mesh = source.mesh;
        let key = (src, v);
        if !s.vertex_far.contains_key(&key) {
            let mut far = Vec::new();
            let walker = s.walker.get_or_insert_with(|| Walker::new(0));
            s.ring.clear();
            s.ring.extend_from_slice(walker.vertex_star(mesh, v));
            'star: for &t in &s.ring {
                let r = mesh.tet(t);
                let Some(iv) = r.index_of(v) else { continue };
                let mut holds = true;
                for j in (0..4).filter(|&j| j != iv) {
                    let f = r.face(j);
                    let (Some(a), Some(b), Some(c), Some(o)) = (mesh.pos(f[0]).grid(), mesh.pos(f[1]).grid(), mesh.pos(f[2]).grid(), mesh.pos(r.vertex(j)).grid()) else {
                        far.clear();
                        break 'star;
                    };
                    let ray = -orient3d(a, b, c, e);
                    if ray != 0 && ray != orient3d(a, b, c, o) {
                        holds = false;
                        break;
                    }
                }
                if holds {
                    far.push(source.region(r.owner()));
                }
            }
            s.vertex_far.insert(key, far);
        }
        let far = &s.vertex_far[&key];
        !far.is_empty() && !far.contains(&r0)
    }
}


/// Sizes of the flood with exact cones (docs/mimari/ortme.md "2.1"; a measurement path, T1.11a).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExactConeStats {
    /// Tets that got a cone, cones they keep at the end, the most one tet keeps.
    pub tets: u32,
    pub cones: u64,
    pub most: u32,
    /// Cones passed through faces (each a clip by the face's three planes), and the candidate facets met.
    pub passes: u64,
    pub candidates: u32,
    /// True if the flood stopped at the bound of passes.
    pub stopped: bool,
}

/// The flood with exact cones (docs/mimari/ortme.md "2.1"), the counterpart of the 2D core's cone search: a tet of the
/// eye's star starts with the frustum's cone clipped by its face opposite the eye; a cone leaves a tet through an
/// unmarked face that does not have the eye strictly beyond, clipped by the face's cone (closed convex polygons of the
/// image, exact); a tet keeps the cones that no other of its cones holds; a marked face seen from the tet's side is a
/// candidate if a cone meets its cone. At most `limit` passes. None if the eye or a vertex met lies below the grid.
pub fn exact_cone_flood(mesh: &Mesh, eye: VertexId, frustum: &Frustum, limit: u64) -> Option<ExactConeStats> {
    use super::{faces_eye, opaque};
    use crate::mesh::Neighbor;
    use std::collections::{BTreeSet, VecDeque};
    let e = *mesh.pos(eye).grid()?;
    let ew = wide(&e);
    let mut geo = Geo::default();
    let c = frustum.corners().map(|c| c.map(|x| x as i128));
    geo.clear([0, 1, 2].map(|k| (0..4).map(|i| c[i][k]).sum::<i128>()));
    for n in frustum.normals() {
        geo.plane(*n);
    }
    let mut whole: Vec<Vtx> = (0..4u32)
        .map(|i| {
            let mut v = geo.meet((i + 3) % 4, i);
            v.next = i;
            v
        })
        .collect();
    whole.shrink_to_fit();
    let mut face_planes: HashMap<[VertexId; 3], Option<[u32; 3]>> = HashMap::new();
    let mut planes_of = |geo: &mut Geo, face: [VertexId; 3]| -> Option<Option<[u32; 3]>> {
        let mut key = face;
        key.sort_unstable();
        if let Some(p) = face_planes.get(&key) {
            return Some(*p);
        }
        let mut dirs = [[0i128; 3]; 3];
        for k in 0..3 {
            dirs[k] = sub(&wide(mesh.pos(face[k]).grid()?), &ew);
        }
        let mut out = Some([0u32; 3]);
        for k in 0..3 {
            let mut n = cross(&dirs[k], &dirs[(k + 1) % 3]);
            match dot(&n, &dirs[(k + 2) % 3]).signum() {
                0 => {
                    out = None;
                    break;
                }
                -1 => n = n.map(|x| -x),
                _ => {}
            }
            if let Some(o) = &mut out {
                o[k] = geo.plane(n);
            }
        }
        face_planes.insert(key, out);
        Some(out)
    };
    // A cone clipped by planes, into `out`.
    let clip_all = |geo: &Geo, src: &[Vtx], area: bool, planes: &[u32], t1: &mut Vec<Vtx>, t2: &mut Vec<Vtx>| -> Option<bool> {
        t1.clear();
        t1.extend_from_slice(src);
        let (mut area, mut line) = (area, 0);
        for &m in planes {
            t2.clear();
            (area, line) = geo.clip(t1, area, line, m, t2)?;
            std::mem::swap(t1, t2);
        }
        let _ = line;
        Some(area)
    };
    let holds = |geo: &Geo, big: &[Vtx], small: &[Vtx]| small.iter().all(|v| big.iter().all(|w| geo.side(v, w.next) >= 0));

    let mut arena: Vec<Vec<Vtx>> = Vec::new();
    let mut areas: Vec<bool> = Vec::new();
    let mut dead: Vec<bool> = Vec::new();
    let mut held: HashMap<TetId, Vec<u32>> = HashMap::new();
    let mut queue: VecDeque<(TetId, u32)> = VecDeque::new();
    let mut candidates: BTreeSet<u32> = BTreeSet::new();
    let mut stats = ExactConeStats::default();
    let (mut t1, mut t2) = (Vec::new(), Vec::new());
    let offer = |t: TetId, cone: &[Vtx], area: bool, geo: &Geo, arena: &mut Vec<Vec<Vtx>>, areas: &mut Vec<bool>, dead: &mut Vec<bool>, held: &mut HashMap<TetId, Vec<u32>>, queue: &mut VecDeque<(TetId, u32)>| {
        let list = held.entry(t).or_default();
        if list.iter().any(|&k| areas[k as usize] && holds(geo, &arena[k as usize], cone)) {
            return;
        }
        list.retain(|&k| {
            let inside = area && holds(geo, cone, &arena[k as usize]);
            if inside {
                dead[k as usize] = true;
            }
            !inside
        });
        let id = arena.len() as u32;
        arena.push(cone.to_vec());
        areas.push(area);
        dead.push(false);
        list.push(id);
        queue.push_back((t, id));
    };
    let mut walker = Walker::new(0);
    let star: Vec<TetId> = walker.vertex_star(mesh, eye).to_vec();
    for t in star {
        let r = mesh.tet(t);
        let i = r.index_of(eye)?;
        let Some(planes) = planes_of(&mut geo, r.face(i))? else { continue };
        if let Some(area) = clip_all(&geo, &whole, true, &planes, &mut t1, &mut t2) {
            let cone = t1.clone();
            offer(t, &cone, area, &geo, &mut arena, &mut areas, &mut dead, &mut held, &mut queue);
        }
    }
    while let Some((t, id)) = queue.pop_front() {
        if dead[id as usize] {
            continue;
        }
        let r = mesh.tet(t);
        let cone = arena[id as usize].clone();
        let area = areas[id as usize];
        for i in 0..4 {
            let face = r.face(i);
            let Some(planes) = planes_of(&mut geo, face)? else { continue };
            let p = face.map(|v| *mesh.pos(v).grid().expect("a grid point"));
            if let Some(facet) = opaque(r.mark(i)) {
                let region = &mesh.owner_sets[r.owner() as usize];
                if !candidates.contains(&facet) && faces_eye(mesh, facet, &e, region) && clip_all(&geo, &cone, area, &planes, &mut t1, &mut t2).is_some() {
                    candidates.insert(facet);
                }
                continue;
            }
            let Neighbor::Tet(u) = r.neighbor(i) else { continue };
            let (se, st) = (orient3d(&p[0], &p[1], &p[2], &e), orient3d(&p[0], &p[1], &p[2], mesh.pos(r.vertex(i)).grid()?));
            if se != 0 && se != st {
                continue;
            }
            stats.passes += 1;
            if stats.passes > limit {
                stats.stopped = true;
                queue.clear();
                break;
            }
            if let Some(a) = clip_all(&geo, &cone, area, &planes, &mut t1, &mut t2) {
                let out = t1.clone();
                offer(u, &out, a, &geo, &mut arena, &mut areas, &mut dead, &mut held, &mut queue);
            }
        }
    }
    stats.tets = held.values().filter(|l| !l.is_empty()).count() as u32;
    stats.cones = held.values().map(|l| l.len() as u64).sum();
    stats.most = held.values().map(|l| l.len() as u32).max().unwrap_or(0);
    stats.candidates = candidates.len() as u32;
    Some(stats)
}
