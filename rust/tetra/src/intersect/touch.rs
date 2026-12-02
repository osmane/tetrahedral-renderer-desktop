//! Edge-surface incidence (T5.10a1; docs/mimari/kesin-temas.md "4. Kesişim katmanı"): where each edge of an object
//! meets the surface of another object. For an edge e and an object B it is e ∩ S_B: the maximal pieces of e that lie
//! on B's surface and the isolated points where e meets it, in order along e from its lower vertex. Every end and point
//! is named by what meets there (`PointKind`): a vertex (coincident vertices of several objects are one point, named
//! by the lowest object and vertex), e meeting an edge of B, or e piercing the open inside of a triangle of B.
//!
//! Facets, not glb triangles, are the unit (K8): the pieces of e on B's coplanar triangles join across B's inner edges,
//! and when e is an inner edge of its own facet, its meetings with a triangle of B in that facet's plane and with an
//! edge of B in that plane are dropped. An inner edge is no constraint in its own plane; those meetings would be
//! points of neither object.
//!
//! Decisions are exact: orient3d and in-plane orientations of grid points, and the order of LPIs along e. Inside a
//! triangle's plane, the line of one of its edges enters an LPI as a wall: the plane through that edge parallel to the
//! dominant axis of the triangle's normal, which meets the triangle's plane in exactly that line.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::bvh::Aabb;
use super::{PointKind, Scene, TriKey};
use crate::error::MeshError;
use crate::grid::Point;
use crate::predicates::{Lpi, Plane, PlaneFrame, orient2d_in_plane, orient3d};

/// An edge of an object: the object and its surface vertices ascending.
pub type EdgeKey = (u32, [u32; 2]);

/// Where an edge meets another object's surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgeOnSurface {
    pub edge: EdgeKey,
    pub other: u32,
    /// The maximal pieces of the edge on the other surface, each by its two ends, in order from the edge's lower vertex.
    pub pieces: Vec<[PointKind; 2]>,
    /// The points where the edge meets the other surface outside the pieces, in order.
    pub points: Vec<PointKind>,
}

/// A position on an edge (p, q): p, a point strictly between p and q, or q.
#[derive(Clone, Copy, Debug)]
pub(super) enum Loc {
    Start,
    Inner(Lpi),
    End,
}

pub(super) fn cmp_loc(a: &Loc, b: &Loc) -> Ordering {
    match (a, b) {
        (Loc::Start, Loc::Start) | (Loc::End, Loc::End) => Ordering::Equal,
        (Loc::Start, _) | (_, Loc::End) => Ordering::Less,
        (_, Loc::Start) | (Loc::End, _) => Ordering::Greater,
        (Loc::Inner(x), Loc::Inner(y)) => x.cmp_along(y),
    }
}

/// A named position on the edge.
pub(super) type At = (Loc, PointKind);

/// What one triangle of the other object gives the edge.
#[derive(Clone, Copy, Debug)]
pub(super) enum Meet {
    Point(At),
    Piece([At; 2]),
}

/// The lowest (object, vertex) at each vertex position of the scene.
fn coincident(scene: &Scene) -> BTreeMap<Point, (u32, u32)> {
    let mut at = BTreeMap::new();
    for (o, s) in scene.surfaces.iter().enumerate() {
        for (v, p) in s.vertices.iter().enumerate() {
            at.entry(*p).or_insert((o as u32, v as u32));
        }
    }
    at
}

pub fn incidence(scene: &Scene) -> Result<Vec<EdgeOnSurface>, MeshError> {
    raw(scene)
        .iter()
        .map(|r| {
            let j = join(scene, r.edge, &r.meets)?;
            Ok(EdgeOnSurface {
                edge: r.edge,
                other: r.other,
                pieces: j.pieces.into_iter().map(|[a, b]| [a.1, b.1]).collect(),
                points: j.points.into_iter().map(|at| at.1).collect(),
            })
        })
        .collect()
}

/// The meetings of one edge with the triangles of one other object, before they are joined: each triangle (its
/// index in the other surface) with what it gives the edge, in the order of the triangles.
pub(super) struct RawMeets {
    pub edge: EdgeKey,
    pub other: u32,
    pub meets: Vec<(u32, Meet)>,
}

/// Every edge's meetings with the triangles of every other object (none empty), ascending by edge and object.
pub(super) fn raw(scene: &Scene) -> Vec<RawMeets> {
    let canon = coincident(scene);
    let n = scene.surfaces.len();
    let mut out = Vec::new();
    let mut found = Vec::new();
    for a in 0..n {
        let sa = scene.surfaces[a];
        for (t, tri) in sa.triangles.iter().enumerate() {
            for k in 0..3 {
                // The edge opposite corner k, once: from the lower of its two triangles.
                let u = sa.neighbors[t][k] as usize;
                if u < t {
                    continue;
                }
                let (x, y) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
                let edge: EdgeKey = (a as u32, [x.min(y), x.max(y)]);
                let (p, q) = (sa.vertices[edge.1[0] as usize], sa.vertices[edge.1[1] as usize]);
                // An inner edge of a facet: the corner of its triangle off the edge tells the facet's plane.
                let inner = (sa.facet_of[t] == sa.facet_of[u]).then_some(sa.vertices[tri[k] as usize]);
                let ebox = Aabb::of(&[p, q]);
                // An object whose box meets the edge's meets the edge's object's.
                for &b in &scene.neighbours[a] {
                    let b = b as usize;
                    if !scene.boxes[b].meets(&ebox) {
                        continue;
                    }
                    found.clear();
                    scene.trees[b].query(&ebox, &mut found);
                    found.sort_unstable();
                    let edge_ends = Ends { edge, p, q, inner, canon: &canon };
                    let meets: Vec<(u32, Meet)> = found.iter().filter_map(|&w| Some((w, edge_ends.meet(scene, (b as u32, w))?))).collect();
                    if !meets.is_empty() {
                        out.push(RawMeets { edge, other: b as u32, meets });
                    }
                }
            }
        }
    }
    out.sort_by_key(|x| (x.edge, x.other));
    out
}

/// An edge with its end points and what it needs to name the points it meets.
struct Ends<'a> {
    edge: EdgeKey,
    p: Point,
    q: Point,
    /// For an inner edge of a facet: a point of that facet's plane off the edge.
    inner: Option<Point>,
    canon: &'a BTreeMap<Point, (u32, u32)>,
}

impl Ends<'_> {
    fn vertex(&self, at: &Point) -> PointKind {
        let (object, vertex) = self.canon[at];
        PointKind::Vertex { object, vertex }
    }

    /// The edge meets the closed triangle u of another object: in a point, in a piece, or not at all.
    fn meet(&self, scene: &Scene, u: TriKey) -> Option<Meet> {
        let s = scene.surfaces[u.0 as usize];
        let corners = s.triangles[u.1 as usize];
        let up = corners.map(|v| s.vertices[v as usize]);
        let plane = scene.plane(u);
        let (p, q) = (&self.p, &self.q);
        let u_edge = |j: usize| {
            let (x, y) = (corners[j], corners[(j + 1) % 3]);
            (u.0, [x.min(y), x.max(y)])
        };
        // The corner of u shared by its edges j and i (j != i).
        let common = |j: usize, i: usize| {
            let (lo, hi) = (j.min(i), j.max(i));
            if (lo, hi) == (0, 2) { 0 } else { hi }
        };
        match (plane.side(p), plane.side(q)) {
            (1, 1) | (-1, -1) => None,
            (0, 0) => {
                if let Some(r) = &self.inner
                    && orient3d(&up[0], &up[1], &up[2], r) == 0
                {
                    // An inner edge of a facet in that facet's plane: no constraint there.
                    return None;
                }
                self.clip(&up, &plane.normal, &u_edge, &common)
            }
            (0, _) => in_closed(&up, &plane.normal, p).then(|| Meet::Point((Loc::Start, self.vertex(p)))),
            (_, 0) => in_closed(&up, &plane.normal, q).then(|| Meet::Point((Loc::End, self.vertex(q)))),
            _ => {
                let o = [0, 1, 2].map(|j| orient3d(p, q, &up[j], &up[(j + 1) % 3]));
                if o.iter().any(|&x| x > 0) && o.iter().any(|&x| x < 0) {
                    return None;
                }
                let at = Loc::Inner(Lpi::new(p, q, plane).expect("the edge crosses the plane"));
                let zeros: Vec<usize> = (0..3).filter(|&j| o[j] == 0).collect();
                if let (Some(r), [j]) = (&self.inner, &zeros[..])
                    && [up[*j], up[(*j + 1) % 3]].iter().all(|f| orient3d(p, q, r, f) == 0)
                {
                    // An inner edge of a facet meets an edge that lies in the facet's plane: no point of either.
                    return None;
                }
                let kind = match zeros[..] {
                    [] => PointKind::EdgeTriangle { edge_object: self.edge.0, edge: self.edge.1, tri_object: u.0, triangle: u.1 },
                    [j] => edge_edge(self.edge, u_edge(j)),
                    [j, i] => self.vertex(&up[common(j, i)]),
                    _ => unreachable!("an edge through the plane meets the triangle in one point"),
                };
                Some(Meet::Point((at, kind)))
            }
        }
    }

    /// The edge lies in the plane of u: its part in the closed triangle, clipped by the three edge lines of u.
    fn clip(&self, up: &[Point; 3], normal: &[i128; 3], u_edge: &dyn Fn(usize) -> EdgeKey, common: &dyn Fn(usize, usize) -> usize) -> Option<Meet> {
        let frame = PlaneFrame::from_normal(*normal).expect("non-degenerate triangle");
        let turn = orient2d_in_plane(&frame, &up[0], &up[1], &up[2]);
        let axis = (0..3).max_by_key(|&i| normal[i].unsigned_abs()).unwrap();
        let (p, q) = (&self.p, &self.q);
        // The lower and upper ends so far and the edge lines of u that bound them there.
        let (mut lo, mut lo_lines): (Loc, Vec<usize>) = (Loc::Start, Vec::new());
        let (mut hi, mut hi_lines): (Loc, Vec<usize>) = (Loc::End, Vec::new());
        let raise = |lo: &mut Loc, lines: &mut Vec<usize>, at: Loc, line: Option<usize>| match cmp_loc(&at, lo) {
            Ordering::Greater => {
                *lo = at;
                *lines = line.into_iter().collect();
            }
            Ordering::Equal => lines.extend(line),
            Ordering::Less => {}
        };
        let lower = |hi: &mut Loc, lines: &mut Vec<usize>, at: Loc, line: Option<usize>| match cmp_loc(&at, hi) {
            Ordering::Less => {
                *hi = at;
                *lines = line.into_iter().collect();
            }
            Ordering::Equal => lines.extend(line),
            Ordering::Greater => {}
        };
        // The edge lines of u that hold the whole edge: they pass through every point of it.
        let mut collinear = Vec::new();
        for j in 0..3 {
            let (f0, f1) = (&up[j], &up[(j + 1) % 3]);
            // Positive on u's side of the line.
            let (a, b) = (orient2d_in_plane(&frame, f0, f1, p) * turn, orient2d_in_plane(&frame, f0, f1, q) * turn);
            match (a, b) {
                (-1, -1) => return None,
                (0, 0) => collinear.push(j),
                (-1, 0) => raise(&mut lo, &mut lo_lines, Loc::End, None),
                (0, -1) => lower(&mut hi, &mut hi_lines, Loc::Start, None),
                (-1, 1) | (1, -1) => {
                    let at = Loc::Inner(Lpi::new(p, q, &wall(f0, f1, axis)).expect("the edge crosses the line"));
                    if a < 0 {
                        raise(&mut lo, &mut lo_lines, at, Some(j));
                    } else {
                        lower(&mut hi, &mut hi_lines, at, Some(j));
                    }
                }
                _ => {}
            }
        }
        let name = |at: &Loc, lines: &[usize]| match at {
            Loc::Start => self.vertex(p),
            Loc::End => self.vertex(q),
            Loc::Inner(_) => {
                let mut all: Vec<usize> = lines.to_vec();
                all.extend(collinear.iter().filter(|j| !lines.contains(j)));
                match all[..] {
                    [j] => edge_edge(self.edge, u_edge(j)),
                    [j, i] => self.vertex(&up[common(j, i)]),
                    _ => unreachable!("a point on the edge lies on one or two edge lines of the triangle"),
                }
            }
        };
        match cmp_loc(&lo, &hi) {
            Ordering::Greater => None,
            Ordering::Equal => {
                let mut lines = lo_lines;
                lines.extend(hi_lines.iter().filter(|j| !lines.contains(j)).copied().collect::<Vec<_>>());
                Some(Meet::Point((lo, name(&lo, &lines))))
            }
            Ordering::Less => Some(Meet::Piece([(lo, name(&lo, &lo_lines)), (hi, name(&hi, &hi_lines))])),
        }
    }
}

/// Two edges of different objects meeting at one point: the lower object first.
fn edge_edge(e: EdgeKey, f: EdgeKey) -> PointKind {
    PointKind::EdgeEdge { edges: if e.0 < f.0 { [e, f] } else { [f, e] } }
}

/// The plane through f0 and f1 parallel to the coordinate axis `axis`.
pub(super) fn wall(f0: &Point, f1: &Point, axis: usize) -> Plane {
    let d = [0, 1, 2].map(|k| (f1[k] - f0[k]) as i128);
    let normal = match axis {
        0 => [0, d[2], -d[1]],
        1 => [-d[2], 0, d[0]],
        _ => [d[1], -d[0], 0],
    };
    Plane { normal, point: *f0 }
}

/// Grid point x of the triangle's plane lies in the closed triangle.
fn in_closed(tri: &[Point; 3], normal: &[i128; 3], x: &Point) -> bool {
    let frame = PlaneFrame::from_normal(*normal).expect("non-degenerate triangle");
    let turn = orient2d_in_plane(&frame, &tri[0], &tri[1], &tri[2]);
    (0..3).all(|k| orient2d_in_plane(&frame, &tri[k], &tri[(k + 1) % 3], x) * turn >= 0)
}

fn same(scene: &Scene, edge: EdgeKey, a: &PointKind, b: &PointKind) -> Result<(), MeshError> {
    if a == b {
        return Ok(());
    }
    Err(MeshError::new(
        "kesisim-tutarsiz",
        format!("{} names one point as {} and as {}", scene.name_edge(edge), scene.name_point(a), scene.name_point(b)),
    ))
}

/// The meetings of one edge with one object, joined.
pub(super) struct Joined {
    /// The maximal pieces in order along the edge.
    pub pieces: Vec<[At; 2]>,
    /// The points outside the pieces, in order.
    pub points: Vec<At>,
    /// The other object's vertices strictly inside the pieces, in order (T5.10a2): the edge runs on through them, but
    /// they are points of the arrangement.
    pub inner: Vec<At>,
}

/// The meetings of one edge with the triangles of one object as maximal pieces, the points outside them and the
/// vertices inside them.
pub(super) fn join(scene: &Scene, edge: EdgeKey, meets: &[(u32, Meet)]) -> Result<Joined, MeshError> {
    let (mut pieces, mut points): (Vec<[At; 2]>, Vec<At>) = (Vec::new(), Vec::new());
    for (_, m) in meets {
        match m {
            Meet::Point(at) => points.push(*at),
            Meet::Piece(ends) => pieces.push(*ends),
        }
    }
    // Every end and point that is a vertex: those strictly inside the joined pieces are kept apart.
    let vertices: Vec<At> =
        pieces.iter().flatten().chain(&points).filter(|at| matches!(at.1, PointKind::Vertex { .. })).copied().collect();
    pieces.sort_by(|x, y| cmp_loc(&x[0].0, &y[0].0));
    let mut merged: Vec<[At; 2]> = Vec::new();
    for piece in pieces {
        if let Some(last) = merged.last_mut() {
            let start = cmp_loc(&piece[0].0, &last[1].0);
            if start != Ordering::Greater {
                if start == Ordering::Equal {
                    same(scene, edge, &piece[0].1, &last[1].1)?;
                }
                match cmp_loc(&piece[1].0, &last[1].0) {
                    Ordering::Greater => last[1] = piece[1],
                    Ordering::Equal => same(scene, edge, &piece[1].1, &last[1].1)?,
                    Ordering::Less => {}
                }
                continue;
            }
        }
        merged.push(piece);
    }
    points.sort_by(|x, y| cmp_loc(&x.0, &y.0));
    let mut kept: Vec<At> = Vec::new();
    'points: for point in points {
        for piece in &merged {
            let (from, to) = (cmp_loc(&point.0, &piece[0].0), cmp_loc(&point.0, &piece[1].0));
            if from == Ordering::Equal {
                same(scene, edge, &point.1, &piece[0].1)?;
            }
            if to == Ordering::Equal {
                same(scene, edge, &point.1, &piece[1].1)?;
            }
            if from != Ordering::Less && to != Ordering::Greater {
                continue 'points;
            }
        }
        if let Some(last) = kept.last()
            && cmp_loc(&last.0, &point.0) == Ordering::Equal
        {
            same(scene, edge, &last.1, &point.1)?;
            continue;
        }
        kept.push(point);
    }
    let mut inner: Vec<At> = vertices
        .into_iter()
        .filter(|v| merged.iter().any(|pc| cmp_loc(&v.0, &pc[0].0) == Ordering::Greater && cmp_loc(&v.0, &pc[1].0) == Ordering::Less))
        .collect();
    inner.sort_by(|x, y| cmp_loc(&x.0, &y.0));
    let mut unique: Vec<At> = Vec::new();
    for v in inner {
        if let Some(last) = unique.last()
            && cmp_loc(&last.0, &v.0) == Ordering::Equal
        {
            same(scene, edge, &last.1, &v.1)?;
            continue;
        }
        unique.push(v);
    }
    Ok(Joined { pieces: merged, points: kept, inner: unique })
}
