//! The contact arrangement (T5.10a2a; docs/mimari/kesin-temas.md "4. Kesişim katmanı"): every point where the
//! surfaces of a scene's objects meet, with the names of one point merged; the points on each edge and in each
//! triangle; and the segments where two triangles of different objects cross properly, with their points in order.
//! Contacts are no error here: coincident vertices, a vertex on another surface, two edges meeting, an edge lying on
//! another surface and coplanar triangles all give points, and points that coincide are one point.
//!
//! 1. Edges. Each edge's meetings with every other surface (`touch`, T5.10a1: the ends of its pieces, its isolated
//!    points and the other object's vertices inside its pieces) are put in one order along the edge; equal positions
//!    under different names are one point (union-find over the names).
//! 2. Triangles. A triangle holds the points of its three edges, the points where edges of other objects meet it and
//!    the points of another object's edge on the part of that edge that lies in it.
//! 3. Segments. Two triangles of different objects cross properly when they are not coplanar and neither has an edge
//!    in the other's plane. Their common part is a segment (or one point) on the line of their planes, its inside in
//!    both open triangles. Its points are those the two triangles hold, ordered along the line; equal ones merge. An
//!    edge lying in another triangle's plane is a piece of `touch`; coplanar triangles are for the clusters (T5.10a2b).
//! 4. Triple points: three triangles of three objects whose segments cross pairwise at one point inside all three
//!    (docs/mimari/ic-ice-gecme.md "3."). The point joins the three triangles.
//! 5. The segments of one triangle on one line (three planes through it) are ordered together; equal points merge.
//!
//! Steps 3 and 5 repeat until no point merges. Every decision is exact: orient3d of grid points and the sides of named
//! points (`Scene::side`). Points on a line are ordered by a plane through one of them that crosses the line.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use super::cluster::{self, Cluster, FacetPieces};
use super::touch::{self, Loc, Meet, cmp_loc};
use super::{EdgeKey, PointKind, Scene, TriKey};
use crate::error::MeshError;
use crate::predicates::{Plane, orient3d, plane_det};

/// The points of a scene's arrangement, contacts included (T5.10a2a).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactGraph {
    /// Each point by its least name, ascending; a point's id is its index.
    pub points: Vec<PointKind>,
    /// Every name of each point, ascending.
    pub names: Vec<Vec<PointKind>>,
    /// The points strictly inside each edge, in order from its lower vertex (edges without such points are left out).
    pub on_edge: BTreeMap<EdgeKey, Vec<u32>>,
    /// The points in each closed triangle, ascending (triangles without points are left out).
    pub on_triangle: BTreeMap<TriKey, Vec<u32>>,
    /// The segments of the properly crossing triangle pairs, ascending by the pair.
    pub segments: Vec<Chain>,
    /// The clusters with their planar graphs, ascending by their least member (T5.10a2b).
    pub clusters: Vec<Cluster>,
}

/// The segment of a properly crossing triangle pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    /// The two triangles, the lower object first.
    pub tris: [TriKey; 2],
    /// Its points in order along d = n_0 x n_1, the normals of the two triangles.
    pub points: Vec<u32>,
}

/// The names met so far and a union-find over them; the lower index is the root.
#[derive(Default)]
struct Names {
    index: BTreeMap<PointKind, u32>,
    kinds: Vec<PointKind>,
    parent: Vec<u32>,
}

impl Names {
    fn id(&mut self, k: PointKind) -> u32 {
        if let Some(&i) = self.index.get(&k) {
            return i;
        }
        let i = self.kinds.len() as u32;
        self.index.insert(k, i);
        self.kinds.push(k);
        self.parent.push(i);
        i
    }

    fn root(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            self.parent[x as usize] = self.parent[self.parent[x as usize] as usize];
            x = self.parent[x as usize];
        }
        x
    }

    /// Joins the classes of a and b; true if they were apart.
    fn union(&mut self, a: u32, b: u32) -> bool {
        let (x, y) = (self.root(a), self.root(b));
        if x != y {
            self.parent[x.max(y) as usize] = x.min(y);
        }
        x != y
    }
}

fn inconsistent(what: String) -> MeshError {
    MeshError::new("kesisim-tutarsiz", what)
}

/// The contact arrangement of a scene (steps 1-5 of the module). Errors: `kesisim-tutarsiz` if two triangles of one
/// object name one point differently or one point lies at two places of an edge (never expected).
pub fn build(scene: &Scene) -> Result<ContactGraph, MeshError> {
    let mut names = Names::default();
    // 1. Edges.
    let raws = touch::raw(scene);
    let mut edges: BTreeMap<EdgeKey, Vec<(Loc, u32)>> = BTreeMap::new();
    for r in &raws {
        let j = touch::join(scene, r.edge, &r.meets)?;
        let list = edges.entry(r.edge).or_default();
        for at in j.pieces.iter().flatten().chain(&j.points).chain(&j.inner) {
            list.push((at.0, names.id(at.1)));
        }
    }
    for list in edges.values_mut() {
        list.sort_by(|x, y| cmp_loc(&x.0, &y.0));
        let mut kept: Vec<(Loc, u32)> = Vec::with_capacity(list.len());
        for &(loc, n) in list.iter() {
            match kept.last() {
                Some(&(l, m)) if cmp_loc(&l, &loc) == Ordering::Equal => {
                    names.union(m, n);
                }
                _ => kept.push((loc, n)),
            }
        }
        *list = kept;
    }
    // 2. Triangles.
    let mut on_tri: BTreeMap<TriKey, BTreeSet<u32>> = BTreeMap::new();
    for (e, list) in &edges {
        for t in scene.edge_triangles(*e) {
            on_tri.entry((e.0, t)).or_default().extend(list.iter().map(|x| x.1));
        }
    }
    for r in &raws {
        let list = &edges[&r.edge];
        for (w, m) in &r.meets {
            let set = on_tri.entry((r.other, *w)).or_default();
            match m {
                Meet::Point(at) => {
                    let Some(&n) = names.index.get(&at.1) else {
                        return Err(inconsistent(format!("{} is not a point of {}", scene.name_point(&at.1), scene.name_edge(r.edge))));
                    };
                    set.insert(n);
                }
                Meet::Piece([lo, hi]) => set.extend(
                    list.iter().filter(|x| cmp_loc(&x.0, &lo.0) != Ordering::Less && cmp_loc(&x.0, &hi.0) != Ordering::Greater).map(|x| x.1),
                ),
            }
        }
    }
    // 3.-5.
    let (pairs, coplanar) = triangle_pairs(scene);
    let mut chains: Vec<Vec<u32>>;
    let mut triples_found = false;
    loop {
        let mut rooted: BTreeMap<TriKey, BTreeSet<u32>> = BTreeMap::new();
        for (t, set) in &on_tri {
            let roots = set.iter().map(|&n| names.root(n)).collect();
            rooted.insert(*t, roots);
        }
        let mut merged = false;
        chains = Vec::with_capacity(pairs.len());
        for &[t, u] in &pairs {
            let pts: Vec<u32> = match (rooted.get(&t), rooted.get(&u)) {
                (Some(a), Some(b)) => a.intersection(b).copied().collect(),
                _ => Vec::new(),
            };
            let (chain, m) = order(scene, &mut names, [&scene.plane(t).normal, &scene.plane(u).normal], pts);
            merged |= m;
            chains.push(chain);
        }
        merged |= collinear(scene, &mut names, &pairs, &chains);
        if !triples_found {
            triples_found = true;
            for key in triples(scene, &names, &pairs, &chains) {
                let n = names.id(PointKind::Triple { triangles: key });
                for t in key {
                    on_tri.entry(t).or_default().insert(n);
                }
            }
            continue;
        }
        if !merged {
            break;
        }
    }
    let (mut graph, ids) = finish(scene, names, &edges, &on_tri, &pairs, &chains)?;
    // The clusters (T5.10a2b): the edges' points by id and the pieces of edges on each facet; an inner edge of a facet
    // also gives its pieces on other surfaces to its own facet (those surfaces cross the facet along it).
    let edges: BTreeMap<EdgeKey, Vec<(Loc, u32)>> = edges.into_iter().map(|(e, list)| (e, list.into_iter().map(|(l, n)| (l, ids[n as usize])).collect())).collect();
    let (mut pieces, mut own) = (FacetPieces::new(), FacetPieces::new());
    for r in &raws {
        let s = scene.surfaces[r.edge.0 as usize];
        let [t0, t1] = scene.edge_triangles(r.edge);
        let inner = (s.facet_of[t0 as usize] == s.facet_of[t1 as usize]).then_some((r.edge.0, s.facet_of[t0 as usize]));
        for (w, m) in &r.meets {
            if let Meet::Piece([lo, hi]) = m {
                let facet = (r.other, scene.surfaces[r.other as usize].facet_of[*w as usize]);
                pieces.entry(facet).or_default().push((r.edge, lo.0, hi.0));
                if let Some(f) = inner {
                    own.entry(f).or_default().push((r.edge, lo.0, hi.0));
                }
            }
        }
    }
    let input = cluster::Input { graph: &graph, edges: &edges, pieces: &pieces, own: &own, coplanar: &coplanar };
    graph.clusters = cluster::build(scene, &input)?;
    Ok(graph)
}

/// The triangle pairs of different objects (the lower object first) that cross properly, and those that are coplanar,
/// each ascending.
fn triangle_pairs(scene: &Scene) -> (Vec<[TriKey; 2]>, Vec<[TriKey; 2]>) {
    let (mut out, mut coplanar) = (Vec::new(), Vec::new());
    let mut found = Vec::new();
    for (a, b) in scene.object_pairs() {
        for t in 0..scene.surfaces[a as usize].triangles.len() as u32 {
            found.clear();
            scene.trees[b as usize].query(scene.trees[a as usize].item_box(t), &mut found);
            for &u in &found {
                let (ka, kb) = ((a, t), (b, u));
                let (tp, up) = (scene.tri(ka), scene.tri(kb));
                let su = up.map(|p| orient3d(&tp[0], &tp[1], &tp[2], &p));
                let st = tp.map(|p| orient3d(&up[0], &up[1], &up[2], &p));
                let one_side = |s: &[i32; 3]| s.iter().all(|&x| x > 0) || s.iter().all(|&x| x < 0);
                let edge_in_plane = |s: &[i32; 3]| (0..3).any(|k| s[k] == 0 && s[(k + 1) % 3] == 0);
                if su == [0; 3] {
                    coplanar.push([ka, kb]);
                } else if !(one_side(&su) || one_side(&st) || edge_in_plane(&su) || edge_in_plane(&st)) {
                    out.push([ka, kb]);
                }
            }
        }
    }
    out.sort_unstable();
    coplanar.sort_unstable();
    (out, coplanar)
}

/// The planes through a named point: it is their only common point.
fn planes_through(scene: &Scene, kind: &PointKind) -> Vec<Plane> {
    let walls = |(o, e): EdgeKey| {
        let s = scene.surfaces[o as usize];
        let (p, q) = (s.vertices[e[0] as usize], s.vertices[e[1] as usize]);
        let d = [0, 1, 2].map(|k| (q[k] - p[k]) as i128);
        [[0, -d[2], d[1]], [d[2], 0, -d[0]], [-d[1], d[0], 0]].into_iter().filter(|n| *n != [0; 3]).map(move |normal| Plane { normal, point: p })
    };
    match *kind {
        PointKind::Vertex { object, vertex } => {
            let x = scene.surfaces[object as usize].vertices[vertex as usize];
            [[1, 0, 0], [0, 1, 0], [0, 0, 1]].into_iter().map(|normal| Plane { normal, point: x }).collect()
        }
        PointKind::EdgeTriangle { edge_object, edge, tri_object, triangle } => {
            std::iter::once(*scene.plane((tri_object, triangle))).chain(walls((edge_object, edge))).collect()
        }
        PointKind::EdgeEdge { edges } => walls(edges[0]).chain(walls(edges[1])).collect(),
        PointKind::Triple { triangles } => triangles.iter().map(|&t| *scene.plane(t)).collect(),
    }
}

/// A plane through the point that crosses the line of the planes with normals n1 and n2, and the sign of its normal
/// along the line's direction d = n1 x n2.
pub(super) fn across(scene: &Scene, kind: &PointKind, line: [&[i128; 3]; 2]) -> (Plane, i32) {
    planes_through(scene, kind)
        .into_iter()
        .find_map(|p| {
            let s = plane_det(&p.normal, line[0], line[1]);
            (s != 0).then_some((p, s))
        })
        .expect("the planes through a point are not all parallel to a line")
}

/// The points (roots) of one line in order along it; equal positions merge. Returns the roots in order and whether a
/// merge happened.
fn order(scene: &Scene, names: &mut Names, line: [&[i128; 3]; 2], mut pts: Vec<u32>) -> (Vec<u32>, bool) {
    pts.sort_unstable();
    pts.dedup();
    let kinds: Vec<PointKind> = pts.iter().map(|&p| names.kinds[p as usize]).collect();
    let planes: Vec<(Plane, i32)> = kinds.iter().map(|k| across(scene, k, line)).collect();
    // j comes after i iff j's side of i's plane times the sign of that plane's normal along d is positive.
    let cmp = |i: usize, j: usize| 0.cmp(&(scene.side(&kinds[j], &planes[i].0) * planes[i].1));
    let mut idx: Vec<usize> = (0..pts.len()).collect();
    idx.sort_by(|&i, &j| cmp(i, j));
    let mut out: Vec<usize> = Vec::with_capacity(idx.len());
    let mut merged = false;
    for i in idx {
        if let Some(&last) = out.last()
            && cmp(last, i) == Ordering::Equal
        {
            merged |= names.union(pts[last], pts[i]);
            continue;
        }
        out.push(i);
    }
    (out.into_iter().map(|i| pts[i]).collect(), merged)
}

/// Step 5: the segments of each triangle that lie on one line are ordered together. Returns whether points merged.
fn collinear(scene: &Scene, names: &mut Names, pairs: &[[TriKey; 2]], chains: &[Vec<u32>]) -> bool {
    let mut by_tri: BTreeMap<TriKey, Vec<usize>> = BTreeMap::new();
    for (i, pair) in pairs.iter().enumerate() {
        if chains[i].len() >= 2 {
            for t in pair {
                by_tri.entry(*t).or_default().push(i);
            }
        }
    }
    let mut merged = false;
    for (t, segs) in by_tri {
        if segs.len() < 2 {
            continue;
        }
        let other = |s: usize| if pairs[s][0] == t { pairs[s][1] } else { pairs[s][0] };
        let mut group: Vec<usize> = (0..segs.len()).collect();
        for i in 0..segs.len() {
            let plane = scene.plane(other(segs[i]));
            for j in i + 1..segs.len() {
                let ch = &chains[segs[j]];
                let on = [ch[0], ch[ch.len() - 1]].iter().all(|&p| scene.side(&names.kinds[p as usize], plane) == 0);
                if on {
                    let (a, b) = (find(&mut group, i), find(&mut group, j));
                    group[a.max(b)] = a.min(b);
                }
            }
        }
        let mut lines: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        let mut size: BTreeMap<usize, usize> = BTreeMap::new();
        for i in 0..segs.len() {
            let g = find(&mut group, i);
            lines.entry(g).or_default().extend(chains[segs[i]].iter().map(|&p| names.root(p)));
            *size.entry(g).or_default() += 1;
        }
        for (g, pts) in lines {
            if size[&g] >= 2 {
                let line = [&scene.plane(t).normal, &scene.plane(other(segs[g])).normal];
                merged |= order(scene, names, line, pts).1;
            }
        }
    }
    merged
}

fn find(g: &mut [usize], mut x: usize) -> usize {
    while g[x] != x {
        g[x] = g[g[x]];
        x = g[x];
    }
    x
}

/// Step 4: the triple points, by their triangles ascending. For triangles a, b, c of three objects whose segments
/// cross pairwise and whose planes meet in one point, the point lies inside the segment a ∩ b iff its ends lie
/// strictly on two sides of c's plane, and inside the segment a ∩ c iff its ends lie strictly on two sides of b's
/// plane; then it lies in all three open triangles. Any other meeting of the three is a point on an edge, which the
/// edges already hold.
fn triples(scene: &Scene, names: &Names, pairs: &[[TriKey; 2]], chains: &[Vec<u32>]) -> Vec<[TriKey; 3]> {
    let by_pair: BTreeMap<[TriKey; 2], usize> = pairs.iter().enumerate().filter(|(i, _)| chains[*i].len() >= 2).map(|(i, p)| (*p, i)).collect();
    let mut by_tri: BTreeMap<TriKey, Vec<usize>> = BTreeMap::new();
    for (&pair, &i) in &by_pair {
        for t in pair {
            by_tri.entry(t).or_default().push(i);
        }
    }
    let ends = |seg: [TriKey; 2]| {
        let ch = &chains[by_pair[&seg]];
        [ch[0], ch[ch.len() - 1]].map(|p| names.kinds[p as usize])
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (&t, segs) in &by_tri {
        for (i, &s1) in segs.iter().enumerate() {
            for &s2 in &segs[i + 1..] {
                let other = |s: usize| if pairs[s][0] == t { pairs[s][1] } else { pairs[s][0] };
                let (u, v) = (other(s1), other(s2));
                if u.0 == v.0 || !by_pair.contains_key(&if u < v { [u, v] } else { [v, u] }) {
                    continue;
                }
                let mut key = [t, u, v];
                key.sort_unstable();
                if !seen.insert(key) {
                    continue;
                }
                let [a, b, c] = key;
                if plane_det(&scene.plane(a).normal, &scene.plane(b).normal, &scene.plane(c).normal) == 0 {
                    continue;
                }
                let sides = |seg: [TriKey; 2], plane: TriKey| ends(seg).map(|k| scene.side(&k, scene.plane(plane)));
                let (h, k) = (sides([a, b], c), sides([a, c], b));
                if h[0] * h[1] < 0 && k[0] * k[1] < 0 {
                    out.push(key);
                }
            }
        }
    }
    out
}

/// The points by their least names and the lists in point ids, and the id of every name. Fails if one point lies at
/// two places of an edge or twice in a segment (never expected).
fn finish(
    scene: &Scene,
    mut names: Names,
    edges: &BTreeMap<EdgeKey, Vec<(Loc, u32)>>,
    on_tri: &BTreeMap<TriKey, BTreeSet<u32>>,
    pairs: &[[TriKey; 2]],
    chains: &[Vec<u32>],
) -> Result<(ContactGraph, Vec<u32>), MeshError> {
    let mut classes: BTreeMap<u32, Vec<PointKind>> = BTreeMap::new();
    for i in 0..names.kinds.len() as u32 {
        let r = names.root(i);
        classes.entry(r).or_default().push(names.kinds[i as usize]);
    }
    let mut sorted: Vec<(Vec<PointKind>, u32)> = classes
        .into_iter()
        .map(|(r, mut v)| {
            v.sort_unstable();
            (v, r)
        })
        .collect();
    sorted.sort();
    let id_of: BTreeMap<u32, u32> = sorted.iter().enumerate().map(|(i, (_, r))| (*r, i as u32)).collect();
    let count = names.kinds.len() as u32;
    let mut id = |n: u32| id_of[&names.root(n)];
    let mut on_edge = BTreeMap::new();
    for (e, list) in edges {
        let ids: Vec<u32> = list.iter().map(|x| id(x.1)).collect();
        if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
            return Err(inconsistent(format!("a point lies at two places of {}", scene.name_edge(*e))));
        }
        let inner: Vec<u32> = list.iter().zip(&ids).filter(|(x, _)| matches!(x.0, Loc::Inner(_))).map(|(_, &i)| i).collect();
        if !inner.is_empty() {
            on_edge.insert(*e, inner);
        }
    }
    let on_triangle = on_tri
        .iter()
        .filter(|(_, set)| !set.is_empty())
        .map(|(t, set)| {
            let ids: BTreeSet<u32> = set.iter().map(|&n| id(n)).collect();
            (*t, ids.into_iter().collect())
        })
        .collect();
    let mut segments = Vec::new();
    for (pair, chain) in pairs.iter().zip(chains) {
        if chain.len() < 2 {
            continue;
        }
        let ids: Vec<u32> = chain.iter().map(|&n| id(n)).collect();
        if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
            return Err(inconsistent(format!("a point lies twice on the segment of {} and {}", scene.name_tri(pair[0]), scene.name_tri(pair[1]))));
        }
        segments.push(Chain { tris: *pair, points: ids });
    }
    let ids: Vec<u32> = (0..count).map(&mut id).collect();
    let points = sorted.iter().map(|(v, _)| v[0]).collect();
    let names = sorted.into_iter().map(|(v, _)| v).collect();
    Ok((ContactGraph { points, names, on_edge, on_triangle, segments, clusters: Vec::new() }, ids))
}
