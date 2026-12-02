//! The move in place of an open object's shell (T1.27 of this repository; docs/mimari/yerinde-tasima-tasarim.md): when
//! a held object moves and its shell keeps its structure, the shell's vertices and Steiner points go to their places at
//! the new pose and the tets around them stay, if every one of them stays positive; else the shell leaves the mesh and
//! is placed again, as ever.
//!
//! - *The new places* (`shell_moves`, "3."): every point of the shell lies in the plane of an input triangle of the
//!   object. Its new place is its affine place in that triangle (s, t, exact) applied to the same triangle at the new
//!   pose. A shell vertex goes to the new shell's vertex of the same index; a Steiner point (a midpoint, so its affine
//!   coordinates are dyadic too) goes where its definition puts it, with no record of it. A place off the grid (deeper
//!   than its 16 empty bits) or a point below the grid (`Mesh::deep`) is no move.
//! - *The move* (`move_in_place`, "4."): one operation of the mesh (`OpKind::Move`). Its plan reads the stars of the
//!   moved vertices and tests every tet's orientation at the new places exactly (`predicates::deep::orient3d`); its
//!   write moves the vertices and writes the planes of the shell's facets. Tets, marks, owner sets and constraint
//!   records stay. A failed plan writes nothing.
//!
//! Exact throughout: grid points, i128 numerators, divisibility tested.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::MeshError;
use crate::grid::Point;
use crate::mesh::{MeshRead, MeshWrite, OpKind, TetId, VertexId};
use crate::ops::mesh_op;
use crate::predicates::PlaneFrame;
use crate::predicates::deep::{Pos, orient3d};
use crate::recover::Placement;
use crate::surface::Surface;
use crate::walk::Walker;

/// What a shell's move in place writes (`shell_moves`): each moved vertex with its new place, ascending by vertex, and
/// each facet of the shell in the mesh with its new plane.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellMove {
    pub vertices: Vec<(VertexId, Point)>,
    pub planes: Vec<(u32, [i128; 3], i128)>,
}

/// Whether two shells (or two posed surfaces) have the same structure: the same vertex count, triangles, input
/// triangles, facets and segments; only the points may differ.
pub fn same_structure(a: &Surface, b: &Surface) -> bool {
    a.vertices.len() == b.vertices.len()
        && a.triangles == b.triangles
        && a.input_triangle == b.input_triangle
        && a.facet_of == b.facet_of
        && a.segments == b.segments
        && a.facets.len() == b.facets.len()
        && a.facets.iter().zip(&b.facets).all(|(f, g)| f.triangles == g.triangles)
}

/// The 2D cross product of b − a and c − a.
fn cross(a: [i64; 2], b: [i64; 2], c: [i64; 2]) -> i128 {
    (b[0] - a[0]) as i128 * (c[1] - a[1]) as i128 - (b[1] - a[1]) as i128 * (c[0] - a[0]) as i128
}

/// The new place of point p of the plane of the triangle with corners `old` (in `frame`) at the triangle's corners
/// `new`, if p lies in the closed triangle and its image is a grid point: p' = A' + s (B' − A') + t (C' − A').
fn image(frame: &PlaneFrame, p: &Point, old: &[Point; 3], new: &[Point; 3]) -> Option<Point> {
    let [a, b, c] = old.map(|q| frame.project(&q));
    let q = frame.project(p);
    let d = cross(a, b, c);
    if d == 0 {
        return None;
    }
    let (ns, nt) = (cross(a, q, c), cross(a, b, q));
    let inside = if d > 0 { ns >= 0 && nt >= 0 && ns + nt <= d } else { ns <= 0 && nt <= 0 && ns + nt >= d };
    if !inside {
        return None;
    }
    let mut out = [0i64; 3];
    for k in 0..3 {
        let num = ns * (new[1][k] - new[0][k]) as i128 + nt * (new[2][k] - new[0][k]) as i128;
        if num % d != 0 {
            return None;
        }
        out[k] = new[0][k] + i64::try_from(num / d).ok()?;
    }
    Some(out)
}

/// What the move in place of object x's shell writes, or None if it is no move (docs/mimari/yerinde-tasima-tasarim.md
/// "2." 2 and 5, "3."): the object's posed surfaces before and after (`old_whole`, `new_whole`) and its shells (`old`,
/// in the mesh as `placement` names it; `new`, built at the new pose) have the same structure; every vertex of the
/// shell's facets in the mesh is a grid point whose image in an input triangle of its facet's part is a grid point; a
/// shell vertex's image is the new shell's vertex. Costs the vertices of the facets times the triangles of their parts.
pub fn shell_moves<M: MeshRead>(mesh: &M, placement: &Placement, old_whole: &Surface, new_whole: &Surface, old: &Surface, new: &Surface) -> Option<ShellMove> {
    if !same_structure(old_whole, new_whole) || !same_structure(old, new) || placement.vertices.len() != old.vertices.len() || placement.facets.len() != old.facets.len() {
        return None;
    }
    // The triangle of the posed surface of each input triangle.
    let whole_of: BTreeMap<u32, usize> = old_whole.input_triangle.iter().enumerate().map(|(t, &i)| (i, t)).collect();
    let corners = |s: &Surface, t: usize| s.triangles[t].map(|v| s.vertices[v as usize]);
    // The shell vertex each mesh vertex of the shell is, for the check against the new shell.
    let shell_vertex: BTreeMap<VertexId, usize> = placement.vertices.iter().enumerate().map(|(k, &v)| (v, k)).collect();
    let mut moves: BTreeMap<VertexId, Point> = BTreeMap::new();
    let mut planes = Vec::with_capacity(old.facets.len());
    for (g, &f) in placement.facets.iter().enumerate() {
        let facet = &old.facets[g];
        let frame = PlaneFrame::from_normal(facet.normal)?;
        // The part of the shell facet: the facet of the posed surface its input triangles lie in.
        let first = whole_of.get(&old.input_triangle[facet.triangles[0] as usize])?;
        let part = old_whole.facet_of[*first] as usize;
        let triangles: &[u32] = &old_whole.facets[part].triangles;
        let vertices: BTreeSet<VertexId> = mesh.facet(f).triangles.iter().flatten().copied().collect();
        for v in vertices {
            if moves.contains_key(&v) {
                continue;
            }
            let Pos::Grid(p) = mesh.pos(v) else { return None };
            let to = triangles.iter().find_map(|&t| image(&frame, p, &corners(old_whole, t as usize), &corners(new_whole, t as usize)))?;
            if let Some(&k) = shell_vertex.get(&v)
                && new.vertices[k] != to
            {
                return None;
            }
            moves.insert(v, to);
        }
        let n = &new.facets[g];
        planes.push((f, n.normal, n.offset));
    }
    Some(ShellMove { vertices: moves.into_iter().collect(), planes })
}

/// Moves the vertices of an open object's shell in place (`OpKind::Move`; docs/mimari/yerinde-tasima-tasarim.md "4."):
/// the plan tests every tet around a moved vertex at the new places exactly and fails with `yerinde-yildiz` if one is
/// not positive (nothing is written then); the write moves the vertices and writes the planes. Costs the stars of the
/// moved vertices.
pub fn move_in_place<M: MeshWrite>(mesh: &mut M, object: u32, moved: &ShellMove) -> Result<(), MeshError> {
    let to: BTreeMap<VertexId, Point> = moved.vertices.iter().copied().collect();
    let text = format!("object {object}: {} vertices, {} facets in place", moved.vertices.len(), moved.planes.len());
    mesh_op(
        mesh,
        OpKind::Move,
        &text,
        |m| {
            let mut walker = Walker::new(m.seed());
            let mut star: BTreeSet<TetId> = BTreeSet::new();
            for &(v, _) in &moved.vertices {
                star.extend(walker.vertex_star(m, v));
            }
            for &t in &star {
                let vs = m.tet(t).vertices();
                let at = |v: VertexId| to.get(&v).map_or_else(|| m.pos(v), Pos::Grid);
                if orient3d(at(vs[0]), at(vs[1]), at(vs[2]), at(vs[3])) <= 0 {
                    return Err(MeshError::new("yerinde-yildiz", format!("object {object}: tet {t} is not positive at the new places")));
                }
            }
            Ok(star.into_iter().collect::<Vec<TetId>>())
        },
        |w, star| {
            for &(v, p) in &moved.vertices {
                w.vertex_move(v, p);
            }
            for &(f, normal, offset) in &moved.planes {
                w.facet_set_plane(f, normal, offset);
            }
            w.tets_changed(&star);
        },
    )?;
    Ok(())
}
