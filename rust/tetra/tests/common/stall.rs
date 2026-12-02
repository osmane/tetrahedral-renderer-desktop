//! The measurement of B-5 (T5.6): where a refused placement stalls and why. A refusal's stall (`recover::Stall`) is
//! read on the mesh the refusal left: the kind of the edge whose budget ran out, the facets around it, the needle
//! ratio of the bent triangles at the stall against the best triangulation of their sub-polygons, the obstacle and its
//! distances to the facet plane, the vertex nearest the stalled segment; from these the class of the refusal
//! (`Diagnosis::class`). Distances and ratios are f64 reports; no decision of the core depends on them. Also the
//! Steiner points on needles of placed scenes. A failed placement of a local change is read the same way
//! (`world::LocalRefusal`, T6.16a): nothing here takes the facets of an object to be consecutive in the mesh, as the
//! rebuild registers them, or the mesh to be free of unused records. A vertex below the grid (T5.17) is read at the
//! corner of its grid cell (`Mesh::near`): the measures are f64 reports, a unit of the grid does not show in them.

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};

use tetra::grid::{Point, Q};
use tetra::intersect::{Arrangement, PointKind};
use tetra::mesh::{Mesh, Neighbor, VertexId, VertexKind};
use tetra::predicates::{PlaneFrame, insphere, orient3d, orient3d_det, triangle_normal};
use tetra::recover::{Placement, Refusal, StallStep};
use tetra::surface::Surface;
use tetra::walk::{Endpoint, Visit, WalkEvent, edge_ring, find_edge, walk_segment};

/// A vertex within Q of the stall (the shift's scale: every component of a shift is below Q) makes a thin structure.
pub const THIN: f64 = Q as f64;
/// Facets meeting at less than this angle (degrees, but not 0) form a shallow kink.
pub const SHALLOW: f64 = 0.01;
/// A bent triangle with a ratio below this is a needle; it is avoidable if its sub-polygon's best triangulation reaches
/// `AVOIDABLE` times its ratio.
pub const NEEDLE: f64 = 1e-6;
pub const AVOIDABLE: f64 = 100.0;

fn fp(p: &Point) -> [f64; 3] {
    p.map(|c| c as f64)
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

/// Distance of x to the closed segment ab.
fn segment_distance(a: [f64; 3], b: [f64; 3], x: [f64; 3]) -> f64 {
    let d = sub(b, a);
    let t = (dot(sub(x, a), d) / dot(d, d)).clamp(0.0, 1.0);
    norm(sub(x, [a[0] + t * d[0], a[1] + t * d[1], a[2] + t * d[2]]))
}

/// Height over the longest edge: twice the area over the longest edge squared (sqrt 3 / 2 for an equilateral
/// triangle, 0 for a flat one). The cross product and the squared lengths are exact integers, so the result does not
/// depend on the order of the corners beyond the last bits.
pub fn ratio(p: &Point, q: &Point, r: &Point) -> f64 {
    let n = triangle_normal(p, q, r).map(|x| x as f64);
    let length2 = |a: &Point, b: &Point| (0..3).map(|k| ((a[k] - b[k]) as i128).pow(2)).sum::<i128>();
    let longest = length2(p, q).max(length2(q, r)).max(length2(r, p)) as f64;
    norm(n) / longest
}

/// Angle between two normals in degrees: 0 for facets facing one way in parallel planes.
fn kink(n: [i128; 3], m: [i128; 3]) -> f64 {
    let (a, b) = (n.map(|x| x as f64), m.map(|x| x as f64));
    norm(cross(a, b)).atan2(dot(a, b)).to_degrees()
}

/// Signed distance of p to the plane normal . x = offset.
fn plane_distance(normal: [i128; 3], offset: i128, p: &Point) -> f64 {
    let v: i128 = (0..3).map(|k| normal[k] * p[k] as i128).sum::<i128>() - offset;
    v as f64 / norm(normal.map(|x| x as f64))
}

/// A sub-polygon of a cut triangle (docs/mimari/ic-ice-gecme.md "4. Bükülen üçgenler"): its outer boundary on the
/// representation's vertices (counterclockwise seen from outside) and its bent triangles; `holed` if the boundary is
/// not one simple cycle (it holds an island).
#[derive(Clone, Debug)]
pub struct SubPolygon {
    pub tri: u32,
    pub boundary: Vec<u32>,
    pub triangles: Vec<u32>,
    pub holed: bool,
}

/// The curve pieces of object k as pairs of its representation's vertices (ascending).
pub fn curve_pieces(arr: &Arrangement, k: usize) -> BTreeSet<(u32, u32)> {
    let rep = &arr.representations[k];
    let vertex: BTreeMap<u32, u32> = rep.point_of.iter().enumerate().filter(|(_, p)| **p != u32::MAX).map(|(v, &p)| (p, v as u32)).collect();
    let mut out = BTreeSet::new();
    for c in arr.curves.iter().filter(|c| c.objects.contains(&(k as u32))) {
        let n = c.points.len();
        for i in 0..n - !c.closed as usize {
            let (u, w) = (vertex[&c.points[i]], vertex[&c.points[(i + 1) % n]]);
            out.insert((u.min(w), u.max(w)));
        }
    }
    out
}

fn root(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        parent[x as usize] = parent[parent[x as usize] as usize];
        x = parent[x as usize];
    }
    x
}

/// The sub-polygons of object k's cut triangles: its bent triangles joined across edges that are not curve pieces.
pub fn sub_polygons(arr: &Arrangement, k: usize) -> Vec<SubPolygon> {
    let rep = &arr.representations[k];
    let curve = curve_pieces(arr, k);
    let mut out = Vec::new();
    for &tri in &rep.cut {
        let tris: Vec<u32> = (0..rep.from.len() as u32).filter(|&t| rep.from[t as usize] == tri).collect();
        let mut parent: Vec<u32> = (0..tris.len() as u32).collect();
        let mut by_edge: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for (i, &t) in tris.iter().enumerate() {
            let v = rep.surface.triangles[t as usize];
            for j in 0..3 {
                let key = (v[j].min(v[(j + 1) % 3]), v[j].max(v[(j + 1) % 3]));
                if curve.contains(&key) {
                    continue;
                }
                match by_edge.get(&key) {
                    Some(&other) => {
                        let (x, y) = (root(&mut parent, i as u32), root(&mut parent, other));
                        parent[x.max(y) as usize] = x.min(y);
                    }
                    None => {
                        by_edge.insert(key, i as u32);
                    }
                }
            }
        }
        let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (i, &t) in tris.iter().enumerate() {
            groups.entry(root(&mut parent, i as u32)).or_default().push(t);
        }
        for group in groups.into_values() {
            let directed: BTreeSet<(u32, u32)> = group
                .iter()
                .flat_map(|&t| {
                    let v = rep.surface.triangles[t as usize];
                    (0..3).map(move |j| (v[j], v[(j + 1) % 3]))
                })
                .collect();
            let mut next: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
            for &(a, b) in &directed {
                if !directed.contains(&(b, a)) {
                    next.entry(a).or_default().push(b);
                }
            }
            let edges: usize = next.values().map(Vec::len).sum();
            let start = *next.keys().next().unwrap();
            let mut boundary = vec![start];
            let mut at = next[&start][0];
            while at != start && boundary.len() <= edges {
                boundary.push(at);
                at = next[&at][0];
            }
            let holed = next.values().any(|v| v.len() > 1) || boundary.len() != edges;
            out.push(SubPolygon { tri, boundary, triangles: group, holed });
        }
    }
    out
}

fn orient2(o: [i64; 2], a: [i64; 2], b: [i64; 2]) -> i32 {
    ((a[0] - o[0]) as i128 * (b[1] - o[1]) as i128 - (a[1] - o[1]) as i128 * (b[0] - o[0]) as i128).signum() as i32
}

fn within(a: [i64; 2], b: [i64; 2], x: [i64; 2]) -> bool {
    (0..2).all(|k| a[k].min(b[k]) <= x[k] && x[k] <= a[k].max(b[k]))
}

/// Closed segments ab and cd meet at a point other than a shared end.
fn crossing2(a: [i64; 2], b: [i64; 2], c: [i64; 2], d: [i64; 2]) -> bool {
    if a == c || a == d || b == c || b == d {
        return false;
    }
    let (o1, o2, o3, o4) = (orient2(a, b, c), orient2(a, b, d), orient2(c, d, a), orient2(c, d, b));
    if o1 * o2 > 0 || o3 * o4 > 0 {
        return false;
    }
    if o1 == 0 && o2 == 0 {
        return within(a, b, c) || within(a, b, d) || within(c, d, a) || within(c, d, b);
    }
    true
}

/// The triangulation of a simple polygon (counterclockwise in `frame`'s projection) whose smallest ratio is largest,
/// by dynamic programming over its diagonals (exact validity in the projection, ratios on the 3D points): the ratio and
/// the triangles. None if the polygon has no valid triangulation (it is not simple in the projection).
pub fn best_triangulation(polygon: &[u32], positions: &[Point], frame: &PlaneFrame) -> Option<(f64, Vec<[u32; 3]>)> {
    let n = polygon.len();
    let p2: Vec<[i64; 2]> = polygon.iter().map(|&v| frame.project(&positions[v as usize])).collect();
    let p3: Vec<Point> = polygon.iter().map(|&v| positions[v as usize]).collect();
    let valid = |i: usize, j: usize| -> bool {
        if (i + 1) % n == j || (j + 1) % n == i {
            return true;
        }
        if p2[i] == p2[j] {
            return false;
        }
        // The diagonal leaves into the polygon's angle at both ends.
        let inside = |v: usize, w: usize| {
            let (prev, next) = (p2[(v + n - 1) % n], p2[(v + 1) % n]);
            let (a, b) = (orient2(p2[v], next, p2[w]), orient2(p2[v], p2[w], prev));
            if orient2(p2[v], next, prev) > 0 { a > 0 && b > 0 } else { a > 0 || b > 0 }
        };
        inside(i, j)
            && inside(j, i)
            && (0..n).all(|e| {
                let f = (e + 1) % n;
                e == i || e == j || f == i || f == j || !crossing2(p2[i], p2[j], p2[e], p2[f])
            })
            && (0..n).all(|v| v == i || v == j || orient2(p2[i], p2[j], p2[v]) != 0 || !within(p2[i], p2[j], p2[v]))
    };
    // best[i][j] for the chain i..j closed by (i, j), and the apex chosen.
    let mut best = vec![vec![f64::NAN; n]; n];
    let mut apex = vec![vec![usize::MAX; n]; n];
    for len in 1..n {
        for i in 0..n - len {
            let j = i + len;
            if len == 1 {
                best[i][j] = f64::INFINITY;
                continue;
            }
            if !valid(i, j) {
                continue;
            }
            for m in i + 1..j {
                let (l, r) = (best[i][m], best[m][j]);
                if l.is_nan() || r.is_nan() || orient2(p2[i], p2[m], p2[j]) <= 0 {
                    continue;
                }
                let v = l.min(r).min(ratio(&p3[i], &p3[m], &p3[j]));
                if best[i][j].is_nan() || v > best[i][j] {
                    best[i][j] = v;
                    apex[i][j] = m;
                }
            }
        }
    }
    if best[0][n - 1].is_nan() {
        return None;
    }
    let mut triangles = Vec::with_capacity(n - 2);
    let mut stack = vec![(0, n - 1)];
    while let Some((i, j)) = stack.pop() {
        if j == i + 1 {
            continue;
        }
        let m = apex[i][j];
        triangles.push([polygon[i], polygon[m], polygon[j]]);
        stack.push((i, m));
        stack.push((m, j));
    }
    Some((best[0][n - 1], triangles))
}

/// The plane frame of triangle `tri` of a surface.
pub fn frame_of(surface: &Surface, tri: u32) -> PlaneFrame {
    let [a, b, c] = surface.triangles[tri as usize].map(|v| surface.vertices[v as usize]);
    PlaneFrame::from_normal(triangle_normal(&a, &b, &c)).unwrap()
}

/// The worst ratio of a sub-polygon's bent triangles and the best its triangulations reach (None if holed).
/// `surfaces` are those the arrangement was built from.
pub fn needle<S: Borrow<Surface>>(arr: &Arrangement, surfaces: &[S], k: usize, sp: &SubPolygon) -> (f64, Option<f64>) {
    let rep = &arr.representations[k];
    let pos = &rep.surface.vertices;
    let worst = sp
        .triangles
        .iter()
        .map(|&t| {
            let v = rep.surface.triangles[t as usize];
            ratio(&pos[v[0] as usize], &pos[v[1] as usize], &pos[v[2] as usize])
        })
        .fold(f64::INFINITY, f64::min);
    let best = if sp.holed { None } else { best_triangulation(&sp.boundary, pos, &frame_of(surfaces[k].borrow(), sp.tri)).map(|(b, _)| b) };
    (worst, best)
}

/// The kind of a segment of the representation (docs/mimari/ic-ice-gecme.md "4. Temsil").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeKind {
    /// An edge of the object between two of its own vertices.
    ObjectEdge,
    /// A piece of a cut triangle's edge that ends at an intersection point.
    EdgePiece,
    /// A piece of an intersection curve.
    CurvePiece,
    /// An edge inside a cut triangle that the triangulation of a sub-polygon adds.
    Chord,
    /// An inner edge of a facet's in-plane triangulation (not a segment).
    FacetInner,
}

/// The kind of the segment (u, w) of object k's representation (its vertices).
pub fn edge_kind(arr: &Arrangement, k: usize, u: u32, w: u32) -> EdgeKind {
    let rep = &arr.representations[k];
    let (pu, pw) = (rep.point_of[u as usize], rep.point_of[w as usize]);
    if pu == u32::MAX && pw == u32::MAX {
        return EdgeKind::ObjectEdge;
    }
    if curve_pieces(arr, k).contains(&(u.min(w), u.max(w))) {
        return EdgeKind::CurvePiece;
    }
    // The object's own edge an intersection point lies on.
    let own_edge = |p: u32| match arr.points[p as usize].kind {
        PointKind::EdgeTriangle { edge_object, edge, .. } if edge_object == k as u32 => Some(edge),
        _ => None,
    };
    let source = |v: u32| rep.surface.source[v as usize];
    let along = match (pu == u32::MAX, pw == u32::MAX) {
        (true, false) => own_edge(pw).is_some_and(|e| e.contains(&source(u))),
        (false, true) => own_edge(pu).is_some_and(|e| e.contains(&source(w))),
        _ => own_edge(pu).is_some() && own_edge(pu) == own_edge(pw),
    };
    if along { EdgeKind::EdgePiece } else { EdgeKind::Chord }
}

/// The class of a refusal (docs/bulgular/B-5.md "Neden"), the first rule that holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// R3 on a segment between two exactly coplanar facets of the object: a constraint K8 would not make.
    CoplanarChord,
    /// The nearest element is within `THIN` and not in a shallow kink: a thin gap or overlap of the object shift.
    ThinShift,
    /// The nearest element lies on a facet at less than `SHALLOW` degrees to the stalled one (but not coplanar).
    ShallowKink,
    /// A bent triangle at the stall is a needle that the best triangulation of its sub-polygon avoids.
    AvoidableNeedle,
    /// F2: the obstacle passes within `THIN` of the facet's boundary (its piercing point is that close to it).
    Graze,
    /// A marked face hides a tet around the obstacle from the piercing point: the cavity cannot take it.
    Blocked,
    /// R3: every vertex the stalled segment crosses lies outside its diametral ball (farther from it than half its
    /// length), so the segment would be a Delaunay edge; the bounded flips and the splits of the constrained mesh do not
    /// make it one.
    Recovery,
    /// R3: the nearest crossed vertex lies inside the stalled segment's diametral ball but farther than `THIN`: a few
    /// more splits would part them, but the segment's budget (k levels at an intersection point) ends first.
    Budget,
    Other,
}

/// What the stall shows.
#[derive(Clone, Debug)]
pub struct Diagnosis {
    pub object: usize,
    pub step: StallStep,
    pub kind: EdgeKind,
    /// Split depth of the stalled (sub)segment (0 for an inner edge) and its length.
    pub depth: u32,
    pub length: f64,
    /// The stalled segment's two facets are exactly coplanar.
    pub coplanar: bool,
    /// The element nearest the stall: R3, the nearest vertex of the faces and edges the stalled segment crosses
    /// (distance to the segment); F2, the obstacle's end nearer the facet plane (distance to the plane). The smallest
    /// angle (degrees) between the stalled facets and the other facets that hold it.
    pub near: Option<(f64, Option<f64>)>,
    /// F2: the obstacle's distances to the plane, sqrt(hd he), the facet vertex nearest the piercing point X and X's
    /// distance to the facet's boundary.
    pub obstacle: Option<([f64; 2], f64, f64, f64)>,
    /// F2: the ring of the obstacle, the faces across which a ring tet is not locally Delaunay, and the marked faces
    /// that hide a ring tet from X.
    pub ring: Option<(usize, usize, usize)>,
    /// The worst bent triangle (of every object) at the stall's vertices: its ratio and the best of its sub-polygon.
    pub needle: Option<(f64, Option<f64>)>,
}

impl Diagnosis {
    pub fn class(&self) -> Class {
        let shallow = |a: Option<f64>| a.is_some_and(|a| a > 0.0 && a < SHALLOW);
        match self.near {
            _ if self.step == StallStep::R3 && self.coplanar => Class::CoplanarChord,
            Some((d, angle)) if d < THIN && !shallow(angle) => Class::ThinShift,
            Some((_, angle)) if shallow(angle) => Class::ShallowKink,
            _ if self.needle.is_some_and(|(w, b)| w < NEEDLE && b.is_some_and(|b| b >= AVOIDABLE * w)) => Class::AvoidableNeedle,
            _ if self.obstacle.is_some_and(|(_, _, _, boundary)| boundary < THIN) => Class::Graze,
            _ if self.ring.is_some_and(|(_, _, hiding)| hiding > 0) => Class::Blocked,
            Some((d, _)) if self.step == StallStep::R3 && d > self.length / 2.0 => Class::Recovery,
            Some(_) if self.step == StallStep::R3 => Class::Budget,
            _ => Class::Other,
        }
    }
}

/// The objects a vertex belongs to: an input vertex its object, an intersection point its objects, a Steiner point
/// the objects of its segment or facet.
pub fn objects_of(mesh: &Mesh, v: VertexId) -> Vec<u32> {
    let r = &mesh.vertices[v as usize];
    if r.is_cube_corner() || r.source() < 0 {
        return Vec::new();
    }
    match r.kind() {
        k if k == VertexKind::Input as i32 => vec![r.source() as u32],
        k if k == VertexKind::Intersection as i32 => r.objects().iter().filter(|&&o| o >= 0).map(|&o| o as u32).collect(),
        k if k == VertexKind::FacetSteiner as i32 => vec![mesh.facets[r.source() as usize].object()],
        k if k == VertexKind::EdgeSteiner as i32 => steiner_facets(mesh, v).iter().map(|&f| mesh.facets[f as usize].object()).collect::<BTreeSet<u32>>().into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The facets of a Steiner point: its facet, or the facets of its segment.
fn steiner_facets(mesh: &Mesh, v: VertexId) -> Vec<u32> {
    let r = &mesh.vertices[v as usize];
    match r.kind() {
        k if k == VertexKind::FacetSteiner as i32 => vec![r.source() as u32],
        k if k == VertexKind::EdgeSteiner as i32 => mesh.segments.values().find(|s| s.root() as u32 == r.source() as u32).map_or(Vec::new(), |s| s.wings.clone()),
        _ => Vec::new(),
    }
}

/// The facets whose in-plane triangulation holds vertex v.
fn facets_of(mesh: &Mesh, v: VertexId) -> Vec<u32> {
    (0..mesh.facets.len() as u32).filter(|&g| mesh.facets[g as usize].triangles.iter().any(|t| t.contains(&v))).collect()
}

/// The representation vertex of mesh vertex v in object o's representation, if it is one.
fn rep_vertex(arr: &Arrangement, mesh: &Mesh, o: usize, v: VertexId) -> Option<u32> {
    let r = &mesh.vertices[v as usize];
    let rep = &arr.representations[o];
    match r.kind() {
        k if k == VertexKind::Input as i32 && r.source() == o as i32 => Some(r.source_index() as u32),
        k if k == VertexKind::Intersection as i32 => rep.point_of.iter().position(|&p| p == r.source() as u32).map(|i| i as u32),
        _ => None,
    }
}

/// The worst bent triangle of every object with a corner at one of the given mesh vertices: its ratio and the best
/// triangulation of its sub-polygon.
fn needle_at<S: Borrow<Surface>>(arr: &Arrangement, surfaces: &[S], mesh: &Mesh, vertices: &[VertexId]) -> Option<(f64, Option<f64>)> {
    let mut worst: Option<(f64, usize, u32)> = None;
    for (o, rep) in arr.representations.iter().enumerate() {
        let corners: Vec<u32> = vertices.iter().filter_map(|&v| rep_vertex(arr, mesh, o, v)).collect();
        for (t, tri) in rep.surface.triangles.iter().enumerate() {
            if rep.cut.contains(&rep.from[t]) && tri.iter().any(|c| corners.contains(c)) {
                let p = tri.map(|v| rep.surface.vertices[v as usize]);
                let x = ratio(&p[0], &p[1], &p[2]);
                if worst.is_none_or(|(w, _, _)| x < w) {
                    worst = Some((x, o, t as u32));
                }
            }
        }
    }
    let (w, o, t) = worst?;
    let sp = sub_polygons(arr, o).into_iter().find(|sp| sp.triangles.contains(&t)).unwrap();
    Some((w, needle(arr, surfaces, o, &sp).1))
}

/// The segment of a representation that holds both of the points p and q (exact): the one a stalled subsegment is a
/// piece of. The segments of a representation meet only at their ends, so there is at most one.
fn root_segment(surface: &Surface, p: &Point, q: &Point) -> Option<[u32; 2]> {
    let on = |u: &Point, w: &Point, x: &Point| {
        let d = [0, 1, 2].map(|i| (w[i] - u[i]) as i128);
        let e = [0, 1, 2].map(|i| (x[i] - u[i]) as i128);
        let cross = [d[1] * e[2] - d[2] * e[1], d[2] * e[0] - d[0] * e[2], d[0] * e[1] - d[1] * e[0]];
        let (along, length): (i128, i128) = ((0..3).map(|i| d[i] * e[i]).sum(), (0..3).map(|i| d[i] * d[i]).sum());
        cross == [0; 3] && (0..=length).contains(&along)
    };
    let exact = surface.segments.iter().map(|x| x.vertices).find(|v| {
        let (u, w) = (&surface.vertices[v[0] as usize], &surface.vertices[v[1] as usize]);
        on(u, w, p) && on(u, w, q)
    });
    // An end below the grid was read at the corner of its cell: within two units of its segment.
    exact.or_else(|| {
        surface.segments.iter().map(|x| x.vertices).find(|v| {
            let (u, w) = (fp(&surface.vertices[v[0] as usize]), fp(&surface.vertices[v[1] as usize]));
            segment_distance(u, w, fp(p)) < 2.0 && segment_distance(u, w, fp(q)) < 2.0
        })
    })
}

/// Reads the refusal of object k of a scene whose arrangement is `arr` (built from `surfaces`). None without a stall.
pub fn diagnose<S: Borrow<Surface>>(arr: &Arrangement, surfaces: &[S], k: usize, r: &Refusal) -> Option<Diagnosis> {
    let s = r.stall.as_ref()?;
    let mesh = r.mesh.as_ref().expect("the refusal keeps the mesh it left");
    let rep = &arr.representations[k];
    let [a, b] = s.edge;
    let (na, nb) = (mesh.near(a), mesh.near(b));
    let (pa, pb) = (fp(&na), fp(&nb));
    let (kind, depth, coplanar, around) = match mesh.segments.get(&(a.min(b), a.max(b))) {
        Some(g) => {
            // On a shared subsegment the object's own facets may be the second pair.
            let own: [u32; 2] = g.wings_of(&mesh.facets, k as u32).try_into().expect("a segment of the object");
            let root = root_segment(&rep.surface, &na, &nb).expect("the original segment that holds the stalled one");
            let [f, h] = own.map(|f| &mesh.facets[f as usize]);
            (edge_kind(arr, k, root[0], root[1]), g.depth, f.normal == h.normal && f.offset == h.offset, own.to_vec())
        }
        None => (EdgeKind::FacetInner, 0, false, vec![s.facet.unwrap()]),
    };
    let at: Vec<VertexId> = [Some(s.edge), s.front, s.obstacle].into_iter().flatten().flatten().collect();
    let mut d = Diagnosis {
        object: k,
        step: s.step,
        kind,
        depth,
        length: norm(sub(pb, pa)),
        coplanar,
        near: None,
        obstacle: None,
        ring: None,
        needle: needle_at(arr, surfaces, mesh, &at),
    };
    // The smallest angle between the stall's facets and the other facets holding v.
    let angle = |v: VertexId, facets: &[u32]| {
        facets_of(mesh, v)
            .iter()
            .filter(|g| !facets.contains(g))
            .flat_map(|&g| facets.iter().map(move |&f| (f, g)))
            .map(|(f, g)| kink(mesh.facets[f as usize].normal, mesh.facets[g as usize].normal))
            .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.min(x))))
    };
    match s.step {
        StallStep::R3 => {
            let mut near: Option<(f64, VertexId)> = None;
            walk_segment(mesh, Endpoint::Vertex(a), Endpoint::Vertex(b), |ev| {
                let vs: Vec<VertexId> = match *ev {
                    WalkEvent::Face { tet, face, .. } => mesh.tet(tet).face(face).to_vec(),
                    WalkEvent::Edge { edge, .. } => edge.to_vec(),
                    _ => Vec::new(),
                };
                for v in vs.into_iter().filter(|&v| v != a && v != b) {
                    let dv = segment_distance(pa, pb, fp(&mesh.near(v)));
                    if near.is_none_or(|(dn, _)| dv < dn) {
                        near = Some((dv, v));
                    }
                }
                Visit::Continue
            })
            .unwrap();
            d.near = near.map(|(dn, v)| (dn, angle(v, &around)));
        }
        StallStep::F2 => {
            let f = s.facet.unwrap();
            let facet = &mesh.facets[f as usize];
            let [od, oe] = s.obstacle.unwrap();
            let h = [od, oe].map(|v| plane_distance(facet.normal, facet.offset, &mesh.near(v)));
            let at = h[0] / (h[0] - h[1]);
            let (pd, pe) = (fp(&mesh.near(od)), fp(&mesh.near(oe)));
            let x = [0, 1, 2].map(|i| pd[i] + at * (pe[i] - pd[i]));
            let nearest = facet.triangles.iter().flatten().map(|&v| norm(sub(fp(&mesh.near(v)), x))).fold(f64::MAX, f64::min);
            let boundary = facet.boundary_edges().iter().map(|&(u, w, _)| segment_distance(fp(&mesh.near(u)), fp(&mesh.near(w)), x)).fold(f64::MAX, f64::min);
            d.obstacle = Some((h, (h[0].abs() * h[1].abs()).sqrt(), nearest, boundary));
            let v = if h[0].abs() < h[1].abs() { od } else { oe };
            d.near = Some((h[0].abs().min(h[1].abs()), angle(v, &[f])));
            // In a local change the obstacle may be gone from the mesh the failure left: the removals tried after the
            // stall (`Lifter::lift`) flip even when they fail. The ring is then not read.
            let Some(start) = find_edge(mesh, od, oe) else { return Some(d) };
            let ring = edge_ring(mesh, start, od, oe);
            let (mut non_delaunay, mut hiding) = (0, 0);
            for &t in &ring {
                let rt = mesh.tet(t);
                let p = rt.vertices().map(|v| mesh.near(v));
                for i in 0..4 {
                    if rt.mark(i) >= 0 {
                        // A marked face hides the tet from X if X lies strictly on its other side.
                        let face = rt.face(i).map(|v| mesh.near(v));
                        let volume = |q: &Point| orient3d_det(&face[0], &face[1], &face[2], q) as f64;
                        let sx = volume(&mesh.near(od)) * (1.0 - at) + volume(&mesh.near(oe)) * at;
                        if sx * orient3d(&face[0], &face[1], &face[2], &p[i]) as f64 > 0.0 {
                            continue;
                        }
                        hiding += 1;
                    } else if let Neighbor::Tet(u) = rt.neighbor(i) {
                        let q = mesh.tet(u).vertex(rt.nface(i));
                        if insphere(&p[0], &p[1], &p[2], &p[3], &mesh.near(q)) > 0 {
                            non_delaunay += 1;
                        }
                    }
                }
            }
            d.ring = Some((ring.len(), non_delaunay, hiding));
        }
    }
    Some(d)
}

/// In a placed scene: the needles (bent triangles below `NEEDLE`), and the Steiner points on their facets and in all.
pub fn steiner_on_needles(arr: &Arrangement, mesh: &Mesh, placements: &[Placement]) -> (u32, u32, u32) {
    let needle_facet = |f: u32| {
        let o = mesh.facets[f as usize].object() as usize;
        let rep = &arr.representations[o];
        let local = placements[o].facets.iter().position(|&g| g == f).expect("a facet of the object");
        rep.surface.facets[local].triangles.iter().any(|&t| {
            let p = rep.surface.triangles[t as usize].map(|v| rep.surface.vertices[v as usize]);
            rep.cut.contains(&rep.from[t as usize]) && ratio(&p[0], &p[1], &p[2]) < NEEDLE
        })
    };
    let needles = (0..mesh.facets.len() as u32).filter(|&f| needle_facet(f)).count() as u32;
    let (mut on, mut all) = (0, 0);
    for v in 0..mesh.vertices.len() as VertexId {
        let facets = steiner_facets(mesh, v);
        if facets.is_empty() {
            continue;
        }
        all += 1;
        if facets.iter().any(|&f| needle_facet(f)) {
            on += 1;
        }
    }
    (needles, on, all)
}
