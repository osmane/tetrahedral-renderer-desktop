//! Solid walls (T6.23c2, K72; docs/mimari/yarik-zarfi.md "14.5"): the part of a shell that lies inside a solid wall
//! is left out. A shell touches no wall, so a component of its kept triangles (joined across their edges) lies wholly
//! inside or wholly outside each closed wall, and one of its vertices tells which (`inside_closed`).

use super::bvh::Aabb;
use super::gap::{Gapped, assemble, corners};
use crate::grid::Point;
use crate::predicates::deep::{self, Int, Place};
use crate::predicates::orient3d;
use crate::surface::Surface;

/// Whether the point p lies inside the closed, outward oriented surface `wall`; p is on none of its triangles. Exact:
/// a segment from p to the inner point q = (a + b + 2c) / 4 of a wall triangle abc (the first in id order for which
/// the segment is in general position: p off abc's plane, and the segment through no edge or corner of another
/// triangle and along no other triangle's plane), and the parity of the other triangles it crosses. Next to q the
/// segment is on p's side of abc's plane: inside where that is the side the outward normal does not point to.
pub fn inside_closed(p: &Point, wall: &Surface) -> bool {
    let mut found = Vec::new();
    for k in 0..wall.triangles.len() {
        let [a, b, c] = corners(wall, k);
        let side = orient3d(&a, &b, &c, p);
        if side == 0 {
            continue;
        }
        let sum: Point = [0, 1, 2].map(|i| a[i] + b[i] + 2 * c[i]);
        let q = Place::from_scaled(sum.map(Int::from_i64), 2);
        let (lo, hi) = (sum.map(|x| x.div_euclid(4)), sum.map(|x| x.div_euclid(4) + 1));
        found.clear();
        wall.tree().query(&Aabb::of(&[*p, lo, hi]), &mut found);
        let (mut crossings, mut general) = (0u32, true);
        for &u in &found {
            if u as usize == k {
                continue;
            }
            let [x, y, z] = corners(wall, u as usize);
            let (sp, sq) = (orient3d(&x, &y, &z, p), deep::orient3d(&x, &y, &z, &q));
            if sp == 0 && sq == 0 {
                // Along the triangle's plane.
                general = false;
                break;
            }
            // In the plane at p only (p is on no triangle) or at q only (q is inside abc, on no other triangle): no
            // crossing; nor on one side.
            if sp == 0 || sq == 0 || sp == sq {
                continue;
            }
            let t = [deep::orient3d(p, &q, &x, &y), deep::orient3d(p, &q, &y, &z), deep::orient3d(p, &q, &z, &x)];
            let (above, below) = (t.iter().any(|&s| s > 0), t.iter().any(|&s| s < 0));
            if above && below {
                continue;
            }
            if t.contains(&0) {
                // Through an edge or a corner.
                general = false;
                break;
            }
            crossings += 1;
        }
        if general {
            return (side < 0) != (crossings % 2 == 1);
        }
    }
    // Not reached: a segment to a triangle whose plane misses p is in general position for some triangle. Outside
    // keeps the component, as an unmarked wall does.
    debug_assert!(wall.triangles.is_empty(), "no segment in general position");
    false
}

/// The gap with the components of its kept triangles that lie inside a solid wall left out (module docs). `whole` is
/// the posed surface the gap was built from, `solid` the solid walls (closed surfaces). The rest is assembled as the
/// gap's own boundary assembles it; the same gap if no component goes, an empty one if none stays.
pub fn outside_solid(whole: &Surface, g: Gapped, solid: &[&Surface]) -> Gapped {
    let s = &g.surface;
    if solid.is_empty() || s.triangles.is_empty() {
        return g;
    }
    let boxes: Vec<Aabb> = solid.iter().map(|w| Aabb::of(&w.vertices)).collect();
    let n = s.triangles.len();
    let mut seen = vec![false; n];
    let mut keep = vec![true; n];
    let (mut members, mut stack) = (Vec::new(), Vec::new());
    let mut dropped = false;
    for first in 0..n {
        if seen[first] {
            continue;
        }
        members.clear();
        seen[first] = true;
        stack.push(first);
        while let Some(t) = stack.pop() {
            members.push(t);
            for &u in &s.neighbors[t] {
                if u != u32::MAX && !seen[u as usize] {
                    seen[u as usize] = true;
                    stack.push(u as usize);
                }
            }
        }
        let p = s.vertices[s.triangles[first][0] as usize];
        let holds = |b: &Aabb| (0..3).all(|k| b.lo[k] <= p[k] && p[k] <= b.hi[k]);
        if solid.iter().zip(&boxes).any(|(w, b)| holds(b) && inside_closed(&p, w)) {
            for &t in &members {
                keep[t] = false;
            }
            dropped = true;
        }
    }
    if !dropped {
        return g;
    }
    // The whole surface's vertices first (they keep their sources), then the corners of the kept cells.
    let own = whole.vertices.len() as u32;
    let mut positions = whole.vertices.clone();
    let index: Vec<u32> = (0..s.vertices.len())
        .map(|v| match s.source[v] {
            u32::MAX => {
                positions.push(s.vertices[v]);
                positions.len() as u32 - 1
            }
            input => whole.vertex_of[input as usize],
        })
        .collect();
    let (mut triangles, mut from) = (Vec::new(), Vec::new());
    for t in (0..n).filter(|&t| keep[t]) {
        triangles.push(s.triangles[t].map(|v| index[v as usize]));
        from.push(g.from[t]);
    }
    assemble(whole, &positions, own, triangles, from, g.cut.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::SceneMap;
    use crate::intersect::{Envelope, enveloped};
    use crate::rng::Rng;
    use crate::surface::{ObjectInput, prepare};

    /// A box from lo to hi turned by `turn` radians about z and then x (world units) in a fixed mapping, and the map.
    fn cuboid(lo: [f64; 3], hi: [f64; 3], turn: f64) -> (Surface, SceneMap) {
        let map = SceneMap::from_points(&[[-8.0; 3], [8.0; 3]]).unwrap();
        let (c, s) = (turn.cos(), turn.sin());
        let positions = (0..8)
            .map(|k| {
                let p = [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] });
                let q = [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]];
                [q[0], c * q[1] - s * q[2], s * q[1] + c * q[2]]
            })
            .collect();
        let quads = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
        let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        let prepared = prepare(&map, &ObjectInput { name: "box".into(), positions, triangles });
        (std::sync::Arc::unwrap_or_clone(prepared.surface.expect("a box is a valid surface")), map)
    }

    #[test]
    fn points_inside_and_outside_a_box() {
        // An axis-aligned box: the grid points on the lines through its corners and edges (the segments to its
        // triangles run along them) and random points are told apart exactly, as the coordinates say.
        let (wall, map) = cuboid([-2.0; 3], [2.0; 3], 0.0);
        let (lo, hi) = (map.to_grid([-2.0; 3]).unwrap(), map.to_grid([2.0; 3]).unwrap());
        let inside = |p: &Point| (0..3).all(|k| lo[k] < p[k] && p[k] < hi[k]);
        let step = (hi[0] - lo[0]) / 8;
        let mut checked = 0;
        for i in -3..=11 {
            for j in -3..=11 {
                for k in [-2, 0, 4, 8, 10] {
                    let p = [lo[0] + i * step, lo[1] + j * step, lo[2] + k * step];
                    let on_surface = (0..3).all(|k| lo[k] <= p[k] && p[k] <= hi[k]) && (0..3).any(|k| p[k] == lo[k] || p[k] == hi[k]);
                    if on_surface {
                        continue;
                    }
                    assert_eq!(inside_closed(&p, &wall), inside(&p), "{p:?}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 900);
        // A turned box: points by their place in its frame, away from its sides.
        let mut rng = Rng::new(3);
        let turn = 0.7f64;
        let (turned, map) = cuboid([-1.0, -2.0, -1.5], [2.0, 1.0, 1.5], turn);
        for _ in 0..500 {
            let w = [0, 1, 2].map(|_| rng.below(8000) as f64 / 1000.0 - 4.0);
            // Back to the box's frame: about x by -turn, then about z by -turn.
            let (c, s) = (turn.cos(), turn.sin());
            let q = [w[0], c * w[1] + s * w[2], -s * w[1] + c * w[2]];
            let r = [c * q[0] + s * q[1], -s * q[0] + c * q[1], q[2]];
            let margin = [r[0] + 1.0, 2.0 - r[0], r[1] + 2.0, 1.0 - r[1], r[2] + 1.5, 1.5 - r[2]];
            if margin.iter().any(|m| m.abs() < 1e-3) {
                continue;
            }
            let p = map.to_grid(w).unwrap();
            assert_eq!(inside_closed(&p, &turned), margin.iter().all(|&m| m > 0.0), "{w:?}");
        }
    }

    #[test]
    fn a_sunk_box_keeps_its_part_above_a_solid_wall() {
        // A box sunk into the top of another, narrow envelope: its shell has a part above the top and one inside
        // the wall, apart. With the wall solid the inner one goes; every kept triangle is above the top.
        let (wall, map) = cuboid([-2.0; 3], [2.0; 3], 0.0);
        let (whole, _) = cuboid([-1.0, -1.0, 1.0], [1.0, 1.0, 4.0], 0.0);
        let top = map.to_grid([0.0, 0.0, 2.0]).unwrap()[2];
        let height = whole.vertices.iter().map(|p| p[2]).max().unwrap() - whole.vertices.iter().map(|p| p[2]).min().unwrap();
        let g = enveloped(&whole, &[&wall], &Envelope::new(height >> 6));
        assert!(g.surface.vertices.iter().any(|p| p[2] < top) && g.surface.vertices.iter().any(|p| p[2] > top));
        let kept = outside_solid(&whole, g.clone(), &[&wall]);
        assert!(!kept.surface.triangles.is_empty() && kept.surface.vertices.iter().all(|p| p[2] > top));
        assert!(kept.surface.triangles.len() < g.surface.triangles.len());
        assert!(kept.open > 0 && kept.open < g.open, "the cut's two sides: one goes");
        // Every input vertex above the top keeps its source.
        assert!(kept.surface.source.iter().enumerate().all(|(v, &s)| s == u32::MAX || whole.vertices[whole.vertex_of[s as usize] as usize] == kept.surface.vertices[v]));
        // Not solid, or a wall it does not sink into: the same gap.
        assert_eq!(outside_solid(&whole, g.clone(), &[]), g);
        let (far, _) = cuboid([4.0; 3], [5.0; 3], 0.0);
        assert_eq!(outside_solid(&whole, g.clone(), &[&far]), g);
        // Wholly inside: nothing stays.
        let (deep_box, _) = cuboid([-1.0, -1.0, -1.0], [1.0, 1.0, 1.9], 0.0);
        let g = enveloped(&deep_box, &[&wall], &Envelope::new(height >> 6));
        assert!(outside_solid(&deep_box, g, &[&wall]).surface.triangles.is_empty());
    }
}
