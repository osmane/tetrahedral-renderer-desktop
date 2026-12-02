//! Vertex removal (T5.3a). docs/mimari/yerel-guncelleme.md "4. Köşe silme".
//!
//! A free vertex leaves the mesh in one `remove` operation: its star is replaced by a fill of its link, the tets that
//! gift wrapping with the empty-sphere rule builds on the link vertices. The plan is checked exactly before anything
//! is written: every new tet strictly positive, the fill's boundary the link exactly (each link face once in its own
//! orientation, every other face twice in opposite orientations) and the volumes equal (256-bit). Positive tets whose
//! boundary is the link tile the star exactly. Ties go to the lexicographic perturbation that builds the mesh
//! (`deep::insphere_perturbed`, T6.25a): in a perturbed Delaunay mesh the fill is the perturbed Delaunay
//! triangulation of the remaining points inside the star, cospherical points or not. When it fails (a constrained
//! mesh), edge removals of the vertex's edges shrink the star two tets at a time and the fill is tried again; at
//! four tets it is the 4-1 flip. When the flips are stuck, the star is filled by the cone from one of its link
//! vertices w (the edge collapse of v onto w): the tets on the link faces without w joined to w, checked as the fill.
//! Strictly positive cones over a closed link tile the star; the faces at w give none.

use std::collections::BTreeMap;

use super::{OpSummary, mesh_op, remove_edge};
use crate::error::MeshError;
use crate::mesh::{FACE_VERTICES, MeshRead, MeshWrite, Neighbor, OpKind, TetId, VertexId, face_key};
use crate::predicates::deep::{self, Sum, insphere_perturbed, orient3d};
use crate::predicates::{I256, orient3d_det};
use crate::walk::Walker;

/// Most flips in one vertex removal (B_SİLME, docs/mimari/yerel-guncelleme.md "9. Bütçeler").
pub const MAX_REMOVAL_FLIPS: u32 = 32;

/// How a vertex removal went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    /// The fill of the link replaced the star at once.
    Fill,
    /// This many edge removals shrank the star before the fill closed it (at four tets the 4-1 flip).
    Flips(u32),
    /// After this many edge removals the cone from a link vertex filled the star.
    Cone(u32),
}

/// Why vertex v with the given star is not free (docs/mimari/yerel-guncelleme.md "4."): a cube corner, the vertex of
/// a marked face, the end of a constraint (sub)segment, or a vertex several objects' surfaces hold. A vertex of a
/// marked facet's triangulation is the vertex of a marked face, so the facets need no scan.
pub fn free_vertex_problem<M: MeshRead>(mesh: &M, v: VertexId, star: &[TetId]) -> Option<MeshError> {
    if mesh.vertex(v).is_cube_corner() {
        return Some(MeshError::new("kose-kisitli", format!("vertex {v} is a cube corner")));
    }
    if mesh.owners_of(v).is_some() {
        return Some(MeshError::new("kose-kisitli", format!("vertex {v} has owners")));
    }
    for &t in star {
        let r = mesh.tet(t);
        for i in 0..4 {
            let w = r.vertex(i);
            if w != v && r.mark(i) >= 0 {
                return Some(MeshError::new("kose-kisitli", format!("vertex {v} is on a face of facet {}", r.mark(i))));
            }
            if w != v && mesh.segment(v, w).is_some() {
                return Some(MeshError::new("kose-kisitli", format!("({v}, {w}) is a constraint segment")));
            }
        }
    }
    None
}

/// Reused work area of vertex removal (docs/kod-kurallari.md "Sıcak yolda ayırma yok").
#[derive(Clone, Debug)]
pub struct Remover {
    walker: Walker,
    star: Vec<TetId>,
    /// The star's faces opposite the vertex, outward (the star on their inner side).
    link: Vec<[VertexId; 3]>,
    /// The link's vertices, ascending.
    candidates: Vec<VertexId>,
    /// Whether the last failed removal stopped because none of the vertex's edges could be removed (not at the flip
    /// budget): tried again on the same star, it fails the same way.
    stalled: bool,
    /// Faces still to be filled, the unfilled region on their inner side.
    open: Vec<[VertexId; 3]>,
    fill: Vec<[VertexId; 4]>,
}

impl Remover {
    pub fn new(seed: u64) -> Self {
        Self { walker: Walker::new(seed), star: Vec::new(), link: Vec::new(), candidates: Vec::new(), stalled: false, open: Vec::new(), fill: Vec::new() }
    }

    /// The walks' random stream as `new(seed)` starts it (`Walker::reseed`).
    pub fn reseed(&mut self, seed: u64) {
        self.walker.reseed(seed);
        self.stalled = false;
    }

    /// Removes the free vertex v (docs/mimari/yerel-guncelleme.md "4."): the fill first, then up to
    /// `MAX_REMOVAL_FLIPS` edge removals with the fill tried after each. Its slot goes to the free list. Errors:
    /// `kose-yok` (no such vertex), `kose-kisitli` (not free), `silme-basarisiz` (neither path; the flips made stay,
    /// the mesh is valid and the vertex is still in it; `stalled` tells why the flips stopped).
    pub fn remove<M: MeshWrite>(&mut self, mesh: &mut M, v: VertexId) -> Result<Removal, MeshError> {
        if mesh.vertex_get(v).is_none_or(|r| r.is_free() || r.raw_tet() < 0) {
            return Err(MeshError::new("kose-yok", format!("vertex {v} is not in the mesh")));
        }
        self.load(mesh, v)?;
        if self.plan_fill(mesh) {
            self.write(mesh, v, "fill");
            return Ok(Removal::Fill);
        }
        let mut flips = 0;
        self.stalled = false;
        while flips < MAX_REMOVAL_FLIPS {
            if !self.flip(mesh, v) {
                self.stalled = true;
                break;
            }
            flips += 1;
            self.load(mesh, v)?;
            if self.plan_fill(mesh) {
                let reason = if self.star.len() == 4 { "4-1".to_string() } else { format!("fill after {flips} flips") };
                self.write(mesh, v, &reason);
                return Ok(Removal::Flips(flips));
            }
        }
        if let Some(w) = self.plan_cone(mesh) {
            self.write(mesh, v, &format!("cone from {w} after {flips} flips"));
            return Ok(Removal::Cone(flips));
        }
        Err(MeshError::new("silme-basarisiz", format!("vertex {v}: no fill of its {}-tet star after {flips} flips", self.star.len())))
    }

    /// Whether the last `silme-basarisiz` stopped because none of the vertex's edges could be removed: its star did
    /// not shrink, and the same star fails the same way (T6.25b). False when it stopped at the flip budget: a new
    /// attempt goes on shrinking the star.
    pub fn stalled(&self) -> bool {
        self.stalled
    }

    /// The link of v's star, each face as its sorted vertices, sorted: a stalled vertex is tried again only once its
    /// star differs from this (T6.25b).
    pub fn link_key<M: MeshRead>(&mut self, mesh: &M, v: VertexId) -> Vec<[VertexId; 3]> {
        let mut out: Vec<[VertexId; 3]> = self
            .walker
            .vertex_star(mesh, v)
            .iter()
            .map(|&t| {
                let r = mesh.tet(t);
                face_key(r.face(r.index_of(v).expect("a star tet holds the vertex")))
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// Reads v's star, checks that v is free and collects the link and its vertices.
    fn load<M: MeshRead>(&mut self, mesh: &M, v: VertexId) -> Result<(), MeshError> {
        self.star.clear();
        self.star.extend_from_slice(self.walker.vertex_star(mesh, v));
        if let Some(problem) = free_vertex_problem(mesh, v, &self.star) {
            return Err(problem);
        }
        self.link.clear();
        self.candidates.clear();
        for &t in &self.star {
            let r = mesh.tet(t);
            let i = r.index_of(v).expect("a star tet holds the vertex");
            let face = r.face(i);
            self.link.push(face);
            self.candidates.extend(face);
        }
        self.candidates.sort_unstable();
        self.candidates.dedup();
        Ok(())
    }

    /// Whether the star's tets and the given ones have the same volume, exactly: 256 bits when every vertex is a grid
    /// point, sums of dyadic values with a deep one among them (`deep::Sum`).
    fn same_volume<M: MeshRead>(&self, mesh: &M, tets: &[[VertexId; 4]]) -> bool {
        let star = self.star.iter().map(|&t| mesh.tet(t).vertices());
        if self.star.iter().any(|&t| mesh.tet(t).vertices().into_iter().any(|x| mesh.is_deep(x))) {
            let volume = |v: [VertexId; 4]| deep::orient3d_det(mesh.pos(v[0]), mesh.pos(v[1]), mesh.pos(v[2]), mesh.pos(v[3]));
            return Sum::of(star.map(volume)) == Sum::of(tets.iter().copied().map(volume));
        }
        let p = |x: VertexId| mesh.position(x);
        let volume = |sum: I256, v: [VertexId; 4]| sum + I256::from_i128(orient3d_det(p(v[0]), p(v[1]), p(v[2]), p(v[3])));
        star.fold(I256::ZERO, volume) == tets.iter().copied().fold(I256::ZERO, volume)
    }

    /// Gift wrapping on the link (module docs); true if the fill passes the exact checks.
    fn plan_fill<M: MeshRead>(&mut self, mesh: &M) -> bool {
        self.fill.clear();
        self.open.clear();
        self.open.extend_from_slice(&self.link);
        let limit = 4 * self.link.len() + 16;
        let p = |x: VertexId| mesh.pos(x);
        while let Some([a, b, c]) = self.open.pop() {
            let (pa, pb, pc) = (p(a), p(b), p(c));
            // The vertex on the inner side whose perturbed sphere through the face holds no other candidate: the
            // perturbation that built the mesh decides ties (T6.25a), so in a Delaunay mesh the fill is the mesh
            // without the vertex.
            let mut best: Option<VertexId> = None;
            for &x in &self.candidates {
                if x == a || x == b || x == c || orient3d(pa, pb, pc, p(x)) >= 0 {
                    continue;
                }
                match best {
                    Some(y) if insphere_perturbed(pa, pc, pb, p(y), p(x)) < 0 => {}
                    _ => best = Some(x),
                }
            }
            let Some(x) = best else { return false };
            if self.fill.len() >= limit {
                return false;
            }
            let tet = [a, c, b, x];
            self.fill.push(tet);
            // Faces 0-2 hold x; face 3 is (a, b, c).
            for face in &FACE_VERTICES[..3] {
                let g = face.map(|k| tet[k]);
                let key = face_key(g);
                match self.open.iter().position(|&h| face_key(h) == key) {
                    Some(k) if same_cycle(self.open[k], g) => {
                        self.open.swap_remove(k);
                    }
                    Some(_) => return false,
                    None => self.open.push([g[0], g[2], g[1]]),
                }
            }
        }
        self.same_volume(mesh, &self.fill)
    }

    /// The cone from a link vertex (module docs): the first w, ascending, whose cone passes the exact checks; the
    /// tets are left in `fill`.
    fn plan_cone<M: MeshRead>(&mut self, mesh: &M) -> Option<VertexId> {
        let p = |x: VertexId| mesh.pos(x);
        for k in 0..self.candidates.len() {
            let w = self.candidates[k];
            self.fill.clear();
            let mut valid = true;
            for &[a, b, c] in &self.link {
                if a == w || b == w || c == w {
                    continue;
                }
                if orient3d(p(a), p(b), p(c), p(w)) >= 0 {
                    valid = false;
                    break;
                }
                self.fill.push([a, c, b, w]);
            }
            if valid && self.same_volume(mesh, &self.fill) {
                return Some(w);
            }
        }
        None
    }

    /// Writes the planned fill: the star goes, the fill comes with the star's owner set, v's slot is freed.
    fn write<M: MeshWrite>(&mut self, mesh: &mut M, v: VertexId, reason: &str) -> OpSummary {
        let owner = mesh.tet(self.star[0]).owner();
        debug_assert!(self.star.iter().all(|&t| mesh.tet(t).owner() == owner), "a free vertex's star has one owner set");
        let mut outside = BTreeMap::new();
        for &t in &self.star {
            let r = mesh.tet(t);
            let i = r.index_of(v).unwrap();
            if let Neighbor::Tet(u) = r.neighbor(i) {
                outside.insert(face_key(r.face(i)), (u, r.nface(i)));
            }
        }
        let (star, fill) = (&self.star, &self.fill);
        mesh_op(
            mesh,
            OpKind::Remove,
            &format!("vertex {v}, {reason}"),
            |_| Ok(()),
            |w, ()| {
                for &t in star {
                    w.tet_remove(t);
                }
                for &tet in fill {
                    w.tet_create(tet, [-1; 4], owner);
                }
                w.link(&outside);
                w.vertex_free(v);
            },
        )
        .expect("the plan was checked")
    }

    /// One edge removal of an edge (v, w), smallest ring first; false if none of v's edges can be removed.
    fn flip<M: MeshWrite>(&mut self, mesh: &mut M, v: VertexId) -> bool {
        let mut rings: Vec<(usize, VertexId, TetId)> = Vec::new();
        for &w in &self.candidates {
            let mut tets = self.star.iter().filter(|&&t| mesh.tet(t).index_of(w).is_some());
            let first = *tets.next().expect("a link vertex is in the star");
            rings.push((1 + tets.count(), w, first));
        }
        rings.sort_unstable();
        rings.into_iter().any(|(_, w, t)| remove_edge(mesh, t, v, w).is_ok())
    }
}

/// Whether two triangles are the same face with the same orientation (one is a rotation of the other).
fn same_cycle(f: [VertexId; 3], g: [VertexId; 3]) -> bool {
    (0..3).any(|k| [g[k], g[(k + 1) % 3], g[(k + 2) % 3]] == f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::audit::{audit_global, errors};
    use crate::ops::Inserter;

    fn mesh_of(points: &[[i64; 3]]) -> Mesh {
        let mut mesh = Mesh::new_cube(5);
        mesh.check_level = 1;
        Inserter::new(5).insert_points(&mut mesh, points, 0).unwrap();
        mesh
    }

    #[test]
    fn the_only_inner_vertex_leaves_a_valid_cube_and_its_slot_is_reused() {
        let s = crate::grid::S;
        let mut mesh = mesh_of(&[[s / 3, s / 2, s / 5]]);
        let mut remover = Remover::new(5);
        // The cube corners are cospherical: the perturbation decides the ties as it built the mesh (T6.25a), and the
        // fill closes the star at once.
        assert!(matches!(remover.remove(&mut mesh, 8), Ok(Removal::Fill)));
        assert!(errors(&audit_global(&mesh)).is_empty(), "{:?}", audit_global(&mesh));
        assert_eq!((mesh.tet_count(), mesh.free_vertices.clone()), (6, vec![8]));
        assert!(mesh.log.last().unwrap().text().contains("remove vertex 8"));
        assert_eq!(remover.remove(&mut mesh, 8).unwrap_err().rule, "kose-yok");
        let mut inserter = Inserter::new(5);
        inserter.insert_points(&mut mesh, &[[s / 2, s / 3, s / 4]], 0).unwrap();
        assert!(mesh.free_vertices.is_empty() && mesh.vertices.len() == 9);
        assert!(errors(&audit_global(&mesh)).is_empty());
    }

    /// The points of an n x n x n lattice inside the cube (cospherical in many ways), corners of boxes (cospherical
    /// eights) and random points.
    fn point_sets() -> Vec<(&'static str, Vec<[i64; 3]>)> {
        let s = crate::grid::S;
        let q = crate::grid::Q;
        let lattice: Vec<[i64; 3]> = (0..64).map(|k| [k % 4, k / 4 % 4, k / 16].map(|i| (s / 5) * (i + 1) / q * q)).collect();
        let boxes: Vec<[i64; 3]> = (0..5)
            .flat_map(|b: i64| (0..8).map(move |k: i64| [0, 1, 2].map(|i| (s / 16) * (1 + b + (k >> i & 1) * (1 + i as i64)) / q * q)))
            .collect();
        let mut rng = crate::rng::Rng::new(9);
        let random: Vec<[i64; 3]> = (0..60).map(|_| [0, 1, 2].map(|_| rng.range(1, s / q - 1) * q)).collect();
        vec![("lattice", lattice), ("boxes", boxes), ("random", random)]
    }

    #[test]
    fn in_a_perturbed_delaunay_mesh_the_fill_holds_at_once() {
        // T6.25a: in the perturbed Delaunay mesh of a point set every inner vertex leaves by the fill alone, in any
        // order: the fill is the mesh without it. Cospherical sets included; the mesh stays valid.
        for (name, points) in point_sets() {
            let mut mesh = mesh_of(&points);
            let mut remover = Remover::new(5);
            let mut order: Vec<VertexId> = (8..mesh.vertices.len() as VertexId).filter(|&v| mesh.vertices[v as usize].raw_tet() >= 0).collect();
            let mut rng = crate::rng::Rng::new(3);
            for k in (1..order.len()).rev() {
                order.swap(k, rng.below(k as u64 + 1) as usize);
            }
            assert!(order.len() > 30, "{name}");
            for v in order {
                let r = remover.remove(&mut mesh, v);
                assert!(matches!(r, Ok(Removal::Fill)), "{name}: vertex {v}: {r:?}");
            }
            assert_eq!(mesh.tet_count(), 6, "{name}: the cube again");
            assert!(errors(&audit_global(&mesh)).is_empty(), "{name}");
        }
    }

    #[test]
    fn the_perturbed_delaunay_mesh_does_not_depend_on_the_insertion_order() {
        // T6.25a (docs/mimari/kanitli-yerlestirme.md "5.", Proposition 3 (c)): the same points inserted in three orders
        // give the same tets.
        let tets = |mesh: &Mesh| -> Vec<[[i64; 3]; 4]> {
            let mut out: Vec<[[i64; 3]; 4]> = mesh
                .active_tets()
                .map(|t| {
                    let mut q = mesh.tet(t).vertices().map(|v| *mesh.position(v));
                    q.sort_unstable();
                    q
                })
                .collect();
            out.sort_unstable();
            out
        };
        for (name, points) in point_sets() {
            let mut rng = crate::rng::Rng::new(11);
            let mut orders = vec![points.clone(), points.iter().rev().copied().collect::<Vec<_>>()];
            let mut shuffled = points.clone();
            for k in (1..shuffled.len()).rev() {
                shuffled.swap(k, rng.below(k as u64 + 1) as usize);
            }
            orders.push(shuffled);
            let meshes: Vec<Vec<[[i64; 3]; 4]>> = orders
                .iter()
                .map(|order| {
                    let mut mesh = Mesh::new_cube(5);
                    let mut inserter = Inserter::new(5);
                    for &p in order {
                        inserter.insert_point(&mut mesh, p, None, 0, -1, -1).unwrap();
                    }
                    tets(&mesh)
                })
                .collect();
            assert!(meshes.iter().all(|m| *m == meshes[0]), "{name}");
        }
    }

    #[test]
    fn cube_corners_are_not_free() {
        let mut mesh = mesh_of(&[[1 << 30, 1 << 31, 1 << 32]]);
        assert_eq!(Remover::new(1).remove(&mut mesh, 3).unwrap_err().rule, "kose-kisitli");
    }
}
