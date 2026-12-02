//! Flips and edge removal (T1.5). docs/mimari/ag-islemleri.md "Çevirmeler", "Kenar kaldırma".
//!
//! Every plan checks protection first (a marked face, a protected segment or the cube boundary is never removed, K6)
//! and validity second (every new tet strictly positive). A failing plan leaves the mesh untouched.

use std::collections::BTreeMap;

use super::{OpSummary, mesh_op};
use crate::error::MeshError;
use crate::mesh::{MeshRead, MeshWrite, Neighbor, OpKind, TetId, VertexId, face_key};
use crate::predicates::deep::{Quality, orient3d};
use crate::walk::edge_ring;

/// Largest ring an edge removal accepts (N_HALKA, docs/mimari/ek-noktalar.md "Bütçeler").
pub const MAX_RING: usize = 10;

/// What a flip plan writes: tets to remove, tets to create (positive vertex order), outside faces and the owner set.
struct FlipPlan {
    removed: Vec<TetId>,
    created: Vec<[VertexId; 4]>,
    outside: BTreeMap<[VertexId; 3], (TetId, usize)>,
    owner: u32,
}

fn apply<M: MeshWrite>(mesh: &mut M, kind: OpKind, reason: &str, plan: FlipPlan) -> OpSummary {
    mesh_op(
        mesh,
        kind,
        reason,
        |_| Ok(plan),
        |w, plan| {
            for &t in &plan.removed {
                w.tet_remove(t);
            }
            for &v in &plan.created {
                w.tet_create(v, [-1; 4], plan.owner);
            }
            w.link(&plan.outside);
        },
    )
    .expect("the plan was checked")
}

fn positive<M: MeshRead>(mesh: &M, v: [VertexId; 4]) -> bool {
    let p = v.map(|k| mesh.pos(k));
    orient3d(p[0], p[1], p[2], p[3]) > 0
}

/// The faces of `tets` that are not shared among them, keyed for linking (frame faces are left to the linker).
fn outside_faces<M: MeshRead>(mesh: &M, tets: &[TetId]) -> BTreeMap<[VertexId; 3], (TetId, usize)> {
    let mut outside = BTreeMap::new();
    for &t in tets {
        let r = mesh.tet(t);
        for i in 0..4 {
            if let Neighbor::Tet(u) = r.neighbor(i)
                && !tets.contains(&u) {
                    outside.insert(face_key(r.face(i)), (u, r.nface(i)));
                }
        }
    }
    outside
}

fn active<M: MeshRead>(mesh: &M, t: TetId) -> Result<(), MeshError> {
    if (t as usize) < mesh.tet_slots() && mesh.tet(t).is_active() {
        Ok(())
    } else {
        Err(MeshError::new("tet-yok", format!("tet {t} is not active")))
    }
}

/// 2-3 flip of face i of tet t: the two tets sharing the face become three around the edge between their opposite
/// vertices d and e. Errors: `cerceve` (a cube face), `korunan-yuz` (a marked face), `cevirme-gecersiz` (de does not
/// cross the face strictly inside).
pub fn flip23<M: MeshWrite>(mesh: &mut M, t: TetId, i: usize) -> Result<OpSummary, MeshError> {
    active(mesh, t)?;
    let r = *mesh.tet(t);
    let Neighbor::Tet(u) = r.neighbor(i) else {
        return Err(MeshError::new("cerceve", format!("face {i} of tet {t} is a cube face")));
    };
    if r.mark(i) >= 0 {
        return Err(MeshError::new("korunan-yuz", format!("face {i} of tet {t} is marked")));
    }
    let d = r.vertex(i);
    let e = mesh.tet(u).vertex(r.nface(i));
    // Face i in outward order (towards e); each of its edges (x, y) gives the positive tet (x, y, d, e).
    let [p, q, s] = r.face(i);
    let created = [[p, q, d, e], [q, s, d, e], [s, p, d, e]];
    if !created.iter().all(|&v| positive(mesh, v)) {
        return Err(MeshError::new("cevirme-gecersiz", format!("edge ({d}, {e}) does not cross face {i} of tet {t} inside")));
    }
    let removed = vec![t, u];
    let outside = outside_faces(mesh, &removed);
    Ok(apply(mesh, OpKind::Flip23, &format!("face ({p}, {q}, {s})"), FlipPlan { removed, created: created.to_vec(), outside, owner: r.owner() }))
}

/// 3-2 flip of edge (a, b) of tet t: the three tets around the edge become two. Errors as `remove_edge`, and
/// `halka-boyu` if the ring does not have exactly three tets.
pub fn flip32<M: MeshWrite>(mesh: &mut M, t: TetId, a: VertexId, b: VertexId) -> Result<OpSummary, MeshError> {
    remove_edge_of_size(mesh, t, a, b, Some(3), Keep::Nothing)
}

/// Edge removal (n -> 2n - 4): the n tets around edge (a, b) of tet t are replaced by the triangulation of the ring
/// polygon joined to a and b whose worst tet has the best exact quality (dynamic programming, O(n^3)). n = 3 is the
/// 3-2 flip, n = 4 the 4-4 flip. Errors: `cerceve` (an edge on the cube boundary), `korunan-kenar` (a protected
/// segment), `korunan-yuz` (a marked face around the edge), `halka-boyu` (n > MAX_RING), `cevirme-gecersiz` (no
/// triangulation with only positive tets), `kenar-yok`.
pub fn remove_edge<M: MeshWrite>(mesh: &mut M, t: TetId, a: VertexId, b: VertexId) -> Result<OpSummary, MeshError> {
    remove_edge_of_size(mesh, t, a, b, None, Keep::Nothing)
}

/// Edge removal for recovery (docs/mimari/ag-islemleri.md "Kenar kaldırma"): as `remove_edge`, but when both ends of
/// `keep` are vertices of the ring polygon the triangulation is chosen among those that hold `keep` as an edge, so
/// the removal creates it. Errors as `remove_edge`; `cevirme-gecersiz` also when no valid triangulation holds `keep`.
pub fn remove_edge_keeping<M: MeshWrite>(mesh: &mut M, t: TetId, a: VertexId, b: VertexId, keep: [VertexId; 2]) -> Result<OpSummary, MeshError> {
    remove_edge_of_size(mesh, t, a, b, None, Keep::Chord(keep))
}

/// Edge removal for facet recovery (docs/mimari/yuzey-yerlestirme.md "3. Parçalar", F1): as `remove_edge`, but the
/// triangulation of the ring polygon must hold the triangle `face` (its three vertices on the polygon), so the removal
/// creates that face. Errors as `remove_edge`; `cevirme-gecersiz` also when a vertex of `face` is not on the polygon
/// or no valid triangulation holds it.
pub fn remove_edge_with_face<M: MeshWrite>(mesh: &mut M, t: TetId, a: VertexId, b: VertexId, face: [VertexId; 3]) -> Result<OpSummary, MeshError> {
    remove_edge_of_size(mesh, t, a, b, None, Keep::Face(face))
}

/// What an edge removal must create.
#[derive(Clone, Copy)]
enum Keep {
    Nothing,
    /// The chord if both ends are polygon vertices; otherwise nothing.
    Chord([VertexId; 2]),
    /// The triangle; all three vertices must be polygon vertices.
    Face([VertexId; 3]),
}

fn remove_edge_of_size<M: MeshWrite>(mesh: &mut M, t: TetId, a: VertexId, b: VertexId, size: Option<usize>, keep: Keep) -> Result<OpSummary, MeshError> {
    active(mesh, t)?;
    if a == b || mesh.tet(t).index_of(a).is_none() || mesh.tet(t).index_of(b).is_none() {
        return Err(MeshError::new("kenar-yok", format!("({a}, {b}) is not an edge of tet {t}")));
    }
    if mesh.segment(a, b).is_some_and(|s| s.protected) {
        return Err(MeshError::new("korunan-kenar", format!("edge ({a}, {b}) is a protected segment")));
    }
    let ring = edge_ring(mesh, t, a, b);
    let closed = ring.iter().all(|&u| {
        let r = mesh.tet(u);
        (0..4).all(|i| r.vertex(i) == a || r.vertex(i) == b || matches!(r.neighbor(i), Neighbor::Tet(_)))
    });
    if !closed {
        return Err(MeshError::new("cerceve", format!("edge ({a}, {b}) lies on the cube boundary")));
    }
    for &u in &ring {
        let r = mesh.tet(u);
        if (0..4).any(|i| r.vertex(i) != a && r.vertex(i) != b && r.mark(i) >= 0) {
            return Err(MeshError::new("korunan-yuz", format!("a face around edge ({a}, {b}) is marked")));
        }
    }
    let n = ring.len();
    if size.is_some_and(|k| k != n) || n > MAX_RING {
        return Err(MeshError::new("halka-boyu", format!("edge ({a}, {b}) has a ring of {n} tets")));
    }
    let polygon = ring_polygon(mesh, &ring, a, b);
    // Orient the polygon counterclockwise seen from the top vertex.
    let (top, bottom) = {
        let p = [polygon[0], polygon[1], a, b].map(|v| mesh.pos(v));
        if orient3d(p[0], p[1], p[2], p[3]) > 0 { (b, a) } else { (a, b) }
    };
    let chord = |x: VertexId, y: VertexId| {
        let (i, j) = (polygon.iter().position(|&v| v == x)?, polygon.iter().position(|&v| v == y)?);
        Some((i.min(j), i.max(j)))
    };
    let chords: Vec<(usize, usize)> = match keep {
        Keep::Nothing => Vec::new(),
        Keep::Chord([x, y]) => chord(x, y).into_iter().collect(),
        Keep::Face([x, y, z]) => {
            let sides = [chord(x, y), chord(y, z), chord(z, x)];
            if sides.iter().any(Option::is_none) {
                return Err(MeshError::new("cevirme-gecersiz", format!("face ({x}, {y}, {z}) is not on the {n}-ring of edge ({a}, {b})")));
            }
            sides.into_iter().flatten().collect()
        }
    };
    let Some(triangles) = best_triangulation(mesh, &polygon, top, bottom, &chords) else {
        return Err(MeshError::new("cevirme-gecersiz", format!("no valid triangulation of the {n}-ring of edge ({a}, {b})")));
    };
    let mut created = Vec::with_capacity(2 * triangles.len());
    for [x, y, z] in triangles {
        created.push([x, y, z, top]);
        created.push([x, z, y, bottom]);
    }
    let owner = mesh.tet(t).owner();
    let outside = outside_faces(mesh, &ring);
    let kind = match n {
        3 => OpKind::Flip32,
        4 => OpKind::Flip44,
        _ => OpKind::EdgeRemoval,
    };
    Ok(apply(mesh, kind, &format!("edge ({a}, {b}), ring {n}"), FlipPlan { removed: ring, created, outside, owner }))
}

/// The ring polygon r_0 .. r_{n-1} of edge (a, b): ring tet k holds a, b, r_k and r_{k+1}.
fn ring_polygon<M: MeshRead>(mesh: &M, ring: &[TetId], a: VertexId, b: VertexId) -> Vec<VertexId> {
    let others = |t: TetId| -> [VertexId; 2] {
        let mut o = mesh.tet(t).vertices().into_iter().filter(|&v| v != a && v != b);
        [o.next().unwrap(), o.next().unwrap()]
    };
    let n = ring.len();
    let [x, y] = others(ring[0]);
    let next = others(ring[1 % n]);
    // r_1 is the vertex ring tet 0 shares with ring tet 1.
    let mut polygon = if next.contains(&y) { vec![x, y] } else { vec![y, x] };
    for &t in &ring[1..n - 1] {
        let [p, q] = others(t);
        let last = *polygon.last().unwrap();
        polygon.push(if p == last { q } else { p });
    }
    polygon
}

/// Score of a sub-polygon: no triangle (an edge), or the worst tet quality of its best triangulation.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Score {
    Finite(Quality),
    Unbounded,
}

/// Best triangulation of the polygon (counterclockwise seen from `top`) whose tets with `top` and `bottom` are all
/// positive, maximizing the worst quality; ties take the smallest apex index. With `chords` (polygon indices u < v)
/// only triangulations holding every chord count: no triangle side may cross one. Three chords forming a triangle
/// (sides of the polygon among them) force that triangle. None if no triangulation is valid.
fn best_triangulation<M: MeshRead>(
    mesh: &M,
    polygon: &[VertexId],
    top: VertexId,
    bottom: VertexId,
    chords: &[(usize, usize)],
) -> Option<Vec<[VertexId; 3]>> {
    let n = polygon.len();
    // Chords (p, q) and (u, v) of a convex-position index cycle cross when their ends interleave strictly.
    let crosses = |p: usize, q: usize| chords.iter().any(|&(u, v)| (p < u && u < q && q < v) || (u < p && p < v && v < q));
    let tri_score = |i: usize, k: usize, j: usize| -> Option<Quality> {
        if crosses(i, k) || crosses(k, j) {
            return None;
        }
        let (x, y, z) = (polygon[i], polygon[k], polygon[j]);
        let up = [x, y, z, top];
        let down = [x, z, y, bottom];
        if !positive(mesh, up) || !positive(mesh, down) {
            return None;
        }
        let q = |v: [VertexId; 4]| {
            let p = v.map(|w| mesh.pos(w));
            Quality::of(p[0], p[1], p[2], p[3])
        };
        Some(q(up).min(q(down)))
    };
    // best[i][j]: best score of the sub-polygon i..=j; apex[i][j] the chosen k.
    let mut best = vec![vec![None; n]; n];
    let mut apex = vec![vec![usize::MAX; n]; n];
    for i in 0..n - 1 {
        best[i][i + 1] = Some(Score::Unbounded);
    }
    for gap in 2..n {
        for i in 0..n - gap {
            let j = i + gap;
            for k in i + 1..j {
                let (Some(left), Some(right), Some(tri)) = (best[i][k].clone(), best[k][j].clone(), tri_score(i, k, j)) else { continue };
                let score = left.min(right).min(Score::Finite(tri));
                if best[i][j].as_ref().is_none_or(|b| score > *b) {
                    best[i][j] = Some(score);
                    apex[i][j] = k;
                }
            }
        }
    }
    best[0][n - 1].as_ref()?;
    let mut triangles = Vec::with_capacity(n - 2);
    let mut stack = vec![(0, n - 1)];
    while let Some((i, j)) = stack.pop() {
        if j - i < 2 {
            continue;
        }
        let k = apex[i][j];
        triangles.push([polygon[i], polygon[k], polygon[j]]);
        stack.push((i, k));
        stack.push((k, j));
    }
    Some(triangles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::audit::audit_global;
    use crate::grid::S;
    use crate::mesh::Segment;
    use crate::ops::Inserter;

    fn cube_with_point() -> Mesh {
        let mut mesh = Mesh::new_cube(1);
        Inserter::new(1).insert_point(&mut mesh, [S / 2 + 1000, S / 3, S / 2 - 777], None, 0, -1, -1).unwrap();
        mesh
    }

    fn inner_faces(mesh: &Mesh) -> Vec<(TetId, usize)> {
        mesh.active_tets()
            .flat_map(|t| (0..4).map(move |i| (t, i)))
            .filter(|&(t, i)| matches!(mesh.tet(t).neighbor(i), Neighbor::Tet(_)))
            .collect()
    }

    #[test]
    fn protection_rejects_frame_marked_faces_and_protected_segments() {
        let mut mesh = cube_with_point();
        let before = mesh.clone();
        let frame = mesh.active_tets().flat_map(|t| (0..4).map(move |i| (t, i))).find(|&(t, i)| matches!(mesh.tet(t).neighbor(i), Neighbor::Frame(_))).unwrap();
        assert_eq!(flip23(&mut mesh, frame.0, frame.1).unwrap_err().rule, "cerceve");
        // A cube edge (corners 0 and 1) is on the boundary.
        let t = mesh.active_tets().find(|&t| mesh.tet(t).index_of(0).is_some() && mesh.tet(t).index_of(1).is_some()).unwrap();
        assert_eq!(remove_edge(&mut mesh, t, 0, 1).unwrap_err().rule, "cerceve");
        // Edges at the inner point are interior: protect one, mark a face around another.
        let t = mesh.vertices[8].raw_tet() as TetId;
        let v = mesh.tet(t).vertices();
        let other = *v.iter().find(|&&x| x != 8).unwrap();
        mesh.segments.insert((other.min(8), other.max(8)), Segment { id: 0, wings: vec![0, 0], parent: -1, depth: 0, protected: true, recovery: None });
        assert_eq!(remove_edge(&mut mesh, t, 8, other).unwrap_err().rule, "korunan-kenar");
        mesh.segments.clear();
        let (ft, fi) = inner_faces(&mesh)[0];
        let Neighbor::Tet(u) = mesh.tet(ft).neighbor(fi) else { unreachable!() };
        let fj = mesh.tet(ft).nface(fi);
        mesh.tets[ft as usize].set_mark(fi, 0);
        mesh.tets[u as usize].set_mark(fj, 0);
        assert_eq!(flip23(&mut mesh, ft, fi).unwrap_err().rule, "korunan-yuz");
        // Every inner face of the cone holds the inner point 8; its edges at 8 are interior.
        let face = mesh.tet(ft).face(fi);
        let far = *face.iter().find(|&&x| x != 8).unwrap();
        assert!(face.contains(&8));
        assert_eq!(remove_edge(&mut mesh, ft, 8, far).unwrap_err().rule, "korunan-yuz");
        mesh.tets[ft as usize].set_mark(fi, -1);
        mesh.tets[u as usize].set_mark(fj, -1);
        assert_eq!(mesh, before);
    }

    #[test]
    fn a_2_3_flip_and_its_3_2_inverse_restore_the_tets() {
        let mut mesh = cube_with_point();
        let tets = |m: &Mesh| {
            let mut s: Vec<[VertexId; 4]> = m.active_tets().map(|t| {
                let mut v = m.tet(t).vertices();
                v.sort_unstable();
                v
            }).collect();
            s.sort_unstable();
            s
        };
        let original = tets(&mesh);
        let mut flipped = 0;
        for (t, i) in inner_faces(&mesh) {
            if !mesh.tet(t).is_active() {
                continue;
            }
            let d = mesh.tet(t).vertex(i);
            let Neighbor::Tet(u) = mesh.tet(t).neighbor(i) else { continue };
            let e = mesh.tet(u).vertex(mesh.tet(t).nface(i));
            let Ok(summary) = flip23(&mut mesh, t, i) else { continue };
            assert_eq!(summary.created.len(), 3);
            assert!(audit_global(&mesh).iter().all(|v| v.rule == "kisitli-delaunay"));
            flip32(&mut mesh, summary.created[0], d, e).unwrap();
            assert_eq!(tets(&mesh), original);
            flipped += 1;
        }
        assert!(flipped > 0);
    }

    #[test]
    fn a_kept_chord_is_an_edge_after_the_removal() {
        let mut mesh = Mesh::new_cube(5);
        let mut ins = Inserter::new(5);
        let mut rng = crate::rng::Rng::new(9);
        for _ in 0..300 {
            let p = [0; 3].map(|_| crate::grid::Q * rng.range(S / crate::grid::Q / 4, 3 * S / crate::grid::Q / 4));
            let _ = ins.insert_point(&mut mesh, p, None, 0, -1, -1);
        }
        let (mut kept, mut refused) = (0, 0);
        let tets: Vec<TetId> = mesh.active_tets().collect();
        for t in tets.into_iter().step_by(7) {
            let v = mesh.tet(t).vertices();
            let (a, b) = (v[0], v[1]);
            let ring = edge_ring(&mesh, t, a, b);
            if !(4..=MAX_RING).contains(&ring.len()) || mesh.frame_side([a, b, a]).is_some() {
                continue;
            }
            let polygon = ring_polygon(&mesh, &ring, a, b);
            for i in 0..polygon.len() {
                for j in i + 2..polygon.len() {
                    if i == 0 && j == polygon.len() - 1 {
                        continue;
                    }
                    let mut m = mesh.clone();
                    match remove_edge_keeping(&mut m, t, a, b, [polygon[i], polygon[j]]) {
                        Ok(_) => {
                            assert!(crate::walk::find_edge(&m, polygon[i], polygon[j]).is_some(), "chord {i}-{j} is kept");
                            assert!(crate::walk::find_edge(&m, a, b).is_none());
                            kept += 1;
                        }
                        Err(e) => {
                            assert!(["cevirme-gecersiz", "cerceve"].contains(&e.rule), "{e}");
                            assert_eq!(m, mesh);
                            refused += 1;
                        }
                    }
                }
            }
        }
        assert!(kept > 0 && refused > 0, "kept {kept}, refused {refused}");
    }
}
