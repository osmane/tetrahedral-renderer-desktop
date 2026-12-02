//! The gap at a crossing (T6.19a; docs/mimari/yarik.md "3. Yarığın sınırı", "4. Kesin kararlar"): instead of the
//! curve two crossing surfaces share, one of them is left open around it. This module decides whether two surfaces
//! cross and builds the open surface; it does not know the mesh, and its output is a pure function of the posed
//! surfaces.
//!
//! The object with the gap keeps its triangles that meet no wall (a triangle of another surface). A triangle that
//! meets one is cut: with level 0 it is left out whole; with level d it is split at the midpoints of its edges, the
//! cells that meet no wall stay and the others are split again, down to level d, where they are left out. Every kept
//! point is a grid point in its triangle's plane (posed vertices are multiples of 2^16, d is at most 16): nothing is
//! rounded and nothing bends. "Meets" is the exact test of two closed triangles on grid points (K7), so the kept
//! surface and the walls are disjoint closed sets.
//!
//! A kept triangle with a vertex of a neighbouring cell inside one of its edges is cut into triangles at it. The
//! facets are the object's facets as far as their kept triangles stay edge-connected. An edge with one triangle is
//! the open boundary: a constraint edge with one wing (`SurfaceSegment::OPEN`).

use std::collections::BTreeMap;

use super::bvh::{Aabb, Bvh};
use super::pair::{classify, meet_properly};
use crate::grid::{MAX_DEPTH, Point};
use crate::predicates::{PlaneFrame, triangle_normal};
use crate::surface::{Surface, SurfaceCache, SurfaceFacet, SurfaceSegment};

pub(super) type Tri = [Point; 3];

pub(super) fn corners(s: &Surface, t: usize) -> Tri {
    s.triangles[t].map(|v| s.vertices[v as usize])
}

/// Two closed triangles have a point in common (exact): they share a corner, or without one they do not stay apart.
pub(super) fn touch(c: &Tri, u: &Tri) -> bool {
    c.iter().any(|p| u.contains(p)) || !meet_properly(c, u)
}

/// The triangles of some surfaces in a box tree.
struct Walls {
    triangles: Vec<Tri>,
    tree: Bvh,
}

impl Walls {
    fn of(surfaces: &[&Surface]) -> Self {
        let triangles: Vec<Tri> = surfaces.iter().flat_map(|s| (0..s.triangles.len()).map(move |t| corners(s, t))).collect();
        let tree = Bvh::new(triangles.iter().map(|t| Aabb::of(t)).collect());
        Self { triangles, tree }
    }

    /// Whether the closed triangle meets a wall.
    fn meet(&self, c: &Tri, found: &mut Vec<u32>) -> bool {
        found.clear();
        self.tree.query(&Aabb::of(c), found);
        found.iter().any(|&u| touch(c, &self.triangles[u as usize]))
    }
}

/// Whether two closed surfaces cross transversally somewhere (docs/mimari/ic-ice-gecme.md "3. Üçgen çifti"): a
/// triangle of one and a triangle of the other whose common part is a segment with its ends on an edge of one inside
/// the other. Contacts alone are no crossing. Exact; costs the triangle pairs whose boxes meet, and b's box tree at its
/// first use.
pub fn crosses(a: &Surface, b: &Surface) -> bool {
    let Some(tree) = near_tree(a, b) else { return false };
    let mut found = Vec::new();
    (0..a.triangles.len()).any(|t| {
        let c = corners(a, t);
        found.clear();
        tree.query(&Aabb::of(&c), &mut found);
        found.iter().any(|&u| matches!(classify(&c, &corners(b, u as usize)), Ok(Some(_))))
    })
}

/// The box tree of b (kept with it, `Surface::tree`; docs/mimari/yarik-zarfi.md "14.3") if a and b have triangles and
/// their boxes meet.
fn near_tree<'a>(a: &Surface, b: &'a Surface) -> Option<&'a Bvh> {
    if a.triangles.is_empty() || b.triangles.is_empty() {
        return None;
    }
    let tree = b.tree();
    tree.bounds().is_some_and(|bounds| Aabb::of(&a.vertices).meets(bounds)).then_some(tree)
}

/// Whether two closed surfaces have a point in common: they touch or cross (K66: a pair with an open surface in it).
/// Exact; costs the triangle pairs whose boxes meet, and b's box tree at its first use.
pub fn meets(a: &Surface, b: &Surface) -> bool {
    let Some(tree) = near_tree(a, b) else { return false };
    let mut found = Vec::new();
    (0..a.triangles.len()).any(|t| {
        let c = corners(a, t);
        found.clear();
        tree.query(&Aabb::of(&c), &mut found);
        found.iter().any(|&u| touch(&c, &corners(b, u as usize)))
    })
}

/// An object's surface with a gap along the surfaces it meets (`gapped`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gapped {
    /// The open surface: the object's vertices that a kept triangle uses, in the order the triangles first use them,
    /// with the corners of the kept cells among them (`source` is `u32::MAX` for these); the facets lie in the
    /// object's facets; an edge of the open boundary is a segment with one wing. It has no umbrellas. Without a
    /// triangle if nothing of the object is left.
    pub surface: Surface,
    /// The triangle of the whole surface each triangle lies in.
    pub from: Vec<u32>,
    /// The facet of the whole surface each facet lies in.
    pub facet_from: Vec<u32>,
    /// The triangles of the whole surface that meet a wall, ascending.
    pub cut: Vec<u32>,
    /// The edges of the open boundary.
    pub open: u32,
}

/// The exact midpoint of two grid points of a posed triangle (the level never goes below the grid).
fn midpoint(a: &Point, b: &Point) -> Point {
    [0, 1, 2].map(|k| {
        debug_assert!((a[k] + b[k]) % 2 == 0, "a cell below the grid");
        (a[k] + b[k]) / 2
    })
}

/// x strictly inside the segment ab: its place along it (exact), or None.
pub(super) fn between(a: &Point, b: &Point, x: &Point) -> Option<i128> {
    if (0..3).any(|k| x[k] < a[k].min(b[k]) || x[k] > a[k].max(b[k])) {
        return None;
    }
    let d = [0, 1, 2].map(|k| (b[k] - a[k]) as i128);
    let e = [0, 1, 2].map(|k| (x[k] - a[k]) as i128);
    let cross = [d[1] * e[2] - d[2] * e[1], d[2] * e[0] - d[0] * e[2], d[0] * e[1] - d[1] * e[0]];
    let (along, length): (i128, i128) = ((0..3).map(|k| d[k] * e[k]).sum(), (0..3).map(|k| d[k] * d[k]).sum());
    (cross == [0; 3] && along > 0 && along < length).then_some(along)
}

/// A convex polygon with vertices inside its edges (counterclockwise in the frame) as triangles without a point
/// inside: an ear is cut at a strict corner whose chord holds no other vertex. Such a corner is there while more than
/// three vertices are left: a corner next to a vertex inside an edge, or any corner of a strictly convex polygon.
fn ears(polygon: &[u32], positions: &[Point], frame: &PlaneFrame) -> Vec<[u32; 3]> {
    let turn = |a: u32, b: u32, c: u32| {
        let [a, b, c] = [a, b, c].map(|v| frame.project(&positions[v as usize]));
        ((b[0] - a[0]) as i128 * (c[1] - a[1]) as i128 - (b[1] - a[1]) as i128 * (c[0] - a[0]) as i128).signum()
    };
    let mut left = polygon.to_vec();
    let mut out = Vec::with_capacity(polygon.len() - 2);
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
            turn(a, b, c) > 0 && left.iter().all(|&v| v == a || v == b || v == c || turn(a, c, v) != 0)
        });
        let i = ear.expect("a convex polygon has an ear");
        out.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
        left.remove(i);
    }
    debug_assert!(turn(left[0], left[1], left[2]) > 0, "the last ear is a triangle");
    out.push([left[0], left[1], left[2]]);
    out
}

fn root(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        parent[x as usize] = parent[parent[x as usize] as usize];
        x = parent[x as usize];
    }
    x
}

/// The surface of an object with a gap along `walls`, the surfaces it is kept clear of, at a level (0: the cut
/// triangles are left out whole; d up to 16: the cells of their midpoint lattice at level d that meet a wall are). A
/// pure function of the surfaces. Costs the object's triangles, a query of the walls' box tree for each and for each
/// cell looked at, and for a cut triangle the square of its kept cells (the vertices inside their edges).
pub fn gapped(whole: &Surface, walls: &[&Surface], level: u32) -> Gapped {
    let level = level.min(MAX_DEPTH);
    let walls = Walls::of(walls);
    let mut found = Vec::new();
    let own = whole.vertices.len() as u32;
    let mut vertex: BTreeMap<Point, u32> = whole.vertices.iter().enumerate().map(|(v, p)| (*p, v as u32)).collect();
    let mut positions = whole.vertices.clone();
    // The kept triangles on `positions`, each with the triangle of the whole surface it lies in; and the cell corners
    // each cut triangle's cells use.
    let mut kept: Vec<([u32; 3], u32)> = Vec::new();
    let mut cut = Vec::new();
    let mut corners_in: Vec<Vec<u32>> = vec![Vec::new(); whole.triangles.len()];
    for (t, cell_corners) in corners_in.iter_mut().enumerate() {
        let c = corners(whole, t);
        if !walls.meet(&c, &mut found) {
            kept.push((whole.triangles[t], t as u32));
            continue;
        }
        cut.push(t as u32);
        let mut stack = vec![(c, 0u32)];
        while let Some((c, depth)) = stack.pop() {
            if !walls.meet(&c, &mut found) {
                let ids = c.map(|p| {
                    *vertex.entry(p).or_insert_with(|| {
                        positions.push(p);
                        (positions.len() - 1) as u32
                    })
                });
                cell_corners.extend(ids.into_iter().filter(|&v| v >= own));
                kept.push((ids, t as u32));
            } else if depth < level {
                let m = [0, 1, 2].map(|k| midpoint(&c[k], &c[(k + 1) % 3]));
                stack.extend([[c[0], m[0], m[2]], [m[0], c[1], m[1]], [m[2], m[1], c[2]], m].map(|x| (x, depth + 1)));
            }
        }
        cell_corners.sort_unstable();
        cell_corners.dedup();
    }
    // A cell corner strictly inside an edge of a kept triangle cuts the triangle: it is a corner of a cell of the
    // same triangle or of the one across that edge.
    let (mut triangles, mut from) = (Vec::new(), Vec::new());
    let mut near: Vec<u32> = Vec::new();
    for (tri, source) in kept {
        near.clear();
        near.extend(&corners_in[source as usize]);
        // An open surface has no triangle across its open boundary.
        for &n in whole.neighbors[source as usize].iter().filter(|&&n| n != u32::MAX) {
            near.extend(&corners_in[n as usize]);
        }
        near.sort_unstable();
        near.dedup();
        let mut polygon = Vec::new();
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            polygon.push(a);
            let mut on: Vec<(i128, u32)> = near
                .iter()
                .filter(|&&v| v != a && v != b)
                .filter_map(|&v| between(&positions[a as usize], &positions[b as usize], &positions[v as usize]).map(|at| (at, v)))
                .collect();
            on.sort_unstable();
            polygon.extend(on.into_iter().map(|(_, v)| v));
        }
        if polygon.len() == 3 {
            triangles.push(tri);
            from.push(source);
            continue;
        }
        let [a, b, c] = corners(whole, source as usize);
        let frame = PlaneFrame::from_normal(triangle_normal(&a, &b, &c)).expect("prepared triangles are not degenerate");
        for t in ears(&polygon, &positions, &frame) {
            triangles.push(t);
            from.push(source);
        }
    }
    let g = assemble(whole, &positions, own, triangles, from, cut);
    debug_assert!((0..g.surface.triangles.len()).all(|t| !walls.meet(&corners(&g.surface, t), &mut found)), "a kept triangle meets a wall");
    g
}

/// The open surface of the kept triangles of an object (on `positions`, of which the first `own` are the object's
/// vertices), each with the triangle of the whole surface it lies in: the vertices the triangles use, in the order
/// they first use them; the vertex table without a neighbour across the open boundary; the facets, as far as kept
/// triangles of one facet of the whole surface share edges; the segments of the facet boundaries and of the open
/// boundary. Shared by the cell boundary and the envelope boundary (`intersect::enveloped`).
pub(super) fn assemble(whole: &Surface, positions: &[Point], own: u32, mut triangles: Vec<[u32; 3]>, from: Vec<u32>, cut: Vec<u32>) -> Gapped {
    // The vertices in use, in the order the triangles first use them.
    let mut id = vec![u32::MAX; positions.len()];
    let mut vertices: Vec<Point> = Vec::new();
    let mut source = Vec::new();
    for tri in &mut triangles {
        for v in tri.iter_mut() {
            if id[*v as usize] == u32::MAX {
                id[*v as usize] = vertices.len() as u32;
                vertices.push(positions[*v as usize]);
                source.push(if *v < own { whole.source[*v as usize] } else { u32::MAX });
            }
            *v = id[*v as usize];
        }
    }
    let vertex_of = whole.vertex_of.iter().map(|&v| if v == u32::MAX { u32::MAX } else { id[v as usize] }).collect();
    let n = triangles.len();
    let mut by_edge: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for (t, tri) in triangles.iter().enumerate() {
        for k in 0..3 {
            let twice = by_edge.insert((tri[k], tri[(k + 1) % 3]), t as u32);
            debug_assert!(twice.is_none(), "an edge runs the same way in two kept triangles");
        }
    }
    // The vertex table, without a neighbour across the open boundary; and the facets: the kept triangles of one facet
    // of the whole surface, as far as they share edges.
    let facet_of_whole = |t: u32| whole.facet_of[from[t as usize] as usize];
    let mut neighbors = vec![[u32::MAX; 3]; n];
    let mut opposite = vec![[u32::MAX; 3]; n];
    let mut group: Vec<u32> = (0..n as u32).collect();
    for (t, tri) in triangles.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
            let Some(&u) = by_edge.get(&(b, a)) else { continue };
            neighbors[t][k] = u;
            opposite[t][k] = triangles[u as usize].into_iter().find(|&v| v != a && v != b).expect("a triangle has a third corner");
            if facet_of_whole(t as u32) == facet_of_whole(u) {
                let (x, y) = (root(&mut group, t as u32), root(&mut group, u));
                group[x.max(y) as usize] = x.min(y);
            }
        }
    }
    let mut facet_of = vec![0u32; n];
    let mut facets: Vec<SurfaceFacet> = Vec::new();
    let mut facet_from = Vec::new();
    let mut of_root: BTreeMap<u32, u32> = BTreeMap::new();
    for t in 0..n as u32 {
        let r = root(&mut group, t);
        let f = *of_root.entry(r).or_insert_with(|| {
            let w = &whole.facets[facet_of_whole(t) as usize];
            facets.push(SurfaceFacet { normal: w.normal, offset: w.offset, triangles: Vec::new() });
            facet_from.push(facet_of_whole(t));
            (facets.len() - 1) as u32
        });
        facet_of[t as usize] = f;
        facets[f as usize].triangles.push(t);
    }
    let mut segments = Vec::new();
    let mut open = 0;
    for (&(a, b), &t) in &by_edge {
        match by_edge.get(&(b, a)) {
            Some(&u) => {
                let (f, g) = (facet_of[t as usize], facet_of[u as usize]);
                if a < b && f != g {
                    segments.push(SurfaceSegment { vertices: [a, b], facets: [f.min(g), f.max(g)] });
                }
            }
            None => {
                open += 1;
                segments.push(SurfaceSegment { vertices: [a.min(b), a.max(b)], facets: [facet_of[t as usize], SurfaceSegment::OPEN] });
            }
        }
    }
    segments.sort_unstable_by_key(|s| s.vertices);
    let surface = Surface {
        source,
        vertex_of,
        input_triangle: from.iter().map(|&t| whole.input_triangle[t as usize]).collect(),
        neighbors,
        opposite,
        umbrella_start: vec![0; vertices.len() + 1],
        umbrellas: Vec::new(),
        cache: SurfaceCache::default(),
        vertices,
        triangles,
        facet_of,
        facets,
        segments,
    };
    Gapped { surface, from, facet_from, cut, open }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::grid::{Q, S, SceneMap};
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

    fn area2(s: &Surface) -> f64 {
        (0..s.triangles.len())
            .map(|t| {
                let [a, b, c] = corners(s, t);
                let n = triangle_normal(&a, &b, &c).map(|x| x as f64);
                (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
            })
            .sum()
    }

    #[test]
    fn crossing_is_told_from_touching_and_apart() {
        let a = cuboid([-2.0; 3], [2.0; 3]);
        // Sunk into a's top, standing on it, and above it.
        let sunk = cuboid([-1.0, -1.0, 1.0], [1.0, 1.0, 4.0]);
        let standing = cuboid([-1.0, -1.0, 2.0], [1.0, 1.0, 4.0]);
        let above = cuboid([-1.0, -1.0, 3.0], [1.0, 1.0, 4.0]);
        assert!(crosses(&a, &sunk) && crosses(&sunk, &a));
        assert!(!crosses(&a, &standing) && !crosses(&standing, &a));
        assert!(!crosses(&a, &above));
        // One inside the other: no surface meets the other.
        assert!(!crosses(&a, &cuboid([-1.0; 3], [1.0; 3])));
    }

    #[test]
    fn the_gap_leaves_an_open_surface_clear_of_the_wall() {
        let wall = cuboid([-2.0; 3], [2.0; 3]);
        let whole = cuboid([-1.0, -1.0, 1.0], [1.0, 1.0, 4.0]);
        let walls = Walls::of(&[&wall]);
        let mut found = Vec::new();
        let mut kept = Vec::new();
        for level in [0, 1, 3, 6] {
            let g = gapped(&whole, &[&wall], level);
            let s = &g.surface;
            // The four sides are cut; the top and the bottom stay whole.
            assert_eq!(g.cut.len(), 8, "level {level}");
            assert!(s.triangles.len() >= 4 && g.open > 0, "level {level}");
            assert!((0..s.triangles.len()).all(|t| !walls.meet(&corners(s, t), &mut found)), "level {level}: a kept triangle meets the wall");
            // Every triangle lies in the plane of its facet, and its facet in the facet it comes from.
            for (t, tri) in s.triangles.iter().enumerate() {
                let f = &s.facets[s.facet_of[t] as usize];
                assert!(tri.iter().all(|&v| (0..3).map(|i| f.normal[i] * s.vertices[v as usize][i] as i128).sum::<i128>() == f.offset));
                assert_eq!(whole.facet_of[g.from[t] as usize], g.facet_from[s.facet_of[t] as usize]);
            }
            // An open segment has one triangle, every other edge two that run opposite ways.
            let mut uses: BTreeMap<(u32, u32), u32> = BTreeMap::new();
            for tri in &s.triangles {
                for k in 0..3 {
                    *uses.entry((tri[k], tri[(k + 1) % 3])).or_default() += 1;
                }
            }
            assert!(uses.values().all(|&n| n == 1));
            let open: BTreeSet<[u32; 2]> = s.segments.iter().filter(|g| g.is_open()).map(|g| g.vertices).collect();
            assert_eq!(open.len() as u32, g.open);
            for &(a, b) in uses.keys() {
                assert_eq!(uses.contains_key(&(b, a)), !open.contains(&[a.min(b), a.max(b)]), "level {level}: edge ({a}, {b})");
            }
            // The object's own vertices keep their input names; the cell corners have none.
            for (v, &name) in s.source.iter().enumerate() {
                match name {
                    u32::MAX => assert!(!whole.vertices.contains(&s.vertices[v]), "level {level}"),
                    name => assert_eq!(whole.vertices[whole.vertex_of[name as usize] as usize], s.vertices[v]),
                }
            }
            assert!(s.vertices.iter().all(|p| p.iter().all(|&c| c > 0 && c < S && c % (Q >> level.min(16)) == 0)));
            kept.push(area2(s));
        }
        // A finer level keeps more of the object.
        assert!(kept.windows(2).all(|w| w[0] < w[1]), "{kept:?}");
        assert!(*kept.last().unwrap() < area2(&whole));
        // The same surfaces give the same surface, and no wall gives the whole one back.
        assert_eq!(gapped(&whole, &[&wall], 3), gapped(&whole, &[&wall], 3));
        let free = gapped(&whole, &[], 3);
        assert!(free.cut.is_empty() && free.open == 0 && free.surface.triangles.len() == whole.triangles.len());
    }

    /// A square in the plane z = `z` from -`half` to `half`, as four triangles about its centre (an open surface).
    fn square(half: f64, z: f64) -> Surface {
        let map = SceneMap::from_points(&[[-8.0; 3], [8.0; 3]]).unwrap();
        let positions = vec![[-half, -half, z], [half, -half, z], [half, half, z], [-half, half, z], [0.0, 0.0, z]];
        let triangles = vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]];
        let prepared = prepare(&map, &ObjectInput { name: "square".into(), positions, triangles });
        std::sync::Arc::unwrap_or_clone(prepared.surface.expect("a square is a valid open surface"))
    }

    #[test]
    fn an_open_surface_meets_and_takes_a_gap() {
        // K66: a square meets a box it cuts and one standing on it, not one above it; cut by the box, the square
        // keeps its open boundary and gets a gap along the box's sides, clear of the box.
        let plane = square(4.0, 0.0);
        let through = cuboid([-1.0, -0.5, -1.0], [1.0, 1.5, 1.0]);
        let standing = cuboid([-1.0, -0.5, 0.0], [1.0, 1.5, 1.0]);
        let above = cuboid([-1.0, -0.5, 0.5], [1.0, 1.5, 1.0]);
        assert!(meets(&plane, &through) && meets(&through, &plane) && meets(&plane, &standing) && meets(&standing, &plane));
        assert!(!meets(&plane, &above) && !meets(&above, &plane));
        assert!(crosses(&plane, &through) && !crosses(&plane, &standing));
        let walls = Walls::of(&[&through]);
        let mut found = Vec::new();
        for level in [0, 2, 4] {
            let g = gapped(&plane, &[&through], level);
            let s = &g.surface;
            assert!(g.open > 4 || level == 0, "level {level}: the square's boundary and the gap's");
            assert!((0..s.triangles.len()).all(|t| !walls.meet(&corners(s, t), &mut found)), "level {level}");
            assert!(s.segments.iter().filter(|x| x.is_open()).count() as u32 == g.open);
        }
        // Nothing to keep clear of: the square comes back whole, its boundary still open.
        let free = gapped(&plane, &[], 2);
        assert_eq!((free.surface.triangles.len(), free.open, free.cut.len()), (4, 4, 0));
        // The box standing on the square loses what touches it.
        let g = gapped(&standing, &[&plane], 2);
        assert!(!g.cut.is_empty() && g.open > 0 && g.surface.triangles.len() > 2);
    }
}
