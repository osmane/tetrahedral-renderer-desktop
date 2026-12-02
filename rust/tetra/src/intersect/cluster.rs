//! The clusters of the contact arrangement and their planar graphs (T5.10a2b; docs/mimari/kesin-temas.md "4. Eş
//! düzlemli gruplar", "Üçgenin bölünmesi genelleşir").
//!
//! A cluster is a set of facets (K8) of one plane, closed under overlap with positive area; a facet that holds a point
//! of the arrangement and overlaps no other is a cluster of its own. Two coplanar triangles overlap iff no edge line of
//! one leaves the other on its closed outer side (exact in-plane orientations).
//!
//! A cluster's PSLG is what lies on its members, in their plane:
//! - each member's boundary edges, cut at their points, with the member's side;
//! - the pieces of edges of other objects that lie on a member;
//! - the pieces of a member's inner edges that lie on another surface: that surface crosses the member along them (an
//!   inner edge is no constraint in its own plane, but it is a curve there);
//! - the segments of the properly crossing pairs whose triangle lies in a member.
//!
//! Constraints on one line are ordered together; between two consecutive nodes of the line there is an edge if a
//! constraint covers them. The line of an edge is also cut out by its wall (the plane through it parallel to the
//! dominant axis of the cluster's normal), that of a segment by the other triangle's plane: a constraint lies on the
//! line of another iff its two ends lie on that plane. The points in the members that no edge holds and the members'
//! inner vertices are isolated nodes. Nodes are ordered on a line as points are (`graph::across`); two nodes at one
//! place are an inconsistency, since the arrangement has merged every point.

use std::collections::{BTreeMap, BTreeSet};

use super::graph::{ContactGraph, across};
use super::touch::{Loc, cmp_loc, wall};
use super::{EdgeKey, PointKind, Scene, TriKey};
use crate::error::MeshError;
use crate::grid::Point;
use crate::predicates::{I256, Plane, PlaneFrame, orient2d_in_plane, triangle_normal};

/// A facet: its object and its index.
type FacetKey = (u32, u32);

/// The pieces of other objects' edges in each facet's triangles, by their places on the edge.
pub(super) type FacetPieces = BTreeMap<FacetKey, Vec<(EdgeKey, Loc, Loc)>>;

/// A node of a cluster's planar graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Node {
    /// A point of the arrangement (its id).
    Point(u32),
    /// A vertex of a member's object that is no point.
    Own { object: u32, vertex: u32 },
}

/// A constraint edge of a cluster's planar graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PslgEdge {
    /// Its nodes (indices into `Cluster::nodes`), ascending.
    pub ends: [u32; 2],
    /// The members whose boundary it is (indices into `Cluster::members`), ascending, each with whether the member
    /// lies on its left: seen from the tip of the first member's outward normal, along ends[0] -> ends[1].
    pub bounds: Vec<(u32, bool)>,
}

/// The facets of one plane that overlap with positive area and the planar graph of what lies on them (T5.10a2b).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cluster {
    /// The members (object, facet), ascending.
    pub members: Vec<FacetKey>,
    /// Whether each member faces the first one's way.
    pub same_way: Vec<bool>,
    /// The nodes, ascending.
    pub nodes: Vec<Node>,
    /// The constraint edges, ascending by their ends.
    pub edges: Vec<PslgEdge>,
    /// The nodes on no edge, ascending.
    pub isolated: Vec<u32>,
}

/// What the clusters take from the arrangement.
pub(super) struct Input<'a> {
    pub graph: &'a ContactGraph,
    /// The points of each edge (by id) with their places, in order.
    pub edges: &'a BTreeMap<EdgeKey, Vec<(Loc, u32)>>,
    pub pieces: &'a FacetPieces,
    /// The pieces of each facet's inner edges on other surfaces.
    pub own: &'a FacetPieces,
    /// The coplanar triangle pairs of different objects.
    pub coplanar: &'a [[TriKey; 2]],
}

fn inconsistent(what: String) -> MeshError {
    MeshError::new("kesisim-tutarsiz", what)
}

fn find(g: &mut [usize], mut x: usize) -> usize {
    while g[x] != x {
        g[x] = g[g[x]];
        x = g[x];
    }
    x
}

fn union(g: &mut [usize], a: usize, b: usize) {
    let (x, y) = (find(g, a), find(g, b));
    g[x.max(y)] = x.min(y);
}

/// The clusters, ascending by their least member.
pub(super) fn build(scene: &Scene, input: &Input) -> Result<Vec<Cluster>, MeshError> {
    let facet = |(o, t): TriKey| (o, scene.surfaces[o as usize].facet_of[t as usize]);
    let featured: Vec<FacetKey> = input.graph.on_triangle.keys().map(|&t| facet(t)).collect::<BTreeSet<_>>().into_iter().collect();
    let mut parent: Vec<usize> = (0..featured.len()).collect();
    for &[t, u] in input.coplanar {
        if !overlap(scene, t, u) {
            continue;
        }
        match (featured.binary_search(&facet(t)), featured.binary_search(&facet(u))) {
            (Ok(a), Ok(b)) => union(&mut parent, a, b),
            _ => return Err(inconsistent(format!("{} and {} overlap without a point", scene.name_tri(t), scene.name_tri(u)))),
        }
    }
    let mut groups: BTreeMap<usize, Vec<FacetKey>> = BTreeMap::new();
    for (i, f) in featured.iter().enumerate() {
        groups.entry(find(&mut parent, i)).or_default().push(*f);
    }
    // The point at each vertex position.
    let mut point_at: BTreeMap<Point, u32> = BTreeMap::new();
    for (id, names) in input.graph.names.iter().enumerate() {
        for k in names {
            if let PointKind::Vertex { object, vertex } = *k {
                point_at.insert(scene.surfaces[object as usize].vertices[vertex as usize], id as u32);
            }
        }
    }
    groups.into_values().map(|members| cluster(scene, input, &point_at, members)).collect()
}

/// Two coplanar triangles overlap with positive area.
fn overlap(scene: &Scene, t: TriKey, u: TriKey) -> bool {
    let (a, b) = (scene.tri(t), scene.tri(u));
    let frame = PlaneFrame::from_normal(scene.plane(t).normal).expect("non-degenerate triangle");
    let apart = |s: &[Point; 3], r: &[Point; 3]| {
        let turn = orient2d_in_plane(&frame, &s[0], &s[1], &s[2]);
        (0..3).any(|k| r.iter().all(|p| orient2d_in_plane(&frame, &s[k], &s[(k + 1) % 3], p) * turn <= 0))
    };
    !apart(&a, &b) && !apart(&b, &a)
}

/// A constraint before the lines are merged: its nodes in order along it.
struct Run {
    nodes: Vec<Node>,
    /// The normals of two planes whose common line holds the run.
    line: [[i128; 3]; 2],
    /// A plane other than the cluster's that holds the run's line.
    carrier: Plane,
    /// For a member's boundary edge: the member and whether it lies left of nodes[0] -> last.
    bound: Option<(u32, bool)>,
}

fn cluster(scene: &Scene, input: &Input, point_at: &BTreeMap<Point, u32>, members: Vec<FacetKey>) -> Result<Cluster, MeshError> {
    let g = input.graph;
    let surface = |o: u32| scene.surfaces[o as usize];
    let facet = |(o, t): TriKey| (o, surface(o).facet_of[t as usize]);
    let first = |(o, f): FacetKey| (o, surface(o).facets[f as usize].triangles[0]);
    let n_ref = scene.plane(first(members[0])).normal;
    let along_ref = |n: &[i128; 3]| (0..3).fold(I256::ZERO, |acc, i| acc + I256::mul_i128(n[i], n_ref[i])).signum() > 0;
    let same_way: Vec<bool> = members.iter().map(|&m| along_ref(&scene.plane(first(m)).normal)).collect();
    let axis = (0..3).max_by_key(|&i| n_ref[i].unsigned_abs()).unwrap();
    let node = |o: u32, v: u32| point_at.get(&surface(o).vertices[v as usize]).map_or(Node::Own { object: o, vertex: v }, |&p| Node::Point(p));
    let kind = |n: &Node| match *n {
        Node::Point(p) => g.points[p as usize],
        Node::Own { object, vertex } => PointKind::Vertex { object, vertex },
    };
    let edge_wall = |(o, e): EdgeKey| wall(&surface(o).vertices[e[0] as usize], &surface(o).vertices[e[1] as usize], axis);
    // The nodes of an edge from its lower vertex: its ends and its points.
    let edge_nodes = |e: EdgeKey| -> Vec<(Loc, Node)> {
        let mut list = vec![(Loc::Start, node(e.0, e.1[0]))];
        list.extend(input.edges.get(&e).into_iter().flatten().filter(|x| matches!(x.0, Loc::Inner(_))).map(|&(l, p)| (l, Node::Point(p))));
        list.push((Loc::End, node(e.0, e.1[1])));
        list
    };
    let mut runs: Vec<Run> = Vec::new();
    // The members' boundary edges.
    for (m, &(o, f)) in members.iter().enumerate() {
        let s = surface(o);
        for &t in &s.facets[f as usize].triangles {
            let tri = s.triangles[t as usize];
            for k in 0..3 {
                if s.facet_of[s.neighbors[t as usize][k] as usize] == f {
                    continue;
                }
                let (x, y) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
                let e: EdgeKey = (o, [x.min(y), x.max(y)]);
                let [p, q] = e.1.map(|v| s.vertices[v as usize]);
                let left = along_ref(&triangle_normal(&p, &q, &s.vertices[tri[k] as usize]));
                let carrier = edge_wall(e);
                let nodes = edge_nodes(e).into_iter().map(|x| x.1).collect();
                runs.push(Run { nodes, line: [n_ref, carrier.normal], carrier, bound: Some((m as u32, left)) });
            }
        }
    }
    // The pieces of other objects' edges on the members and of the members' inner edges on other surfaces: the
    // stretches between consecutive nodes of an edge that a piece covers.
    let mut on: BTreeMap<EdgeKey, Vec<(Loc, Loc)>> = BTreeMap::new();
    for m in &members {
        for &(e, lo, hi) in input.pieces.get(m).into_iter().flatten().chain(input.own.get(m).into_iter().flatten()) {
            on.entry(e).or_default().push((lo, hi));
        }
    }
    for (e, mut pieces) in on {
        // The pieces in the members' triangles joined across the members' inner edges.
        pieces.sort_by(|x, y| cmp_loc(&x.0, &y.0));
        let mut ranges: Vec<(Loc, Loc)> = Vec::new();
        for (lo, hi) in pieces {
            match ranges.last_mut() {
                Some(last) if cmp_loc(&lo, &last.1).is_le() => {
                    if cmp_loc(&hi, &last.1).is_gt() {
                        last.1 = hi;
                    }
                }
                _ => ranges.push((lo, hi)),
            }
        }
        let list = edge_nodes(e);
        let covered = |i: usize| ranges.iter().any(|(lo, hi)| cmp_loc(lo, &list[i].0).is_le() && cmp_loc(&list[i + 1].0, hi).is_le());
        let carrier = edge_wall(e);
        let mut i = 0;
        while i + 1 < list.len() {
            if !covered(i) {
                i += 1;
                continue;
            }
            let start = i;
            while i + 1 < list.len() && covered(i) {
                i += 1;
            }
            runs.push(Run { nodes: list[start..=i].iter().map(|x| x.1).collect(), line: [n_ref, carrier.normal], carrier, bound: None });
        }
    }
    // The segments whose triangle lies in a member.
    let member_of: BTreeSet<FacetKey> = members.iter().copied().collect();
    for ch in &g.segments {
        for (i, &t) in ch.tris.iter().enumerate() {
            if member_of.contains(&facet(t)) {
                let u = ch.tris[1 - i];
                let nodes = ch.points.iter().map(|&p| Node::Point(p)).collect();
                runs.push(Run { nodes, line: [scene.plane(t).normal, scene.plane(u).normal], carrier: *scene.plane(u), bound: None });
            }
        }
    }
    // The runs on one line.
    let mut group: Vec<usize> = (0..runs.len()).collect();
    for i in 0..runs.len() {
        for j in i + 1..runs.len() {
            if find(&mut group, i) == find(&mut group, j) {
                continue;
            }
            let r = &runs[j];
            if [r.nodes[0], r.nodes[r.nodes.len() - 1]].iter().all(|n| scene.side(&kind(n), &runs[i].carrier) == 0) {
                union(&mut group, i, j);
            }
        }
    }
    let mut lines: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..runs.len() {
        lines.entry(find(&mut group, i)).or_default().push(i);
    }
    let mut edges: BTreeMap<(Node, Node), Vec<(u32, bool)>> = BTreeMap::new();
    for line_runs in lines.values() {
        let r0 = &runs[line_runs[0]];
        let pts: Vec<Node> = line_runs.iter().flat_map(|&i| runs[i].nodes.iter().copied()).collect::<BTreeSet<_>>().into_iter().collect();
        let kinds: Vec<PointKind> = pts.iter().map(kind).collect();
        let planes: Vec<(Plane, i32)> = kinds.iter().map(|k| across(scene, k, [&r0.line[0], &r0.line[1]])).collect();
        let cmp = |i: usize, j: usize| 0.cmp(&(scene.side(&kinds[j], &planes[i].0) * planes[i].1));
        let mut order: Vec<usize> = (0..pts.len()).collect();
        order.sort_by(|&i, &j| cmp(i, j));
        if let Some(w) = order.windows(2).find(|w| cmp(w[0], w[1]).is_eq()) {
            return Err(inconsistent(format!("{} and {} are at one place", scene.name_point(&kinds[w[0]]), scene.name_point(&kinds[w[1]]))));
        }
        let sorted: Vec<Node> = order.iter().map(|&i| pts[i]).collect();
        let pos: BTreeMap<Node, usize> = sorted.iter().enumerate().map(|(i, n)| (*n, i)).collect();
        let mut cover: Vec<Option<Vec<(u32, bool)>>> = vec![None; sorted.len() - 1];
        for &ri in line_runs {
            let r = &runs[ri];
            let (a, b) = (pos[&r.nodes[0]], pos[&r.nodes[r.nodes.len() - 1]]);
            for c in &mut cover[a.min(b)..a.max(b)] {
                let bounds = c.get_or_insert_with(Vec::new);
                if let Some((m, left)) = r.bound {
                    bounds.push((m, left == (a < b)));
                }
            }
        }
        for (k, c) in cover.iter().enumerate() {
            let Some(bounds) = c else { continue };
            let (x, y) = (sorted[k], sorted[k + 1]);
            let (key, flip) = if x < y { ((x, y), false) } else { ((y, x), true) };
            edges.entry(key).or_default().extend(bounds.iter().map(|&(m, l)| (m, l != flip)));
        }
    }
    // The nodes: those of the edges, the points in the members and the members' inner vertices.
    let on_edges: BTreeSet<Node> = edges.keys().flat_map(|&(a, b)| [a, b]).collect();
    let mut all = on_edges.clone();
    for &(o, f) in &members {
        let s = surface(o);
        for &t in &s.facets[f as usize].triangles {
            all.extend(g.on_triangle.get(&(o, t)).into_iter().flatten().map(|&p| Node::Point(p)));
            for &v in &s.triangles[t as usize] {
                if s.umbrella(v).iter().all(|&u| s.facet_of[u as usize] == f) {
                    all.insert(node(o, v));
                }
            }
        }
    }
    let nodes: Vec<Node> = all.into_iter().collect();
    let index = |n: &Node| nodes.binary_search(n).expect("a node") as u32;
    let edges = edges
        .into_iter()
        .map(|((a, b), mut bounds)| {
            bounds.sort_unstable();
            bounds.dedup();
            PslgEdge { ends: [index(&a), index(&b)], bounds }
        })
        .collect();
    let isolated = nodes.iter().filter(|n| !on_edges.contains(n)).map(index).collect();
    Ok(Cluster { members, same_way, nodes, edges, isolated })
}
