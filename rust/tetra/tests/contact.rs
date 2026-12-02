//! Exact contacts (T5.7, T5.10; docs/mimari/kesin-temas.md "2. Ölçüm", "4. Kesişim katmanı").
//!
//! The surveys (release, `--ignored`) take the prepared surfaces of the scenes of T5.2a, the touching box pairs and the
//! four crossing motion sequences, remove each object's shift (`grid::object_shift`) and count the exact contacts of
//! every pair of triangles of different objects, by kind. A second survey places the same scenes and steps with and
//! without the shift. The counts are pinned; the census is independent of `intersect` (a brute force over all
//! triangle pairs).
//!
//! The edge-surface incidence (`intersect::incidence`, T5.10a1) is checked against an oracle that clips every edge with
//! every triangle of the other objects in big-integer rationals: parameters along the edge and the affine half-plane
//! functions of the triangle, independent of the core's orient3d signs, walls and LPI order.

mod common;

use std::sync::Arc;
use std::cmp::Ordering;
use std::f64::consts::PI;
use std::collections::{BTreeMap, BTreeSet};

use common::big::{self, Big, BigV};
use common::crossing::{C, HEX, crossing_scenes, grid_a, grid_box, grid_surface, hex, surfaces_of, touching_pairs};
use common::oracle::{Convex, Ray, RayCaster, directions, oracle, pairs, seen_in};
use common::placed::{add_scene_points, check_owners, check_placed};
use common::prepare_unshifted;
use common::stall;
use tetra::grid::{Point, Q};
use tetra::intersect::{Arrangement, Chain, ContactGraph, EdgeKey, EdgeOnSurface, GRIDS, Node, PointKind, Prepared, PslgEdge, contact_graph, contact_tilings, incidence, intersect};
use tetra::predicates::{PlaneFrame, orient2d_in_plane_wide, orient3d, triangle_normal};
use tetra::scenes::{MotionKind, SceneKind, axis_angle, motion_scene, scene_points};
use tetra::surface::Surface;
use tetra::recover::PlacementStats;
use tetra::rng::Rng;
use tetra::visibility::{Camera, Eye, Frustum, PartView, Visibility};
use tetra::world::{Contact, Element, Overlap, Pose, Relation, UpdateMode, VertexKey, World, find_overlaps, place_all, rotation_centre};

const SEED: u64 = 23;

/// The kinds of exact contact between two objects (docs/mimari/kesin-temas.md "1. Kapsam").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// Coplanar triangles facing opposite ways overlap with positive area (boxes face to face).
    CoplanarOpposite,
    /// Coplanar triangles facing the same way overlap with positive area (a box flush inside another).
    CoplanarSame,
    /// Coplanar triangles meet only along an edge or at a point.
    CoplanarTouch,
    /// A vertex of one object is a vertex of the other.
    VertexVertex,
    /// A vertex of one lies on an open edge of the other.
    VertexEdge,
    /// A vertex of one lies in the open inside of a triangle of the other.
    VertexFace,
    /// An edge of one meets an edge of the other, or lies in the other's plane and meets its triangle.
    EdgeEdge,
}

/// In-plane orientation on grid points or on points scaled by a small factor (a centroid times 3).
fn side(frame: &PlaneFrame, a: &Point, b: &Point, p: &Point) -> i32 {
    let wide = |x: &Point| x.map(|c| c as i128);
    orient2d_in_plane_wide(frame, &wide(a), &wide(b), &wide(p))
}

fn in_closed(frame: &PlaneFrame, tri: &[Point; 3], p: &Point) -> bool {
    let s = side(frame, &tri[0], &tri[1], &tri[2]);
    (0..3).all(|k| side(frame, &tri[k], &tri[(k + 1) % 3], p) * s >= 0)
}

fn in_open(frame: &PlaneFrame, tri: &[Point; 3], p: &Point) -> bool {
    let s = side(frame, &tri[0], &tri[1], &tri[2]);
    (0..3).all(|k| side(frame, &tri[k], &tri[(k + 1) % 3], p) * s > 0)
}

fn on_segment(a: &Point, b: &Point, p: &Point) -> bool {
    (0..3).all(|k| a[k].min(b[k]) <= p[k] && p[k] <= a[k].max(b[k]))
}

/// The closed segments (a, b) and (c, d) of one plane meet.
fn segments_meet(frame: &PlaneFrame, a: &Point, b: &Point, c: &Point, d: &Point) -> bool {
    let (o1, o2, o3, o4) = (side(frame, a, b, c), side(frame, a, b, d), side(frame, c, d, a), side(frame, c, d, b));
    if o1 * o2 > 0 || o3 * o4 > 0 {
        return false;
    }
    if o1 == 0 && o2 == 0 {
        return on_segment(a, b, c) || on_segment(a, b, d) || on_segment(c, d, a) || on_segment(c, d, b);
    }
    true
}

fn segments_cross(frame: &PlaneFrame, a: &Point, b: &Point, c: &Point, d: &Point) -> bool {
    side(frame, a, b, c) * side(frame, a, b, d) < 0 && side(frame, c, d, a) * side(frame, c, d, b) < 0
}

/// Coplanar closed triangles that meet overlap with positive area: a corner strictly inside the other, two edges
/// crossing properly, equal triangles, or the centroid of one strictly inside the other (all exact, scaled by 3).
fn overlap_area(frame: &PlaneFrame, t: &[Point; 3], u: &[Point; 3]) -> bool {
    if t.iter().any(|p| in_open(frame, u, p)) || u.iter().any(|p| in_open(frame, t, p)) {
        return true;
    }
    if (0..9).any(|n| segments_cross(frame, &t[n / 3], &t[(n / 3 + 1) % 3], &u[n % 3], &u[(n % 3 + 1) % 3])) {
        return true;
    }
    let (mut a, mut b) = (t.to_vec(), u.to_vec());
    a.sort();
    b.sort();
    let centroid3 = |x: &[Point; 3]| [0, 1, 2].map(|k| x[0][k] + x[1][k] + x[2][k]);
    let scaled = |x: &[Point; 3]| x.map(|p| p.map(|c| 3 * c));
    a == b || in_open(frame, &scaled(u), &centroid3(t)) || in_open(frame, &scaled(t), &centroid3(u))
}

/// The kinds of exact contact between the objects of a scene (brute force over the triangle pairs whose boxes meet).
fn contacts(surfaces: &[Surface]) -> BTreeSet<Kind> {
    let mut out = BTreeSet::new();
    let bbox = |s: &Surface, t: &[u32; 3]| {
        let p = t.map(|v| s.vertices[v as usize]);
        ([0, 1, 2].map(|k| p.iter().map(|q| q[k]).min().unwrap()), [0, 1, 2].map(|k| p.iter().map(|q| q[k]).max().unwrap()))
    };
    for i in 0..surfaces.len() {
        for j in i + 1..surfaces.len() {
            let (a, b) = (&surfaces[i], &surfaces[j]);
            let corners: BTreeSet<Point> = a.vertices.iter().copied().collect();
            if b.vertices.iter().any(|p| corners.contains(p)) {
                out.insert(Kind::VertexVertex);
            }
            for ta in &a.triangles {
                let (la, ha) = bbox(a, ta);
                let t = ta.map(|v| a.vertices[v as usize]);
                for tb in &b.triangles {
                    let (lb, hb) = bbox(b, tb);
                    if (0..3).any(|k| ha[k] < lb[k] || hb[k] < la[k]) {
                        continue;
                    }
                    let u = tb.map(|v| b.vertices[v as usize]);
                    classify(&t, &u, &mut out);
                }
            }
        }
    }
    out
}

fn classify(t: &[Point; 3], u: &[Point; 3], out: &mut BTreeSet<Kind>) {
    let su = u.map(|p| orient3d(&t[0], &t[1], &t[2], &p));
    let st = t.map(|p| orient3d(&u[0], &u[1], &u[2], &p));
    let one_side = |s: &[i32; 3]| s.iter().all(|&x| x > 0) || s.iter().all(|&x| x < 0);
    if one_side(&su) || one_side(&st) {
        return;
    }
    let nt = triangle_normal(&t[0], &t[1], &t[2]);
    let frame_t = PlaneFrame::from_normal(nt).unwrap();
    if su == [0; 3] {
        let meet = (0..3).any(|k| {
            in_closed(&frame_t, u, &t[k]) || in_closed(&frame_t, t, &u[k]) || (0..3).any(|m| segments_meet(&frame_t, &t[k], &t[(k + 1) % 3], &u[m], &u[(m + 1) % 3]))
        });
        if meet {
            out.insert(if !overlap_area(&frame_t, t, u) {
                Kind::CoplanarTouch
            } else {
                let nu = triangle_normal(&u[0], &u[1], &u[2]);
                // Exactly parallel normals: the sign of any nonzero component pair tells the way.
                let k = (0..3).find(|&k| nt[k] != 0).unwrap();
                if nt[k].signum() == nu[k].signum() { Kind::CoplanarSame } else { Kind::CoplanarOpposite }
            });
        }
        return;
    }
    let frame_u = PlaneFrame::from_normal(triangle_normal(&u[0], &u[1], &u[2])).unwrap();
    for (s, p, q, frame) in [(&su, u, t, &frame_t), (&st, t, u, &frame_u)] {
        for k in 0..3 {
            if s[k] == 0 && in_closed(frame, q, &p[k]) {
                out.insert(if q.contains(&p[k]) {
                    Kind::VertexVertex
                } else if (0..3).any(|m| side(frame, &q[m], &q[(m + 1) % 3], &p[k]) == 0) {
                    Kind::VertexEdge
                } else {
                    Kind::VertexFace
                });
            }
            if s[k] == 0 && s[(k + 1) % 3] == 0 && (0..3).any(|m| segments_meet(frame, &p[k], &p[(k + 1) % 3], &q[m], &q[(m + 1) % 3])) {
                out.insert(Kind::EdgeEdge);
            }
        }
    }
    // An edge crossing the other's plane exactly at an edge or a corner of the other triangle.
    for (s, p, q) in [(&st, t, u), (&su, u, t)] {
        for k in 0..3 {
            let (x, y) = (&p[k], &p[(k + 1) % 3]);
            if s[k] * s[(k + 1) % 3] >= 0 {
                continue;
            }
            let o = [0, 1, 2].map(|i| orient3d(x, y, &q[i], &q[(i + 1) % 3]));
            let strict = o.iter().all(|&v| v > 0) || o.iter().all(|&v| v < 0);
            let mixed = o.iter().any(|&v| v > 0) && o.iter().any(|&v| v < 0);
            if !strict && !mixed {
                out.insert(Kind::EdgeEdge);
            }
        }
    }
}

/// How many cases have a contact, and per kind how many cases have it.
fn census(cases: &[Vec<Surface>]) -> (usize, Vec<(Kind, u32)>) {
    let mut per: BTreeMap<Kind, u32> = BTreeMap::new();
    let mut with = 0;
    for s in cases {
        let kinds = contacts(s);
        with += !kinds.is_empty() as usize;
        for k in kinds {
            *per.entry(k).or_default() += 1;
        }
    }
    (with, per.into_iter().collect())
}

/// The prepared surfaces of every step of a motion sequence, as the world would place them.
fn steps_of(kind: MotionKind) -> (u64, Vec<Vec<Surface>>) {
    let scene = motion_scene(kind, 100);
    let mut w = World::new(scene.seed);
    w.set_mode(UpdateMode::Rebuild);
    for r in w.add_objects(scene.objects.clone()) {
        r.unwrap();
    }
    w.build(None).unwrap();
    let mut out = Vec::new();
    for step in &scene.steps {
        out.push(w.posed_surfaces(step).unwrap().into_iter().map(Arc::unwrap_or_clone).collect());
        let _ = w.set_poses(step);
    }
    (scene.seed, out)
}

fn scenes(of: Vec<(String, Vec<tetra::surface::ObjectInput>)>) -> Vec<(String, Vec<Surface>)> {
    of.into_iter().map(|(name, objects)| (name, surfaces_of(&objects))).collect()
}

/// The exact contacts of these scenes (T5.7 counted them without the object shift, which T5.10c removed): the
/// touching pairs, all 77 of them; the crossing scenes and the motion sequences have none.
#[test]
#[ignore]
fn survey_contacts() {
    use Kind::*;
    let crossing: Vec<Vec<Surface>> = scenes(crossing_scenes()).into_iter().map(|(_, s)| s).collect();
    let touching: Vec<Vec<Surface>> = scenes(touching_pairs()).into_iter().map(|(_, s)| s).collect();
    assert_eq!(census(&crossing), (0, vec![]));
    let (with, per) = census(&touching);
    println!("touching pairs: {with} of {} with a contact; cases per kind {per:?}", touching.len());
    assert_eq!(
        (with, per),
        (77, vec![(CoplanarOpposite, 35), (CoplanarTouch, 64), (VertexVertex, 31), (VertexEdge, 35), (VertexFace, 13), (EdgeEdge, 77)])
    );
    for kind in MotionKind::CROSSING {
        let (_, steps) = steps_of(kind);
        assert_eq!(census(&steps), (0, vec![]), "{}", kind.name());
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Edge-surface incidence (T5.10a1).

/// A parameter t = num / den along an edge, den > 0.
#[derive(Clone, Debug)]
struct Param {
    num: Big,
    den: Big,
}

impl Param {
    fn int(x: i128) -> Self {
        Param { num: Big::from_i128(x), den: Big::from_i128(1) }
    }

    /// a / (a - b) for a != b, with a positive denominator.
    fn crossing(a: &Big, b: &Big) -> Self {
        let d = a.sub(b);
        if d.sign() < 0 { Param { num: a.negated(), den: d.negated() } } else { Param { num: a.clone(), den: d } }
    }

    fn cmp(&self, other: &Param) -> Ordering {
        Big::fraction_cmp(&self.num, &self.den, &other.num, &other.den)
    }

    /// The value at t of the affine function with values fp at p and fq at q, times den.
    fn affine(&self, fp: &Big, fq: &Big) -> Big {
        fp.mul(&self.den).add(&fq.sub(fp).mul(&self.num))
    }
}

fn big_point(p: &Point) -> BigV {
    p.map(|c| Big::from_i128(c as i128))
}

fn bsub(a: &BigV, b: &BigV) -> BigV {
    [a[0].sub(&b[0]), a[1].sub(&b[1]), a[2].sub(&b[2])]
}

/// An affine function n . (x - o) on grid points.
struct Affine {
    n: BigV,
    o: BigV,
}

impl Affine {
    fn at(&self, x: &Point) -> Big {
        big::dot(&self.n, &bsub(&big_point(x), &self.o))
    }
}

/// The oracle's view of a triangle of another object: its plane and, in that plane, the inward functions of its edge
/// lines, (n x (u_{j+1} - u_j)) . (x - u_j), positive inside.
struct OTri {
    plane: Affine,
    lines: [Affine; 3],
    corners: [u32; 3],
    points: [Point; 3],
}

impl OTri {
    fn new(s: &Surface, t: u32) -> Self {
        let corners = s.triangles[t as usize];
        let points = corners.map(|v| s.vertices[v as usize]);
        let [a, b, c] = points.map(|p| big_point(&p));
        let n = big::cross(&bsub(&b, &a), &bsub(&c, &a));
        let lines = [0, 1, 2].map(|j| {
            let (f0, f1) = (big_point(&points[j]), big_point(&points[(j + 1) % 3]));
            Affine { n: big::cross(&n, &bsub(&f1, &f0)), o: f0 }
        });
        OTri { plane: Affine { n, o: a }, lines, corners, points }
    }
}

/// One meeting of an edge with a triangle in the oracle: a point or a piece, by parameters and names.
enum OMeet {
    Point(Param, PointKind),
    Piece([(Param, PointKind); 2]),
}

/// The corner of a triangle shared by its edge lines j and i (edge j runs from corner j to corner j + 1).
fn common_corner(j: usize, i: usize) -> usize {
    if (j.min(i), j.max(i)) == (0, 2) { 0 } else { j.max(i) }
}

/// The oracle's incidence: every edge of every object with every triangle of every other object.
fn incidence_oracle(surfaces: &[&Surface]) -> Vec<EdgeOnSurface> {
    let mut canon: BTreeMap<Point, (u32, u32)> = BTreeMap::new();
    for (o, s) in surfaces.iter().enumerate() {
        for (v, p) in s.vertices.iter().enumerate() {
            canon.entry(*p).or_insert((o as u32, v as u32));
        }
    }
    let vertex = |p: &Point| {
        let (object, vertex) = canon[p];
        PointKind::Vertex { object, vertex }
    };
    let ee = |e: EdgeKey, f: EdgeKey| PointKind::EdgeEdge { edges: if e.0 < f.0 { [e, f] } else { [f, e] } };
    let mut out = Vec::new();
    for (a, sa) in surfaces.iter().enumerate() {
        // Each edge with one of its triangles and that triangle's corner off the edge.
        let mut edges: BTreeMap<[u32; 2], (usize, usize)> = BTreeMap::new();
        for (t, tri) in sa.triangles.iter().enumerate() {
            for k in 0..3 {
                let (x, y) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
                edges.entry([x.min(y), x.max(y)]).or_insert((t, k));
            }
        }
        for (&ev, &(t, k)) in &edges {
            let e: EdgeKey = (a as u32, ev);
            let (p, q) = (sa.vertices[ev[0] as usize], sa.vertices[ev[1] as usize]);
            let u = sa.neighbors[t][k] as usize;
            let inner = (sa.facet_of[t] == sa.facet_of[u]).then_some(sa.vertices[sa.triangles[t][k] as usize]);
            for (b, sb) in surfaces.iter().enumerate() {
                if b == a {
                    continue;
                }
                let mut meets = Vec::new();
                for w in 0..sb.triangles.len() as u32 {
                    let corners = sb.triangles[w as usize].map(|v| sb.vertices[v as usize]);
                    let apart = (0..3).any(|i| {
                        let (lo, hi) = (corners.iter().map(|c| c[i]).min().unwrap(), corners.iter().map(|c| c[i]).max().unwrap());
                        p[i].max(q[i]) < lo || p[i].min(q[i]) > hi
                    });
                    if apart {
                        continue;
                    }
                    let ot = OTri::new(sb, w);
                    let u_edge = |j: usize| {
                        let (x, y) = (ot.corners[j], ot.corners[(j + 1) % 3]);
                        (b as u32, [x.min(y), x.max(y)])
                    };
                    let h = |j: usize, t: &Param| t.affine(&ot.lines[j].at(&p), &ot.lines[j].at(&q));
                    // The name of the point at parameter t of the edge on the closed triangle (in its plane).
                    let name = |t: &Param| -> PointKind {
                        if t.num.sign() == 0 {
                            return vertex(&p);
                        }
                        if t.cmp(&Param::int(1)) == Ordering::Equal {
                            return vertex(&q);
                        }
                        let zeros: Vec<usize> = (0..3).filter(|&j| h(j, t).sign() == 0).collect();
                        match zeros[..] {
                            [] => PointKind::EdgeTriangle { edge_object: a as u32, edge: ev, tri_object: b as u32, triangle: w },
                            [j] => ee(e, u_edge(j)),
                            [j, i] => vertex(&ot.points[common_corner(j, i)]),
                            _ => unreachable!("a point lies on at most two edge lines"),
                        }
                    };
                    let (gp, gq) = (ot.plane.at(&p), ot.plane.at(&q));
                    let (sp, sq) = (gp.sign(), gq.sign());
                    if sp * sq > 0 {
                        continue;
                    }
                    if sp == 0 && sq == 0 {
                        if let Some(r) = inner
                            && ot.plane.at(&r).sign() == 0
                        {
                            continue;
                        }
                        // Clip [0, 1] by the half-planes h_j(t) >= 0.
                        let (mut lo, mut hi) = (Param::int(0), Param::int(1));
                        let mut empty = false;
                        for line in &ot.lines {
                            let (hp, hq) = (line.at(&p), line.at(&q));
                            let (a, b) = (hp.sign(), hq.sign());
                            if a < 0 && b < 0 {
                                empty = true;
                            } else if a < 0 {
                                let tj = Param::crossing(&hp, &hq);
                                if tj.cmp(&lo) == Ordering::Greater {
                                    lo = tj;
                                }
                            } else if b < 0 {
                                let tj = Param::crossing(&hp, &hq);
                                if tj.cmp(&hi) == Ordering::Less {
                                    hi = tj;
                                }
                            }
                        }
                        if empty || lo.cmp(&hi) == Ordering::Greater {
                            continue;
                        }
                        let (nl, nh) = (name(&lo), name(&hi));
                        if lo.cmp(&hi) == Ordering::Equal {
                            meets.push(OMeet::Point(lo, nl));
                        } else {
                            meets.push(OMeet::Piece([(lo, nl), (hi, nh)]));
                        }
                        continue;
                    }
                    let t = if sp == 0 {
                        Param::int(0)
                    } else if sq == 0 {
                        Param::int(1)
                    } else {
                        Param::crossing(&gp, &gq)
                    };
                    if (0..3).all(|j| h(j, &t).sign() >= 0) {
                        let kind = name(&t);
                        // An inner edge meeting an edge of B that lies in its facet's plane: not a point.
                        if let (Some(r), PointKind::EdgeEdge { edges }) = (inner, &kind) {
                            let f = if edges[0].0 == b as u32 { edges[0] } else { edges[1] };
                            let facet = Affine { n: big::cross(&bsub(&big_point(&q), &big_point(&p)), &bsub(&big_point(&r), &big_point(&p))), o: big_point(&p) };
                            if f.1.iter().all(|&v| facet.at(&sb.vertices[v as usize]).sign() == 0) {
                                continue;
                            }
                        }
                        meets.push(OMeet::Point(t, kind));
                    }
                }
                if let Some(on) = oracle_join(e, b as u32, meets) {
                    out.push(on);
                }
            }
        }
    }
    out.sort_by_key(|x| (x.edge, x.other));
    out
}

/// The meetings of one edge with one object's triangles as maximal pieces and the points outside them.
fn oracle_join(edge: EdgeKey, other: u32, meets: Vec<OMeet>) -> Option<EdgeOnSurface> {
    let (mut pieces, mut points) = (Vec::new(), Vec::new());
    for m in meets {
        match m {
            OMeet::Point(t, k) => points.push((t, k)),
            OMeet::Piece(ends) => pieces.push(ends),
        }
    }
    pieces.sort_by(|x: &[(Param, PointKind); 2], y| x[0].0.cmp(&y[0].0));
    let mut merged: Vec<[(Param, PointKind); 2]> = Vec::new();
    for piece in pieces {
        if let Some(last) = merged.last_mut() {
            let start = piece[0].0.cmp(&last[1].0);
            if start != Ordering::Greater {
                assert!(start != Ordering::Equal || piece[0].1 == last[1].1, "{edge:?}: one point named twice");
                if piece[1].0.cmp(&last[1].0) == Ordering::Greater {
                    last[1] = piece[1].clone();
                }
                continue;
            }
        }
        merged.push(piece);
    }
    points.sort_by(|x: &(Param, PointKind), y| x.0.cmp(&y.0));
    let mut kept: Vec<(Param, PointKind)> = Vec::new();
    for point in points {
        if merged.iter().any(|pc| point.0.cmp(&pc[0].0) != Ordering::Less && point.0.cmp(&pc[1].0) != Ordering::Greater) {
            continue;
        }
        if kept.last().is_some_and(|last| last.0.cmp(&point.0) == Ordering::Equal) {
            continue;
        }
        kept.push(point);
    }
    if merged.is_empty() && kept.is_empty() {
        return None;
    }
    Some(EdgeOnSurface { edge, other, pieces: merged.into_iter().map(|[a, b]| [a.1, b.1]).collect(), points: kept.into_iter().map(|x| x.1).collect() })
}

const TET: [[u32; 3]; 4] = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];

/// The constructed contact scenes of the paper (docs/mimari/kesin-temas.md "13."), on grid points, without the shift.
fn contact_scenes() -> Vec<(&'static str, Vec<Surface>)> {
    let g = |name: &str, points: &[Point], tris: &[[u32; 3]]| grid_surface(name, points, tris, [0; 3]);
    let (x1, z1) = (C + 8 * Q, C + 8 * Q);
    let top = |lo: [i64; 2], hi: [i64; 2], height: i64| grid_box([lo[0], lo[1], z1], [hi[0], hi[1], z1 + height]);
    vec![
        ("a vertex on a face", vec![grid_a(), g("b", &[[x1, C + 2 * Q, C - 3 * Q], [x1 + 4 * Q, C - 4 * Q, C - 4 * Q], [x1 + 4 * Q, C + 4 * Q, C - 4 * Q], [x1 + 4 * Q, C, C + 4 * Q]], &TET)]),
        (
            "crossing edges",
            vec![grid_a(), g("b", &[[x1 + 2 * Q, C + Q, z1 - 2 * Q], [x1 - 2 * Q, C + Q, z1 + 2 * Q], [x1 + 3 * Q, C - 3 * Q, z1 + 3 * Q], [x1 + 3 * Q, C + 4 * Q, z1 + 3 * Q]], &TET)],
        ),
        ("a box on another", vec![grid_a(), g("b", &top([C - 3 * Q, C - 2 * Q], [C + 2 * Q, C + 4 * Q], 4 * Q), &HEX)]),
        ("a box flush inside another", vec![grid_a(), g("b", &grid_box([C - 3 * Q, C - 2 * Q, C - 8 * Q], [C + 2 * Q, C + 4 * Q, C - 4 * Q]), &HEX)]),
        (
            "three boxes at a face and a corner",
            vec![grid_a(), g("b", &top([C - 6 * Q, C - 3 * Q], [C, C + 3 * Q], 4 * Q), &HEX), g("c", &top([C, C - 2 * Q], [C + 5 * Q, C + 5 * Q], 3 * Q), &HEX)],
        ),
        ("a tet on its edge", vec![grid_a(), g("b", &[[C - 4 * Q, C, z1], [C + 4 * Q, C, z1], [C, C - 3 * Q, z1 + 4 * Q], [C, C + 3 * Q, z1 + 4 * Q]], &TET)]),
        ("a turned box on a face", vec![grid_a(), g("b", &hex([C + 6 * Q, C - 2 * Q, z1], [3 * Q, Q, 0], [-Q, 3 * Q, 0], [0, 0, 4 * Q]), &HEX)]),
        ("a box through a wall, flush with the top", vec![grid_a(), g("b", &grid_box([C + 6 * Q, C - 3 * Q, C + 4 * Q], [C + 11 * Q, C + 2 * Q, z1]), &HEX)]),
        (
            "two tets on a slanted plane",
            vec![
                g("a", &[[C + 4 * Q, C, C], [C, C + 4 * Q, C], [C, C, C + 4 * Q], [C - 2 * Q, C - 2 * Q, C - 2 * Q]], &TET),
                g("b", &[[C + 3 * Q, C + Q, C], [C, C + 3 * Q, C + Q], [C + Q, C, C + 3 * Q], [C + 3 * Q, C + 3 * Q, C + 3 * Q]], &TET),
            ],
        ),
        // B's square base x + z = C + z1 crosses A's top along the base's inner edge P0-P2, which lies on the top.
        (
            "a pyramid whose base crosses a face along its diagonal",
            vec![
                grid_a(),
                g(
                    "b",
                    &[[C, C - 4 * Q, z1], [C + 2 * Q, C, z1 - 2 * Q], [C, C + 4 * Q, z1], [C - 2 * Q, C, z1 + 2 * Q], [C + 3 * Q, C, z1 + 3 * Q]],
                    &[[0, 2, 1], [0, 3, 2], [0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]],
                ),
            ],
        ),
    ]
}

/// How many ends and points of each kind the incidences name, and how many pieces they have.
fn kinds_of(on: &[EdgeOnSurface]) -> BTreeMap<&'static str, u32> {
    let mut out = BTreeMap::new();
    for e in on {
        for k in e.pieces.iter().flatten().chain(&e.points) {
            let name = match k {
                PointKind::Vertex { .. } => "vertex",
                PointKind::EdgeTriangle { .. } => "edge x triangle",
                PointKind::EdgeEdge { .. } => "edge x edge",
                PointKind::Triple { .. } => "triple",
            };
            *out.entry(name).or_default() += 1;
        }
        *out.entry("pieces").or_default() += e.pieces.len() as u32;
    }
    out
}

#[test]
fn the_edge_surface_incidence_matches_the_oracle() {
    let mut scenes: Vec<(String, Vec<Surface>)> = contact_scenes().into_iter().map(|(n, s)| (n.to_string(), s)).collect();
    scenes.extend(touching_pairs().into_iter().map(|(n, o)| (format!("unshifted {n}"), prepare_unshifted(&o))));
    let mut touching = 0;
    for (name, owned) in &scenes {
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let got = incidence(&surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(got, incidence_oracle(&surfaces), "{name}");
        assert!(!got.is_empty(), "{name}: the objects touch");
        if name.starts_with("unshifted") {
            touching += 1;
        } else {
            println!("{name}: {} edges meet another surface; {:?}", got.len(), kinds_of(&got));
        }
    }
    assert_eq!(touching, 77);
}

#[test]
fn without_contacts_the_incidence_is_the_crossing_points() {
    // In the crossing scenes (shifted, no contact) an edge meets another surface only where it pierces a triangle: the
    // points are the arrangement's "edge x triangle" points and there are no pieces.
    for (name, objects) in crossing_scenes() {
        let owned = surfaces_of(&objects);
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let on = incidence(&surfaces).unwrap();
        let arr = intersect(&surfaces).unwrap();
        let points: BTreeSet<PointKind> = on.iter().flat_map(|e| e.points.iter().copied()).collect();
        let expected: BTreeSet<PointKind> = arr.points.iter().map(|p| p.kind).filter(|k| matches!(k, PointKind::EdgeTriangle { .. })).collect();
        assert!(on.iter().all(|e| e.pieces.is_empty()), "{name}");
        assert_eq!(points, expected, "{name}");
        assert_eq!(on, incidence_oracle(&surfaces), "{name}");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The contact graph (T5.10a2a): its points, the points of each edge and triangle and the segments against rational
// coordinates. The oracle takes the names of the incidence oracle above, the other object's vertices strictly inside
// its pieces and the triple points of a brute force over triangle triples; it computes every name's coordinates with
// its own formulas (line and plane, two lines, Cramer's rule) and merges equal coordinates. The points of an edge, a
// triangle and a segment are then found by rational tests on all of them.

/// A rational point n / d with d > 0.
#[derive(Clone, Debug)]
struct RPoint {
    n: BigV,
    d: Big,
}

impl RPoint {
    fn new(n: BigV, d: Big) -> Self {
        assert!(d.sign() != 0, "a point with a zero denominator");
        if d.sign() < 0 { RPoint { n: n.map(|x| x.negated()), d: d.negated() } } else { RPoint { n, d } }
    }

    fn grid(p: &Point) -> Self {
        RPoint { n: big_point(p), d: Big::from_i128(1) }
    }

    fn cmp(&self, o: &RPoint) -> Ordering {
        (0..3).map(|k| Big::fraction_cmp(&self.n[k], &self.d, &o.n[k], &o.d)).find(|c| *c != Ordering::Equal).unwrap_or(Ordering::Equal)
    }

    /// n - x d: the point minus a grid point, times d.
    fn minus(&self, x: &Point) -> BigV {
        let x = big_point(x);
        [0, 1, 2].map(|k| self.n[k].sub(&x[k].mul(&self.d)))
    }

    fn approx(&self) -> [f64; 3] {
        let d = self.d.to_f64();
        [0, 1, 2].map(|k| self.n[k].to_f64() / d)
    }
}

fn vertex_at(surfaces: &[&Surface], o: u32, v: u32) -> Point {
    surfaces[o as usize].vertices[v as usize]
}

/// The coordinates of a named point.
fn rpoint(surfaces: &[&Surface], kind: &PointKind) -> RPoint {
    match *kind {
        PointKind::Vertex { object, vertex } => RPoint::grid(&vertex_at(surfaces, object, vertex)),
        PointKind::EdgeTriangle { edge_object, edge, tri_object, triangle } => {
            let (p, q) = (vertex_at(surfaces, edge_object, edge[0]), vertex_at(surfaces, edge_object, edge[1]));
            let plane = OTri::new(surfaces[tri_object as usize], triangle).plane;
            let (gp, gq) = (plane.at(&p), plane.at(&q));
            let (p, q) = (big_point(&p), big_point(&q));
            RPoint::new([0, 1, 2].map(|k| q[k].mul(&gp).sub(&p[k].mul(&gq))), gp.sub(&gq))
        }
        PointKind::EdgeEdge { edges: [(a, e), (b, f)] } => {
            let (p, q) = (big_point(&vertex_at(surfaces, a, e[0])), big_point(&vertex_at(surfaces, a, e[1])));
            let (r, w) = (big_point(&vertex_at(surfaces, b, f[0])), big_point(&vertex_at(surfaces, b, f[1])));
            let (d1, d2) = (bsub(&q, &p), bsub(&w, &r));
            let c = big::cross(&d1, &d2);
            let den = big::dot(&c, &c);
            let s = big::dot(&big::cross(&bsub(&r, &p), &d2), &c);
            RPoint::new([0, 1, 2].map(|k| p[k].mul(&den).add(&d1[k].mul(&s))), den)
        }
        PointKind::Triple { triangles } => {
            let planes: Vec<Affine> = triangles.iter().map(|&(o, t)| OTri::new(surfaces[o as usize], t).plane).collect();
            let e: Vec<Big> = planes.iter().map(|p| big::dot(&p.n, &p.o)).collect();
            let (n1, n2, n3) = (&planes[0].n, &planes[1].n, &planes[2].n);
            let crosses = [big::cross(n2, n3), big::cross(n3, n1), big::cross(n1, n2)];
            let det = big::dot(n1, &crosses[0]);
            RPoint::new([0, 1, 2].map(|k| e[0].mul(&crosses[0][k]).add(&e[1].mul(&crosses[1][k])).add(&e[2].mul(&crosses[2][k]))), det)
        }
    }
}

/// The rational point lies in the closed (or open) triangle: in its plane and on the inner side of its edges.
fn in_triangle(x: &RPoint, tri: &[Point; 3], open: bool) -> bool {
    let [a, b, c] = tri.map(|p| big_point(&p));
    let n = big::cross(&bsub(&b, &a), &bsub(&c, &a));
    if big::dot(&n, &x.minus(&tri[0])).sign() != 0 {
        return false;
    }
    (0..3).all(|k| {
        let s = big::dot(&big::cross(&bsub(&big_point(&tri[(k + 1) % 3]), &big_point(&tri[k])), &x.minus(&tri[k])), &n).sign();
        if open { s > 0 } else { s >= 0 }
    })
}

fn near_box(x: &[f64; 3], pts: &[Point]) -> bool {
    (0..3).all(|k| {
        let (lo, hi) = (pts.iter().map(|p| p[k]).min().unwrap(), pts.iter().map(|p| p[k]).max().unwrap());
        x[k] >= lo as f64 - 1.0 && x[k] <= hi as f64 + 1.0
    })
}

type IBox = ([i64; 3], [i64; 3]);

fn ibox(t: &[Point; 3]) -> IBox {
    ([0, 1, 2].map(|k| t.iter().map(|p| p[k]).min().unwrap()), [0, 1, 2].map(|k| t.iter().map(|p| p[k]).max().unwrap()))
}

fn iboxes_meet(a: &IBox, b: &IBox) -> bool {
    (0..3).all(|k| a.0[k] <= b.1[k] && b.0[k] <= a.1[k])
}

/// The oracle's points: every name with its coordinates, merged by equal coordinates; each class by its names
/// ascending, the classes by their least names.
fn oracle_points(surfaces: &[&Surface]) -> Vec<(Vec<PointKind>, RPoint)> {
    let mut canon: BTreeMap<Point, (u32, u32)> = BTreeMap::new();
    for (o, s) in surfaces.iter().enumerate() {
        for (v, p) in s.vertices.iter().enumerate() {
            canon.entry(*p).or_insert((o as u32, v as u32));
        }
    }
    let mut named: Vec<(PointKind, RPoint)> = Vec::new();
    for on in incidence_oracle(surfaces) {
        for k in on.pieces.iter().flatten().chain(&on.points) {
            named.push((*k, rpoint(surfaces, k)));
        }
        // The other object's vertices strictly inside a piece.
        let (p, q) = (vertex_at(surfaces, on.edge.0, on.edge.1[0]), vertex_at(surfaces, on.edge.0, on.edge.1[1]));
        let d = [0, 1, 2].map(|k| (q[k] - p[k]) as i128);
        let dir = d.map(Big::from_i128);
        let param = |x: &RPoint| (big::dot(&x.minus(&p), &dir), x.d.clone());
        for piece in &on.pieces {
            let (lo, hi) = (param(&rpoint(surfaces, &piece[0])), param(&rpoint(surfaces, &piece[1])));
            for w in &surfaces[on.other as usize].vertices {
                let rel = [0, 1, 2].map(|k| (w[k] - p[k]) as i128);
                if (0..3).any(|k| rel[(k + 1) % 3] * d[(k + 2) % 3] != rel[(k + 2) % 3] * d[(k + 1) % 3]) {
                    continue;
                }
                let t = param(&RPoint::grid(w));
                if Big::fraction_cmp(&lo.0, &lo.1, &t.0, &t.1) == Ordering::Less && Big::fraction_cmp(&t.0, &t.1, &hi.0, &hi.1) == Ordering::Less {
                    let (object, vertex) = canon[w];
                    named.push((PointKind::Vertex { object, vertex }, RPoint::grid(w)));
                }
            }
        }
    }
    // Triple points: three triangles of three objects whose planes meet at a point inside all three.
    let n = surfaces.len() as u32;
    let tris = |o: u32| -> Vec<([Point; 3], IBox)> {
        let s = surfaces[o as usize];
        s.triangles
            .iter()
            .map(|t| {
                let p = t.map(|v| s.vertices[v as usize]);
                (p, ibox(&p))
            })
            .collect()
    };
    for a in 0..n {
        for b in a + 1..n {
            for c in b + 1..n {
                let (ta, tb, tc) = (tris(a), tris(b), tris(c));
                for (i, x) in ta.iter().enumerate() {
                    for (j, y) in tb.iter().enumerate() {
                        if !iboxes_meet(&x.1, &y.1) {
                            continue;
                        }
                        for (k, z) in tc.iter().enumerate() {
                            if !iboxes_meet(&x.1, &z.1) || !iboxes_meet(&y.1, &z.1) {
                                continue;
                            }
                            let key = [(a, i as u32), (b, j as u32), (c, k as u32)];
                            let normals: Vec<BigV> = key.iter().map(|&(o, t)| OTri::new(surfaces[o as usize], t).plane.n).collect();
                            if big::dot(&normals[0], &big::cross(&normals[1], &normals[2])).sign() == 0 {
                                continue;
                            }
                            let kind = PointKind::Triple { triangles: key };
                            let p = rpoint(surfaces, &kind);
                            if in_triangle(&p, &x.0, true) && in_triangle(&p, &y.0, true) && in_triangle(&p, &z.0, true) {
                                named.push((kind, p));
                            }
                        }
                    }
                }
            }
        }
    }
    named.sort_by(|x, y| x.1.cmp(&y.1).then(x.0.cmp(&y.0)));
    let mut classes: Vec<(Vec<PointKind>, RPoint)> = Vec::new();
    for (k, p) in named {
        match classes.last_mut() {
            Some(last) if last.1.cmp(&p) == Ordering::Equal => {
                if !last.0.contains(&k) {
                    last.0.push(k);
                }
            }
            _ => classes.push((vec![k], p)),
        }
    }
    for c in &mut classes {
        c.0.sort_unstable();
    }
    classes.sort_by(|x, y| x.0[0].cmp(&y.0[0]));
    classes
}

/// The edges of an object, each once (vertices ascending).
fn edges_of(s: &Surface) -> BTreeSet<[u32; 2]> {
    s.triangles.iter().flat_map(|t| (0..3).map(move |k| [t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3])])).collect()
}

/// The oracle's arrangement: the points (names and coordinates), the points strictly inside each edge in order, the
/// points in each closed triangle and the segments of the properly crossing pairs.
struct OracleGraph {
    classes: Vec<(Vec<PointKind>, RPoint)>,
    on_edge: BTreeMap<EdgeKey, Vec<u32>>,
    on_tri: BTreeMap<(u32, u32), Vec<u32>>,
    segments: Vec<Chain>,
}

/// The graph's points, edges, triangles and segments equal the oracle's (by least names).
fn check_contact_graph(surfaces: &[&Surface], g: &ContactGraph, what: &str) -> OracleGraph {
    let o = oracle_graph(surfaces);
    let names: Vec<Vec<PointKind>> = o.classes.iter().map(|c| c.0.clone()).collect();
    assert_eq!(g.names, names, "{what}: the points and their names");
    assert_eq!(g.points, names.iter().map(|v| v[0]).collect::<Vec<_>>(), "{what}: the least names");
    assert_eq!(g.on_edge, o.on_edge, "{what}: the points of the edges");
    assert_eq!(g.on_triangle, o.on_tri, "{what}: the points of the triangles");
    assert_eq!(g.segments, o.segments, "{what}: the segments");
    o
}

fn oracle_graph(surfaces: &[&Surface]) -> OracleGraph {
    let classes = oracle_points(surfaces);
    let approx: Vec<[f64; 3]> = classes.iter().map(|c| c.1.approx()).collect();
    // The points strictly inside each edge, in order.
    let mut on_edge: BTreeMap<EdgeKey, Vec<u32>> = BTreeMap::new();
    for (o, s) in surfaces.iter().enumerate() {
        for e in edges_of(s) {
            let (p, q) = (s.vertices[e[0] as usize], s.vertices[e[1] as usize]);
            let dir = big_point(&[0, 1, 2].map(|k| q[k] - p[k]));
            let len = big::dot(&dir, &dir);
            let mut inside: Vec<(Big, Big, u32)> = Vec::new();
            for (i, (_, x)) in classes.iter().enumerate() {
                if !near_box(&approx[i], &[p, q]) {
                    continue;
                }
                let rel = x.minus(&p);
                if big::cross(&rel, &dir).iter().any(|c| c.sign() != 0) {
                    continue;
                }
                let t = big::dot(&rel, &dir);
                if t.sign() > 0 && len.mul(&x.d).sub(&t).sign() > 0 {
                    inside.push((t, x.d.clone(), i as u32));
                }
            }
            inside.sort_by(|x, y| Big::fraction_cmp(&x.0, &x.1, &y.0, &y.1));
            if !inside.is_empty() {
                on_edge.insert((o as u32, e), inside.into_iter().map(|x| x.2).collect());
            }
        }
    }
    // The points in each closed triangle.
    let mut on_tri: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
    for (o, s) in surfaces.iter().enumerate() {
        for (t, tri) in s.triangles.iter().enumerate() {
            let p = tri.map(|v| s.vertices[v as usize]);
            let ids: Vec<u32> = (0..classes.len()).filter(|&i| near_box(&approx[i], &p) && in_triangle(&classes[i].1, &p, false)).map(|i| i as u32).collect();
            if !ids.is_empty() {
                on_tri.insert((o as u32, t as u32), ids);
            }
        }
    }
    // The segments of the properly crossing pairs: the points both triangles hold, along n_t x n_u.
    let mut segments = Vec::new();
    for a in 0..surfaces.len() as u32 {
        for b in a + 1..surfaces.len() as u32 {
            for t in 0..surfaces[a as usize].triangles.len() as u32 {
                let Some(pt) = on_tri.get(&(a, t)) else { continue };
                for u in 0..surfaces[b as usize].triangles.len() as u32 {
                    let Some(pu) = on_tri.get(&(b, u)) else { continue };
                    let common: Vec<u32> = pt.iter().filter(|i| pu.contains(i)).copied().collect();
                    if common.len() < 2 {
                        continue;
                    }
                    let (ot, ou) = (OTri::new(surfaces[a as usize], t), OTri::new(surfaces[b as usize], u));
                    let st = ot.points.map(|p| ou.plane.at(&p).sign());
                    let su = ou.points.map(|p| ot.plane.at(&p).sign());
                    let in_plane = |s: &[i32; 3]| (0..3).any(|k| s[k] == 0 && s[(k + 1) % 3] == 0);
                    if in_plane(&st) || in_plane(&su) {
                        continue;
                    }
                    let d = big::cross(&ot.plane.n, &ou.plane.n);
                    let mut along: Vec<(Big, Big, u32)> =
                        common.iter().map(|&i| (big::dot(&classes[i as usize].1.n, &d), classes[i as usize].1.d.clone(), i)).collect();
                    along.sort_by(|x, y| Big::fraction_cmp(&x.0, &x.1, &y.0, &y.1));
                    segments.push(Chain { tris: [(a, t), (b, u)], points: along.into_iter().map(|x| x.2).collect() });
                }
            }
        }
    }
    segments.sort_by_key(|c| c.tris);
    OracleGraph { classes, on_edge, on_tri, segments }
}

/// A scene where two curves cross one edge at one point (docs/mimari/ic-ice-gecme.md "1."; refused today): A's edge
/// (y, z) = (C - 8Q, C + 8Q) is crossed at X = (C, C - 8Q, C + 8Q) by B's side x = C and by C's face through X.
fn two_curves_at_one_edge_point() -> Vec<Surface> {
    let (y0, z1) = (C - 8 * Q, C + 8 * Q);
    let x = [C, y0, z1];
    let off = |d: [i64; 3]| [0, 1, 2].map(|k| x[k] + d[k] * Q);
    let b = grid_box([C, y0 - 2 * Q, z1 - Q], [C + 5 * Q, y0 + 3 * Q, z1 + 4 * Q]);
    let c = [off([-3, -3, 6]), off([3, -3, 0]), off([0, 3, -3]), off([3, -3, 5])];
    vec![grid_a(), grid_surface("b", &b, &HEX, [0; 3]), grid_surface("c", &c, &TET, [0; 3])]
}

/// Scenes whose points have several names (T5.10a2a): segments of one triangle on one line, a triple point on a fourth
/// object's edge, an edge lying on a face through the face's inner vertex.
fn merging_scenes() -> Vec<(&'static str, Vec<Surface>)> {
    let g = |name: &str, points: &[Point], tris: &[[u32; 3]]| grid_surface(name, points, tris, [0; 3]);
    let at = |d: [i64; 3]| [0, 1, 2].map(|k| C + d[k] * Q);
    // B crosses the flush tops of A and C across their seam x = x1 and their common side x = x1.
    let seam = vec![
        grid_a(),
        g("b", &[at([5, -1, 5]), at([12, 2, 6]), at([9, -4, 11]), at([7, 5, 12])], &TET),
        g("c", &grid_box(at([8, -8, -8]), at([16, 8, 8])), &HEX),
    ];
    // A's side x = 8, B's side y = 2 and C's side z = 3 meet at T = (8, 2, 3); D's edge runs through T.
    let four = vec![
        grid_a(),
        g("b", &grid_box(at([4, -6, -5]), at([12, 2, 7])), &HEX),
        g("c", &grid_box(at([5, -3, -6]), at([11, 5, 3])), &HEX),
        g("d", &[at([6, 1, 0]), at([10, 3, 6]), at([6, 6, 6]), at([11, -2, 1])], &TET),
    ];
    // A's top is a fan around its centre; B lies on its edge across the top through the centre.
    let mut corners = grid_box(at([-8; 3]), at([8; 3]));
    corners.push(at([0, 0, 8]));
    let mut fan = HEX[..10].to_vec();
    fan.extend([[4, 5, 8], [5, 7, 8], [7, 6, 8], [6, 4, 8]]);
    let centre = vec![g("a", &corners, &fan), g("b", &[at([-3, -1, 8]), at([3, 1, 8]), at([0, 4, 11]), at([1, -4, 12])], &TET)];
    vec![("a tet across the seam of two flush boxes", seam), ("a triple point on an edge", four), ("an edge on a face through its centre", centre)]
}

#[test]
fn the_contact_graph_matches_the_oracle() {
    let mut scenes: Vec<(String, Vec<Surface>)> = contact_scenes().into_iter().map(|(n, s)| (n.to_string(), s)).collect();
    scenes.push(("two curves at one point of an edge".into(), two_curves_at_one_edge_point()));
    scenes.extend(merging_scenes().into_iter().map(|(n, s)| (n.to_string(), s)));
    scenes.extend(touching_pairs().into_iter().map(|(n, o)| (format!("unshifted {n}"), prepare_unshifted(&o))));
    let mut merged_scenes = 0;
    for (name, owned) in &scenes {
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let g = contact_graph(&surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        let o = check_contact_graph(&surfaces, &g, name);
        let (points, merged, segments) = (o.classes.len(), o.classes.iter().filter(|c| c.0.len() > 1).count(), o.segments.len());
        assert_eq!(contact_graph(&surfaces).unwrap(), g, "{name}: deterministic");
        merged_scenes += (merged > 0) as usize;
        // The merges these scenes are built for.
        let has = |f: &dyn Fn(&[PointKind]) -> bool| g.names.iter().any(|v| f(v));
        let edge_triangles = |v: &[PointKind]| v.iter().filter(|k| matches!(k, PointKind::EdgeTriangle { .. })).count();
        match name.as_str() {
            "two curves at one point of an edge" => assert!(has(&|v| edge_triangles(v) == 2), "{name}"),
            "a tet across the seam of two flush boxes" => assert!(has(&|v| edge_triangles(v) == 2 && v.iter().any(|k| k.objects() == [0, 1])), "{name}"),
            "a triple point on an edge" => assert!(has(&|v| matches!(v[..], [.., PointKind::Triple { .. }]) && edge_triangles(v) == 3), "{name}"),
            "an edge on a face through its centre" => assert!(g.on_edge.values().flatten().any(|&p| g.points[p as usize] == PointKind::Vertex { object: 0, vertex: 8 })),
            _ => {}
        }
        if !name.starts_with("unshifted") {
            println!("{name}: {points} points ({merged} with several names), {segments} segments");
        }
    }
    println!("{merged_scenes} of {} scenes merge names", scenes.len());
}

#[test]
fn without_contacts_the_contact_graph_is_the_arrangement() {
    // In the crossing scenes (shifted, no contact) the graph has the arrangement's points, each with one name, and its
    // segments link the points the curves link.
    for (name, objects) in crossing_scenes() {
        let owned = surfaces_of(&objects);
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let g = contact_graph(&surfaces).unwrap();
        let arr = intersect(&surfaces).unwrap();
        assert_eq!(g.points, arr.points.iter().map(|p| p.kind).collect::<Vec<_>>(), "{name}");
        assert!(g.names.iter().all(|v| v.len() == 1), "{name}");
        let mut links: BTreeSet<[u32; 2]> = BTreeSet::new();
        for s in &g.segments {
            for w in s.points.windows(2) {
                links.insert([w[0].min(w[1]), w[0].max(w[1])]);
            }
        }
        let mut curve_links: BTreeSet<[u32; 2]> = BTreeSet::new();
        for c in &arr.curves {
            let n = c.points.len();
            for i in 0..n {
                let (a, b) = (c.points[i], c.points[(i + 1) % n]);
                curve_links.insert([a.min(b), a.max(b)]);
            }
        }
        assert_eq!(links, curve_links, "{name}");
        check_contact_graph(&surfaces, &g, &name);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The clusters and their planar graphs (T5.10a2b). The oracle builds them from its own arrangement above: the members
// from rational coplanarity and a rational separating-edge test, the expected edges from the members' boundary edges
// (cut at the oracle's points, with the member's side), the segments in the members and the stretches of edges lying
// in the plane whose rational midpoints lie in a member of another object. The graph must equal it, and its edges must
// meet only at shared ends with no node inside an edge (rational orientations in the plane).

/// The sign of the 2D orientation of three rational points in the plane, seen along `drop` (its axis left out).
fn orient2(a: &RPoint, b: &RPoint, c: &RPoint, drop: usize) -> i32 {
    let (i, j) = ((drop + 1) % 3, (drop + 2) % 3);
    let rel = |x: &RPoint, k: usize| x.n[k].mul(&a.d).sub(&a.n[k].mul(&x.d));
    rel(b, i).mul(&rel(c, j)).sub(&rel(b, j).mul(&rel(c, i))).sign()
}

/// c lies on the closed segment (a, b), given that the three are collinear.
fn between(a: &RPoint, b: &RPoint, c: &RPoint) -> bool {
    (0..3).all(|k| {
        let (ac, cb) = (Big::fraction_cmp(&a.n[k], &a.d, &c.n[k], &c.d), Big::fraction_cmp(&c.n[k], &c.d, &b.n[k], &b.d));
        ac != Ordering::Greater && cb != Ordering::Greater || ac != Ordering::Less && cb != Ordering::Less
    })
}

fn same_point(a: &RPoint, b: &RPoint) -> bool {
    a.cmp(b) == Ordering::Equal
}

/// The midpoint of two rational points.
fn midpoint(a: &RPoint, b: &RPoint) -> RPoint {
    let two = Big::from_i128(2);
    RPoint::new([0, 1, 2].map(|k| a.n[k].mul(&b.d).add(&b.n[k].mul(&a.d))), a.d.mul(&b.d).mul(&two))
}

/// Two coplanar triangles overlap with positive area: no edge line of one leaves the other on its closed outer side
/// (rational, with the first one's normal).
fn coplanar_overlap(t: &[Point; 3], u: &[Point; 3]) -> bool {
    let n = {
        let [a, b, c] = t.map(|p| big_point(&p));
        big::cross(&bsub(&b, &a), &bsub(&c, &a))
    };
    let apart = |s: &[Point; 3], r: &[Point; 3]| {
        let turn = big::dot(&big::cross(&bsub(&big_point(&s[1]), &big_point(&s[0])), &bsub(&big_point(&s[2]), &big_point(&s[0]))), &n).sign();
        (0..3).any(|k| {
            r.iter().all(|p| big::dot(&big::cross(&bsub(&big_point(&s[(k + 1) % 3]), &big_point(&s[k])), &bsub(&big_point(p), &big_point(&s[k]))), &n).sign() * turn <= 0)
        })
    };
    !apart(t, u) && !apart(u, t)
}

/// The clusters equal the oracle's. Returns the number of clusters, of members and of edges.
fn check_clusters(surfaces: &[&Surface], g: &ContactGraph, o: &OracleGraph, what: &str) -> (usize, usize, usize) {
    let facet = |(ob, t): (u32, u32)| (ob, surfaces[ob as usize].facet_of[t as usize]);
    let tri = |(ob, t): (u32, u32)| surfaces[ob as usize].triangles[t as usize].map(|v| surfaces[ob as usize].vertices[v as usize]);
    // The members: the facets with a point, joined by coplanar overlaps of their triangles.
    let featured: Vec<(u32, u32)> = o.on_tri.keys().map(|&t| facet(t)).collect::<BTreeSet<_>>().into_iter().collect();
    let mut parent: Vec<usize> = (0..featured.len()).collect();
    fn root(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            x = p[x];
        }
        x
    }
    for a in 0..surfaces.len() as u32 {
        for b in a + 1..surfaces.len() as u32 {
            for t in 0..surfaces[a as usize].triangles.len() as u32 {
                let (tt, bt) = (tri((a, t)), ibox(&tri((a, t))));
                let plane = OTri::new(surfaces[a as usize], t).plane;
                for u in 0..surfaces[b as usize].triangles.len() as u32 {
                    let tu = tri((b, u));
                    if !iboxes_meet(&bt, &ibox(&tu)) || tu.iter().any(|p| plane.at(p).sign() != 0) || !coplanar_overlap(&tt, &tu) {
                        continue;
                    }
                    let (x, y) = (featured.binary_search(&facet((a, t))).expect("featured"), featured.binary_search(&facet((b, u))).expect("featured"));
                    let (x, y) = (root(&mut parent, x), root(&mut parent, y));
                    parent[x.max(y)] = x.min(y);
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<(u32, u32)>> = BTreeMap::new();
    for (i, f) in featured.iter().enumerate() {
        groups.entry(root(&mut parent, i)).or_default().push(*f);
    }
    let expected_members: Vec<Vec<(u32, u32)>> = groups.into_values().collect();
    assert_eq!(g.clusters.iter().map(|c| c.members.clone()).collect::<Vec<_>>(), expected_members, "{what}: the members of the clusters");
    let mut point_at: BTreeMap<Point, u32> = BTreeMap::new();
    for (id, (names, _)) in o.classes.iter().enumerate() {
        for k in names {
            if let PointKind::Vertex { object, vertex } = *k {
                point_at.insert(vertex_at(surfaces, object, vertex), id as u32);
            }
        }
    }
    let node = |ob: u32, v: u32| point_at.get(&vertex_at(surfaces, ob, v)).map_or(Node::Own { object: ob, vertex: v }, |&p| Node::Point(p));
    let coord = |n: &Node| match *n {
        Node::Point(p) => o.classes[p as usize].1.clone(),
        Node::Own { object, vertex } => RPoint::grid(&vertex_at(surfaces, object, vertex)),
    };
    let incidence = incidence_oracle(surfaces);
    let mut edge_count = 0;
    for c in &g.clusters {
        let first = |(ob, f): (u32, u32)| (ob, surfaces[ob as usize].facets[f as usize].triangles[0]);
        let reference = OTri::new(surfaces[c.members[0].0 as usize], first(c.members[0]).1);
        let n_ref = reference.plane.n.clone();
        let same_way: Vec<bool> = c.members.iter().map(|&m| big::dot(&OTri::new(surfaces[m.0 as usize], first(m).1).plane.n, &n_ref).sign() > 0).collect();
        assert_eq!(c.same_way, same_way, "{what}: which way the members face");
        let members: BTreeSet<(u32, u32)> = c.members.iter().copied().collect();
        let member_tris: Vec<(u32, u32)> =
            c.members.iter().flat_map(|&(ob, f)| surfaces[ob as usize].facets[f as usize].triangles.iter().map(move |&t| (ob, t))).collect();
        let edge_nodes = |(ob, e): EdgeKey| {
            let mut list = vec![node(ob, e[0])];
            list.extend(o.on_edge.get(&(ob, e)).into_iter().flatten().map(|&p| Node::Point(p)));
            list.push(node(ob, e[1]));
            list
        };
        let mut expected: BTreeMap<(Node, Node), BTreeSet<(u32, bool)>> = BTreeMap::new();
        let mut add = |x: Node, y: Node, bound: Option<(u32, bool)>| {
            let (key, flip) = if x < y { ((x, y), false) } else { ((y, x), true) };
            let set = expected.entry(key).or_default();
            if let Some((m, left)) = bound {
                set.insert((m, left != flip));
            }
        };
        // The members' boundary edges, with the member on the side of its triangle's third corner.
        for (m, &(ob, f)) in c.members.iter().enumerate() {
            let s = surfaces[ob as usize];
            for &t in &s.facets[f as usize].triangles {
                let tv = s.triangles[t as usize];
                for k in 0..3 {
                    if s.facet_of[s.neighbors[t as usize][k] as usize] == f {
                        continue;
                    }
                    let (x, y) = (tv[(k + 1) % 3], tv[(k + 2) % 3]);
                    let e = [x.min(y), x.max(y)];
                    let [p, q] = e.map(|v| big_point(&s.vertices[v as usize]));
                    let third = big_point(&s.vertices[tv[k] as usize]);
                    let left = big::dot(&big::cross(&bsub(&q, &p), &bsub(&third, &p)), &n_ref).sign() > 0;
                    for w in edge_nodes((ob, e)).windows(2) {
                        add(w[0], w[1], Some((m as u32, left)));
                    }
                }
            }
        }
        // The segments in the members.
        for ch in &o.segments {
            if ch.tris.iter().any(|&t| members.contains(&facet(t))) {
                for w in ch.points.windows(2) {
                    add(Node::Point(w[0]), Node::Point(w[1]), None);
                }
            }
        }
        // The edges in the plane: their stretches whose midpoints lie in a member of another object. An inner edge of
        // a facet in this plane is no constraint there (K8); but where it lies on a triangle of another object across
        // the plane, that surface crosses the facet along it, and the stretch is a constraint of the facet's cluster.
        for (ob, s) in surfaces.iter().enumerate() {
            for e in edges_of(s) {
                if e.iter().any(|&v| reference.plane.at(&s.vertices[v as usize]).sign() != 0) {
                    continue;
                }
                let sides: Vec<usize> = (0..s.triangles.len()).filter(|&t| e.iter().all(|v| s.triangles[t].contains(v))).collect();
                let off = |t: usize| *s.triangles[t].iter().find(|v| !e.contains(v)).unwrap();
                if s.facet_of[sides[0]] == s.facet_of[sides[1]] && reference.plane.at(&s.vertices[off(sides[0]) as usize]).sign() == 0 {
                    // Its pieces on other surfaces by the incidence oracle, which keeps only those across the plane.
                    if members.contains(&(ob as u32, s.facet_of[sides[0]])) {
                        let list = edge_nodes((ob as u32, e));
                        for piece in incidence.iter().filter(|x| x.edge == (ob as u32, e)).flat_map(|x| &x.pieces) {
                            let at = |k: &PointKind| {
                                let id = o.classes.iter().position(|c| c.0.contains(k)).expect("a named point") as u32;
                                list.iter().position(|n| *n == Node::Point(id)).expect("a piece end is a node of its edge")
                            };
                            let (i, j) = (at(&piece[0]), at(&piece[1]));
                            for w in list[i.min(j)..=i.max(j)].windows(2) {
                                add(w[0], w[1], None);
                            }
                        }
                    }
                    continue;
                }
                for w in edge_nodes((ob as u32, e)).windows(2) {
                    let mid = midpoint(&coord(&w[0]), &coord(&w[1]));
                    let approx = mid.approx();
                    if member_tris.iter().any(|&t| t.0 != ob as u32 && near_box(&approx, &tri(t)) && in_triangle(&mid, &tri(t), false)) {
                        add(w[0], w[1], None);
                    }
                }
            }
        }
        // The nodes: the edges' ends, the points in the members and the members' inner vertices.
        let ends: BTreeSet<Node> = expected.keys().flat_map(|&(a, b)| [a, b]).collect();
        let mut nodes = ends.clone();
        for &(ob, t) in &member_tris {
            nodes.extend(o.on_tri.get(&(ob, t)).into_iter().flatten().map(|&p| Node::Point(p)));
            let s = surfaces[ob as usize];
            let f = s.facet_of[t as usize];
            for &v in &s.triangles[t as usize] {
                if s.umbrella(v).iter().all(|&u| s.facet_of[u as usize] == f) {
                    nodes.insert(node(ob, v));
                }
            }
        }
        let nodes: Vec<Node> = nodes.into_iter().collect();
        assert_eq!(c.nodes, nodes, "{what}: the nodes of cluster {:?}", c.members);
        let index = |n: &Node| nodes.binary_search(n).unwrap() as u32;
        let edges: Vec<PslgEdge> = expected.iter().map(|(&(a, b), bounds)| PslgEdge { ends: [index(&a), index(&b)], bounds: bounds.iter().copied().collect() }).collect();
        assert_eq!(c.edges, edges, "{what}: the edges of cluster {:?}", c.members);
        let isolated: Vec<u32> = nodes.iter().filter(|n| !ends.contains(n)).map(index).collect();
        assert_eq!(c.isolated, isolated, "{what}: the isolated nodes of cluster {:?}", c.members);
        // The graph lies in the plane; its edges meet only at shared ends and hold no node inside.
        let at: Vec<RPoint> = nodes.iter().map(coord).collect();
        for x in &at {
            assert_eq!(big::dot(&n_ref, &x.minus(&reference.points[0])).sign(), 0, "{what}: a node off the plane");
        }
        let drop = (0..3).max_by(|&i, &j| n_ref[i].to_f64().abs().total_cmp(&n_ref[j].to_f64().abs())).unwrap();
        for (i, e) in edges.iter().enumerate() {
            let (a, b) = (&at[e.ends[0] as usize], &at[e.ends[1] as usize]);
            for (k, x) in at.iter().enumerate() {
                if !e.ends.contains(&(k as u32)) {
                    assert!(!(orient2(a, b, x, drop) == 0 && between(a, b, x)), "{what}: a node inside an edge");
                }
            }
            for f in &edges[i + 1..] {
                let (c2, d2) = (&at[f.ends[0] as usize], &at[f.ends[1] as usize]);
                let shared: Vec<u32> = e.ends.iter().filter(|v| f.ends.contains(v)).copied().collect();
                if shared.is_empty() {
                    let (o1, o2, o3, o4) = (orient2(a, b, c2, drop), orient2(a, b, d2, drop), orient2(c2, d2, a, drop), orient2(c2, d2, b, drop));
                    let meet = if o1 == 0 && o2 == 0 { between(a, b, c2) || between(a, b, d2) || between(c2, d2, a) } else { o1 * o2 <= 0 && o3 * o4 <= 0 };
                    assert!(!meet, "{what}: two edges of cluster {:?} meet away from their ends", c.members);
                } else {
                    // One shared end (two would be the same edge): the edges must not run along each other.
                    let s = &at[shared[0] as usize];
                    let (p, q) = (if same_point(a, s) { b } else { a }, if same_point(c2, s) { d2 } else { c2 });
                    assert!(!(orient2(s, p, q, drop) == 0 && (between(s, p, q) || between(s, q, p))), "{what}: two edges overlap");
                }
            }
        }
        edge_count += edges.len();
    }
    (g.clusters.len(), g.clusters.iter().map(|c| c.members.len()).sum(), edge_count)
}

#[test]
fn the_clusters_match_the_oracle() {
    let mut scenes: Vec<(String, Vec<Surface>)> = contact_scenes().into_iter().map(|(n, s)| (n.to_string(), s)).collect();
    scenes.push(("two curves at one point of an edge".into(), two_curves_at_one_edge_point()));
    scenes.extend(merging_scenes().into_iter().map(|(n, s)| (n.to_string(), s)));
    scenes.extend(touching_pairs().into_iter().map(|(n, o)| (format!("unshifted {n}"), prepare_unshifted(&o))));
    scenes.extend(crossing_scenes().into_iter().map(|(n, o)| (n, surfaces_of(&o))));
    let (mut shared, mut total) = (0, 0);
    for (name, owned) in &scenes {
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let g = contact_graph(&surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        let o = oracle_graph(&surfaces);
        let (clusters, members, edges) = check_clusters(&surfaces, &g, &o, name);
        shared += g.clusters.iter().filter(|c| c.members.len() > 1).count();
        total += clusters;
        if !name.starts_with("unshifted") {
            println!("{name}: {clusters} clusters, {members} members, {edges} edges");
        }
    }
    println!("{total} clusters, {shared} with more than one member");
    assert!(shared > 0);
}

// ---------------------------------------------------------------------------------------------------------------
// The tilings of the clusters (T5.10a3a): the triangulation of each cluster's graph on the rounded points. Checked
// against the graph (every edge a triangle edge, every node a corner), against each member (its triangles positive in
// the projection, their boundary exactly the member's boundary edges with the member on the right side, their area on
// the exact points the facet's area) and against an oracle that clips every coplanar triangle pair of two objects in
// big-integer rationals (the shared area of each object pair and plane). The faces of each graph that are simple
// polygons meet the needle acceptance of K32 against the best triangulation (dynamic programming).

/// A rational number n / d with d > 0.
#[derive(Clone, Debug)]
struct Frac {
    n: Big,
    d: Big,
}

impl Frac {
    fn int(x: i128) -> Self {
        Frac { n: Big::from_i128(x), d: Big::from_i128(1) }
    }

    fn add(&self, o: &Frac) -> Frac {
        Frac { n: self.n.mul(&o.d).add(&o.n.mul(&self.d)), d: self.d.mul(&o.d) }
    }

    fn abs(&self) -> Frac {
        Frac { n: if self.n.sign() < 0 { self.n.negated() } else { self.n.clone() }, d: self.d.clone() }
    }

    fn eq(&self, o: &Frac) -> bool {
        Big::fraction_cmp(&self.n, &self.d, &o.n, &o.d) == Ordering::Equal
    }
}

/// Twice the signed area of a closed polygon of rational points, projected along `drop` (the cyclic remaining axes).
fn area2_rational(poly: &[RPoint], drop: usize) -> Frac {
    let (i, j) = ((drop + 1) % 3, (drop + 2) % 3);
    let mut sum = Frac::int(0);
    for k in 0..poly.len() {
        let (p, q) = (&poly[k], &poly[(k + 1) % poly.len()]);
        sum = sum.add(&Frac { n: p.n[i].mul(&q.n[j]).sub(&p.n[j].mul(&q.n[i])), d: p.d.mul(&q.d) });
    }
    sum
}

/// A rational point of the projection along `drop`: (x, y) / d, d > 0.
#[derive(Clone)]
struct R2 {
    x: Big,
    y: Big,
    d: Big,
}

/// The overlap of two coplanar triangles: t clipped by the closed half-planes of u's edges, in the projection along
/// `drop` (Sutherland-Hodgman in rationals).
fn clip(t: &[Point; 3], u: &[Point; 3], drop: usize) -> Vec<R2> {
    let (i, j) = ((drop + 1) % 3, (drop + 2) % 3);
    let p2 = |p: &Point| [p[i] as i128, p[j] as i128];
    let one = Big::from_i128(1);
    let mut poly: Vec<R2> = t.iter().map(|p| R2 { x: Big::from_i128(p2(p)[0]), y: Big::from_i128(p2(p)[1]), d: one.clone() }).collect();
    let [a, b, c] = u.map(|p| p2(&p));
    let turn = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).signum() as i32;
    for k in 0..3 {
        let (r, s) = (p2(&u[k]), p2(&u[(k + 1) % 3]));
        let (ex, ey) = (Big::from_i128(s[0] - r[0]), Big::from_i128(s[1] - r[1]));
        // The side of p times its d: (s - r) x (p - r).
        let side = |p: &R2| ex.mul(&p.y.sub(&Big::from_i128(r[1]).mul(&p.d))).sub(&ey.mul(&p.x.sub(&Big::from_i128(r[0]).mul(&p.d))));
        let mut out = Vec::new();
        for m in 0..poly.len() {
            let (p, q) = (&poly[m], &poly[(m + 1) % poly.len()]);
            let (sp, sq) = (side(p), side(q));
            if sp.sign() * turn >= 0 {
                out.push(p.clone());
            }
            if sp.sign() * sq.sign() < 0 {
                // (sp q - sq p) / (sp dq - sq dp).
                let den = sp.mul(&q.d).sub(&sq.mul(&p.d));
                let (x, y) = (sp.mul(&q.x).sub(&sq.mul(&p.x)), sp.mul(&q.y).sub(&sq.mul(&p.y)));
                out.push(if den.sign() < 0 { R2 { x: x.negated(), y: y.negated(), d: den.negated() } } else { R2 { x, y, d: den } });
            }
        }
        poly = out;
        if poly.is_empty() {
            break;
        }
    }
    poly
}

fn area2_r2(poly: &[R2]) -> Frac {
    let mut sum = Frac::int(0);
    for k in 0..poly.len() {
        let (p, q) = (&poly[k], &poly[(k + 1) % poly.len()]);
        sum = sum.add(&Frac { n: p.x.mul(&q.y).sub(&p.y.mul(&q.x)), d: p.d.mul(&q.d) });
    }
    sum
}

/// A facet's plane with its normal turned so that the first non-zero component is positive.
fn plane_key(s: &Surface, f: u32) -> ([i128; 3], i128) {
    let facet = &s.facets[f as usize];
    let flip = facet.normal.iter().find(|&&x| x != 0).is_some_and(|&x| x < 0);
    if flip { (facet.normal.map(|x| -x), -facet.offset) } else { (facet.normal, facet.offset) }
}

fn dominant(n: &[i128; 3]) -> usize {
    (0..3).max_by_key(|&k| (n[k].unsigned_abs(), std::cmp::Reverse(k))).unwrap()
}

/// A pair of objects, a plane and whether the two face one way.
type SharedKey = (u32, u32, [i128; 3], i128, bool);

/// The oracle's shared areas: for each pair of objects, plane and way (the two facing one way or opposite ways),
/// twice the area (projected along the plane's dominant axis) of the overlaps of their coplanar triangles.
fn shared_oracle(surfaces: &[&Surface]) -> BTreeMap<SharedKey, Frac> {
    let tri = |ob: u32, t: u32| surfaces[ob as usize].triangles[t as usize].map(|v| surfaces[ob as usize].vertices[v as usize]);
    let mut out: BTreeMap<SharedKey, Frac> = BTreeMap::new();
    for a in 0..surfaces.len() as u32 {
        for b in a + 1..surfaces.len() as u32 {
            for t in 0..surfaces[a as usize].triangles.len() as u32 {
                let (tt, bt) = (tri(a, t), ibox(&tri(a, t)));
                let plane = OTri::new(surfaces[a as usize], t).plane;
                for u in 0..surfaces[b as usize].triangles.len() as u32 {
                    let tu = tri(b, u);
                    if !iboxes_meet(&bt, &ibox(&tu)) || tu.iter().any(|p| plane.at(p).sign() != 0) || !coplanar_overlap(&tt, &tu) {
                        continue;
                    }
                    let (n, off) = plane_key(surfaces[a as usize], surfaces[a as usize].facet_of[t as usize]);
                    let area = area2_r2(&clip(&tt, &tu, dominant(&n))).abs();
                    let same = big::dot(&big::bigv(&triangle_normal(&tt[0], &tt[1], &tt[2])), &big::bigv(&triangle_normal(&tu[0], &tu[1], &tu[2]))).sign() > 0;
                    let e = out.entry((a, b, n, off, same)).or_insert_with(|| Frac::int(0));
                    *e = e.add(&area);
                }
            }
        }
    }
    out
}

/// What the tilings of the scenes hold, for the summary.
#[derive(Default)]
struct TilingCount {
    triangles: usize,
    shared: usize,
    moved: usize,
    faces: usize,
    holed: usize,
    lowest: f64,
}

fn find_root(p: &mut [usize], mut x: usize) -> usize {
    while p[x] != x {
        x = p[x];
    }
    x
}

/// Checks the tilings of a scene's clusters against the graph, the members, the exact points and the shared-area
/// oracle; with `lattice`, no point moves and no triangle bends.
fn check_tilings(surfaces: &[&Surface], g: &ContactGraph, o: &OracleGraph, k: u32, what: &str, lattice: bool, count: &mut TilingCount) {
    let tilings = contact_tilings(surfaces, g, k).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(contact_tilings(surfaces, g, k).unwrap(), tilings, "{what}: deterministic");
    assert_eq!(tilings.len(), g.clusters.len());
    let mut shared: BTreeMap<SharedKey, Frac> = BTreeMap::new();
    let half = (1i128 << k) / 2;
    for (c, t) in g.clusters.iter().zip(&tilings) {
        let exact: Vec<RPoint> = c
            .nodes
            .iter()
            .map(|n| match *n {
                Node::Point(p) => o.classes[p as usize].1.clone(),
                Node::Own { object, vertex } => RPoint::grid(&vertex_at(surfaces, object, vertex)),
            })
            .collect();
        // The positions: vertices exact, other points on the grid 2^k and within 2^(k-1) of their exact place.
        for (i, n) in c.nodes.iter().enumerate() {
            let at = &t.positions[i];
            let off = exact[i].minus(at);
            let moved = off.iter().any(|x| x.sign() != 0);
            let vertex = match *n {
                Node::Own { .. } => true,
                Node::Point(p) => matches!(g.points[p as usize], PointKind::Vertex { .. }),
            };
            if vertex {
                assert!(!moved, "{what}: a vertex moved");
                continue;
            }
            assert!(at.iter().all(|x| x % (1 << k) == 0), "{what}: a point off the grid");
            let bound = exact[i].d.mul(&Big::from_i128(half));
            for x in &off {
                assert!(x.sub(&bound).sign() <= 0 && x.add(&bound).sign() >= 0, "{what}: a point rounded too far");
            }
            count.moved += moved as usize;
            assert!(!(lattice && moved), "{what}: a point of a lattice contact is rounded");
        }
        let (mo, mf) = c.members[0];
        let s0 = surfaces[mo as usize];
        let first = s0.facets[mf as usize].triangles[0];
        let ref_tri = s0.triangles[first as usize].map(|v| s0.vertices[v as usize]);
        let ref_normal = triangle_normal(&ref_tri[0], &ref_tri[1], &ref_tri[2]);
        let frame = PlaneFrame::from_normal(ref_normal).unwrap();
        let p2: Vec<[i64; 2]> = t.positions.iter().map(|x| frame.project(x)).collect();
        // The triangles: canonical, ascending, positive in the projection, each covered.
        let mut directed: BTreeSet<(u32, u32)> = BTreeSet::new();
        for (tri, cov) in t.triangles.iter().zip(&t.covers) {
            assert!(tri[0] < tri[1] && tri[0] < tri[2], "{what}: a triangle starts at its least node");
            let [a, b, c2] = tri.map(|v| p2[v as usize]);
            let turn = (b[0] - a[0]) as i128 * (c2[1] - a[1]) as i128 - (b[1] - a[1]) as i128 * (c2[0] - a[0]) as i128;
            assert!(turn > 0, "{what}: a triangle is not positive");
            assert!(!cov.is_empty() && cov.windows(2).all(|w| w[0] < w[1]), "{what}: covers");
            for k2 in 0..3 {
                assert!(directed.insert((tri[k2], tri[(k2 + 1) % 3])), "{what}: a directed edge twice");
            }
            if lattice {
                let corners = tri.map(|v| t.positions[v as usize]);
                assert!(corners.iter().all(|x| orient3d(&ref_tri[0], &ref_tri[1], &ref_tri[2], x) == 0), "{what}: a bent triangle in a lattice contact");
            }
        }
        assert!(t.triangles.windows(2).all(|w| w[0] < w[1]), "{what}: the triangles ascend");
        count.triangles += t.triangles.len();
        // Every node is a corner; every edge of the graph is an edge of a triangle.
        let corners: BTreeSet<u32> = t.triangles.iter().flatten().copied().collect();
        assert_eq!(corners.len(), c.nodes.len(), "{what}: every node is a corner");
        for e in &c.edges {
            let [x, y] = e.ends;
            assert!(directed.contains(&(x, y)) || directed.contains(&(y, x)), "{what}: an edge of the graph is no triangle edge");
        }
        // Each member: the boundary of its triangles is its boundary in the graph, with the member on the left of the
        // directed edges; its area on the exact points is the facet's.
        let drop = dominant(&ref_normal);
        for (m, &(ob, f)) in c.members.iter().enumerate() {
            let mine: BTreeSet<(u32, u32)> = t
                .triangles
                .iter()
                .zip(&t.covers)
                .filter(|(_, cov)| cov.contains(&(m as u32)))
                .flat_map(|(tri, _)| (0..3).map(move |k2| (tri[k2], tri[(k2 + 1) % 3])))
                .collect();
            let boundary: BTreeSet<(u32, u32)> = mine.iter().filter(|&&(x, y)| !mine.contains(&(y, x))).copied().collect();
            let expected: BTreeSet<(u32, u32)> = c
                .edges
                .iter()
                .filter_map(|e| e.bounds.iter().find(|b| b.0 == m as u32).map(|&(_, left)| if left { (e.ends[0], e.ends[1]) } else { (e.ends[1], e.ends[0]) }))
                .collect();
            assert_eq!(boundary, expected, "{what}: the boundary of member {m} of cluster {:?}", c.members);
            let mut area = Frac::int(0);
            for &(x, y) in &boundary {
                let piece = [exact[x as usize].clone(), exact[y as usize].clone(), RPoint::grid(&[0; 3])];
                area = area.add(&area2_rational(&piece, drop));
            }
            let s = surfaces[ob as usize];
            let facet: i128 = s.facets[f as usize]
                .triangles
                .iter()
                .map(|&tt| {
                    let [a, b, c2] = s.triangles[tt as usize].map(|v| s.vertices[v as usize]);
                    triangle_normal(&a, &b, &c2)[drop].abs()
                })
                .sum();
            assert!(area.abs().eq(&Frac::int(facet)), "{what}: the area of member {m} of cluster {:?}", c.members);
        }
        // The shared areas: each triangle covered by members of two objects, on the exact points.
        let (n_key, off_key) = plane_key(s0, mf);
        for (tri, cov) in t.triangles.iter().zip(&t.covers) {
            let way: BTreeMap<u32, bool> = cov.iter().map(|&m| (c.members[m as usize].0, c.same_way[m as usize])).collect();
            if way.len() < 2 {
                continue;
            }
            count.shared += 1;
            let area = area2_rational(&tri.map(|v| exact[v as usize].clone()), dominant(&n_key)).abs();
            let objects: Vec<u32> = way.keys().copied().collect();
            for (i, &a) in objects.iter().enumerate() {
                for &b in &objects[i + 1..] {
                    let e = shared.entry((a, b, n_key, off_key, way[&a] == way[&b])).or_insert_with(|| Frac::int(0));
                    *e = e.add(&area);
                }
            }
        }
        // K32 on the faces of the graph that are simple polygons without inner nodes.
        let fixed: BTreeSet<(u32, u32)> = c.edges.iter().map(|e| (e.ends[0], e.ends[1])).collect();
        let mut parent: Vec<usize> = (0..t.triangles.len()).collect();
        let by_edge: BTreeMap<(u32, u32), usize> =
            t.triangles.iter().enumerate().flat_map(|(i, tri)| (0..3).map(move |k2| ((tri[k2], tri[(k2 + 1) % 3]), i))).collect();
        for (&(x, y), &i) in &by_edge {
            if let Some(&j) = by_edge.get(&(y, x))
                && !fixed.contains(&(x.min(y), x.max(y)))
            {
                let (a, b) = (find_root(&mut parent, i), find_root(&mut parent, j));
                parent[a.max(b)] = a.min(b);
            }
        }
        let mut faces: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..t.triangles.len() {
            faces.entry(find_root(&mut parent, i)).or_default().push(i);
        }
        for tris in faces.values() {
            count.faces += 1;
            let edges: BTreeSet<(u32, u32)> = tris.iter().flat_map(|&i| (0..3).map(move |k2| (t.triangles[i][k2], t.triangles[i][(k2 + 1) % 3]))).collect();
            let mut rim: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
            for &(x, y) in edges.iter().filter(|&&(x, y)| !edges.contains(&(y, x))) {
                rim.entry(x).or_default().push(y);
            }
            let inner = tris.iter().flat_map(|&i| t.triangles[i]).any(|v| !rim.contains_key(&v));
            if inner || rim.values().any(|v| v.len() > 1) {
                count.holed += 1;
                continue;
            }
            let start = *rim.keys().next().unwrap();
            let mut polygon = vec![start];
            let mut at = rim[&start][0];
            while at != start && polygon.len() <= rim.len() {
                polygon.push(at);
                at = rim[&at][0];
            }
            if polygon.len() != rim.len() {
                count.holed += 1;
                continue;
            }
            let (best, _) = stall::best_triangulation(&polygon, &t.positions, &frame).unwrap_or_else(|| panic!("{what}: a face has no triangulation"));
            let worst = tris
                .iter()
                .map(|&i| {
                    let [a, b, c2] = t.triangles[i].map(|v| t.positions[v as usize]);
                    stall::ratio(&a, &b, &c2)
                })
                .fold(f64::INFINITY, f64::min);
            assert!(best >= worst * (1.0 - 1e-12), "{what}: the oracle is worse than the tiling ({best} < {worst})");
            assert!(worst >= best / 4.0, "{what}: the worst triangle {worst:e} is below 1/4 of the oracle's {best:e}");
            count.lowest = count.lowest.min(worst / best);
        }
    }
    let oracle = shared_oracle(surfaces);
    assert_eq!(shared.keys().collect::<Vec<_>>(), oracle.keys().collect::<Vec<_>>(), "{what}: the object pairs and planes that share area");
    for (key, area) in &shared {
        assert!(area.eq(&oracle[key]), "{what}: the shared area of {key:?}");
    }
}

#[test]
fn the_clusters_tile_their_graphs() {
    let mut scenes: Vec<(String, Vec<Surface>, bool)> = contact_scenes().into_iter().map(|(n, s)| (n.to_string(), s, false)).collect();
    scenes.push(("two curves at one point of an edge".into(), two_curves_at_one_edge_point(), false));
    scenes.extend(merging_scenes().into_iter().map(|(n, s)| (n.to_string(), s, false)));
    scenes.extend(touching_pairs().into_iter().map(|(n, o)| (format!("unshifted {n}"), prepare_unshifted(&o), true)));
    scenes.extend(crossing_scenes().into_iter().map(|(n, o)| (n, surfaces_of(&o), false)));
    let mut count = TilingCount { lowest: f64::INFINITY, ..Default::default() };
    for (name, owned, lattice) in &scenes {
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let g = contact_graph(&surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        let o = oracle_graph(&surfaces);
        let before = (count.triangles, count.shared, count.moved);
        check_tilings(&surfaces, &g, &o, 8, name, *lattice, &mut count);
        if !lattice {
            println!("{name}: {} triangles, {} shared, {} nodes rounded off their place", count.triangles - before.0, count.shared - before.1, count.moved - before.2);
        }
    }
    println!(
        "{} scenes: {} triangles, {} shared, {} nodes rounded off their place; {} faces, {} with holes or inner nodes skipped, worst / best down to {:.2}",
        scenes.len(),
        count.triangles,
        count.shared,
        count.moved,
        count.faces,
        count.holed,
        count.lowest
    );
    assert!(count.shared > 0 && count.faces > 500 && count.holed > 0);
}

#[test]
fn a_near_coincidence_tiles_on_a_finer_grid() {
    // The curve passes 64 units from a corner: the tilings exist on 2^4 (on 2^8 they may fail, as the audit does).
    let owned = common::crossing::near_coincidence();
    let surfaces: Vec<&Surface> = owned.iter().collect();
    let g = contact_graph(&surfaces).unwrap();
    let o = oracle_graph(&surfaces);
    let mut count = TilingCount { lowest: f64::INFINITY, ..Default::default() };
    check_tilings(&surfaces, &g, &o, 4, "near coincidence", false, &mut count);
    println!("near coincidence: on 2^8 the tilings {}", if contact_tilings(&surfaces, &g, 8).is_ok() { "exist" } else { "fail" });
}

/// What the representations of the contact scenes hold, for the summary.
#[derive(Default)]
struct RepCount {
    shared_facets: usize,
    shared_triangles: usize,
    shared_edges: usize,
    slits: usize,
    bent: usize,
    rounded: usize,
}

/// The rep vertex's point: its `point_of`, or for an own vertex the oracle's class at its place (coincident vertices
/// are one class, named by the least of them).
fn rep_point(surfaces: &[&Surface], arr: &Arrangement, o: &OracleGraph, ob: usize, v: u32) -> Option<u32> {
    match arr.representations[ob].point_of[v as usize] {
        u32::MAX => {
            let at = RPoint::grid(&surfaces[ob].vertices[v as usize]);
            o.classes.iter().position(|c| matches!(c.0[0], PointKind::Vertex { .. }) && c.1.cmp(&at) == Ordering::Equal).map(|i| i as u32)
        }
        p => Some(p),
    }
}

/// A triangle of points turned to start at its least point.
fn canonical(t: [u32; 3]) -> [u32; 3] {
    let r = (0..3).min_by_key(|&k| t[k]).unwrap();
    [t[r], t[(r + 1) % 3], t[(r + 2) % 3]]
}

/// The representations of a scene with contacts (T5.10a) against the oracle's points and shared areas:
/// - the points are the oracle's classes by their least names, in order; vertices stay, the others lie on the grid
///   within 2^(k-1) of their place; on a lattice no point moves;
/// - every representation is a valid surface (closed, oriented, manifold: `assemble` checks it) with the object's
///   Euler characteristic and its own vertices first;
/// - on the exact points, the triangles from each facet face its way and cover its area; on a lattice they lie in its
///   plane (nothing bends);
/// - each shared facet is one facet of every owner, of exactly its triangles wound the owner's way; the shared area per
///   object pair, plane and way is the oracle's;
/// - K8 with owners: two facets meet only where they are not coplanar and facing one way, their owners differ or the
///   edge is a shared edge; a slit is a shared edge;
/// - item 3 of the audit equals the brute force on every grid that drafts.
fn check_contact_representations(surfaces: &[&Surface], arr: &Arrangement, o: &OracleGraph, what: &str, lattice: bool, count: &mut RepCount) {
    let kinds: Vec<PointKind> = arr.points.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, o.classes.iter().map(|c| c.0[0]).collect::<Vec<_>>(), "{what}: the points by their least names");
    let half = (1i128 << arr.k) / 2;
    for (p, (_, x)) in arr.points.iter().zip(&o.classes) {
        let off = x.minus(&p.position);
        let moved = off.iter().any(|v| v.sign() != 0);
        assert!(!(moved && (lattice || matches!(p.kind, PointKind::Vertex { .. }))), "{what}: {:?} moved", p.kind);
        assert!(!moved || p.position.iter().all(|c| c % (1 << arr.k) == 0), "{what}: a point off the grid");
        let bound = x.d.mul(&Big::from_i128(half));
        assert!(off.iter().all(|v| v.sub(&bound).sign() <= 0 && v.add(&bound).sign() >= 0), "{what}: {:?} is rounded too far", p.kind);
        count.rounded += moved as usize;
    }
    let euler = |s: &Surface| s.vertices.len() as i64 - s.edge_count() as i64 + s.triangles.len() as i64;
    let exact = |ob: usize, v: u32| match arr.representations[ob].point_of[v as usize] {
        u32::MAX => RPoint::grid(&surfaces[ob].vertices[v as usize]),
        p => o.classes[p as usize].1.clone(),
    };
    // The owners of each facet of each representation (an object alone where it shares none).
    let mut owners_of: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
    for sf in &arr.shared_facets {
        let objects: Vec<u32> = sf.owners.iter().map(|x| x.0).collect();
        for &(ob, f, _) in &sf.owners {
            assert!(owners_of.insert((ob, f), objects.clone()).is_none(), "{what}: a facet in two shared facets");
        }
    }
    let shared_edges: BTreeSet<[u32; 2]> = arr.shared_edges.iter().map(|e| e.points).collect();
    for (ob, (s, r)) in surfaces.iter().zip(&arr.representations).enumerate() {
        let rs = &r.surface;
        assert_eq!(euler(rs), euler(s), "{what}: object {ob}: Euler characteristic");
        assert_eq!(&rs.vertices[..s.vertices.len()], &s.vertices[..], "{what}: object {ob}: own vertices");
        for (v, &p) in r.point_of.iter().enumerate() {
            assert_eq!(p == u32::MAX, v < s.vertices.len(), "{what}: object {ob}: the points follow the vertices");
            if p != u32::MAX {
                assert_eq!(rs.vertices[v], arr.points[p as usize].position, "{what}: object {ob}: a point's position");
            }
        }
        // The area of each facet on the exact points.
        let mut area: Vec<Frac> = vec![Frac::int(0); s.facets.len()];
        for (t, tri) in rs.triangles.iter().enumerate() {
            let f = s.facet_of[r.from[t] as usize] as usize;
            let (n, offset) = (s.facets[f].normal, s.facets[f].offset);
            let drop = dominant(&n);
            let mut a = area2_rational(&tri.map(|v| exact(ob, v)), drop);
            if n[drop] < 0 {
                a.n = a.n.negated();
            }
            assert!(a.n.sign() > 0, "{what}: object {ob}: triangle {t} does not face its facet's way");
            area[f] = area[f].add(&a);
            let flat = tri.iter().all(|&v| (0..3).map(|k| n[k] * rs.vertices[v as usize][k] as i128).sum::<i128>() == offset);
            assert!(!lattice || flat, "{what}: object {ob}: triangle {t} bends in a lattice contact");
            count.bent += !flat as usize;
        }
        for (f, facet) in s.facets.iter().enumerate() {
            let drop = dominant(&facet.normal);
            let input: i128 = facet
                .triangles
                .iter()
                .map(|&t| {
                    let [a, b, c] = s.triangles[t as usize].map(|v| s.vertices[v as usize]);
                    triangle_normal(&a, &b, &c)[drop].abs()
                })
                .sum();
            assert!(area[f].eq(&Frac::int(input)), "{what}: object {ob}: the area of facet {f}");
        }
        // K8 with owners and the slits.
        let segments: BTreeSet<[u32; 2]> = rs.segments.iter().map(|g| g.vertices).collect();
        let owners = |f: u32| owners_of.get(&(ob as u32, f)).cloned().unwrap_or_else(|| vec![ob as u32]);
        for (t, tri) in rs.triangles.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
                let u = rs.neighbors[t][k] as usize;
                if a > b {
                    continue;
                }
                let shared = match (rep_point(surfaces, arr, o, ob, a), rep_point(surfaces, arr, o, ob, b)) {
                    (Some(p), Some(q)) => shared_edges.contains(&[p.min(q), p.max(q)]),
                    _ => false,
                };
                let (f, g) = (rs.facet_of[t], rs.facet_of[u]);
                if f == g {
                    if segments.contains(&[a, b]) {
                        assert!(shared, "{what}: object {ob}: a slit that is no shared edge");
                        count.slits += 1;
                    }
                    continue;
                }
                assert!(segments.contains(&[a, b]), "{what}: object {ob}: two facets meet off a constraint");
                let p = tri.map(|v| rs.vertices[v as usize]);
                let q = rs.triangles[u].map(|v| rs.vertices[v as usize]);
                let (n, m) = (triangle_normal(&p[0], &p[1], &p[2]), triangle_normal(&q[0], &q[1], &q[2]));
                let facing = big::dot(&big::bigv(&n), &big::bigv(&m)).sign() > 0;
                let coplanar = orient3d(&p[0], &p[1], &p[2], &rs.vertices[rs.opposite[t][k] as usize]) == 0;
                assert!(!(coplanar && facing) || shared || owners(f) != owners(g), "{what}: object {ob}: facets {f} and {g} break K8");
            }
        }
    }
    // The shared facets: each owner's facet holds exactly the shared triangles, wound its way.
    let mut shared: BTreeMap<SharedKey, Frac> = BTreeMap::new();
    for sf in &arr.shared_facets {
        assert!(sf.owners.len() >= 2 && sf.owners.windows(2).all(|w| w[0].0 < w[1].0) && sf.owners[0].2, "{what}: the owners of a shared facet");
        let expected: BTreeSet<[u32; 3]> = sf.triangles.iter().map(|&t| canonical(t)).collect();
        assert_eq!(expected.len(), sf.triangles.len(), "{what}: a shared triangle twice");
        for &(ob, f, same) in &sf.owners {
            let rep = &arr.representations[ob as usize];
            let mine: BTreeSet<[u32; 3]> = rep
                .surface
                .triangles
                .iter()
                .enumerate()
                .filter(|(t, _)| rep.surface.facet_of[*t] == f)
                .map(|(_, tri)| {
                    let mut p = tri.map(|v| rep_point(surfaces, arr, o, ob as usize, v).expect("a corner of a shared triangle is a point"));
                    if !same {
                        p.swap(1, 2);
                    }
                    canonical(p)
                })
                .collect();
            assert_eq!(mine, expected, "{what}: facet {f} of object {ob} is not its shared facet");
        }
        count.shared_facets += 1;
        count.shared_triangles += sf.triangles.len();
        let (o0, f0, _) = sf.owners[0];
        let r0 = &arr.representations[o0 as usize];
        let t0 = r0.surface.facets[f0 as usize].triangles[0];
        let s0 = surfaces[o0 as usize];
        let (n_key, off_key) = plane_key(s0, s0.facet_of[r0.from[t0 as usize] as usize]);
        let area = sf.triangles.iter().fold(Frac::int(0), |acc, t| acc.add(&area2_rational(&t.map(|p| o.classes[p as usize].1.clone()), dominant(&n_key)).abs()));
        for (i, &(a, _, wa)) in sf.owners.iter().enumerate() {
            for &(b, _, wb) in &sf.owners[i + 1..] {
                let e = shared.entry((a, b, n_key, off_key, wa == wb)).or_insert_with(|| Frac::int(0));
                *e = e.add(&area);
            }
        }
    }
    let oracle = shared_oracle(surfaces);
    assert_eq!(shared.keys().collect::<Vec<_>>(), oracle.keys().collect::<Vec<_>>(), "{what}: the object pairs, planes and ways that share area");
    for (key, area) in &shared {
        assert!(area.eq(&oracle[key]), "{what}: the shared area of {key:?}");
    }
    // Each shared edge: two wings of every object that holds it.
    for e in &arr.shared_edges {
        let mut per: BTreeMap<u32, usize> = BTreeMap::new();
        for &(ob, _) in &e.wings {
            *per.entry(ob).or_default() += 1;
        }
        assert!(per.len() >= 2 && per.values().all(|&n| n == 2), "{what}: the wings of {:?}", e.points);
    }
    count.shared_edges += arr.shared_edges.len();
    let prepared = Prepared::new(surfaces).unwrap();
    assert!(prepared.has_contact(), "{what}: the contact path");
    for k in GRIDS {
        if let Ok(d) = prepared.draft(k) {
            assert_eq!(d.improper_pairs(false), d.improper_pairs(true), "{what}: k = {k}: item 3 equals the brute force");
        }
    }
}

#[test]
fn contact_representations_match_the_oracle() {
    let mut scenes: Vec<(String, Vec<Surface>, bool)> = contact_scenes().into_iter().map(|(n, s)| (n.to_string(), s, false)).collect();
    scenes.push(("two curves at one point of an edge".into(), two_curves_at_one_edge_point(), false));
    scenes.extend(merging_scenes().into_iter().map(|(n, s)| (n.to_string(), s, false)));
    scenes.extend(touching_pairs().into_iter().map(|(n, o)| (format!("unshifted {n}"), prepare_unshifted(&o), true)));
    let mut count = RepCount::default();
    for (name, owned, lattice) in &scenes {
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let arr = intersect(&surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(intersect(&surfaces).unwrap(), arr, "{name}: deterministic");
        let o = oracle_graph(&surfaces);
        let before = (count.shared_facets, count.shared_triangles, count.shared_edges, count.slits, count.bent, count.rounded);
        check_contact_representations(&surfaces, &arr, &o, name, *lattice, &mut count);
        if *lattice {
            assert_eq!(arr.k, 8, "{name}: a lattice contact holds on the first grid");
            assert!(arr.curves.is_empty(), "{name}: touching boxes do not cross");
        } else {
            println!(
                "{name}: k = {}, {} points ({} rounded), {} curves ({} open), {} shared facets ({} triangles), {} shared edges, {} slits, {} bent triangles",
                arr.k,
                arr.points.len(),
                count.rounded - before.5,
                arr.curves.len(),
                arr.curves.iter().filter(|c| !c.closed).count(),
                count.shared_facets - before.0,
                count.shared_triangles - before.1,
                count.shared_edges - before.2,
                count.slits - before.3,
                count.bent - before.4
            );
        }
    }
    println!(
        "{} scenes: {} shared facets ({} triangles), {} shared edges, {} slits, {} bent triangles, {} rounded points",
        scenes.len(),
        count.shared_facets,
        count.shared_triangles,
        count.shared_edges,
        count.slits,
        count.bent,
        count.rounded
    );
    assert!(count.shared_facets > 0 && count.slits > 0);
}

/// The largest element two objects share by brute force, independent of `intersect`'s path: a face where coplanar
/// triangles overlap with area (`contacts`), else an edge where an edge of one lies on the other's surface along a
/// positive length (`incidence_oracle`), else a vertex where they meet at all.
fn oracle_element(surfaces: &[Surface]) -> Option<Element> {
    let kinds = contacts(surfaces);
    if kinds.contains(&Kind::CoplanarOpposite) || kinds.contains(&Kind::CoplanarSame) {
        return Some(Element::Face);
    }
    let refs: Vec<&Surface> = surfaces.iter().collect();
    if incidence_oracle(&refs).iter().any(|e| !e.pieces.is_empty()) {
        return Some(Element::Edge);
    }
    (!kinds.is_empty()).then_some(Element::Vertex)
}

#[test]
fn the_world_places_touching_pairs_with_their_contacts() {
    // T5.10c: without the object shift, each of the 77 touching pairs places through the world with 300 scene points:
    // no thin overlap or gap is left, so there is no curve and no overlap. L2 is clean, the marked faces around every
    // segment are its wings, the owner sets are the ray parity of the representations, and the contact list names the
    // pair with the element the brute force gives.
    let mut per: BTreeMap<Element, u32> = BTreeMap::new();
    for (name, objects) in touching_pairs() {
        let mut w = World::new(SEED);
        w.set_mode(UpdateMode::Rebuild);
        for r in w.add_objects(objects.clone()) {
            r.unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        w.set_scene(scene_points(SceneKind::Random, 300, 0, SEED).unwrap()).unwrap();
        w.build(None).unwrap_or_else(|e| panic!("{name}: {e}"));
        check_placed(w.mesh(), &name, true);
        assert!(w.arrangement().curves.is_empty() && w.overlaps().is_empty(), "{name}: {:?}", w.overlaps());
        // A contact edge is no piece of an intersection curve: the draw packet has no crossing bit (T5.2c2).
        assert!(!w.mesh().segments.iter().any(|(&(a, b), s)| tetra::inspect::crosses(w.mesh(), a, b, s)), "{name}: a crossing segment");
        let reps: Vec<&Surface> = (0..2).map(|o| w.representation(o)).collect();
        check_owners(w.mesh(), &reps, &name);
        let surfaces: Vec<Surface> = w.prepared().iter().map(|p| p.surface.as_deref().unwrap().clone()).collect();
        let element = oracle_element(&surfaces).unwrap_or_else(|| panic!("{name}: no contact"));
        assert_eq!(w.contacts(), [Contact { objects: [0, 1], element }], "{name}");
        *per.entry(element).or_default() += 1;
    }
    println!("77 touching pairs placed through the world; contacts by element {per:?}");
    assert_eq!(per, BTreeMap::from([(Element::Vertex, 21), (Element::Edge, 21), (Element::Face, 35)]));
}

#[test]
fn a_box_slides_on_another_touching_it_exactly() {
    // T5.10c2 (docs/mimari/kesin-temas.md "9."): every step of the sliding box rebuilds the world with a new shared
    // region. L2 is clean at every step and the marked faces around every segment are its wings; every tenth step the
    // owner sets are the ray parity of the representations. The contact list (the world's and the step report's) is
    // the brute force's at every step and changes where the box leaves the top: a face from step 1 (flush with the
    // left side, then across the top and flush with the right side at step 65), an edge at step 97, nothing after.
    let scene = motion_scene(MotionKind::SlidingBox, 100);
    let mut w = World::new(scene.seed);
    w.set_mode(UpdateMode::Rebuild);
    for r in w.add_objects(scene.objects.clone()) {
        r.unwrap();
    }
    w.set_scene(scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap()).unwrap();
    w.build(None).unwrap();
    let mut changes: Vec<(usize, Option<Element>)> = Vec::new();
    let mut last: Option<Vec<Contact>> = None;
    for (k, step) in scene.steps.iter().enumerate() {
        let what = format!("sliding box step {}", k + 1);
        w.set_poses(step).unwrap_or_else(|e| panic!("{what}: {e}"));
        common::compare::same_as_oracle(&w, &what);
        check_placed(w.mesh(), &what, true);
        if k % 10 == 9 {
            let reps: Vec<&Surface> = (0..2).map(|o| w.representation(o)).collect();
            check_owners(w.mesh(), &reps, &what);
        }
        let surfaces: Vec<Surface> = w.prepared().iter().map(|p| p.surface.as_deref().unwrap().clone()).collect();
        let element = oracle_element(&surfaces);
        let contacts = w.contacts();
        assert_eq!(contacts, element.map(|element| Contact { objects: [0, 1], element }).into_iter().collect::<Vec<_>>(), "{what}");
        assert!(w.overlaps().is_empty(), "{what}");
        if last.as_ref() != Some(&contacts) {
            changes.push((k + 1, element));
            last = Some(contacts);
        }
    }
    println!("sliding box: contacts change at {changes:?}");
    assert_eq!(changes, [(1, Some(Element::Face)), (97, Some(Element::Edge)), (98, None)]);
}

/// The touching pairs turned together about their common centre (docs/mimari/kesin-temas.md "10. Yakın temas"; release,
/// `--ignored`, not part of the acceptance): rounding to Q keeps faces normal to the turning axis exact but breaks the
/// What every intersection grid fails at in the turned touching pair whose representation cannot be built (B-6;
/// T5.17c, docs/mimari/ic-ice-gecme.md "5."): the pair "(1, 2, 3) 0.4 edge to edge 1 [-1, 1, 0]". A measurement.
#[test]
#[ignore]
fn the_grids_of_the_pair_without_a_representation() {
    use common::crossing::{TURNS, turned_together};
    let (turn, axis, angle) = TURNS[2];
    let (name, objects) = touching_pairs().into_iter().find(|(name, _)| name == "edge to edge 1 [-1.0, 1.0, 0.0]").expect("the pair of B-6");
    let mut w = World::new(SEED);
    for r in w.add_objects(objects.clone()) {
        r.unwrap();
    }
    w.set_poses(&turned_together(&objects, axis, angle)).unwrap();
    println!("{turn} {name}: out of the mesh {:?}", w.unmeshed());
    let surfaces: Vec<Surface> = w.prepared().iter().map(|p| p.surface.as_deref().unwrap().clone()).collect();
    let refs: Vec<&Surface> = surfaces.iter().collect();
    println!("the whole arrangement: {:?}", intersect(&refs).map(|a| a.k).map_err(|e| e.to_string()));
    let prepared = Prepared::new(&refs).unwrap();
    println!("the path with contacts: {}", prepared.has_contact());
    for k in GRIDS {
        match prepared.draft(k) {
            Ok(d) => println!("k = {k}: the draft is built; {} improper pairs {:?}", d.improper_pairs(true).len(), d.improper_pairs(true).iter().take(4).collect::<Vec<_>>()),
            Err(why) => println!("k = {k}: no draft: {why}"),
        }
    }
    for (o, s) in surfaces.iter().enumerate() {
        println!("object {o}: {} vertices {:?}", s.vertices.len(), s.vertices);
    }
}

/// coplanarity of the others, so a contact can become a thin overlap or a thin gap. Per turn, the pairs placed with a
/// contact, with a curve (crossing), with both, apart, and refused by rule.
#[test]
#[ignore]
fn survey_turned_touching_pairs() {
    let turns: [(&str, [f64; 3], f64); 3] = [("z 0.25", [0.0, 0.0, 1.0], 0.25), ("x 0.3", [1.0, 0.0, 0.0], 0.3), ("(1, 2, 3) 0.4", [1.0, 2.0, 3.0], 0.4)];
    let mut table = Vec::new();
    for (turn, axis, angle) in turns {
        let mut outcome: BTreeMap<String, u32> = BTreeMap::new();
        for (name, objects) in touching_pairs() {
            let mut w = World::new(SEED);
            w.set_mode(UpdateMode::Rebuild);
            for r in w.add_objects(objects.clone()) {
                r.unwrap();
            }
            w.build(None).unwrap();
            // Each object turns about its own centre c_k; the translation R (c_k - c) + c - c_k turns it about c.
            let all: Vec<[f64; 3]> = objects.iter().flat_map(|o| o.positions.iter().copied()).collect();
            let c = rotation_centre(&all);
            let q = axis_angle(axis, angle);
            let r = Pose { q, t: [0.0; 3] }.rotation();
            let poses: Vec<(u32, Pose)> = (0..2u32)
                .map(|o| {
                    let ck = w.centre(o);
                    let d = [0, 1, 2].map(|i| ck[i] - c[i]);
                    let t = [0, 1, 2].map(|i| (0..3).map(|j| r[i][j] * d[j]).sum::<f64>() + c[i] - ck[i]);
                    (o, Pose { q, t })
                })
                .collect();
            let key = match w.set_poses(&poses) {
                Ok(_) => {
                    let violations = tetra::audit::audit(w.mesh(), 2);
                    assert!(tetra::audit::errors(&violations).is_empty(), "{turn} {name}");
                    match (!w.contacts().is_empty(), !w.arrangement().curves.is_empty()) {
                        (true, false) => "contact".to_string(),
                        (false, true) => "crossing".to_string(),
                        (true, true) => "contact and crossing".to_string(),
                        (false, false) => "apart".to_string(),
                    }
                }
                Err(e) => {
                    println!("  {turn} {name}: {e}");
                    format!("refused {}", e.rule)
                }
            };
            *outcome.entry(key).or_default() += 1;
        }
        println!("turned {turn}: {outcome:?}");
        table.push((turn, outcome));
    }
    let counts: Vec<(&str, Vec<(String, u32)>)> = table.into_iter().map(|(t, o)| (t, o.into_iter().collect())).collect();
    let row = |pairs: &[(&str, u32)]| pairs.iter().map(|&(k, n)| (k.to_string(), n)).collect::<Vec<_>>();
    // The refusals are finding B-6: thin structures of near contacts that exact contact does not resolve.
    let expected: Vec<(&str, Vec<(String, u32)>)> = vec![
        ("z 0.25", row(&[("apart", 6), ("contact", 58), ("contact and crossing", 13)])),
        ("x 0.3", row(&[("apart", 3), ("contact", 63), ("contact and crossing", 6), ("crossing", 4), ("refused ek-nokta-butcesi", 1)])),
        (
            "(1, 2, 3) 0.4",
            row(&[("apart", 11), ("contact", 31), ("contact and crossing", 10), ("crossing", 19), ("refused ek-nokta-butcesi", 5), ("refused kesisim-yuvarlama", 1)]),
        ),
    ];
    assert_eq!(counts, expected);
}

/// What the visibility checks of a case found: vertex pairs, camera rays counted and those that hit, and of the camera
/// view the label conflicts and the rays that disagree with the oracle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sight {
    pairs: u32,
    wrong_pairs: u32,
    rays: u32,
    hits: u32,
    conflicts: u32,
    wrong_rays: u32,
}

/// Visibility in a placed world with exact contacts against oracles of the true geometry (T5.10d,
/// docs/mimari/kesin-temas.md "8."): `pairs` vertex pairs against the convex oracle (K26 on convex objects: a sight
/// through a shared wall is cut, one along it is not unless it also runs along the other objects' walls, K34), and a
/// camera at input vertex 0 of the last object looking at
/// the first one's centre, with `rays` directions against exact ray casting on the representations (a shared triangle
/// is one hit; directions on a boundary are not counted). The pairs and rays that disagree and the view's label
/// conflicts are counted.
fn check_visibility(w: &World, vis: &mut Visibility, view: &mut PartView, pairs_n: usize, rays: usize, what: &str) -> Sight {
    let mesh = w.mesh();
    let n = w.placements().len() as u32;
    let surfaces: Vec<Surface> = (0..n).map(|o| w.representation(o).clone()).collect();
    let convex: Vec<Convex> = w.placements().iter().zip(&surfaces).map(|(p, s)| Convex::of(mesh, p, s)).collect();
    for (k, (c, s)) in convex.iter().zip(&surfaces).enumerate() {
        assert!(s.vertices.iter().all(|p| c.values(p).all(|v| v <= 0)), "{what}: object {k} is not convex");
    }
    let tested = pairs(mesh, &convex, pairs_n, 0x7e5 ^ mesh.digest());
    let wrong_pairs = tested.iter().filter(|&&(a, b)| vis.visible(mesh, a, b).unwrap().visible() != oracle(&convex, mesh.position(a), mesh.position(b))).count() as u32;
    let eye = w.vertex_by_key(VertexKey::Input { object: n - 1, vertex: 0 }).unwrap();
    let e = *mesh.position(eye);
    let target = surfaces[0].vertices.iter().fold([0.0f64; 3], |acc, p| [0, 1, 2].map(|k| acc[k] + p[k] as f64 / surfaces[0].vertices.len() as f64));
    let look = [0, 1, 2].map(|k| target[k] - e[k] as f64);
    let up = if look[0].abs() + look[1].abs() < 1e-9 * look[2].abs() { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, up, PI / 3.0, 1.5).unwrap() };
    let stats = view.view(mesh, &camera).unwrap();
    assert_eq!(stats.unresolved, 0, "{what}: {stats:?}");
    let caster = RayCaster::new(&e, &surfaces, w.placements());
    let mut rng = Rng::new(0x5eed ^ eye as u64);
    let (mut counted, mut hits, mut wrong) = (0, 0, 0);
    for d in directions(&camera.frustum, rays, &mut rng) {
        let expected = match caster.cast(&d) {
            Ray::Boundary => continue,
            Ray::Hit(f) => BTreeSet::from([f]),
            Ray::Nothing => BTreeSet::new(),
        };
        let Some(seen) = seen_in(view, &d) else { continue };
        wrong += (seen != expected) as u32;
        counted += 1;
        hits += !expected.is_empty() as u32;
    }
    Sight { pairs: tested.len() as u32, wrong_pairs, rays: counted, hits, conflicts: stats.conflicts, wrong_rays: wrong }
}

/// The visibility checks on the touching pairs and on every tenth step of the sliding box, with `pairs_n` vertex
/// pairs and `rays` camera directions each. Returns the sums and the cases whose camera view is wrong.
fn visibility_with_contacts(pairs_n: usize, rays: usize) -> (Sight, u32) {
    let (mut vis, mut view) = (Visibility::new(SEED), PartView::new(SEED));
    let (mut sum, mut wrong_views) = (Sight::default(), 0);
    let mut add = |s: Sight| {
        sum = Sight {
            pairs: sum.pairs + s.pairs,
            wrong_pairs: sum.wrong_pairs + s.wrong_pairs,
            rays: sum.rays + s.rays,
            hits: sum.hits + s.hits,
            conflicts: sum.conflicts + s.conflicts,
            wrong_rays: sum.wrong_rays + s.wrong_rays,
        };
        wrong_views += (s.wrong_pairs > 0 || s.conflicts > 0 || s.wrong_rays > 0) as u32;
    };
    for (name, objects) in touching_pairs() {
        let mut w = World::new(SEED);
        w.set_mode(UpdateMode::Rebuild);
        for r in w.add_objects(objects.clone()) {
            r.unwrap();
        }
        w.set_scene(scene_points(SceneKind::Random, 100, 0, SEED).unwrap()).unwrap();
        w.build(None).unwrap();
        add(check_visibility(&w, &mut vis, &mut view, pairs_n, rays, &name));
    }
    let scene = motion_scene(MotionKind::SlidingBox, 100);
    let mut w = World::new(scene.seed);
    w.set_mode(UpdateMode::Rebuild);
    for r in w.add_objects(scene.objects.clone()) {
        r.unwrap();
    }
    w.set_scene(scene_points(SceneKind::Random, scene.points, 0, scene.seed).unwrap()).unwrap();
    w.build(None).unwrap();
    for (k, step) in scene.steps.iter().enumerate() {
        w.set_poses(step).unwrap();
        if k % 10 == 9 {
            add(check_visibility(&w, &mut vis, &mut view, pairs_n, rays, &format!("sliding box step {}", k + 1)));
        }
    }
    println!("visibility with contacts: {sum:?}; {wrong_views} of 87 cases disagree");
    assert!(sum.rays > 0 && sum.hits > 0);
    (sum, wrong_views)
}

#[test]
fn visibility_with_contacts_against_the_oracles() {
    // T5.10d (docs/mimari/kesin-temas.md "8."): vertex pairs agree with the convex oracle and camera views with ray
    // casting, without a label conflict. A sight in the plane of a contact that runs along one object's facet, the
    // shared facet and the other's facet is cut: no region holds it (K34).
    let (sum, wrong_cases) = visibility_with_contacts(200, 500);
    assert_eq!((sum.wrong_pairs, sum.conflicts, sum.wrong_rays, wrong_cases), (0, 0, 0, 0));
}

/// The acceptance counts of T5.10d (release, `--ignored`): 10^4 vertex pairs and 10^4 camera directions per case.
#[test]
#[ignore]
fn visibility_with_contacts_at_full_counts() {
    let (sum, wrong_cases) = visibility_with_contacts(10_000, 10_000);
    assert_eq!((sum.wrong_pairs, sum.conflicts, sum.wrong_rays, wrong_cases), (0, 0, 0, 0));
}

/// The overlaps of a placed scene by pair and relation.
type Pinned = Vec<([u32; 2], Relation)>;

#[test]
fn contact_scenes_place_sharing_their_facets_edges_and_vertices() {
    // T5.10b (docs/mimari/kesin-temas.md "6.", "7.", "13."): each of the 91 scenes with contacts places with 500 scene
    // points. L2 has no error, every facet is marked and every subsegment protected, the marked faces around every
    // segment are its wings; every tet's owner set is the exact ray parity of the representations (a shared triangle
    // counts for each owner). Every surface vertex has its mesh vertex at its place, and the mesh vertex names the
    // objects whose representations hold it; every shared facet is one mesh facet with its owners and their ways.
    // Touching pairs do not overlap; the overlaps of the built scenes are pinned.
    let mut scenes: Vec<(String, Vec<Surface>)> = contact_scenes().into_iter().map(|(n, s)| (n.to_string(), s)).collect();
    scenes.push(("two curves at one point of an edge".into(), two_curves_at_one_edge_point()));
    scenes.extend(merging_scenes().into_iter().map(|(n, s)| (n.to_string(), s)));
    scenes.extend(touching_pairs().into_iter().map(|(n, o)| (format!("unshifted {n}"), prepare_unshifted(&o))));
    let (mut tets, mut facets, mut multi_wings, mut skipped) = (0, 0, 0, 0);
    let mut found = PlacementStats::default();
    let mut overlaps: Vec<(String, Vec<Overlap>)> = Vec::new();
    for (name, owned) in &scenes {
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let arr = intersect(&surfaces).unwrap();
        let (mut mesh, placements) = place_all(SEED, &arr).unwrap_or_else(|(k, e)| panic!("{name}: object {k}: {e}"));
        let mut holding: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (o, (rep, p)) in arr.representations.iter().zip(&placements).enumerate() {
            for (k, &v) in p.vertices.iter().enumerate() {
                assert_eq!(*mesh.position(v), rep.surface.vertices[k], "{name}: vertex {k} of object {o}");
                holding.entry(v).or_default().push(o as u32);
            }
            let s = &p.stats;
            assert_eq!(s.facets, s.facets_natural + s.facets_by_flips + s.facets_split + s.shared_facets, "{name}: every facet of object {o} has an outcome");
            found.shared_points += p.stats.shared_points;
            found.shared_segments += p.stats.shared_segments;
            found.shared_facets += p.stats.shared_facets;
        }
        for (v, objects) in holding {
            assert_eq!(mesh.vertex_objects(v), objects, "{name}: the objects of vertex {v}");
        }
        for sf in &arr.shared_facets {
            let ids: BTreeSet<u32> = sf.owners.iter().map(|&(o, f, _)| placements[o as usize].facets[f as usize]).collect();
            let [id] = ids.into_iter().collect::<Vec<_>>()[..] else { panic!("{name}: a shared facet is one mesh facet") };
            let owners: Vec<(u32, bool)> = sf.owners.iter().map(|&(o, _, same)| (o, same)).collect();
            assert_eq!(mesh.facets[id as usize].owners, owners, "{name}: facet {id}");
        }
        assert_eq!(mesh.facets.iter().filter(|f| f.owners.len() > 1).count(), arr.shared_facets.len(), "{name}");
        facets += arr.shared_facets.len();
        skipped += add_scene_points(&mut mesh, 500, SEED);
        multi_wings += check_placed(&mesh, name, true);
        let reps: Vec<&Surface> = arr.representations.iter().map(|r| &*r.surface).collect();
        tets += check_owners(&mesh, &reps, name);
        let found_overlaps = find_overlaps(&arr, &placements);
        if name.starts_with("unshifted") {
            assert_eq!(found_overlaps, [], "{name}: touching boxes do not overlap");
        } else if !found_overlaps.is_empty() {
            overlaps.push((name.clone(), found_overlaps));
        }
    }
    println!(
        "{} scenes placed with 500 scene points ({skipped} skipped); {facets} shared facets, {} found by a later owner; {} shared points and {} shared segments found; {multi_wings} segments with more than two wings; {tets} tets' owners agree",
        scenes.len(),
        found.shared_facets,
        found.shared_points,
        found.shared_segments
    );
    for (name, list) in &overlaps {
        println!("  {name}: {list:?}");
    }
    let pinned: Vec<(&str, Pinned)> = overlaps.iter().map(|(n, l)| (n.as_str(), l.iter().map(|o| (o.objects, o.relation)).collect())).collect();
    use Relation::{Containing, Crossing};
    let all_pairs = |n: u32| (0..n).flat_map(|a| (a + 1..n).map(move |b| ([a, b], Crossing))).collect::<Vec<_>>();
    let expected: Vec<(&str, Pinned)> = vec![
        // The inner box sits on the outer one's floor: a contact facing one way is containment.
        ("a box flush inside another", vec![([0, 1], Containing)]),
        ("a box through a wall, flush with the top", vec![([0, 1], Crossing)]),
        ("a pyramid whose base crosses a face along its diagonal", vec![([0, 1], Crossing)]),
        ("two curves at one point of an edge", all_pairs(3)),
        // The two flush boxes touch side to side and do not overlap.
        ("a tet across the seam of two flush boxes", vec![([0, 1], Crossing), ([1, 2], Crossing)]),
        ("a triple point on an edge", all_pairs(4)),
    ];
    assert_eq!(pinned, expected);
}
