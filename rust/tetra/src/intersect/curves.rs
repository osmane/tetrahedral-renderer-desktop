//! The exact arrangement of the intersection curves (docs/mimari/ic-ice-gecme.md "3. Kesin kesişim düzenlemesi"):
//! crossing triangle pairs and their ends, the intersection points on each edge in order, the triple points, the
//! points along each crossing segment and the closed curves. Everything here is combinatorial and exact: orient3d of
//! input points and the implicit predicates of `predicates::implicit`; nothing depends on the intersection grid. A
//! scene with an exact contact (a zero sign that is no transversal crossing, or two points at one place) has no such
//! arrangement: it is built with contacts (`graph`, docs/mimari/kesin-temas.md "4.").

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use super::pair::{End, classify};
use super::{Curve, PointKind, Scene, TriKey};
use crate::error::MeshError;
use crate::predicates::plane_det;

/// The common segment of two crossing triangles of different objects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// The triangles, the lower object first.
    pub tris: [TriKey; 2],
    /// Its points (ids into `Arrangement::points`) from one end to the other, the triple points between them.
    pub chain: Vec<u32>,
    /// The chain runs along d = n_0 x n_1 (the normals of `tris`); only meaningful with triple points.
    pub along: bool,
}

/// The combinatorial arrangement.
#[derive(Clone, Debug, Default)]
pub struct Combinatorics {
    pub points: Vec<PointKind>,
    pub segments: Vec<Segment>,
    /// The segments of each cut triangle, ascending.
    pub by_triangle: BTreeMap<TriKey, Vec<u32>>,
    /// The points on each edge (object, its vertices ascending) in order from the lower vertex.
    pub on_edge: BTreeMap<(u32, [u32; 2]), Vec<u32>>,
    pub curves: Vec<Curve>,
}

/// A crossing triangle pair (the lower object first) and the keys of its two ends.
type Crossing = ([TriKey; 2], [PointKind; 2]);

/// The arrangement of a scene without contacts; None if two objects touch. Errors: `kesisim-tutarsiz` (a point of a
/// curve without two pieces, never expected).
pub fn arrange(scene: &Scene) -> Result<Option<Combinatorics>, MeshError> {
    let Some(raw) = crossings(scene) else { return Ok(None) };
    let Some(on_edge_keys) = order_on_edges(scene, &raw) else { return Ok(None) };
    let by_pair: BTreeMap<[TriKey; 2], usize> = raw.iter().enumerate().map(|(i, s)| (s.0, i)).collect();
    let mut by_triangle: BTreeMap<TriKey, Vec<u32>> = BTreeMap::new();
    for (i, (tris, _)) in raw.iter().enumerate() {
        for t in tris {
            by_triangle.entry(*t).or_default().push(i as u32);
        }
    }
    let Some(triples) = triple_points(scene, &raw, &by_pair, &by_triangle) else { return Ok(None) };

    // Point ids: the sorted keys.
    let mut keys: BTreeSet<PointKind> = raw.iter().flat_map(|(_, ends)| ends.iter().copied()).collect();
    keys.extend(triples.iter().map(|&t| PointKind::Triple { triangles: t }));
    let points: Vec<PointKind> = keys.into_iter().collect();
    let id = |k: &PointKind| points.binary_search(k).expect("a known point") as u32;
    let on_edge = on_edge_keys.into_iter().map(|(e, ks)| (e, ks.iter().map(&id).collect())).collect();

    // The triple points of each segment, in order along it.
    let mut on_segment: BTreeMap<[TriKey; 2], Vec<[TriKey; 3]>> = BTreeMap::new();
    for t in &triples {
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            on_segment.entry([t[i], t[j]]).or_default().push(*t);
        }
    }
    let mut segments = Vec::with_capacity(raw.len());
    for (tris, ends) in &raw {
        let mut on = on_segment.remove(tris).unwrap_or_default();
        let third = |t: &[TriKey; 3]| *t.iter().find(|k| !tris.contains(k)).unwrap();
        let (n0, n1) = (scene.plane(tris[0]).normal, scene.plane(tris[1]).normal);
        // det(n_0, n_1, n_c): the sign of d . n_c for the plane of a triple point's third triangle.
        let dir = |c: TriKey| plane_det(&n0, &n1, &scene.plane(c).normal);
        let mut tie = false;
        on.sort_by(|p, q| {
            // q comes after p along d iff q's side of p's third plane times d . n_c is positive.
            let c = third(p);
            let s = scene.side(&PointKind::Triple { triangles: *q }, scene.plane(c)) * dir(c);
            tie |= s == 0 && p != q;
            0.cmp(&s)
        });
        if tie {
            // Two triple points coincide.
            return Ok(None);
        }
        let mut chain = vec![id(&ends[0])];
        let mut along = true;
        if let Some(first) = on.first() {
            let c = third(first);
            // The first end comes before the first triple point along d iff its side of that plane times d . n_c is
            // negative (it is not zero: triple points lie strictly inside their segments).
            along = scene.side(&ends[0], scene.plane(c)) * dir(c) < 0;
            if !along {
                on.reverse();
            }
        }
        chain.extend(on.iter().map(|t| id(&PointKind::Triple { triangles: *t })));
        chain.push(id(&ends[1]));
        segments.push(Segment { tris: *tris, chain, along });
    }
    let curves = curves(&points, &segments, scene)?;
    Ok(Some(Combinatorics { points, segments, by_triangle, on_edge, curves }))
}

/// Every crossing triangle pair of different objects with the keys of its two ends, sorted by the pair; None at a
/// contact of two triangles.
fn crossings(scene: &Scene) -> Option<Vec<Crossing>> {
    let mut out = Vec::new();
    let mut found = Vec::new();
    for (a, b) in scene.object_pairs() {
        // The object with fewer triangles queries the other's tree.
        let (sa, sb) = (scene.surfaces[a as usize], scene.surfaces[b as usize]);
        let (query, tree) = if sa.triangles.len() <= sb.triangles.len() { (a, b) } else { (b, a) };
        let mut pairs = Vec::new();
        for t in 0..scene.surfaces[query as usize].triangles.len() as u32 {
            found.clear();
            scene.trees[tree as usize].query(scene.trees[query as usize].item_box(t), &mut found);
            pairs.extend(found.iter().map(|&u| if query == a { (t, u) } else { (u, t) }));
        }
        pairs.sort_unstable();
        for (t, u) in pairs {
            let (ka, kb) = ((a, t), (b, u));
            match classify(&scene.tri(ka), &scene.tri(kb)) {
                Ok(None) => {}
                Ok(Some(ends)) => out.push(([ka, kb], ends.map(|e| end_key(scene, ka, kb, e)))),
                Err(_) => return None,
            }
        }
    }
    out.sort_unstable();
    Some(out)
}

/// The key of an end of a crossing: the edge of one triangle and the other triangle.
fn end_key(scene: &Scene, a: TriKey, b: TriKey, e: End) -> PointKind {
    let ((eo, et), (to, tt)) = if e.first { (a, b) } else { (b, a) };
    let v = scene.surfaces[eo as usize].triangles[et as usize];
    let (x, y) = (v[e.edge], v[(e.edge + 1) % 3]);
    PointKind::EdgeTriangle { edge_object: eo, edge: [x.min(y), x.max(y)], tri_object: to, triangle: tt }
}

/// An edge: its object and its vertices ascending.
type EdgeKey = (u32, [u32; 2]);

/// The intersection points of each edge in order from its lower vertex; None if two are equal (a contact: two curves
/// through one point of an edge).
fn order_on_edges(scene: &Scene, raw: &[Crossing]) -> Option<BTreeMap<EdgeKey, Vec<PointKind>>> {
    let mut on_edge: BTreeMap<EdgeKey, BTreeSet<PointKind>> = BTreeMap::new();
    for (_, ends) in raw {
        for k in ends {
            if let PointKind::EdgeTriangle { edge_object, edge, .. } = *k {
                on_edge.entry((edge_object, edge)).or_default().insert(*k);
            }
        }
    }
    let mut out = BTreeMap::new();
    for (edge, set) in on_edge {
        let mut list: Vec<PointKind> = set.into_iter().collect();
        let lpis: BTreeMap<PointKind, crate::predicates::Lpi> = list.iter().map(|k| (*k, scene.lpi(k))).collect();
        list.sort_by(|p, q| lpis[p].cmp_along(&lpis[q]));
        if list.windows(2).any(|w| lpis[&w[0]].cmp_along(&lpis[&w[1]]) == Ordering::Equal) {
            return None;
        }
        out.insert(edge, list);
    }
    Some(out)
}

/// The triple points: triangles of three objects whose three planes meet at a point inside all three. For triangles
/// A, B, C (objects ascending) crossing pairwise, the point lies in the open segment A ∩ B iff the ends of that segment
/// lie strictly on two sides of C's plane, and in the open triangle C iff the ends of A ∩ C lie strictly on two sides
/// of B's plane. An end on the plane while the other end is not strictly on the same side is a contact (None); so are
/// three planes through one line (conservatively).
fn triple_points(
    scene: &Scene,
    raw: &[Crossing],
    by_pair: &BTreeMap<[TriKey; 2], usize>,
    by_triangle: &BTreeMap<TriKey, Vec<u32>>,
) -> Option<Vec<[TriKey; 3]>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (&t, segs) in by_triangle {
        for (i, &s1) in segs.iter().enumerate() {
            for &s2 in &segs[i + 1..] {
                let other = |s: u32| *raw[s as usize].0.iter().find(|k| **k != t).unwrap();
                let (u, v) = (other(s1), other(s2));
                if u.0 == v.0 {
                    continue;
                }
                let pair = if u < v { [u, v] } else { [v, u] };
                if !by_pair.contains_key(&pair) {
                    continue;
                }
                let mut key = [t, u, v];
                key.sort_unstable();
                if !seen.insert(key) {
                    continue;
                }
                let [a, b, c] = key;
                let sides = |seg: [TriKey; 2], plane: TriKey| raw[by_pair[&seg]].1.map(|e| scene.side(&e, scene.plane(plane)));
                let (h, k) = (sides([a, b], c), sides([a, c], b));
                let apart = |s: [i32; 2]| s[0] * s[1] > 0;
                if apart(h) || apart(k) {
                    continue;
                }
                if h[0] * h[1] < 0 && k[0] * k[1] < 0 {
                    out.push(key);
                } else {
                    return None;
                }
            }
        }
    }
    Some(out)
}

/// The closed curves of each object pair: the pieces of its segments between consecutive points, joined at the points.
/// Every point has two pieces in each curve through it.
fn curves(points: &[PointKind], segments: &[Segment], scene: &Scene) -> Result<Vec<Curve>, MeshError> {
    let mut by_objects: BTreeMap<[u32; 2], Vec<[u32; 2]>> = BTreeMap::new();
    for s in segments {
        let pieces = by_objects.entry([s.tris[0].0, s.tris[1].0]).or_default();
        pieces.extend(s.chain.windows(2).map(|w| [w[0], w[1]]));
    }
    let mut out = Vec::new();
    for (objects, pieces) in by_objects {
        let mut at: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, p) in pieces.iter().enumerate() {
            at.entry(p[0]).or_default().push(i);
            at.entry(p[1]).or_default().push(i);
        }
        if let Some((&p, list)) = at.iter().find(|(_, list)| list.len() != 2) {
            return Err(MeshError::new(
                "kesisim-tutarsiz",
                format!("objects {objects:?}: {} has {} curve pieces", scene.name_point(&points[p as usize]), list.len()),
            ));
        }
        let mut used = vec![false; pieces.len()];
        for &start in at.keys() {
            let Some(&first) = at[&start].iter().find(|&&i| !used[i]) else { continue };
            let mut cycle = vec![start];
            let (mut node, mut piece) = (start, first);
            loop {
                used[piece] = true;
                node = if pieces[piece][0] == node { pieces[piece][1] } else { pieces[piece][0] };
                if node == start {
                    break;
                }
                cycle.push(node);
                piece = *at[&node].iter().find(|&&i| !used[i]).expect("two pieces at every point");
            }
            out.push(Curve { objects, points: cycle, closed: true });
        }
    }
    Ok(out)
}
