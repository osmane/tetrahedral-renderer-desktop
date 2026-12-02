//! The representations of a scene with exact contacts (T5.10a3b; docs/mimari/kesin-temas.md "5. Temsil").
//!
//! Each cluster's tiling (`tile`) replaces its members: a member facet of an object is represented by the tiling's
//! triangles that it covers, turned to the object's outside; facets without points stay as they are. A triangle that
//! members of several objects cover is a shared triangle: the same three points in each owner's representation, wound
//! the other way where an owner faces away.
//!
//! - Vertices: the object's own, then the points it uses that are no vertex of its own, ascending. Coincident vertices
//!   of several objects are one point; each object keeps its vertex.
//! - Facets (K8 with owners): the object's facets without points stay; the triangles of a tiling are joined across the
//!   edges that are no edge of the cluster's planar graph while they are covered by the same members, exactly coplanar
//!   and facing one way. The edges of the planar graph (the members' boundaries, the curve pieces, the pieces of other
//!   objects' edges) thus separate facets; one that a single facet borders on both sides is a slit and stays a
//!   constraint.
//! - Audit: every position holds one point or one vertex that is no point; items 1 and 2 are the tilings' own checks.
//! - Curves: the pieces of the crossing segments of each object pair, joined at their points into paths, closed where
//!   they come back; a curve ends where it meets a contact of the two.

use std::collections::{BTreeMap, BTreeSet};

use super::cluster::{Cluster, Node};
use super::graph::ContactGraph;
use super::tile::{self, Tiling};
use super::{Curve, Draft, DraftObject, IntersectionPoint, PointKind, Representation, Scene, SharedFacet, root};
use crate::grid::Point;
use crate::predicates::{I256, orient3d, triangle_normal};
use crate::surface::Surface;

/// An owner of a tiling triangle: the object, its facet in the object's representation and the covering member.
type TileOwner = (u32, u32, u32);

/// An owner of a shared facet: the object, its facet and whether it faces the first owner's way.
type FacetOwner = (u32, u32, bool);

/// The clusters of a contact scene with their tilings on one grid.
#[derive(Clone, Debug)]
pub(super) struct Tiled {
    clusters: Vec<Cluster>,
    tilings: Vec<Tiling>,
    /// The edges of each cluster's planar graph by their nodes, ascending.
    edges: Vec<BTreeSet<[u32; 2]>>,
    /// The point at each vertex (object, vertex) that is one.
    pub(super) vertex_point: BTreeMap<(u32, u32), u32>,
}

/// The tilings of a contact graph's clusters with the points at `positions`, in the order of the clusters.
pub(super) fn tilings(scene: &Scene, graph: &ContactGraph, positions: &[Point]) -> Result<Vec<Tiling>, String> {
    graph
        .clusters
        .iter()
        .map(|c| {
            let (o, f) = c.members[0];
            tile::tile(scene, c, positions).map_err(|why| format!("the cluster of facet {f} of object {o}: {why}"))
        })
        .collect()
}

/// The representations of a contact scene on the grid 2^k, checked except for the pairs of triangles.
pub(super) fn draft(scene: &Scene, graph: &ContactGraph, k: u32) -> Result<Draft, String> {
    let points: Vec<IntersectionPoint> = graph.points.iter().map(|kind| IntersectionPoint { kind: *kind, position: scene.position(kind, k) }).collect();
    // A point named by a vertex is at that vertex; coincident vertices of several objects are one point, named by the
    // least of them, so every vertex at its place is that point.
    let mut point_at: BTreeMap<Point, u32> = BTreeMap::new();
    for (id, names) in graph.names.iter().enumerate() {
        for name in names {
            if let PointKind::Vertex { object, vertex } = *name {
                point_at.insert(scene.surfaces[object as usize].vertices[vertex as usize], id as u32);
            }
        }
    }
    let mut vertex_point = BTreeMap::new();
    for (o, s) in scene.surfaces.iter().enumerate() {
        for (v, p) in s.vertices.iter().enumerate() {
            if let Some(&id) = point_at.get(p) {
                vertex_point.insert((o as u32, v as u32), id);
            }
        }
    }
    // Every position holds one point or one vertex that is no point.
    let mut at: BTreeMap<Point, (Option<u32>, String)> = BTreeMap::new();
    for (o, s) in scene.surfaces.iter().enumerate() {
        for (v, p) in s.vertices.iter().enumerate() {
            let id = vertex_point.get(&(o as u32, v as u32)).copied();
            let name = format!("vertex {} of object {o}", s.source[v]);
            if let Some((other, what)) = at.insert(*p, (id, name.clone()))
                && (other.is_none() || other != id)
            {
                return Err(format!("{what} and {name} are at one point"));
            }
        }
    }
    for (id, p) in points.iter().enumerate() {
        match at.get(&p.position) {
            Some((Some(x), _)) if *x == id as u32 => {}
            Some((_, what)) => return Err(format!("{} rounds onto {what}", scene.name_point(&p.kind))),
            None => {
                at.insert(p.position, (Some(id as u32), scene.name_point(&p.kind)));
            }
        }
    }
    let positions: Vec<Point> = points.iter().map(|p| p.position).collect();
    let tilings = tilings(scene, graph, &positions)?;
    let mut member: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
    for (c, cl) in graph.clusters.iter().enumerate() {
        for (m, &key) in cl.members.iter().enumerate() {
            member.insert(key, (c as u32, m as u32));
        }
    }
    let objects = scene
        .surfaces
        .iter()
        .enumerate()
        .map(|(o, s)| object(o as u32, s, &graph.clusters, &tilings, &member, &vertex_point, &positions))
        .collect::<Result<Vec<_>, String>>()?;
    let names = scene.surfaces.iter().map(|s| s.input_triangle.clone()).collect();
    let edges = graph.clusters.iter().map(|c| c.edges.iter().map(|e| e.ends).collect()).collect();
    let tiled = Tiled { clusters: graph.clusters.clone(), tilings, edges, vertex_point };
    Ok(Draft { k, points, curves: curves(graph), objects, names, tiled: Some(tiled) })
}

/// One object's representation in the draft: its triangles in order, the tiling triangles a member facet covers in
/// place of that facet's triangles (`from` is the facet's first triangle).
fn object(
    o: u32,
    s: &Surface,
    clusters: &[Cluster],
    tilings: &[Tiling],
    member: &BTreeMap<(u32, u32), (u32, u32)>,
    vertex_point: &BTreeMap<(u32, u32), u32>,
    positions: &[Point],
) -> Result<DraftObject, String> {
    let n = s.vertices.len() as u32;
    let own: BTreeMap<u32, u32> = vertex_point.range((o, 0)..=(o, u32::MAX)).map(|(&(_, v), &p)| (p, v)).collect();
    let covered = |c: u32, m: u32| tilings[c as usize].covers.iter().enumerate().filter(move |(_, cov)| cov.binary_search(&m).is_ok()).map(|(i, _)| i);
    // The points of the object's tiling triangles that are no vertex of its own.
    let mut extra = BTreeSet::new();
    for f in 0..s.facets.len() as u32 {
        let Some(&(c, m)) = member.get(&(o, f)) else { continue };
        for i in covered(c, m) {
            for &v in &tilings[c as usize].triangles[i] {
                if let Node::Point(p) = clusters[c as usize].nodes[v as usize]
                    && !own.contains_key(&p)
                {
                    extra.insert(p);
                }
            }
        }
    }
    let extra: Vec<u32> = extra.into_iter().collect();
    let index = |node: Node| match node {
        Node::Own { object, vertex } if object == o => Ok(vertex),
        Node::Point(p) => Ok(own.get(&p).copied().unwrap_or_else(|| n + extra.binary_search(&p).expect("a point of the object") as u32)),
        Node::Own { object, vertex } => Err(format!("vertex {vertex} of object {object} is a corner of a triangle of object {o}")),
    };
    let mut obj = DraftObject {
        positions: s.vertices.iter().copied().chain(extra.iter().map(|&p| positions[p as usize])).collect(),
        point_of: std::iter::repeat_n(u32::MAX, n as usize).chain(extra.iter().copied()).collect(),
        triangles: Vec::new(),
        from: Vec::new(),
        bent: Vec::new(),
        cut: Vec::new(),
        tile_of: Vec::new(),
    };
    for (t, tri) in s.triangles.iter().enumerate() {
        let f = s.facet_of[t];
        let Some(&(c, m)) = member.get(&(o, f)) else {
            obj.triangles.push(*tri);
            obj.from.push(t as u32);
            obj.bent.push(false);
            obj.tile_of.push(None);
            continue;
        };
        obj.cut.push(t as u32);
        if s.facets[f as usize].triangles[0] != t as u32 {
            continue;
        }
        let cl = &clusters[c as usize];
        for i in covered(c, m) {
            let corners = tilings[c as usize].triangles[i];
            let mut r = [index(cl.nodes[corners[0] as usize])?, index(cl.nodes[corners[1] as usize])?, index(cl.nodes[corners[2] as usize])?];
            if !cl.same_way[m as usize] {
                r.swap(1, 2);
            }
            obj.triangles.push(r);
            obj.from.push(t as u32);
            obj.bent.push(true);
            obj.tile_of.push(Some([c, i as u32, m]));
        }
    }
    Ok(obj)
}

impl Tiled {
    /// The clusters, in the order of the contact graph's.
    pub(super) fn clusters(&self) -> &[Cluster] {
        &self.clusters
    }

    /// The facet groups of an object's representation (K8 with owners) and its constraint edges inside the tilings,
    /// which stay constraints where one facet borders them on both sides (slits).
    pub(super) fn groups(&self, obj: &DraftObject, s: &Surface) -> (Vec<u32>, BTreeSet<[u32; 2]>) {
        let len = obj.triangles.len();
        let mut parent: Vec<u32> = (0..len as u32).collect();
        let union = |parent: &mut Vec<u32>, a: u32, b: u32| {
            let (x, y) = (root(parent, a), root(parent, b));
            parent[x.max(y) as usize] = x.min(y);
        };
        // The object's own triangles stay in their facets.
        let mut first: BTreeMap<u32, u32> = BTreeMap::new();
        for r in 0..len {
            if obj.tile_of[r].is_none() {
                let g = *first.entry(s.facet_of[obj.from[r] as usize]).or_insert(r as u32);
                union(&mut parent, g, r as u32);
            }
        }
        // The node of each vertex of the tiling triangles, by cluster.
        let mut node_of: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for (r, tile) in obj.tile_of.iter().enumerate() {
            let Some([c, i, m]) = *tile else { continue };
            let mut corners = self.tilings[c as usize].triangles[i as usize];
            if !self.clusters[c as usize].same_way[m as usize] {
                corners.swap(1, 2);
            }
            for (&v, node) in obj.triangles[r].iter().zip(corners) {
                node_of.insert((c, v), node);
            }
        }
        let mut by_edge: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for (t, tri) in obj.triangles.iter().enumerate() {
            for k in 0..3 {
                by_edge.insert((tri[k], tri[(k + 1) % 3]), t as u32);
            }
        }
        let pos = |v: u32| &obj.positions[v as usize];
        let normal = |t: u32| {
            let [p, q, r] = obj.triangles[t as usize].map(pos);
            triangle_normal(p, q, r)
        };
        let mut constraints = BTreeSet::new();
        for (&(a, b), &t) in &by_edge {
            let Some(&u) = by_edge.get(&(b, a)) else { continue };
            let (Some([c, i, _]), Some([d, j, _])) = (obj.tile_of[t as usize], obj.tile_of[u as usize]) else { continue };
            if a > b || c != d {
                continue;
            }
            let (x, y) = (node_of[&(c, a)], node_of[&(c, b)]);
            if self.edges[c as usize].contains(&[x.min(y), x.max(y)]) {
                constraints.insert([a, b]);
                continue;
            }
            let tl = &self.tilings[c as usize];
            if tl.covers[i as usize] != tl.covers[j as usize] {
                continue;
            }
            let [p, q, r] = obj.triangles[t as usize].map(pos);
            let w = obj.triangles[u as usize].into_iter().find(|&v| v != a && v != b).expect("a third corner");
            let (nt, nu) = (normal(t), normal(u));
            let facing = (0..3).fold(I256::ZERO, |acc, k| acc + I256::mul_i128(nt[k], nu[k])).signum() > 0;
            if facing && orient3d(p, q, r, pos(w)) == 0 {
                union(&mut parent, t, u);
            }
        }
        let groups = (0..len as u32).map(|r| root(&mut parent, r)).collect();
        (groups, constraints)
    }

    /// The facets several objects share: the tiling triangles covered by members of several objects, by their owners'
    /// facets in the representations.
    pub(super) fn shared_facets(&self, objects: &[DraftObject], reps: &[Representation]) -> Vec<SharedFacet> {
        // The owners of each tiling triangle, objects ascending.
        let mut owners: BTreeMap<(u32, u32), Vec<TileOwner>> = BTreeMap::new();
        for (o, (obj, rep)) in objects.iter().zip(reps).enumerate() {
            for (r, tile) in obj.tile_of.iter().enumerate() {
                if let Some([c, i, m]) = *tile {
                    owners.entry((c, i)).or_default().push((o as u32, rep.surface.facet_of[r], m));
                }
            }
        }
        let mut facets: BTreeMap<Vec<FacetOwner>, Vec<[u32; 3]>> = BTreeMap::new();
        for ((c, i), list) in owners {
            if list.len() < 2 {
                continue;
            }
            let cl = &self.clusters[c as usize];
            let way = |m: u32| cl.same_way[m as usize];
            let first = way(list[0].2);
            let key = list.iter().map(|&(o, f, m)| (o, f, way(m) == first)).collect();
            let mut tri = self.tilings[c as usize].triangles[i as usize].map(|v| match cl.nodes[v as usize] {
                Node::Point(p) => p,
                Node::Own { .. } => unreachable!("a corner of a shared triangle lies on two surfaces: it is a point"),
            });
            if !first {
                tri.swap(1, 2);
            }
            facets.entry(key).or_default().push(tri);
        }
        facets.into_iter().map(|(owners, triangles)| SharedFacet { owners, triangles }).collect()
    }
}

/// The intersection curves of a contact scene: the pieces of the crossing segments of each object pair joined at their
/// points into paths (from the points where they do not go on in one way), then the closed ones.
fn curves(graph: &ContactGraph) -> Vec<Curve> {
    let key = |a: u32, b: u32| [a.min(b), a.max(b)];
    let mut pieces: BTreeMap<[u32; 2], BTreeSet<[u32; 2]>> = BTreeMap::new();
    for ch in &graph.segments {
        let set = pieces.entry([ch.tris[0].0, ch.tris[1].0]).or_default();
        set.extend(ch.points.windows(2).map(|w| key(w[0], w[1])));
    }
    let mut out = Vec::new();
    for (objects, set) in pieces {
        let mut at: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for &[a, b] in &set {
            at.entry(a).or_default().push(b);
            at.entry(b).or_default().push(a);
        }
        let starts: Vec<u32> = at.iter().filter(|(_, n)| n.len() != 2).chain(at.iter().filter(|(_, n)| n.len() == 2)).map(|(&p, _)| p).collect();
        let mut used: BTreeSet<[u32; 2]> = BTreeSet::new();
        for start in starts {
            for &next in &at[&start] {
                if !used.insert(key(start, next)) {
                    continue;
                }
                let (mut points, mut cur, mut closed) = (vec![start], next, false);
                loop {
                    if cur == start {
                        closed = true;
                        break;
                    }
                    points.push(cur);
                    if at[&cur].len() != 2 {
                        break;
                    }
                    let Some(&x) = at[&cur].iter().find(|&&x| !used.contains(&key(cur, x))) else { break };
                    used.insert(key(cur, x));
                    cur = x;
                }
                out.push(Curve { objects, points, closed });
            }
        }
    }
    out
}
