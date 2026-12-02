//! T5.15's oracle (test code; arsiv/gorevler/T5.15.md, docs/mimari/kanitli-yerlestirme.md): the perturbed constrained
//! Delaunay tetrahedralization of a step's representation, built as the paper's "8.1" builds it, and its certificate.
//! T5.20 adds a second criterion to Koru (`Criterion::Delaunay`, a candidate without a written proof): a leaf is split
//! when it is no edge of the perturbed Delaunay mesh of P, instead of when its diametral ball holds a point.
//!
//! - The PLC X ("2."): the representations' vertices (one per position), their constraint edges (the root edges) and
//!   their facets (a facet several objects share once).
//! - Koru ("6."): the points to put on the root edges so that X is edge protected, a computation on points only:
//!   acute vertices, r_v and shell points ("6.2"), rules (A) and (B) to their least fixed point ("6.3"), lazily or with
//!   every acute vertex armed; coordinates with F = 60 fractional bits.
//! - The perturbed Delaunay mesh of the points ("5."): Bowyer-Watson from the cube's six tets with `insphere_sos`.
//! - Facet insertion (D4, "7."): the tets whose inside meets the facet are deleted and the cavity is filled by
//!   gift-wrapping; the facet and the cavity's walls block sight. The first vertex in the sphere order of a face whose
//!   tet meets no wall is the constrained Delaunay apex (a vertex before it lies inside the apex's sphere, so it must be
//!   hidden, and a hidden vertex's tet meets a wall).
//! - The certificate ("4."): I1 a tetrahedralization of the cube, I2 every leaf an edge and every facet covered by its
//!   marked faces (area, exact), I3 every leaf's closed diametral ball empty, I4 every other inner face locally regular.
//!
//! Every decision is exact (`common::wide`); f64 only prunes (boxes, the k-d tree) with a margin, and reports.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Instant;

use tetra::grid::{Point, S};
use tetra::intersect::Arrangement;
use tetra::mesh::FACE_VERTICES;
use tetra::predicates::triangle_normal;
use tetra::rng::Rng;
use tetra::surface::Surface;

use super::wide::{P, W, W8, insphere_sos, orient3d};

/// Fractional bits of the oracle's coordinates (the depth-unlimited mode of T5.15).
pub const F: u32 = 60;
/// Koru stops past this many points of P (a cost, not a theorem: long nearly parallel features need leaves as short as
/// their distance all along).
pub const KORU_LIMIT: usize = 400_000;
pub const NONE: u32 = u32::MAX;
const TET_EDGES: [(usize, usize); 6] = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];

pub fn wide(p: &Point) -> P {
    p.map(|x| (x as i128) << F)
}

fn wsub(a: &P, b: &P) -> [W8; 3] {
    [0, 1, 2].map(|k| W8::from_i128(a[k] - b[k]))
}

fn wdot(u: &[W8; 3], v: &[W8; 3]) -> W8 {
    u[0].mul(v[0]).add(u[1].mul(v[1])).add(u[2].mul(v[2]))
}

/// (x - a) . (x - b) <= 0: x is in the closed diametral ball of [a, b] ("2.").
pub fn in_ball(a: &P, b: &P, x: &P) -> bool {
    wdot(&wsub(x, a), &wsub(x, b)).signum() <= 0
}

fn to_f64(p: &P) -> [f64; 3] {
    p.map(|x| x as f64)
}

// ---------------------------------------------------------------------------------------------------------------------
// The PLC.

/// The PLC X of a step ("2."): vertices (grid points), root edges (ascending vertex pairs, ascending) and facets.
#[derive(Clone, Debug, Default)]
pub struct Plc {
    pub vertices: Vec<Point>,
    pub edges: Vec<[u32; 2]>,
    pub facets: Vec<PlcFacet>,
}

/// A planar facet: its owners (object, facet of the object's representation) and its region's triangles.
#[derive(Clone, Debug)]
pub struct PlcFacet {
    pub owners: Vec<(u32, u32)>,
    pub triangles: Vec<[u32; 3]>,
}

impl Plc {
    pub fn of_arrangement(arr: &Arrangement) -> Plc {
        Self::of_surfaces(&arr.representations.iter().map(|r| &*r.surface).collect::<Vec<_>>())
    }

    /// The PLC of surfaces that meet only in shared vertices, edges and facets (representations, or disjoint objects).
    /// A facet is identified by its triangles' vertex sets.
    pub fn of_surfaces(surfaces: &[&Surface]) -> Plc {
        let mut plc = Plc::default();
        let mut index: HashMap<Point, u32> = HashMap::new();
        let mut edges: BTreeSet<[u32; 2]> = BTreeSet::new();
        let mut facet_of: HashMap<Vec<[u32; 3]>, usize> = HashMap::new();
        for (k, s) in surfaces.iter().enumerate() {
            let ids: Vec<u32> = s
                .vertices
                .iter()
                .map(|p| {
                    *index.entry(*p).or_insert_with(|| {
                        plc.vertices.push(*p);
                        plc.vertices.len() as u32 - 1
                    })
                })
                .collect();
            for seg in &s.segments {
                let (a, b) = (ids[seg.vertices[0] as usize], ids[seg.vertices[1] as usize]);
                edges.insert([a.min(b), a.max(b)]);
            }
            for (j, f) in s.facets.iter().enumerate() {
                let triangles: Vec<[u32; 3]> = f.triangles.iter().map(|&t| s.triangles[t as usize].map(|v| ids[v as usize])).collect();
                let mut key: Vec<[u32; 3]> = triangles
                    .iter()
                    .map(|t| {
                        let mut x = *t;
                        x.sort_unstable();
                        x
                    })
                    .collect();
                key.sort_unstable();
                let at = *facet_of.entry(key).or_insert_with(|| {
                    plc.facets.push(PlcFacet { owners: Vec::new(), triangles });
                    plc.facets.len() - 1
                });
                plc.facets[at].owners.push((k as u32, j as u32));
            }
        }
        plc.edges = edges.into_iter().collect();
        plc
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// A k-d tree over points: the ball queries of Koru and of the certificate.

struct KdNode {
    lo: [f64; 3],
    hi: [f64; 3],
    start: usize,
    end: usize,
    children: Option<(usize, usize)>,
}

pub struct KdTree {
    order: Vec<u32>,
    at: Vec<[f64; 3]>,
    nodes: Vec<KdNode>,
}

impl KdTree {
    pub fn new(points: &[P]) -> Self {
        let at: Vec<[f64; 3]> = points.iter().map(to_f64).collect();
        let mut tree = Self { order: (0..points.len() as u32).collect(), at, nodes: Vec::new() };
        if !points.is_empty() {
            tree.build(0, points.len());
        }
        tree
    }

    fn build(&mut self, start: usize, end: usize) -> usize {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for &i in &self.order[start..end] {
            for k in 0..3 {
                lo[k] = lo[k].min(self.at[i as usize][k]);
                hi[k] = hi[k].max(self.at[i as usize][k]);
            }
        }
        let node = self.nodes.len();
        self.nodes.push(KdNode { lo, hi, start, end, children: None });
        if end - start > 8 {
            let axis = (0..3).max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b]))).unwrap();
            let mid = (start + end) / 2;
            let at = &self.at;
            self.order[start..end].select_nth_unstable_by(mid - start, |&a, &b| at[a as usize][axis].total_cmp(&at[b as usize][axis]));
            let left = self.build(start, mid);
            let right = self.build(mid, end);
            self.nodes[node].children = Some((left, right));
        }
        node
    }

    /// Calls `visit` with every point in the closed diametral ball of [a, b] (exactly), until it returns true; returns
    /// whether it did.
    pub fn ball(&self, points: &[P], a: &P, b: &P, visit: &mut dyn FnMut(u32) -> bool) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let (fa, fb) = (to_f64(a), to_f64(b));
        let c = [0, 1, 2].map(|k| 0.5 * (fa[k] + fb[k]));
        let r = 0.5 * ((0..3).map(|k| (fb[k] - fa[k]).powi(2)).sum::<f64>()).sqrt();
        // f64 coordinates are within 2^47 of the exact ones (|x| <= 2^101).
        let reach = r * (1.0 + 1e-9) + 2f64.powi(50);
        let mut stack = vec![0usize];
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n];
            let d2: f64 = (0..3).map(|k| (node.lo[k] - c[k]).max(0.0).max(c[k] - node.hi[k]).powi(2)).sum();
            if d2 > reach * reach {
                continue;
            }
            match node.children {
                Some((l, r)) => {
                    stack.push(l);
                    stack.push(r);
                }
                None => {
                    for &i in &self.order[node.start..node.end] {
                        let x = self.at[i as usize];
                        if (0..3).map(|k| (x[k] - c[k]).powi(2)).sum::<f64>() <= reach * reach && in_ball(a, b, &points[i as usize]) && visit(i) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Koru ("6.").

/// Lazy arming (the paper's) or every acute vertex armed from the start (Shewchuk's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arming {
    Lazy,
    Eager,
}

/// The order the rules are applied in: every applicable rule each round, or splits first and arming only when no split
/// applies (Proposition 6: both reach the least fixed point).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Batch,
    SplitsFirst,
}

/// What makes a leaf fail ("6.3"): a point of P in its closed diametral ball that is not on its root edge (the paper's
/// rule), or the leaf missing from the perturbed Delaunay mesh of P and the cube's corners (T5.20's candidate; the
/// condition stays true as P grows, since an edge of the mesh of more points is an edge of the mesh of fewer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Criterion {
    Ball,
    Delaunay,
}

/// A dyadic parameter j / 2^d along a root edge, reduced (j odd or zero).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Dy {
    j: i128,
    d: u32,
}

impl Dy {
    fn new(j: i128, d: u32) -> Self {
        if j == 0 {
            return Self { j: 0, d: 0 };
        }
        let t = j.trailing_zeros().min(d);
        Self { j: j >> t, d: d - t }
    }

    fn one_minus(self) -> Self {
        Self::new((1i128 << self.d) - self.j, self.d)
    }

    fn mid(self, o: Self) -> Self {
        let d = self.d.max(o.d);
        Self::new((self.j << (d - self.d)) + (o.j << (d - o.d)), d + 1)
    }
}

/// The point v + t (w - v) in dyadic coordinates and the fractional bits (in grid units) it needs; None past F bits.
fn point_on(v: &Point, w: &Point, t: Dy) -> Option<(P, u32)> {
    let mut out = [0i128; 3];
    let mut bits = 0;
    for k in 0..3 {
        let delta = (w[k] - v[k]) as i128;
        out[k] = (v[k] as i128) << F;
        if delta == 0 || t.j == 0 {
            continue;
        }
        let (a1, a2) = (t.j.trailing_zeros(), delta.trailing_zeros());
        let need = t.d as i64 - a1 as i64 - a2 as i64;
        if need > F as i64 {
            return None;
        }
        bits = bits.max(need.max(0) as u32);
        out[k] += ((t.j >> a1) * (delta >> a2)) << (F as i64 - need) as u32;
    }
    Some((out, bits))
}

/// What carries a point of P: a vertex of X, or a root edge (a shell point or a midpoint).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carrier {
    Vertex,
    Edge(u32),
}

/// Koru's result: P* (X's vertices with their ids, then the edge points), the leaves (subsegments) and the measures.
#[derive(Clone, Debug)]
pub struct Protection {
    pub points: Vec<P>,
    pub carrier: Vec<Carrier>,
    /// The leaves by point ids, edge by edge along each edge.
    pub leaves: Vec<[u32; 2]>,
    pub acute: u32,
    pub armed: u32,
    /// The largest b of a shell point ("6.2").
    pub shell_bits: u32,
    /// Leaves of the middles at each bisection depth (index = depth).
    pub depth: Vec<u32>,
    /// The most fractional bits (grid units) of a point's coordinates: the F the step needs.
    pub fraction_bits: u32,
    /// Smallest angle between two root edges at a vertex (degrees) and smallest lfs of a vertex (grid units).
    pub min_angle: f64,
    pub min_lfs: f64,
    pub rounds: u32,
}

impl Protection {
    pub fn steiner(&self) -> usize {
        self.carrier.iter().filter(|c| matches!(c, Carrier::Edge(_))).count()
    }

    pub fn max_depth(&self) -> u32 {
        self.depth.len().saturating_sub(1) as u32
    }
}

fn gdiff(a: &Point, b: &Point) -> [i128; 3] {
    [0, 1, 2].map(|k| (b[k] - a[k]) as i128)
}

fn idot(u: [i128; 3], v: [i128; 3]) -> i128 {
    u[0] * v[0] + u[1] * v[1] + u[2] * v[2]
}

/// f64 distance of x to the closed segment ab.
fn segment_distance(a: [f64; 3], b: [f64; 3], x: [f64; 3]) -> f64 {
    let d = [0, 1, 2].map(|k| b[k] - a[k]);
    let w = [0, 1, 2].map(|k| x[k] - a[k]);
    let t = ((0..3).map(|k| w[k] * d[k]).sum::<f64>() / (0..3).map(|k| d[k] * d[k]).sum::<f64>()).clamp(0.0, 1.0);
    (0..3).map(|k| (w[k] - t * d[k]).powi(2)).sum::<f64>().sqrt()
}

/// |x - y|^2 >= 4^k (wide units), exactly.
fn far_from_point(x: &P, y: &P, k: u32) -> bool {
    let d = wsub(x, y);
    wdot(&d, &d).cmp(&W8::from_i128(1).shl(2 * k)).is_ge()
}

/// The distance of v to the closed segment [a, b] is at least 2^k (wide units), exactly.
fn far_from_segment(v: &P, a: &P, b: &P, k: u32) -> bool {
    let (u, w) = (wsub(b, a), wsub(v, a));
    let (wu, uu) = (wdot(&w, &u), wdot(&u, &u));
    if wu.signum() <= 0 {
        return far_from_point(v, a, k);
    }
    if wu.cmp(&uu).is_ge() {
        return far_from_point(v, b, k);
    }
    // |w|^2 - (w.u)^2 / (u.u) >= 4^k
    wdot(&w, &w).mul(uu).sub(wu.mul(wu)).cmp(&uu.shl(2 * k)).is_ge()
}

/// Koru on X with the paper's criterion (`Criterion::Ball`).
pub fn protect(plc: &Plc, arming: Arming, order: Order) -> Result<Protection, String> {
    protect_by(plc, arming, order, Criterion::Ball)
}

/// Koru on X: P* and its leaves, or the reason it stops: `depth:` or `shell:` (a point past F fractional bits) or
/// `cost:` (past `KORU_LIMIT` points).
///
/// With `Criterion::Delaunay` the leaves of a root edge are the parts between the consecutive points on it, and a
/// failing leaf (no edge of the mesh of P) arms the edge's acute ends first; once they are armed the failing leaves of
/// the middle are bisected. The ends at an armed vertex never fail (Proposition 5: their balls stay empty).
pub fn protect_by(plc: &Plc, arming: Arming, order: Order, criterion: Criterion) -> Result<Protection, String> {
    let n0 = plc.vertices.len();
    let gv = &plc.vertices;
    let edges = &plc.edges;
    let mut incident: Vec<Vec<u32>> = vec![Vec::new(); n0];
    for (e, &[a, b]) in edges.iter().enumerate() {
        incident[a as usize].push(e as u32);
        incident[b as usize].push(e as u32);
    }
    let other = |e: u32, v: u32| -> u32 {
        let [a, b] = edges[e as usize];
        if a == v { b } else { a }
    };
    // Acute vertices and the smallest angle.
    let mut acute = vec![false; n0];
    let mut min_angle = 180f64;
    for v in 0..n0 {
        let dirs: Vec<[i128; 3]> = incident[v].iter().map(|&e| gdiff(&gv[v], &gv[other(e, v as u32) as usize])).collect();
        for i in 0..dirs.len() {
            for j in i + 1..dirs.len() {
                let d = idot(dirs[i], dirs[j]);
                acute[v] |= d > 0;
                let (a, b) = (dirs[i].map(|x| x as f64), dirs[j].map(|x| x as f64));
                let n = |x: [f64; 3]| (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
                min_angle = min_angle.min((d as f64 / (n(a) * n(b))).clamp(-1.0, 1.0).acos().to_degrees());
            }
        }
    }
    // lfs (f64) of every vertex: the nearest other vertex or root edge without it.
    let fv: Vec<[f64; 3]> = gv.iter().map(|p| p.map(|x| x as f64)).collect();
    let wv: Vec<P> = gv.iter().map(wide).collect();
    let mut lfs = vec![f64::INFINITY; n0];
    let mut near: Vec<Vec<(f64, bool, u32)>> = vec![Vec::new(); n0];
    for v in 0..n0 {
        let mut feats: Vec<(f64, bool, u32)> = Vec::new();
        for u in 0..n0 {
            if u != v {
                feats.push(((0..3).map(|k| (fv[u][k] - fv[v][k]).powi(2)).sum::<f64>().sqrt(), false, u as u32));
            }
        }
        for (e, &[a, b]) in edges.iter().enumerate() {
            if a as usize != v && b as usize != v {
                feats.push((segment_distance(fv[a as usize], fv[b as usize], fv[v]), true, e as u32));
            }
        }
        lfs[v] = feats.iter().map(|f| f.0).fold(f64::INFINITY, f64::min);
        if acute[v] {
            near[v] = feats;
        }
    }
    let min_lfs = lfs.iter().copied().fold(f64::INFINITY, f64::min);
    // r_v = 2^k (wide units): the largest power of two at most min(lfs(v), l_v / 3), exactly.
    let mut r = vec![0u32; n0];
    for v in 0..n0 {
        if !acute[v] {
            continue;
        }
        let shortest = incident[v].iter().map(|&e| (0..3).map(|k| (fv[other(e, v as u32) as usize][k] - fv[v][k]).powi(2)).sum::<f64>().sqrt()).fold(f64::INFINITY, f64::min);
        let m = lfs[v].min(shortest / 3.0) * 2f64.powi(F as i32);
        let ok = |k: u32| -> bool {
            let reach = 2f64.powi(k as i32 + 1 - F as i32) * (1.0 + 1e-6);
            near[v].iter().filter(|f| f.0 <= reach).all(|&(_, is_edge, i)| {
                if is_edge {
                    let [a, b] = edges[i as usize];
                    far_from_segment(&wv[v], &wv[a as usize], &wv[b as usize], k)
                } else {
                    far_from_point(&wv[v], &wv[i as usize], k)
                }
            }) && incident[v].iter().all(|&e| {
                let d = wsub(&wv[other(e, v as u32) as usize], &wv[v]);
                wdot(&d, &d).cmp(&W8::from_i128(9).mul(W8::from_i128(1).shl(2 * k))).is_ge()
            })
        };
        let mut k = (m.log2().floor() as i64 + 2).max(0) as u32;
        while k > 0 && !ok(k) {
            k -= 1;
        }
        if !ok(k) {
            return Err(format!("r_v: vertex {v} is closer than one unit of 2^-{F} to a feature"));
        }
        r[v] = k;
    }
    // Shell points ("6.2"): for each acute vertex, the smallest b at which the shell points of its edges are outside
    // each other's end balls.
    let mut shell: HashMap<(u32, u32), Dy> = HashMap::new();
    let mut shell_bits = 0;
    for v in 0..n0 {
        if !acute[v] {
            continue;
        }
        let r2 = W8::from_i128(1).shl(2 * r[v]);
        let mut found = None;
        for b in 0..=F + 41 {
            let limit = r2.shl(2 * b);
            let mut ts = Vec::new();
            let mut pts = Vec::new();
            let mut representable = true;
            for &e in &incident[v] {
                let w = other(e, v as u32) as usize;
                let d = wsub(&wv[w], &wv[v]);
                let l2 = wdot(&d, &d);
                let fits = |j: i128| W8::from_i128(j).mul(W8::from_i128(j)).mul(l2).cmp(&limit).is_le();
                let mut j = ((2f64.powi(b as i32) * 2f64.powi(r[v] as i32) / l2.to_f64().sqrt()).floor() as i128).max(0);
                while j > 0 && !fits(j) {
                    j -= 1;
                }
                while fits(j + 1) {
                    j += 1;
                }
                let t = Dy::new(j, b);
                match point_on(&gv[v], &gv[w], t) {
                    Some((p, _)) => pts.push(p),
                    None => representable = false,
                }
                ts.push((e, t));
            }
            if !representable {
                break;
            }
            let separate = (0..pts.len()).all(|i| {
                (0..pts.len()).all(|k| i == k || {
                    let (p, q) = (&pts[i], &pts[k]);
                    wdot(&wsub(q, &wv[v]), &wsub(q, p)).signum() > 0
                })
            });
            if separate {
                found = Some((b, ts));
                break;
            }
        }
        let Some((b, ts)) = found else {
            return Err(format!("shell: vertex {v} needs more than {F} fractional bits"));
        };
        shell_bits = shell_bits.max(b);
        for (e, t) in ts {
            shell.insert((v as u32, e), t);
        }
    }
    // The middles: parameters along [a, b] (a < b, the edge's order).
    let middle = |e: usize| -> (Dy, Dy) {
        let [a, b] = edges[e];
        let lo = if acute[a as usize] { shell[&(a, e as u32)] } else { Dy::new(0, 0) };
        let hi = if acute[b as usize] { shell[&(b, e as u32)].one_minus() } else { Dy::new(1, 0) };
        (lo, hi)
    };
    let mut points: Vec<P> = wv.clone();
    let mut carrier: Vec<Carrier> = vec![Carrier::Vertex; n0];
    let mut fraction_bits = 0;
    let mut armed = vec![false; n0];
    let mut shell_id: HashMap<(u32, u32), u32> = HashMap::new();
    let mut leaves_of: Vec<Vec<(Dy, Dy, u32)>> = (0..edges.len()).map(|e| {
        let (lo, hi) = middle(e);
        vec![(lo, hi, 0)]
    }).collect();
    let mut active = vec![false; edges.len()];
    let arm = |v: usize, points: &mut Vec<P>, carrier: &mut Vec<Carrier>, armed: &mut Vec<bool>, shell_id: &mut HashMap<(u32, u32), u32>, fraction_bits: &mut u32| {
        armed[v] = true;
        for &e in &incident[v] {
            let w = other(e, v as u32) as usize;
            let (p, bits) = point_on(&gv[v], &gv[w], shell[&(v as u32, e)]).unwrap();
            *fraction_bits = (*fraction_bits).max(bits);
            shell_id.insert((v as u32, e), points.len() as u32);
            points.push(p);
            carrier.push(Carrier::Edge(e));
        }
    };
    if arming == Arming::Eager {
        for v in (0..n0).filter(|&v| acute[v]) {
            arm(v, &mut points, &mut carrier, &mut armed, &mut shell_id, &mut fraction_bits);
        }
    }
    let node_point = |e: usize, t: Dy| -> Option<(P, u32)> {
        let [a, b] = edges[e];
        point_on(&gv[a as usize], &gv[b as usize], t)
    };
    let on_edge = |carrier: &[Carrier], i: u32, e: usize| -> bool {
        match carrier[i as usize] {
            Carrier::Edge(x) => x as usize == e,
            Carrier::Vertex => edges[e][0] == i || edges[e][1] == i,
        }
    };
    let mut rounds = 0;
    // The Delaunay criterion keeps the perturbed Delaunay mesh of P: the mesh vertex of each point of P and the points
    // of P by position.
    let mut delaunay = (criterion == Criterion::Delaunay).then(|| Tets::cube(1));
    let mut mesh_vertex: Vec<u32> = Vec::new();
    let mut point_at: HashMap<P, u32> = HashMap::new();
    loop {
        rounds += 1;
        let mut to_arm: Vec<usize> = Vec::new();
        let mut to_split: Vec<(usize, usize)> = Vec::new();
        if let Some(mesh) = &mut delaunay {
            let from = mesh_vertex.len();
            mesh_vertex.resize(points.len(), NONE);
            for i in brio(&points[from..], rounds as u64) {
                let k = from + i as usize;
                mesh_vertex[k] = mesh.insert(points[k])?;
                point_at.insert(points[k], k as u32);
            }
            let present = mesh.edges();
            let is_edge = |x: u32, y: u32| {
                let (i, j) = (mesh_vertex[x as usize], mesh_vertex[y as usize]);
                present.contains(&(i.min(j), i.max(j)))
            };
            for e in 0..edges.len() {
                let [a, b] = edges[e];
                // An acute end that is not armed has no shell point yet: the leaf next to it reaches the vertex.
                let open: Vec<usize> = [a as usize, b as usize].into_iter().filter(|&v| acute[v] && !armed[v]).collect();
                let last = leaves_of[e].len() - 1;
                for (i, &(lo, hi, _)) in leaves_of[e].iter().enumerate() {
                    let x = if i == 0 && open.contains(&(a as usize)) { a } else { point_at[&node_point(e, lo).unwrap().0] };
                    let y = if i == last && open.contains(&(b as usize)) { b } else { point_at[&node_point(e, hi).unwrap().0] };
                    if is_edge(x, y) {
                        continue;
                    }
                    if open.is_empty() {
                        to_split.push((e, i));
                    }
                    for &v in &open {
                        if !to_arm.contains(&v) {
                            to_arm.push(v);
                        }
                    }
                }
            }
        } else {
            let tree = KdTree::new(&points);
            let foreign = |e: usize, a: &P, b: &P| tree.ball(&points, a, b, &mut |i| !on_edge(&carrier, i, e));
            for e in 0..edges.len() {
                if !active[e] {
                    let [a, b] = edges[e];
                    active[e] = foreign(e, &wv[a as usize], &wv[b as usize]);
                }
            }
            for e in 0..edges.len() {
                if active[e] {
                    for v in edges[e] {
                        if acute[v as usize] && !armed[v as usize] && !to_arm.contains(&(v as usize)) {
                            to_arm.push(v as usize);
                        }
                    }
                }
            }
            for e in 0..edges.len() {
                if !active[e] {
                    continue;
                }
                for (i, &(lo, hi, _)) in leaves_of[e].iter().enumerate() {
                    let (Some((pa, _)), Some((pb, _))) = (node_point(e, lo), node_point(e, hi)) else { unreachable!() };
                    if foreign(e, &pa, &pb) {
                        to_split.push((e, i));
                    }
                }
            }
        }
        to_arm.sort_unstable();
        let (do_split, do_arm) = match order {
            Order::Batch => (true, true),
            Order::SplitsFirst => (true, to_split.is_empty()),
        };
        let mut changed = false;
        if do_arm {
            for &v in &to_arm {
                arm(v, &mut points, &mut carrier, &mut armed, &mut shell_id, &mut fraction_bits);
                changed = true;
            }
        }
        if do_split && !to_split.is_empty() {
            changed = true;
            let mut by_edge: HashMap<usize, Vec<usize>> = HashMap::new();
            for (e, i) in to_split {
                by_edge.entry(e).or_default().push(i);
            }
            let mut split_edges: Vec<usize> = by_edge.keys().copied().collect();
            split_edges.sort_unstable();
            for e in split_edges {
                let split = &by_edge[&e];
                let mut next = Vec::new();
                for (i, &(lo, hi, depth)) in leaves_of[e].iter().enumerate() {
                    if !split.contains(&i) {
                        next.push((lo, hi, depth));
                        continue;
                    }
                    let m = lo.mid(hi);
                    let Some((p, bits)) = node_point(e, m) else {
                        return Err(format!("depth: a midpoint of root edge {e} at depth {} needs more than {F} fractional bits", depth + 1));
                    };
                    fraction_bits = fraction_bits.max(bits);
                    points.push(p);
                    carrier.push(Carrier::Edge(e as u32));
                    next.push((lo, m, depth + 1));
                    next.push((m, hi, depth + 1));
                }
                leaves_of[e] = next;
            }
        }
        if !changed {
            break;
        }
        if points.len() > KORU_LIMIT {
            let depth = leaves_of.iter().flatten().map(|l| l.2).max().unwrap_or(0);
            return Err(format!("cost: more than {KORU_LIMIT} points after {rounds} rounds (depth {depth}, fraction bits {fraction_bits}); min lfs {min_lfs:.3e}, min angle {min_angle:.3} deg"));
        }
    }
    // The leaves, along each edge; the midpoints are found by position.
    let mut index: HashMap<P, u32> = HashMap::new();
    for (i, p) in points.iter().enumerate() {
        index.insert(*p, i as u32);
    }
    let mut leaves = Vec::new();
    let mut depth: Vec<u32> = Vec::new();
    for (e, &[a, b]) in edges.iter().enumerate() {
        let mut chain = vec![a];
        if armed[a as usize] {
            chain.push(shell_id[&(a, e as u32)]);
        }
        let ls = &leaves_of[e];
        for &(_, hi, _) in &ls[..ls.len() - 1] {
            chain.push(index[&node_point(e, hi).unwrap().0]);
        }
        if armed[b as usize] {
            chain.push(shell_id[&(b, e as u32)]);
        }
        chain.push(b);
        leaves.extend(chain.windows(2).map(|w| [w[0], w[1]]));
        for &(_, _, d) in ls {
            if depth.len() <= d as usize {
                depth.resize(d as usize + 1, 0);
            }
            depth[d as usize] += 1;
        }
    }
    Ok(Protection {
        points,
        carrier,
        leaves,
        acute: acute.iter().filter(|&&a| a).count() as u32,
        armed: armed.iter().filter(|&&a| a).count() as u32,
        shell_bits,
        depth,
        fraction_bits,
        min_angle,
        min_lfs,
        rounds,
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// Separation of an open tet and a relatively open triangle.

/// Whether the inside of the positively oriented tet t meets the relative inside of the triangle x: no plane among the
/// candidates of the separating axis theorem (the tet's faces, x's plane, the planes through an edge of t parallel to
/// an edge of x) separates them weakly. For a full-dimensional and a flat polytope these candidates are the facet
/// normals of their Minkowski difference, so the test is exact.
pub fn tet_meets_triangle(t: [&P; 4], x: [&P; 3]) -> bool {
    for f in FACE_VERTICES {
        let (a, b, c) = (t[f[0]], t[f[1]], t[f[2]]);
        if x.iter().all(|p| orient3d(a, b, c, p) >= 0) {
            return false;
        }
    }
    let s = t.map(|p| orient3d(x[0], x[1], x[2], p));
    if s.iter().all(|&v| v >= 0) || s.iter().all(|&v| v <= 0) {
        return false;
    }
    for (i, j) in TET_EDGES {
        let (u, v) = (t[i], t[j]);
        let rest: Vec<&P> = (0..4).filter(|&k| k != i && k != j).map(|k| t[k]).collect();
        for (k, l) in [(0, 1), (1, 2), (2, 0)] {
            let w: P = [0, 1, 2].map(|m| u[m] + x[l][m] - x[k][m]);
            let to = [orient3d(u, v, &w, rest[0]), orient3d(u, v, &w, rest[1])];
            if to == [0, 0] {
                continue;
            }
            let tx = x.map(|p| orient3d(u, v, &w, p));
            if (to.iter().all(|&s| s >= 0) && tx.iter().all(|&s| s <= 0)) || (to.iter().all(|&s| s <= 0) && tx.iter().all(|&s| s >= 0)) {
                return false;
            }
        }
    }
    true
}

fn bbox<const N: usize>(pts: [&P; N]) -> (P, P) {
    let mut lo = *pts[0];
    let mut hi = *pts[0];
    for p in pts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

/// The open box (lo, hi) of a tet meets the closed box [a, b].
fn open_meets_closed(lo: &P, hi: &P, a: &P, b: &P) -> bool {
    (0..3).all(|k| lo[k] < b[k] && a[k] < hi[k])
}

/// A node of a `BoxTree`: its box, its range of `order`, its children.
type BoxNode = (P, P, usize, usize, Option<(usize, usize)>);

/// A bounding volume tree over closed boxes: the walls of a cavity.
struct BoxTree {
    order: Vec<u32>,
    boxes: Vec<(P, P)>,
    nodes: Vec<BoxNode>,
}

impl BoxTree {
    fn new(boxes: Vec<(P, P)>) -> Self {
        let mut t = Self { order: (0..boxes.len() as u32).collect(), boxes, nodes: Vec::new() };
        if !t.boxes.is_empty() {
            t.build(0, t.order.len());
        }
        t
    }

    fn build(&mut self, start: usize, end: usize) -> usize {
        let (mut lo, mut hi) = self.boxes[self.order[start] as usize];
        for &i in &self.order[start..end] {
            let (a, b) = self.boxes[i as usize];
            for k in 0..3 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(b[k]);
            }
        }
        let node = self.nodes.len();
        self.nodes.push((lo, hi, start, end, None));
        if end - start > 8 {
            let axis = (0..3).max_by_key(|&k| hi[k] - lo[k]).unwrap();
            let mid = (start + end) / 2;
            let boxes = &self.boxes;
            self.order[start..end].select_nth_unstable_by_key(mid - start, |&i| boxes[i as usize].0[axis] + boxes[i as usize].1[axis]);
            let l = self.build(start, mid);
            let r = self.build(mid, end);
            self.nodes[node].4 = Some((l, r));
        }
        node
    }

    /// Calls `hit` with every box the open box (lo, hi) meets, until it returns true; returns whether it did.
    fn any(&self, lo: &P, hi: &P, hit: &mut dyn FnMut(u32) -> bool) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let mut stack = vec![0usize];
        while let Some(n) = stack.pop() {
            let (a, b, start, end, children) = &self.nodes[n];
            if !open_meets_closed(lo, hi, a, b) {
                continue;
            }
            match children {
                Some((l, r)) => {
                    stack.push(*l);
                    stack.push(*r);
                }
                None => {
                    for &i in &self.order[*start..*end] {
                        let (x, y) = &self.boxes[i as usize];
                        if open_meets_closed(lo, hi, x, y) && hit(i) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// The closed ball of centre c and radius r (f64, for pruning) as a diametral pair of dyadic points.
fn ball_pair(c: [f64; 3], r: f64) -> (P, P) {
    let r = r * (1.0 + 1e-6) + 2f64.powi(62);
    ([c[0] - r, c[1], c[2]].map(|x| x as i128), [c[0] + r, c[1], c[2]].map(|x| x as i128))
}

/// The circumsphere of a tet in f64 (for pruning): centre and radius; None if it is too flat to trust.
fn circumsphere(a: &P, b: &P, c: &P, d: &P) -> Option<([f64; 3], f64)> {
    let fa = to_f64(a);
    let rel = |p: &P| -> [f64; 3] { let q = to_f64(p); [q[0] - fa[0], q[1] - fa[1], q[2] - fa[2]] };
    let (u, v, w) = (rel(b), rel(c), rel(d));
    let dot = |x: [f64; 3], y: [f64; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    let cross = |x: [f64; 3], y: [f64; 3]| [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
    let det = dot(u, cross(v, w));
    let scale = dot(u, u).sqrt() * dot(v, v).sqrt() * dot(w, w).sqrt();
    if det.abs() < 1e-9 * scale {
        return None;
    }
    let (vw, wu, uv) = (cross(v, w), cross(w, u), cross(u, v));
    let (nu, nv, nw) = (dot(u, u), dot(v, v), dot(w, w));
    let x = [0, 1, 2].map(|k| (nu * vw[k] + nv * wu[k] + nw * uv[k]) / (2.0 * det));
    Some(([0, 1, 2].map(|k| fa[k] + x[k]), dot(x, x).sqrt()))
}

// ---------------------------------------------------------------------------------------------------------------------
// Facets in the plane.

fn orient2(a: [i128; 2], b: [i128; 2], c: [i128; 2]) -> i32 {
    let w = |x: i128| W::<4>::from_i128(x);
    let (ux, uy, vx, vy) = (w(b[0] - a[0]), w(b[1] - a[1]), w(c[0] - a[0]), w(c[1] - a[1]));
    ux.mul(vy).sub(uy.mul(vx)).signum()
}

/// A facet's geometry in dyadic coordinates: its triangles, a plane triangle, the axis its normal is longest along (the
/// projection drops it) and its box.
#[derive(Clone, Debug)]
pub struct FacetGeom {
    pub triangles: Vec<[P; 3]>,
    pub plane: [P; 3],
    pub axis: usize,
    pub lo: P,
    pub hi: P,
    /// A corner (a vertex of X): the search for the tets near the facet starts at it.
    pub corner: u32,
}

impl FacetGeom {
    pub fn new(plc: &Plc, f: &PlcFacet) -> Self {
        let g = &plc.vertices;
        let t0 = f.triangles[0].map(|v| g[v as usize]);
        let n = triangle_normal(&t0[0], &t0[1], &t0[2]);
        let axis = (0..3).max_by_key(|&k| n[k].unsigned_abs()).unwrap();
        let triangles: Vec<[P; 3]> = f.triangles.iter().map(|t| t.map(|v| wide(&g[v as usize]))).collect();
        let mut lo = triangles[0][0];
        let mut hi = lo;
        for t in &triangles {
            for p in t {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        Self { plane: triangles[0], triangles, axis, lo, hi, corner: f.triangles[0][0] }
    }

    fn project(&self, p: &P) -> [i128; 2] {
        let (i, j) = ((self.axis + 1) % 3, (self.axis + 2) % 3);
        [p[i], p[j]]
    }

    pub fn on_plane(&self, p: &P) -> bool {
        orient3d(&self.plane[0], &self.plane[1], &self.plane[2], p) == 0
    }

    /// A point of the plane (given three times over: x = 3p) is in the closed region.
    fn holds_tripled(&self, x3: &P) -> bool {
        let q = self.project(x3);
        self.triangles.iter().any(|t| {
            let [a, b, c] = t.map(|p| self.project(&p.map(|x| 3 * x)));
            let s = [orient2(a, b, q), orient2(b, c, q), orient2(c, a, q)];
            s.iter().all(|&v| v >= 0) || s.iter().all(|&v| v <= 0)
        })
    }

    /// A point of the plane is in the closed region.
    pub fn holds(&self, p: &P) -> bool {
        self.holds_tripled(&p.map(|x| 3 * x))
    }

    /// The face (a, b, c), in the plane, lies in the region: its centroid does (a face of a tetrahedralization holding
    /// the facet's subsegments cannot cross the region's boundary in its plane).
    pub fn holds_face(&self, f: [&P; 3]) -> bool {
        self.holds_tripled(&[0, 1, 2].map(|k| f[0][k] + f[1][k] + f[2][k]))
    }

    /// Twice the area of a triangle of the plane in the projection.
    pub fn area2(&self, t: [&P; 3]) -> W<4> {
        let [a, b, c] = t.map(|p| self.project(p));
        let w = |x: i128| W::<4>::from_i128(x);
        let s = w(b[0] - a[0]).mul(w(c[1] - a[1])).sub(w(b[1] - a[1]).mul(w(c[0] - a[0])));
        if s.signum() < 0 { s.neg() } else { s }
    }

    pub fn area(&self) -> W<4> {
        self.triangles.iter().fold(W::<4>::zero(), |acc, t| acc.add(self.area2([&t[0], &t[1], &t[2]])))
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The tet mesh.

/// A face waiting for its tet in the gift-wrapping, and what lies across it.
#[derive(Clone, Copy, Debug)]
enum Link {
    Hull,
    Outside(u32),
    New(u32, u8),
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    /// The face, its positive side the one to fill.
    face: [u32; 3],
    link: Link,
}

/// A facet insertion's cavity: the deleted tets, the faces of its boundary, its vertices, the tets the gift-wrapping
/// built and the candidates it rejected because their tet met a wall.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cavity {
    pub tets: u32,
    pub faces: u32,
    pub vertices: u32,
    pub created: u32,
    pub rejected: u32,
}

fn key(f: [u32; 3]) -> [u32; 3] {
    let mut k = f;
    k.sort_unstable();
    k
}

/// A tet mesh of the cube in dyadic coordinates: positively oriented tets, neighbours across the face opposite each
/// corner (`FACE_VERTICES`, outward), marked faces.
pub struct Tets {
    pub points: Vec<P>,
    pub tets: Vec<[u32; 4]>,
    pub nbr: Vec<[u32; 4]>,
    pub alive: Vec<bool>,
    free: Vec<u32>,
    last: u32,
    rng: Rng,
    /// Marked faces: sorted vertex triple -> facet.
    pub marks: HashMap<[u32; 3], u32>,
    /// Counters of the insertions (reports): walk steps, cavity tets.
    pub walked: u64,
    pub carved: u64,
    /// A tet of each vertex.
    hint: Vec<u32>,
}

impl Tets {
    /// The 8 cube corners and the 6 tets around the main diagonal 0-7 (K10).
    pub fn cube(seed: u64) -> Self {
        let corner = |k: u32| -> P { [k & 1, k >> 1 & 1, k >> 2 & 1].map(|b| (b as i128 * S as i128) << F) };
        let mut m = Self { points: (0..8).map(corner).collect(), tets: Vec::new(), nbr: Vec::new(), alive: Vec::new(), free: Vec::new(), last: 0, rng: Rng::new(seed), marks: HashMap::new(), walked: 0, carved: 0, hint: vec![0; 8] };
        for axes in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            let mut v = [0u32; 4];
            for (step, axis) in axes.iter().enumerate() {
                v[step + 1] = v[step] | 1 << axis;
            }
            if m.orient(v) < 0 {
                v.swap(2, 3);
            }
            m.tets.push(v);
            m.nbr.push([NONE; 4]);
            m.alive.push(true);
        }
        for t in 0..6u32 {
            for v in m.tets[t as usize] {
                m.hint[v as usize] = t;
            }
        }
        let mut faces: HashMap<[u32; 3], (u32, usize)> = HashMap::new();
        for t in 0..6u32 {
            for i in 0..4 {
                let k = key(m.face(t, i));
                if let Some((o, j)) = faces.remove(&k) {
                    m.nbr[t as usize][i] = o;
                    m.nbr[o as usize][j] = t;
                } else {
                    faces.insert(k, (t, i));
                }
            }
        }
        m
    }

    fn orient(&self, v: [u32; 4]) -> i32 {
        let p = v.map(|i| &self.points[i as usize]);
        orient3d(p[0], p[1], p[2], p[3])
    }

    pub fn face(&self, t: u32, i: usize) -> [u32; 3] {
        FACE_VERTICES[i].map(|k| self.tets[t as usize][k])
    }

    fn pt(&self, v: u32) -> &P {
        &self.points[v as usize]
    }

    pub fn alive_tets(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.tets.len() as u32).filter(|&t| self.alive[t as usize])
    }

    pub fn tet_count(&self) -> usize {
        self.alive.iter().filter(|&&a| a).count()
    }

    fn alloc(&mut self, v: [u32; 4]) -> u32 {
        match self.free.pop() {
            Some(t) => {
                self.tets[t as usize] = v;
                self.nbr[t as usize] = [NONE; 4];
                self.alive[t as usize] = true;
                t
            }
            None => {
                self.tets.push(v);
                self.nbr.push([NONE; 4]);
                self.alive.push(true);
                self.tets.len() as u32 - 1
            }
        }
    }

    fn release(&mut self, t: u32) {
        self.alive[t as usize] = false;
        self.free.push(t);
    }

    /// The tet that holds p (closed), by a visibility walk with random face order.
    fn locate(&mut self, p: &P) -> Result<u32, String> {
        let mut t = self.last;
        if !self.alive[t as usize] {
            t = self.alive_tets().next().unwrap();
        }
        for _ in 0..10_000_000 {
            let start = self.rng.below(4) as usize;
            let mut next = None;
            for k in 0..4 {
                let i = (start + k) % 4;
                let f = self.face(t, i);
                if orient3d(self.pt(f[0]), self.pt(f[1]), self.pt(f[2]), p) > 0 {
                    next = Some(i);
                    break;
                }
            }
            match next {
                None => return Ok(t),
                Some(i) => {
                    let n = self.nbr[t as usize][i];
                    if n == NONE {
                        return Err("a point outside the cube".into());
                    }
                    self.walked += 1;
                    t = n;
                }
            }
        }
        Err("the walk does not end".into())
    }

    /// Bowyer-Watson insertion with the perturbed insphere: the new vertex.
    pub fn insert(&mut self, p: P) -> Result<u32, String> {
        Ok(self.insert_unless(p, None)?.expect("an insertion without guarded edges is not skipped"))
    }

    /// Bowyer-Watson insertion unless it would delete one of the `guarded` edges (sorted vertex pairs): the new vertex,
    /// or None and the mesh as it was. An edge goes when every tet around it is in the cavity, that is when it is on no
    /// face of the cavity's boundary.
    pub fn insert_guarded(&mut self, p: P, guarded: &HashSet<(u32, u32)>) -> Result<Option<u32>, String> {
        self.insert_unless(p, Some(guarded))
    }

    fn insert_unless(&mut self, p: P, guarded: Option<&HashSet<(u32, u32)>>) -> Result<Option<u32>, String> {
        let t0 = self.locate(&p)?;
        if self.tets[t0 as usize].iter().any(|&v| self.points[v as usize] == p) {
            return Err("a point twice".into());
        }
        let mut state: HashMap<u32, bool> = HashMap::new();
        state.insert(t0, true);
        let mut cavity = vec![t0];
        let mut boundary: Vec<(u32, usize)> = Vec::new();
        let mut k = 0;
        while k < cavity.len() {
            let t = cavity[k];
            k += 1;
            for i in 0..4 {
                let n = self.nbr[t as usize][i];
                if n == NONE {
                    boundary.push((t, i));
                    continue;
                }
                let inside = match state.get(&n) {
                    Some(&s) => s,
                    None => {
                        let v = self.tets[n as usize].map(|x| &self.points[x as usize]);
                        let s = insphere_sos(v[0], v[1], v[2], v[3], &p) > 0;
                        state.insert(n, s);
                        if s {
                            cavity.push(n);
                        }
                        s
                    }
                };
                if !inside {
                    boundary.push((t, i));
                }
            }
        }
        if let Some(guarded) = guarded {
            let pair = |a: u32, b: u32| (a.min(b), a.max(b));
            let mut kept: HashSet<(u32, u32)> = HashSet::new();
            for &(t, i) in &boundary {
                let f = self.face(t, i);
                kept.extend([pair(f[0], f[1]), pair(f[1], f[2]), pair(f[0], f[2])]);
            }
            for &t in &cavity {
                let v = self.tets[t as usize];
                if TET_EDGES.iter().any(|&(i, j)| guarded.contains(&pair(v[i], v[j])) && !kept.contains(&pair(v[i], v[j]))) {
                    return Ok(None);
                }
            }
        }
        let id = self.points.len() as u32;
        self.points.push(p);
        self.hint.push(t0);
        // The boundary faces, outward, with what lies across.
        let mut faces = Vec::with_capacity(boundary.len());
        for &(t, i) in &boundary {
            let f = self.face(t, i);
            if orient3d(self.pt(f[0]), self.pt(f[1]), self.pt(f[2]), &p) >= 0 {
                return Err("the cavity is not star-shaped".into());
            }
            let n = self.nbr[t as usize][i];
            let j = if n == NONE { 0 } else { self.nbr[n as usize].iter().position(|&x| x == t).unwrap() };
            faces.push((f, n, j));
        }
        self.carved += cavity.len() as u64;
        for &t in &cavity {
            self.release(t);
        }
        let mut open: HashMap<(u32, u32), (u32, usize)> = HashMap::new();
        for (f, n, j) in faces {
            let [x, y, z] = f;
            let t = self.alloc([x, z, y, id]);
            self.nbr[t as usize][3] = n;
            if n != NONE {
                self.nbr[n as usize][j] = t;
            }
            for v in [x, y, z, id] {
                self.hint[v as usize] = t;
            }
            for (i, e) in [(0, (y, z)), (1, (x, y)), (2, (x, z))] {
                let e = (e.0.min(e.1), e.0.max(e.1));
                if let Some((o, oi)) = open.remove(&e) {
                    self.nbr[t as usize][i] = o;
                    self.nbr[o as usize][oi] = t;
                } else {
                    open.insert(e, (t, i));
                }
            }
            self.last = t;
        }
        if !open.is_empty() {
            return Err("the cavity's new tets do not close".into());
        }
        Ok(Some(id))
    }

    /// The tets as sets of corner positions (independent of ids and of the insertion order).
    pub fn tet_set(&self) -> BTreeSet<[P; 4]> {
        self.alive_tets()
            .map(|t| {
                let mut v = self.tets[t as usize].map(|x| self.points[x as usize]);
                v.sort_unstable();
                v
            })
            .collect()
    }

    /// The edges, as sorted vertex pairs.
    pub fn edges(&self) -> HashSet<(u32, u32)> {
        let mut out = HashSet::new();
        for t in self.alive_tets() {
            let v = self.tets[t as usize];
            for (i, j) in TET_EDGES {
                out.insert((v[i].min(v[j]), v[i].max(v[j])));
            }
        }
        out
    }

    /// The tets that may meet the closed facet: from a tet of its corner `seed`, across faces, every tet whose closed
    /// box meets the facet's and that has corners on both closed sides of its plane. The tets that meet the closed
    /// facet are among them: they are face-connected (the facet is connected and the star of a point is).
    fn near(&self, g: &FacetGeom, seed: u32) -> Vec<u32> {
        let start = self.hint[seed as usize];
        debug_assert!(self.alive[start as usize] && self.tets[start as usize].contains(&seed));
        let keep = |t: u32| -> bool {
            let v = self.tets[t as usize].map(|x| &self.points[x as usize]);
            let (lo, hi) = bbox(v);
            if (0..3).any(|k| hi[k] < g.lo[k] || g.hi[k] < lo[k]) {
                return false;
            }
            let s = v.map(|p| orient3d(&g.plane[0], &g.plane[1], &g.plane[2], p));
            !(s.iter().all(|&x| x > 0) || s.iter().all(|&x| x < 0))
        };
        let mut seen: HashSet<u32> = HashSet::new();
        seen.insert(start);
        let mut out = vec![start];
        let mut k = 0;
        while k < out.len() {
            let t = out[k];
            k += 1;
            for &n in &self.nbr[t as usize] {
                if n != NONE && seen.insert(n) && keep(n) {
                    out.push(n);
                }
            }
        }
        out
    }

    /// The tets whose inside meets the facet's region.
    fn crossing(&self, g: &FacetGeom, seed: u32) -> Vec<u32> {
        let tri_boxes: Vec<(P, P)> = g.triangles.iter().map(|t| bbox([&t[0], &t[1], &t[2]])).collect();
        let mut out = Vec::new();
        for t in self.near(g, seed) {
            let v = self.tets[t as usize].map(|x| &self.points[x as usize]);
            let (lo, hi) = bbox(v);
            if !open_meets_closed(&lo, &hi, &g.lo, &g.hi) {
                continue;
            }
            let s = v.map(|p| orient3d(&g.plane[0], &g.plane[1], &g.plane[2], p));
            if !(s.contains(&1) && s.contains(&-1)) {
                continue;
            }
            if g.triangles.iter().zip(&tri_boxes).any(|(x, (a, b))| open_meets_closed(&lo, &hi, a, b) && tet_meets_triangle(v, [&x[0], &x[1], &x[2]])) {
                out.push(t);
            }
        }
        out
    }

    /// Inserts facet `id` (D4): deletes the tets whose inside meets it and fills the cavity by gift-wrapping, then marks
    /// the faces in its region. `seed` is the mesh vertex of the facet's corner. The cavity, or None if the facet was
    /// there.
    pub fn insert_facet(&mut self, id: u32, g: &FacetGeom, seed: u32) -> Result<Option<Cavity>, String> {
        let crossing = self.crossing(g, seed);
        let cavity = if crossing.is_empty() { None } else { Some(self.fill(g, &crossing)?) };
        self.mark(id, g, seed)?;
        Ok(cavity)
    }

    fn fill(&mut self, g: &FacetGeom, crossing: &[u32]) -> Result<Cavity, String> {
        let in_cavity: HashSet<u32> = crossing.iter().copied().collect();
        let mut pending: HashMap<[u32; 3], Pending> = HashMap::new();
        let mut queue: VecDeque<[u32; 3]> = VecDeque::new();
        let mut walls: Vec<[P; 3]> = g.triangles.clone();
        let mut inner_marks: Vec<[u32; 3]> = Vec::new();
        let mut verts: BTreeSet<u32> = BTreeSet::new();
        for &t in crossing {
            verts.extend(self.tets[t as usize]);
            for i in 0..4 {
                let n = self.nbr[t as usize][i];
                let f = self.face(t, i);
                if n == NONE || !in_cavity.contains(&n) {
                    let inward = [f[0], f[2], f[1]];
                    pending.insert(key(f), Pending { face: inward, link: if n == NONE { Link::Hull } else { Link::Outside(n) } });
                    queue.push_back(key(f));
                    walls.push(f.map(|v| self.points[v as usize]));
                } else if t < n && self.marks.contains_key(&key(f)) {
                    inner_marks.push(key(f));
                    walls.push(f.map(|v| self.points[v as usize]));
                }
            }
        }
        let wall_tree = BoxTree::new(walls.iter().map(|w| bbox([&w[0], &w[1], &w[2]])).collect());
        let verts: Vec<u32> = verts.into_iter().collect();
        let vpts: Vec<P> = verts.iter().map(|&v| self.points[v as usize]).collect();
        let vtree = KdTree::new(&vpts);
        let mut stats = Cavity { tets: crossing.len() as u32, faces: pending.len() as u32, vertices: verts.len() as u32, ..Default::default() };
        let mut built: Vec<[u32; 4]> = Vec::new();
        let mut links: Vec<[Link; 4]> = Vec::new();
        while let Some(k) = queue.pop_front() {
            let Some(pf) = pending.remove(&k) else { continue };
            let [a, b, c] = pf.face.map(|v| self.points[v as usize]);
            // Candidates (indices into `vpts`) on the positive side, first in growing balls about the face until one
            // is clear (v0), then in v0's circumsphere: the apex precedes v0 in the sphere order, so it lies there.
            let clear = |i: usize| -> bool {
                let tet = [&a, &b, &c, &vpts[i]];
                let (lo, hi) = bbox(tet);
                !wall_tree.any(&lo, &hi, &mut |w| {
                    let w = &walls[w as usize];
                    tet_meets_triangle(tet, [&w[0], &w[1], &w[2]])
                })
            };
            let mut rejected: HashSet<usize> = HashSet::new();
            // The first clear candidate of a set in the sphere order (a strict total order with the perturbation: y
            // precedes x when y is inside the sphere of (a, b, c, x)); the others before it are rejected.
            let mut first_clear = |mut cands: Vec<usize>, rejected: &mut HashSet<usize>| -> Option<usize> {
                cands.sort_by(|&x, &y| match insphere_sos(&a, &b, &c, &vpts[x], &vpts[y]) {
                    s if s > 0 => std::cmp::Ordering::Greater,
                    s if s < 0 => std::cmp::Ordering::Less,
                    _ => std::cmp::Ordering::Equal,
                });
                for v in cands {
                    if clear(v) {
                        return Some(v);
                    }
                    rejected.insert(v);
                    stats.rejected += 1;
                }
                None
            };
            let gather = |pair: Option<(P, P)>, rejected: &HashSet<usize>| -> Vec<usize> {
                let mut out = Vec::new();
                let mut take = |i: u32| {
                    let i = i as usize;
                    if !rejected.contains(&i) && orient3d(&a, &b, &c, &vpts[i]) > 0 {
                        out.push(i);
                    }
                };
                match pair {
                    Some((x, y)) => {
                        vtree.ball(&vpts, &x, &y, &mut |i| {
                            take(i);
                            false
                        });
                    }
                    None => (0..vpts.len() as u32).for_each(take),
                }
                out
            };
            let (fa, fb, fc) = (to_f64(&a), to_f64(&b), to_f64(&c));
            let centroid = [0, 1, 2].map(|k| (fa[k] + fb[k] + fc[k]) / 3.0);
            let d = |x: [f64; 3], y: [f64; 3]| (0..3).map(|k| (x[k] - y[k]).powi(2)).sum::<f64>().sqrt();
            let mut r = d(fa, fb).max(d(fb, fc)).max(d(fc, fa));
            let v0 = loop {
                let whole = r > 2f64.powi(103);
                let cands = gather(if whole { None } else { Some(ball_pair(centroid, r)) }, &rejected);
                if let Some(v) = first_clear(cands, &mut rejected) {
                    break v;
                }
                if whole {
                    return Err(format!("gift-wrapping is stuck at face {:?}", pf.face));
                }
                r *= 2.0;
            };
            let mut cands = gather(circumsphere(&a, &b, &c, &vpts[v0]).map(|(o, r)| ball_pair(o, r)), &rejected);
            if !cands.contains(&v0) {
                cands.push(v0);
            }
            let apex = verts[first_clear(cands, &mut rejected).expect("v0 is clear")];
            let nt = built.len() as u32;
            let tet = [pf.face[0], pf.face[1], pf.face[2], apex];
            let mut l = [Link::Hull; 4];
            l[3] = pf.link;
            if let Link::New(o, oi) = pf.link {
                links[o as usize][oi as usize] = Link::New(nt, 3);
            }
            for i in 0..3 {
                let f = FACE_VERTICES[i].map(|x| tet[x]);
                let fk = key(f);
                match pending.remove(&fk) {
                    Some(other) => {
                        let o = other.face.map(|v| &self.points[v as usize]);
                        if orient3d(o[0], o[1], o[2], self.pt(tet[i])) <= 0 {
                            return Err(format!("gift-wrapping overlaps at face {f:?}"));
                        }
                        l[i] = other.link;
                        if let Link::New(o, oi) = other.link {
                            links[o as usize][oi as usize] = Link::New(nt, i as u8);
                        }
                    }
                    None => {
                        pending.insert(fk, Pending { face: f, link: Link::New(nt, i as u8) });
                        queue.push_back(fk);
                    }
                }
            }
            built.push(tet);
            links.push(l);
        }
        if !pending.is_empty() {
            return Err("gift-wrapping left open faces".into());
        }
        stats.created = built.len() as u32;
        // Write: the cavity's tets go, the built ones come with their neighbours.
        for &t in crossing {
            self.release(t);
        }
        let ids: Vec<u32> = built.iter().map(|&v| self.alloc(v)).collect();
        for (k, l) in links.iter().enumerate() {
            let t = ids[k];
            for (i, &li) in l.iter().enumerate() {
                self.nbr[t as usize][i] = match li {
                    Link::Hull => NONE,
                    Link::New(o, _) => ids[o as usize],
                    Link::Outside(n) => {
                        let f = key(self.face(t, i));
                        let j = (0..4).find(|&j| !f.contains(&self.tets[n as usize][j])).unwrap();
                        self.nbr[n as usize][j] = t;
                        n
                    }
                };
            }
            self.last = t;
            for v in self.tets[t as usize] {
                self.hint[v as usize] = t;
            }
        }
        let faces: HashSet<[u32; 3]> = ids.iter().flat_map(|&t| (0..4).map(move |i| (t, i))).map(|(t, i)| key(self.face(t, i))).collect();
        if let Some(f) = inner_marks.iter().find(|f| !faces.contains(*f)) {
            return Err(format!("a marked face {f:?} inside the cavity is lost"));
        }
        Ok(stats)
    }

    /// Marks the faces in the facet's region with `id`.
    fn mark(&mut self, id: u32, g: &FacetGeom, seed: u32) -> Result<(), String> {
        let mut found = Vec::new();
        for t in self.near(g, seed) {
            let v = self.tets[t as usize].map(|x| &self.points[x as usize]);
            let on: Vec<bool> = v.iter().map(|p| g.on_plane(p)).collect();
            for (i, f) in FACE_VERTICES.iter().enumerate() {
                if f.iter().all(|&k| on[k]) && g.holds_face(f.map(|k| v[k])) {
                    found.push(key(self.face(t, i)));
                }
            }
        }
        for k in found {
            if let Some(&o) = self.marks.get(&k).filter(|&&o| o != id) {
                return Err(format!("face {k:?} lies in facets {o} and {id}"));
            }
            self.marks.insert(k, id);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The oracle and its certificate.

/// A biased randomized insertion order (Amenta, Choi and Rote): rounds of doubling size, drawn at random by `seed`,
/// each in Morton order of the top 21 bits of the coordinates. The mesh does not depend on the order (Proposition 2);
/// the order only keeps the walks short.
pub fn brio(points: &[P], seed: u64) -> Vec<u32> {
    let mut perm: Vec<u32> = (0..points.len() as u32).collect();
    Rng::new(seed).shuffle(&mut perm);
    let morton = |p: &P| -> u64 {
        let c = p.map(|x| (x >> (S.trailing_zeros() + F - 20)) as u64);
        let mut m = 0u64;
        for bit in (0..21).rev() {
            for ck in c {
                m = m << 1 | (ck >> bit & 1);
            }
        }
        m
    };
    let mut end = perm.len();
    let mut rounds = Vec::new();
    while end > 0 {
        let start = if end <= 64 { 0 } else { end / 2 };
        rounds.push((start, end));
        end = start;
    }
    for (start, end) in rounds {
        perm[start..end].sort_by_key(|&i| morton(&points[i as usize]));
    }
    perm
}

/// What the oracle built and measured.
pub struct Outcome {
    pub criterion: Criterion,
    pub protection: Protection,
    pub mesh: Tets,
    pub facets: Vec<FacetGeom>,
    /// The mesh vertex of each point of P*.
    pub vertex_of: Vec<u32>,
    pub cavities: Vec<Cavity>,
    /// Facets that were already in the Delaunay mesh (or in the mesh when their turn came).
    pub present: u32,
    pub scene_accepted: u32,
    pub scene_skipped: u32,
    /// Milliseconds: Koru, the Delaunay mesh, the facets, the certificate.
    pub ms: [f64; 4],
}

/// Where the oracle stopped.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// H2 fails: Koru needs more than F fractional bits.
    Koru(String),
    /// The Delaunay mesh or a leaf missing from it (never expected).
    Delaunay(String),
    /// A facet's insertion failed (the stop condition of T5.15: a contradiction with the theory unless a bug).
    Facet(u32, String),
    Certificate(String),
}

/// The scene points the mesh does not take whatever its tets ("6.5"): those at a point of P* or on a facet and, with
/// `balls` (the paper's rule), those in a leaf's closed diametral ball.
pub fn scene_skips(protection: &Protection, facets: &[FacetGeom], scene: &[P], balls: bool) -> Vec<bool> {
    let mut skip = vec![false; scene.len()];
    if balls {
        let tree = KdTree::new(scene);
        for &[a, b] in &protection.leaves {
            tree.ball(scene, &protection.points[a as usize], &protection.points[b as usize], &mut |i| {
                skip[i as usize] = true;
                false
            });
        }
    }
    let taken: HashSet<P> = protection.points.iter().copied().collect();
    for (i, p) in scene.iter().enumerate() {
        skip[i] |= taken.contains(p) || facets.iter().any(|g| (0..3).all(|k| g.lo[k] <= p[k] && p[k] <= g.hi[k]) && g.on_plane(p) && g.holds(p));
    }
    skip
}

/// The oracle with the paper's criterion (`Criterion::Ball`).
pub fn oracle(plc: &Plc, scene: &[Point], arming: Arming, seed: u64) -> Result<Outcome, Failure> {
    oracle_by(plc, scene, arming, Criterion::Ball, seed)
}

/// The oracle on X with the scene points: Koru, the perturbed Delaunay mesh of the points in an order shuffled by
/// `seed`, the facets in id order, the certificate.
///
/// Scene points ("6.5"): those on a facet or at a point of P* are skipped. With `Criterion::Ball` those in a leaf's
/// closed ball are skipped too and the rest enter with P*. With `Criterion::Delaunay` (T5.20's trial rule) the rest are
/// inserted after P* in lexicographic order, and a point whose insertion would take a leaf out of the mesh is skipped.
pub fn oracle_by(plc: &Plc, scene: &[Point], arming: Arming, criterion: Criterion, seed: u64) -> Result<Outcome, Failure> {
    let start = Instant::now();
    let protection = protect_by(plc, arming, Order::Batch, criterion).map_err(Failure::Koru)?;
    let t_koru = start.elapsed().as_secs_f64() * 1e3;
    let facets: Vec<FacetGeom> = plc.facets.iter().map(|f| FacetGeom::new(plc, f)).collect();
    let scene_w: Vec<P> = scene.iter().map(wide).collect();
    let mut skip = scene_skips(&protection, &facets, &scene_w, criterion == Criterion::Ball);
    let mut order: Vec<P> = protection.points.clone();
    if criterion == Criterion::Ball {
        order.extend(scene_w.iter().zip(&skip).filter(|(_, s)| !**s).map(|(p, _)| *p));
    }
    let perm = brio(&order, seed);
    let mut mesh = Tets::cube(seed);
    let mut vertex_of = vec![NONE; protection.points.len()];
    for &i in &perm {
        let v = mesh.insert(order[i as usize]).map_err(Failure::Delaunay)?;
        if (i as usize) < vertex_of.len() {
            vertex_of[i as usize] = v;
        }
    }
    let edges = mesh.edges();
    let leaves: HashSet<(u32, u32)> = protection.leaves.iter().map(|&[a, b]| (vertex_of[a as usize], vertex_of[b as usize])).map(|(x, y)| (x.min(y), x.max(y))).collect();
    if let Some(&(x, y)) = leaves.iter().find(|l| !edges.contains(l)) {
        return Err(Failure::Delaunay(format!("the leaf of mesh vertices {x} and {y} is not an edge of the Delaunay mesh")));
    }
    if criterion == Criterion::Delaunay {
        let mut rest: Vec<usize> = (0..scene_w.len()).filter(|&i| !skip[i]).collect();
        rest.sort_unstable_by_key(|&i| scene_w[i]);
        for i in rest {
            skip[i] = mesh.insert_guarded(scene_w[i], &leaves).map_err(Failure::Delaunay)?.is_none();
        }
    }
    let t_delaunay = start.elapsed().as_secs_f64() * 1e3 - t_koru;
    let mut cavities = Vec::new();
    let mut present = 0;
    for (id, g) in facets.iter().enumerate() {
        match mesh.insert_facet(id as u32, g, vertex_of[g.corner as usize]).map_err(|e| Failure::Facet(id as u32, e))? {
            Some(c) => cavities.push(c),
            None => present += 1,
        }
    }
    let t_facets = start.elapsed().as_secs_f64() * 1e3 - t_koru - t_delaunay;
    let mut out = Outcome {
        criterion,
        protection,
        mesh,
        facets,
        vertex_of,
        cavities,
        present,
        scene_accepted: skip.iter().filter(|s| !**s).count() as u32,
        scene_skipped: skip.iter().filter(|s| **s).count() as u32,
        ms: [t_koru, t_delaunay, t_facets, 0.0],
    };
    certify(&out).map_err(Failure::Certificate)?;
    out.ms[3] = start.elapsed().as_secs_f64() * 1e3 - t_koru - t_delaunay - t_facets;
    Ok(out)
}

/// The certificate I1-I4 ("4."; Proposition 1). With `Criterion::Delaunay` the leaves' balls need not be empty and I3
/// is not checked: I1, I2 and I4 alone make the mesh a constrained Delaunay tetrahedralization of X (D3), the only one
/// with the perturbation (D2); I3 only promised beforehand that there is one.
pub fn certify(o: &Outcome) -> Result<(), String> {
    check_tetrahedralization(&o.mesh)?;
    check_respect(o)?;
    if o.criterion == Criterion::Ball {
        check_protection(&o.mesh, &o.protection, &o.vertex_of)?;
    }
    check_regular(&o.mesh)
}

/// I1: positively oriented tets, mirror neighbours, faces without a neighbour on the cube, the cube's volume.
pub fn check_tetrahedralization(m: &Tets) -> Result<(), String> {
    let side = (S as i128) << F;
    let mut volume = W8::zero();
    for t in m.alive_tets() {
        let v = m.tets[t as usize].map(|x| &m.points[x as usize]);
        if orient3d(v[0], v[1], v[2], v[3]) <= 0 {
            return Err(format!("I1: tet {t} is not positively oriented"));
        }
        let (a, b, c) = (wsub(v[1], v[0]), wsub(v[2], v[0]), wsub(v[3], v[0]));
        let cross = [a[1].mul(b[2]).sub(a[2].mul(b[1])), a[2].mul(b[0]).sub(a[0].mul(b[2])), a[0].mul(b[1]).sub(a[1].mul(b[0]))];
        volume = volume.add(wdot(&cross, &c));
        for i in 0..4 {
            let n = m.nbr[t as usize][i];
            let f = key(m.face(t, i));
            if n == NONE {
                if !(0..3).any(|k| f.iter().all(|&x| m.points[x as usize][k] == 0) || f.iter().all(|&x| m.points[x as usize][k] == side)) {
                    return Err(format!("I1: face {f:?} of tet {t} has no neighbour and is not on the cube"));
                }
            } else if !m.alive[n as usize] || !(0..4).any(|j| m.nbr[n as usize][j] == t && key(m.face(n, j)) == f) {
                return Err(format!("I1: tets {t} and {n} are not mirror neighbours"));
            }
        }
    }
    if volume.cmp(&W8::from_i128(6).mul(W8::from_i128(side)).mul(W8::from_i128(side)).mul(W8::from_i128(side))).is_ne() {
        return Err("I1: the tets do not fill the cube's volume".into());
    }
    let mut used = vec![false; m.points.len()];
    for t in m.alive_tets() {
        for v in m.tets[t as usize] {
            used[v as usize] = true;
        }
    }
    if let Some(v) = used.iter().position(|u| !u) {
        return Err(format!("I1: point {v} is no vertex"));
    }
    Ok(())
}

/// I2: every leaf an edge, every facet covered by its marked faces.
pub fn check_respect(o: &Outcome) -> Result<(), String> {
    let m = &o.mesh;
    let edges = m.edges();
    let pv = &o.vertex_of;
    for &[a, b] in &o.protection.leaves {
        let (x, y) = (pv[a as usize], pv[b as usize]);
        if !edges.contains(&(x.min(y), x.max(y))) {
            return Err(format!("I2: leaf [{a}, {b}] is not an edge"));
        }
    }
    let mut marked: Vec<W<4>> = vec![W::<4>::zero(); o.facets.len()];
    for (k, &f) in &m.marks {
        let g = &o.facets[f as usize];
        marked[f as usize] = marked[f as usize].add(g.area2(k.map(|x| &m.points[x as usize])));
    }
    for (f, g) in o.facets.iter().enumerate() {
        if marked[f].cmp(&g.area()).is_ne() {
            return Err(format!("I2: facet {f} is not covered by its marked faces"));
        }
    }
    Ok(())
}

/// I3: every leaf's closed diametral ball holds no vertex of the mesh but its ends.
pub fn check_protection(m: &Tets, protection: &Protection, pv: &[u32]) -> Result<(), String> {
    let tree = KdTree::new(&m.points);
    for &[a, b] in &protection.leaves {
        let (x, y) = (pv[a as usize], pv[b as usize]);
        if tree.ball(&m.points, &m.points[x as usize], &m.points[y as usize], &mut |i| i != x && i != y) {
            return Err(format!("I3: the ball of leaf [{a}, {b}] holds a vertex"));
        }
    }
    Ok(())
}

/// I4: every inner face that is no constraint (not marked) is locally regular with the perturbed insphere.
pub fn check_regular(m: &Tets) -> Result<(), String> {
    for t in m.alive_tets() {
        for i in 0..4 {
            let n = m.nbr[t as usize][i];
            if n == NONE || n < t || m.marks.contains_key(&key(m.face(t, i))) {
                continue;
            }
            let v = m.tets[t as usize].map(|x| &m.points[x as usize]);
            let j = (0..4).find(|&j| m.nbr[n as usize][j] == t).unwrap();
            let e = &m.points[m.tets[n as usize][j] as usize];
            if insphere_sos(v[0], v[1], v[2], v[3], e) >= 0 {
                return Err(format!("I4: the face between tets {t} and {n} is not locally regular"));
            }
        }
    }
    Ok(())
}
