//! Constrained Bowyer-Watson insertion and batch insertion (T1.3); insertion on a constraint segment (T3.2).
//! docs/mimari/ag-islemleri.md "Kısıtlı Bowyer–Watson ekleme", "Kısıt üstüne ekleme", "Toplu ekleme";
//! docs/mimari/sayisal-model.md "Eşitlik kuralı" (a tet enters the cavity only if p is strictly inside its
//! circumsphere).

use std::collections::BTreeMap;

use super::{OpSummary, mesh_op};
use crate::error::MeshError;
use crate::grid::{MAX_DEPTH, Point, S_BITS, midpoint_exact};
use crate::mesh::{Marks, MeshRead, MeshWrite, Neighbor, OpKind, TetId, VertexId, VertexKind, face_key};
use crate::predicates::deep::{self, Place, Pos, insphere_perturbed, orient3d};
use crate::rng::Rng;
use crate::walk::{LocKind, edge_ring, locate};

/// What an insertion may split: nothing (an ordinary point), the constraint segment (a, b) at p, or the inner edge
/// (a, b) of facet f's in-plane triangulation at p (a facet Steiner point; the facet is not marked yet, so p is an
/// ordinary point of the mesh).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Point,
    Segment(VertexId, VertexId),
    Facet(u32, VertexId, VertexId),
}

/// What an inserted vertex records of the objects whose surfaces hold it: an intersection point's objects in its
/// record, and the others in the side table (`Mesh::vertex_owners`).
#[derive(Clone, Debug, Default)]
struct Owners {
    objects: Option<[i32; 3]>,
    others: Vec<u32>,
}

/// Reusable workspace of point insertion: stamped marks, the cavity and its boundary, the walk's random stream.
pub struct Inserter {
    in_cavity: Marks,
    rejected: Marks,
    /// Stamped vertices of the cavity boundary (vertex guard).
    on_boundary: Marks,
    /// Cavity tets in entry order; the first `seeds` contain p in their closure.
    cavity: Vec<TetId>,
    seeds: usize,
    /// Boundary faces: outward vertices seen from the cavity and the owner set of their cavity tet.
    boundary: Vec<([VertexId; 3], u32)>,
    outside: BTreeMap<[VertexId; 3], (TetId, usize)>,
    /// Marked faces split by p: each edge of such a face that does not hold p, with the face's mark. The new face
    /// (edge, p) lies in the face and takes the mark ("Kısıt üstüne ekleme").
    split: Vec<((VertexId, VertexId), i32)>,
    rng: Rng,
    /// Steiner points this workspace may still insert (`split_segment`, `split_facet_edge`); None without a limit. A
    /// test sets it to zero to force a placement's failure (arsiv/gorevler/T5.3.md, T5.3b2).
    budget: Option<u32>,
    /// A tet near the points to come, where a walk without a hint starts (`set_near`); None: the tet of the mesh's
    /// newest vertex (`default_hint`).
    near: Option<TetId>,
    /// The Steiner points may lie below the grid (`set_unbounded_depth`).
    unbounded: bool,
    /// The deep fallback of the placement at hand (`set_deep_fallback`): the Steiner points it may insert once it
    /// goes below the grid; None when not armed, and once taken (`escalate`).
    fallback: Option<u32>,
    /// The placement at hand went below the grid (`escalate`).
    escalated: bool,
}

impl Inserter {
    /// A workspace whose walk randomness comes from `seed` (the world's seed).
    pub fn new(seed: u64) -> Self {
        Self {
            in_cavity: Marks::default(),
            rejected: Marks::default(),
            on_boundary: Marks::default(),
            cavity: Vec::new(),
            seeds: 0,
            boundary: Vec::new(),
            outside: BTreeMap::new(),
            split: Vec::new(),
            rng: Rng::new(seed),
            budget: None,
            near: None,
            unbounded: false,
            fallback: None,
            escalated: false,
        }
    }

    /// The walk's random stream as `new(seed)` starts it, the workspace kept (a unit of the mesh's writing, T1.22 of
    /// this repository: its walks do not depend on the units before it).
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed);
    }

    /// Arms the deep fallback of the placement to come (docs/mimari/yerel-guncelleme.md "7.", the deep rung; K56),
    /// or disarms it: a placement that can go no further within the grid's depth asks for it (`escalate`), and from
    /// there on its splits go below the grid, within `budget` Steiner points.
    pub fn set_deep_fallback(&mut self, budget: Option<u32>) {
        self.fallback = budget;
        self.escalated = false;
    }

    /// Lifts the depth limit for the rest of the placement if its deep fallback is armed: the depth is unbounded and
    /// the Steiner budget is the fallback's. Returns whether it was armed; it is taken, so the next call says no.
    pub fn escalate(&mut self) -> bool {
        let Some(budget) = self.fallback.take() else { return false };
        (self.unbounded, self.budget, self.escalated) = (true, Some(budget), true);
        true
    }

    /// Ends the placement's deep fallback: it is disarmed, and if the placement took it the depth is the grid's
    /// again and the Steiner budget is gone. Returns whether the placement went below the grid.
    pub fn end_deep_fallback(&mut self) -> bool {
        self.fallback = None;
        let escalated = std::mem::take(&mut self.escalated);
        if escalated {
            (self.unbounded, self.budget) = (false, None);
        }
        escalated
    }

    /// Lets the Steiner points of this workspace go below the grid from now on, or not (K56;
    /// docs/mimari/ek-noktalar.md "Bütçeler"). Without it a split stops at depth D_EN_ÇOK and at a midpoint that is
    /// not a grid point, with `ek-nokta-butcesi`; with it a split always has its midpoint, a deep point where the grid
    /// has none, and only the Steiner budget (`set_steiner_budget`) ends a placement's splits.
    pub fn set_unbounded_depth(&mut self, unbounded: bool) {
        self.unbounded = unbounded;
    }

    /// The exact midpoint of the mesh edge (a, b): the grid's where it has one; otherwise a deep point if the depth is
    /// unbounded, and `ek-nokta-butcesi` if not.
    fn midpoint<M: MeshRead>(&self, mesh: &M, a: VertexId, b: VertexId) -> Result<Place, MeshError> {
        match (mesh.pos(a), mesh.pos(b)) {
            (Pos::Grid(p), Pos::Grid(q)) => match midpoint_exact(p, q) {
                Ok((m, _)) => Ok(Place::Grid(m)),
                Err(_) if self.unbounded => Ok(deep::midpoint(p, q)),
                Err(e) => Err(e),
            },
            (p, q) if self.unbounded => Ok(deep::midpoint(p, q)),
            (p, q) => Err(MeshError::new("ek-nokta-butcesi", format!("the midpoint of {p} and {q} is below the grid (depth budget {MAX_DEPTH} used up)"))),
        }
    }

    /// Limits the Steiner points this workspace inserts from now on (None: no limit). Out of it, `split_segment` and
    /// `split_facet_edge` fail with `ek-nokta-butcesi` and leave the mesh untouched.
    pub fn set_steiner_budget(&mut self, budget: Option<u32>) {
        self.budget = budget;
    }

    /// Where the walks without a hint start from now on (T6.8b): a tet near the points to come, or None for the tet
    /// of the mesh's newest vertex. A local placement gives the tet of the vertex it placed last, so that a walk costs
    /// the way from there and not the way across the mesh. A tet that is no longer active is not used.
    pub fn set_near(&mut self, near: Option<TetId>) {
        self.near = near;
    }

    /// The tet a walk starts from: the hint, else the near tet, else the newest vertex's; the first that is active.
    fn start<M: MeshRead>(&self, mesh: &M, hint: Option<TetId>) -> TetId {
        let active = |t: &TetId| (*t as usize) < mesh.tet_slots() && mesh.tet(*t).is_active();
        hint.filter(active).or(self.near.filter(active)).unwrap_or_else(|| default_hint(mesh))
    }

    /// Whether the Steiner points of this workspace may lie below the grid (`set_unbounded_depth`).
    pub fn unbounded_depth(&self) -> bool {
        self.unbounded
    }

    /// The vertex at p, if p is one (a walk from `hint`, or from where `start` says).
    pub fn vertex_at<'a, M: MeshRead>(&mut self, mesh: &M, p: impl Into<Pos<'a>>, hint: Option<TetId>) -> Result<Option<VertexId>, MeshError> {
        let start = self.start(mesh, hint);
        let at = locate(mesh, p, start, &mut self.rng)?;
        Ok(match at.kind {
            LocKind::Vertex(i) => Some(mesh.tet(at.tet).vertex(i)),
            _ => None,
        })
    }

    /// Takes one Steiner point from the budget, or fails with `ek-nokta-butcesi` when none is left.
    fn spend(&mut self, what: &str) -> Result<(), MeshError> {
        match &mut self.budget {
            Some(0) => Err(MeshError::new("ek-nokta-butcesi", format!("{what}: the Steiner budget of this placement is used up"))),
            Some(n) => {
                *n -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Inserts p (docs/mimari/ag-islemleri.md "Kısıtlı Bowyer–Watson ekleme"). `hint` is a tet to start the walk
    /// from (if None or not active: the near tet, else the newest vertex's; `set_near`). Errors leave the mesh
    /// untouched: `cerceve-disi` (p not strictly inside the cube), `ayni-konum` (p is a vertex), `kisit-ustu` (p on a
    /// marked face, on a protected
    /// segment or on an edge of a marked face: only `split_segment` inserts there), `yuruyus-siniri`.
    pub fn insert_point<M: MeshWrite>(
        &mut self,
        mesh: &mut M,
        p: Point,
        hint: Option<TetId>,
        flags: i32,
        source: i32,
        source_index: i32,
    ) -> Result<(VertexId, OpSummary), MeshError> {
        self.insert(mesh, Place::Grid(p), hint, Target::Point, OpKind::Insert, "", [flags, source, source_index], Owners::default())
    }

    /// Inserts an intersection point (docs/mimari/ic-ice-gecme.md "6."): an ordinary insertion of a vertex of kind
    /// `Intersection` whose `source` is the point's id in the arrangement. Its objects (ascending, at least two) go to
    /// the record, the first three, and past them to the side table (docs/mimari/kesin-temas.md "6."). Errors as
    /// `insert_point`.
    pub fn insert_intersection<M: MeshWrite>(&mut self, mesh: &mut M, p: Point, hint: Option<TetId>, point: u32, objects: &[u32]) -> Result<(VertexId, OpSummary), MeshError> {
        let fields = [VertexKind::Intersection.flags(), point as i32, -1];
        let mut first = [-1; 3];
        for (k, &o) in objects.iter().take(3).enumerate() {
            first[k] = o as i32;
        }
        let owners = Owners { objects: Some(first), others: objects.iter().skip(3).copied().collect() };
        self.insert(mesh, Place::Grid(p), hint, Target::Point, OpKind::Insert, "intersection point", fields, owners)
    }

    /// Inserts vertex `vertex` of `object` (an input vertex) where the surfaces of other objects hold it too
    /// (docs/mimari/kesin-temas.md "6."): its record names the object, the side table the others (ascending; empty
    /// for a vertex no other surface holds). Errors as `insert_point`.
    pub fn insert_input<M: MeshWrite>(&mut self, mesh: &mut M, p: Point, hint: Option<TetId>, object: u32, vertex: u32, others: &[u32]) -> Result<(VertexId, OpSummary), MeshError> {
        let fields = [VertexKind::Input.flags(), object as i32, vertex as i32];
        let owners = Owners { objects: None, others: others.to_vec() };
        self.insert(mesh, Place::Grid(p), hint, Target::Point, OpKind::Insert, "", fields, owners)
    }

    /// Inserts points in the given order (see `brio_order`), each walk starting at the previous vertex's tet.
    pub fn insert_points<M: MeshWrite>(&mut self, mesh: &mut M, points: &[Point], flags: i32) -> Result<Vec<VertexId>, MeshError> {
        let mut vertices = Vec::with_capacity(points.len());
        for p in points {
            let (v, _) = self.insert_point(mesh, *p, None, flags, -1, -1)?;
            vertices.push(v);
        }
        Ok(vertices)
    }

    /// Splits the constraint segment (a, b) at its exact midpoint m, an edge Steiner point (docs/mimari/ek-noktalar.md;
    /// `source` the original segment, `source_index` the reason code). If (a, b) is an edge, m is inserted on it
    /// ("Kısıt üstüne ekleme"): the cavity is the whole ring and its sides grow apart from the marked faces around
    /// the edge, which are split at m; otherwise (R3 of a missing segment) m is an ordinary point. In the same
    /// operation the segment record is replaced by (a, m) and (m, b) (`OpWriter::segment_split`).
    ///
    /// Errors leave the mesh untouched: `kisit-yok` (no such segment), `ek-nokta-butcesi` (depth D_EN_ÇOK reached or
    /// the midpoint is off the grid; neither with the depth unbounded, `set_unbounded_depth`), and those of
    /// `insert_point`; `kisit-ustu` and `ayni-konum` mean that the segment runs through another constraint or a
    /// vertex.
    pub fn split_segment<M: MeshWrite>(&mut self, mesh: &mut M, a: VertexId, b: VertexId, reason: i32) -> Result<(VertexId, OpSummary), MeshError> {
        let Some(segment) = mesh.segment(a, b) else {
            return Err(MeshError::new("kisit-yok", format!("({a}, {b}) is not a constraint segment")));
        };
        if segment.depth >= MAX_DEPTH && !self.unbounded {
            return Err(MeshError::new(
                "ek-nokta-butcesi",
                format!("segment {} ({a}, {b}) is at split depth {}: D_EN_ÇOK = {MAX_DEPTH} reached", segment.id, segment.depth),
            ));
        }
        let m = self.midpoint(mesh, a, b)?;
        let text = format!("segment {} ({a}, {b}), depth {}", segment.id, segment.depth + 1);
        let fields = [VertexKind::EdgeSteiner.flags(), segment.root() as i32, reason];
        let hint = Some(mesh.vertex(a).raw_tet() as TetId);
        let budget = self.budget;
        self.spend(&format!("segment ({a}, {b})"))?;
        let inserted = self.insert(mesh, m, hint, Target::Segment(a, b), OpKind::ConstraintInsert, &text, fields, Owners::default());
        if inserted.is_err() {
            self.budget = budget;
        }
        inserted
    }

    /// Inserts the exact midpoint m of the inner edge (a, b) of facet f's in-plane triangulation, a facet Steiner point
    /// (docs/mimari/ek-noktalar.md; `source` the facet, `source_index` the reason code), and in the same operation
    /// splits the two facet triangles on (a, b) at m (`OpWriter::facet_split`). The facet must not be marked yet (F2 of
    /// docs/mimari/yuzey-yerlestirme.md inserts before marking), so m is an ordinary point of the mesh. Returns m and
    /// its midpoint depth.
    ///
    /// Errors leave the mesh untouched: `ek-nokta-butcesi` (the midpoint is off the grid: depth D_EN_ÇOK used up),
    /// `kisit-yok` (a marked facet or not an inner edge of it), and those of `insert_point`; `kisit-ustu` and
    /// `ayni-konum` mean that another constraint or a vertex lies inside the facet.
    pub fn split_facet_edge<M: MeshWrite>(&mut self, mesh: &mut M, f: u32, a: VertexId, b: VertexId, reason: i32) -> Result<(VertexId, u32), MeshError> {
        let Some(facet) = mesh.facet_get(f) else {
            return Err(MeshError::new("kisit-yok", format!("facet {f} does not exist")));
        };
        let inner = facet.triangles.iter().filter(|t| t.contains(&a) && t.contains(&b)).count() == 2;
        if facet.marked || !inner {
            return Err(MeshError::new("kisit-yok", format!("({a}, {b}) is not an inner edge of unmarked facet {f}")));
        }
        let m = self.midpoint(mesh, a, b)?;
        let depth = m.pos().depth();
        let text = format!("facet {f} ({a}, {b}), depth {depth}");
        let fields = [VertexKind::FacetSteiner.flags(), f as i32, reason];
        let hint = Some(mesh.vertex(a).raw_tet() as TetId);
        let budget = self.budget;
        self.spend(&format!("facet {f} ({a}, {b})"))?;
        let inserted = self.insert(mesh, m, hint, Target::Facet(f, a, b), OpKind::ConstraintInsert, &text, fields, Owners::default());
        if inserted.is_err() {
            self.budget = budget;
        }
        let (v, _) = inserted?;
        Ok((v, depth))
    }

    #[allow(clippy::too_many_arguments)]
    fn insert<M: MeshWrite>(
        &mut self,
        mesh: &mut M,
        p: Place,
        hint: Option<TetId>,
        target: Target,
        kind: OpKind,
        reason: &str,
        [flags, source, source_index]: [i32; 3],
        owners: Owners,
    ) -> Result<(VertexId, OpSummary), MeshError> {
        let mut vertex = 0;
        let summary = mesh_op(
            mesh,
            kind,
            reason,
            |m| {
                self.plan(m, p.pos(), hint, target)?;
                Ok(&mut *self)
            },
            |w, plan| {
                vertex = w.vertex_add_at(p.clone(), flags, source, source_index);
                if let Some(objects) = owners.objects {
                    w.vertex_set_objects(vertex, objects);
                }
                if !owners.others.is_empty() {
                    w.vertex_add_owners(vertex, owners.others);
                }
                for &t in &plan.cavity {
                    w.tet_remove(t);
                }
                for &([a, b, c], owner) in &plan.boundary {
                    // Faces 0, 1, 2 of (a, c, b, p) hold p and the edges (c, b), (a, b), (a, c).
                    let marks = [plan.split_mark(c, b), plan.split_mark(a, b), plan.split_mark(a, c), -1];
                    w.tet_create([a, c, b, vertex], marks, owner);
                }
                w.link(&plan.outside);
                match target {
                    Target::Segment(a, b) => w.segment_split(a, b, vertex),
                    Target::Facet(f, a, b) => w.facet_split(f, a, b, vertex),
                    Target::Point => {}
                }
            },
        )?;
        Ok((vertex, summary))
    }

    /// The mark of the new face (x, y, p): that of the marked face p splits through edge (x, y), or -1.
    fn split_mark(&self, x: VertexId, y: VertexId) -> i32 {
        let key = (x.min(y), x.max(y));
        self.split.iter().find(|(e, _)| *e == key).map_or(-1, |&(_, mark)| mark)
    }

    /// Read-only plan: locate, cavity, protected edges, star test, vertex guard, boundary.
    fn plan<M: MeshRead>(&mut self, mesh: &M, p: Pos, hint: Option<TetId>, target: Target) -> Result<(), MeshError> {
        if !p.strictly_inside() {
            return Err(MeshError::new("cerceve-disi", format!("{p} is not strictly inside the cube")));
        }
        let start = self.start(mesh, hint);
        let at = locate(mesh, p, start, &mut self.rng)?;
        let r = *mesh.tet(at.tet);
        self.in_cavity.begin(mesh.tet_slots());
        self.rejected.begin(mesh.tet_slots());
        self.cavity.clear();
        self.split.clear();
        match at.kind {
            LocKind::Vertex(i) => {
                return Err(MeshError::new("ayni-konum", format!("{p} is vertex {}", r.vertex(i))));
            }
            LocKind::Inside => self.cavity.push(at.tet),
            LocKind::Face(i) => {
                if r.mark(i) >= 0 {
                    return Err(on_constraint(p, "a marked face"));
                }
                let Neighbor::Tet(u) = r.neighbor(i) else {
                    return Err(MeshError::new("cerceve-disi", format!("{p} is on a cube face")));
                };
                self.cavity.extend([at.tet, u]);
            }
            LocKind::Edge(i, j) => {
                let (a, b) = (r.vertex(i), r.vertex(j));
                let on_target = matches!(target, Target::Segment(x, y) if (x.min(y), x.max(y)) == (a.min(b), a.max(b)));
                if !on_target && mesh.segment(a, b).is_some_and(|s| s.protected) {
                    return Err(on_constraint(p, "a protected segment"));
                }
                let ring = edge_ring(mesh, at.tet, a, b);
                for &t in &ring {
                    let rt = mesh.tet(t);
                    for k in (0..4).filter(|&k| rt.vertex(k) != a && rt.vertex(k) != b && rt.mark(k) >= 0) {
                        if !on_target {
                            return Err(on_constraint(p, "an edge of a marked face"));
                        }
                        // Face k holds a, b and x; it is seen from both of its tets, so keep one entry per edge.
                        let x = rt.face(k).into_iter().find(|&v| v != a && v != b).unwrap();
                        for e in [(a.min(x), a.max(x)), (b.min(x), b.max(x))] {
                            if !self.split.iter().any(|(f, _)| *f == e) {
                                self.split.push((e, rt.mark(k)));
                            }
                        }
                    }
                }
                self.cavity.extend(ring);
            }
        }
        if let Target::Segment(a, b) = target
            && mesh.segment(a, b).is_some_and(|s| s.protected)
            && self.cavity.len() < 3
        {
            // A protected segment is an edge, so its midpoint is on it and the seeds are its ring.
            return Err(MeshError::new("yuruyus-tutarsiz", format!("the midpoint of protected segment ({a}, {b}) is not on it")));
        }
        self.seeds = self.cavity.len();
        for &t in &self.cavity {
            self.in_cavity.set(t);
        }
        self.grow(mesh, p);
        loop {
            let protected_changed = self.keep_protected_edges(mesh);
            let star_changed = self.enforce_star(mesh, p)?;
            let vertex_changed = !protected_changed && !star_changed && self.keep_vertices(mesh);
            if !protected_changed && !star_changed && !vertex_changed {
                break;
            }
        }
        self.collect_boundary(mesh);
        Ok(())
    }

    /// Breadth-first growth: a neighbor enters if the shared face is unmarked, p is inside its perturbed circumsphere
    /// (`deep::insphere_perturbed`, T6.25a: on the sphere the lexicographic perturbation decides),
    /// and no marked face separates it from the cavity (a marked face never ends up inside the cavity, K6; the marked
    /// faces p splits are between seeds).
    fn grow<M: MeshRead>(&mut self, mesh: &M, p: Pos) {
        let mut next = 0;
        while next < self.cavity.len() {
            let t = self.cavity[next];
            next += 1;
            let r = *mesh.tet(t);
            for i in 0..4 {
                let Neighbor::Tet(u) = r.neighbor(i) else { continue };
                if r.mark(i) >= 0 || self.in_cavity.get(u) || self.rejected.get(u) {
                    continue;
                }
                let ru = mesh.tet(u);
                let q = ru.vertices().map(|v| mesh.pos(v));
                let blocked = (0..4).any(|j| matches!(ru.neighbor(j), Neighbor::Tet(w) if ru.mark(j) >= 0 && self.in_cavity.get(w)));
                if !blocked && insphere_perturbed(q[0], q[1], q[2], q[3], p) > 0 {
                    self.in_cavity.set(u);
                    self.cavity.push(u);
                } else {
                    self.rejected.set(u);
                }
            }
        }
    }

    /// Protected-edge rule: if the cavity holds the whole ring of a protected segment, the ring tet that does not
    /// contain p and entered last leaves the cavity. Returns true if the cavity changed. The segment a split
    /// inserts on is in seeds only, so it is not checked here.
    fn keep_protected_edges<M: MeshRead>(&mut self, mesh: &M) -> bool {
        if !mesh.has_segments() {
            return false;
        }
        let mut changed = false;
        let mut k = self.seeds;
        while k < self.cavity.len() {
            let t = self.cavity[k];
            k += 1;
            let v = mesh.tet(t).vertices();
            for (i, j) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)] {
                let (a, b) = (v[i].min(v[j]), v[i].max(v[j]));
                if !mesh.segment(a, b).is_some_and(|s| s.protected) || !self.in_cavity.get(t) {
                    continue;
                }
                let ring = edge_ring(mesh, t, a, b);
                if ring.iter().all(|&u| self.in_cavity.get(u)) {
                    let last = self.cavity[self.seeds..]
                        .iter()
                        .rev()
                        .copied()
                        .find(|u| ring.contains(u))
                        .expect("a ring wholly in the cavity has a non-seed tet");
                    self.in_cavity.clear(last);
                    changed = true;
                }
            }
        }
        if changed {
            let in_cavity = &self.in_cavity;
            self.cavity.retain(|&t| in_cavity.get(t));
        }
        changed
    }

    /// Star test: p must be strictly on the inner side of every boundary face; the cavity tet of an offending face
    /// leaves the cavity. Returns true if the cavity changed.
    fn enforce_star<M: MeshRead>(&mut self, mesh: &M, p: Pos) -> Result<bool, MeshError> {
        let mut changed = false;
        for k in 0..self.cavity.len() {
            let t = self.cavity[k];
            let r = mesh.tet(t);
            let offending = (0..4).any(|i| {
                let f = r.face(i).map(|v| mesh.pos(v));
                self.is_boundary(r.neighbor(i)) && orient3d(f[0], f[1], f[2], p) >= 0
            });
            if offending {
                if k < self.seeds {
                    return Err(MeshError::new("yildiz", format!("{p}: a tet containing p fails the star test")));
                }
                self.in_cavity.clear(t);
                changed = true;
            }
        }
        if changed {
            let in_cavity = &self.in_cavity;
            self.cavity.retain(|&t| in_cavity.get(t));
        }
        Ok(changed)
    }

    /// Vertex guard: every vertex of a cavity tet must be on the cavity boundary, or the filling would drop it. In a
    /// Delaunay mesh this always holds; after recovery flips a star-shaped cavity can enclose a vertex. For each
    /// enclosed vertex the non-seed cavity tet holding it that entered last leaves the cavity (its faces at the
    /// vertex then are boundary faces). Returns true if the cavity changed.
    fn keep_vertices<M: MeshRead>(&mut self, mesh: &M) -> bool {
        self.on_boundary.begin(mesh.vertex_slots());
        for &t in &self.cavity {
            let r = mesh.tet(t);
            for i in 0..4 {
                if self.is_boundary(r.neighbor(i)) {
                    for v in r.face(i) {
                        self.on_boundary.set(v);
                    }
                }
            }
        }
        let mut changed = false;
        for k in 0..self.cavity.len() {
            let t = self.cavity[k];
            if !self.in_cavity.get(t) {
                continue;
            }
            for v in mesh.tet(t).vertices() {
                if self.on_boundary.get(v) {
                    continue;
                }
                let last = self.cavity[self.seeds..]
                    .iter()
                    .rev()
                    .copied()
                    .find(|&u| self.in_cavity.get(u) && mesh.tet(u).index_of(v).is_some())
                    .expect("a vertex inside the cavity has non-seed tets around it");
                self.in_cavity.clear(last);
                self.on_boundary.set(v);
                changed = true;
            }
        }
        if changed {
            let in_cavity = &self.in_cavity;
            self.cavity.retain(|&t| in_cavity.get(t));
        }
        changed
    }

    /// True if what lies across a face of a cavity tet is outside the cavity (a tet not in it, or the frame).
    fn is_boundary(&self, n: Neighbor) -> bool {
        match n {
            Neighbor::Frame(_) => true,
            Neighbor::Tet(u) => !self.in_cavity.get(u),
        }
    }

    fn collect_boundary<M: MeshRead>(&mut self, mesh: &M) {
        self.boundary.clear();
        self.outside.clear();
        for &t in &self.cavity {
            let r = mesh.tet(t);
            for i in 0..4 {
                match r.neighbor(i) {
                    Neighbor::Tet(u) if self.in_cavity.get(u) => {}
                    Neighbor::Tet(u) => {
                        self.boundary.push((r.face(i), r.owner()));
                        self.outside.insert(face_key(r.face(i)), (u, r.nface(i)));
                    }
                    Neighbor::Frame(_) => self.boundary.push((r.face(i), r.owner())),
                }
            }
        }
        // Each split edge is on the boundary in exactly two faces, one on each side of the split face.
        debug_assert!(
            self.split.iter().all(|&((x, y), _)| self.boundary.iter().filter(|(f, _)| f.contains(&x) && f.contains(&y)).count() == 2),
            "a marked face split by p must leave two halves on the cavity boundary"
        );
    }
}

fn on_constraint(p: Pos, what: &str) -> MeshError {
    MeshError::new("kisit-ustu", format!("{p} lies on {what}; only a split of that constraint inserts there"))
}

/// The tet of the most recent vertex (always active after an operation).
pub(crate) fn default_hint<M: MeshRead>(mesh: &M) -> TetId {
    mesh.newest_hint()
}

/// Insertion order for a batch (docs/mimari/ag-islemleri.md "Toplu ekleme"): a seeded shuffle split into BRIO rounds
/// whose sizes double (the last round is half of all points), each round sorted along a 3D Hilbert curve.
pub fn brio_order(points: &[Point], seed: u64) -> Vec<Point> {
    brio_permutation(points, seed).into_iter().map(|i| points[i]).collect()
}

/// `brio_order` as indices into `points`.
pub fn brio_permutation(points: &[Point], seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..points.len()).collect();
    Rng::new(seed ^ 0xb410_0e7d).shuffle(&mut order);
    let mut bounds = vec![points.len()];
    let mut m = points.len();
    while m > 64 {
        m /= 2;
        bounds.push(m);
    }
    bounds.push(0);
    bounds.reverse();
    for w in bounds.windows(2) {
        // Cached key: one hilbert_index per point instead of one per comparison. (key, i) is unique, so the
        // order is the same for any sort.
        order[w[0]..w[1]].sort_by_cached_key(|&i| (hilbert_index(&points[i]), i));
    }
    order
}

/// Bits per axis of the Hilbert key.
const HILBERT_BITS: u32 = 16;

/// Position of p along a 3D Hilbert curve over the cube at 2^16 cells per axis (Skilling 2004, axes to transpose).
pub fn hilbert_index(p: &Point) -> u64 {
    let mut x = p.map(|c| (c >> (S_BITS - HILBERT_BITS)).clamp(0, (1 << HILBERT_BITS) - 1) as u32);
    let top = 1u32 << (HILBERT_BITS - 1);
    let mut q = top;
    while q > 1 {
        let low = q - 1;
        for i in 0..3 {
            if x[i] & q != 0 {
                x[0] ^= low;
            } else {
                let t = (x[0] ^ x[i]) & low;
                x[0] ^= t;
                x[i] ^= t;
            }
        }
        q >>= 1;
    }
    for i in 1..3 {
        x[i] ^= x[i - 1];
    }
    let mut t = 0;
    q = top;
    while q > 1 {
        if x[2] & q != 0 {
            t ^= q - 1;
        }
        q >>= 1;
    }
    for c in &mut x {
        *c ^= t;
    }
    let mut key = 0u64;
    for bit in (0..HILBERT_BITS).rev() {
        for c in x {
            key = key << 1 | ((c >> bit) & 1) as u64;
        }
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::audit::audit_global;
    use crate::grid::{Q, S};
    use crate::mesh::{Segment, cube_corner};

    #[test]
    fn the_first_interior_point_empties_the_cube_into_twelve_tets() {
        let mut mesh = Mesh::new_cube(1);
        let mut ins = Inserter::new(1);
        let (v, summary) = ins.insert_point(&mut mesh, [S / 2 + Q, S / 3, S / 2 - 5 * Q], None, 0, -1, -1).unwrap();
        assert_eq!(v, 8);
        assert_eq!((summary.removed.len(), summary.created.len()), (6, 12));
        assert_eq!(mesh.tet_count(), 12);
        assert_eq!(audit_global(&mesh), Vec::new());
    }

    #[test]
    fn errors_leave_the_mesh_untouched() {
        let mut mesh = Mesh::new_cube(1);
        let mut ins = Inserter::new(1);
        ins.insert_point(&mut mesh, [S / 2; 3], None, 0, -1, -1).unwrap();
        let before = mesh.clone();
        let rule = |r: Result<_, MeshError>| r.unwrap_err().rule;
        assert_eq!(rule(ins.insert_point(&mut mesh, [S / 2; 3], None, 0, -1, -1)), "ayni-konum");
        assert_eq!(rule(ins.insert_point(&mut mesh, [0, S / 2, S / 2], None, 0, -1, -1)), "cerceve-disi");
        assert_eq!(rule(ins.insert_point(&mut mesh, [S + 1, S / 2, S / 2], None, 0, -1, -1)), "cerceve-disi");
        assert_eq!(mesh, before);
    }

    #[test]
    fn points_on_faces_and_edges_are_inserted() {
        let mut mesh = Mesh::new_cube(1);
        let mut ins = Inserter::new(4);
        // On the main diagonal (an edge of all six tets), then on inner faces and edges of the result.
        let points = [[S / 4; 3], [S / 2, S / 2, S / 4], [S / 2; 3], [S / 4, S / 4, S / 2], [3 * S / 4; 3]];
        for p in points {
            ins.insert_point(&mut mesh, p, None, 0, -1, -1).unwrap();
            assert_eq!(audit_global(&mesh), Vec::new(), "after {p:?}");
        }
    }

    #[test]
    fn a_protected_segment_survives_an_insertion_that_would_remove_it() {
        // The diagonal 0-7 is in all six tets, whose circumsphere is the cube's: any interior point would empty the
        // cube. Protected, the diagonal must stay an edge.
        let mut mesh = Mesh::new_cube(1);
        mesh.segments.insert((0, 7), Segment { id: 0, wings: vec![0, 0], parent: -1, depth: 0, protected: true, recovery: None });
        let mut ins = Inserter::new(1);
        let p = [S / 2 + 7 * Q, S / 3, S / 2];
        ins.insert_point(&mut mesh, p, None, 0, -1, -1).unwrap();
        // The segment has no facets, so `kenar-kanat` reports its wings; the mesh itself has only warnings.
        let rules: Vec<_> = audit_global(&mesh).iter().map(|v| v.rule).collect();
        assert!(rules.iter().all(|&r| r == "kisitli-delaunay" || r == "kenar-kanat"), "{rules:?}");
        assert!(mesh.active_tets().any(|t| mesh.tet(t).index_of(0).is_some() && mesh.tet(t).index_of(7).is_some()));
    }

    #[test]
    fn a_marked_face_is_never_removed() {
        let mut mesh = Mesh::new_cube(1);
        let (t, i) = mesh
            .active_tets()
            .flat_map(|t| (0..4).map(move |i| (t, i)))
            .find(|&(t, i)| matches!(mesh.tet(t).neighbor(i), Neighbor::Tet(_)))
            .unwrap();
        let Neighbor::Tet(u) = mesh.tet(t).neighbor(i) else { unreachable!() };
        let j = mesh.tet(t).nface(i);
        mesh.tets[t as usize].set_mark(i, 0);
        mesh.tets[u as usize].set_mark(j, 0);
        let key = face_key(mesh.tet(t).face(i));
        let mut ins = Inserter::new(2);
        for p in [[S / 2 + 3 * Q, S / 3, S / 2 + Q], [S / 5, S / 2, 2 * S / 3], [2 * S / 3, S / 4, S / 6]] {
            match ins.insert_point(&mut mesh, p, None, 0, -1, -1) {
                Ok(_) | Err(MeshError { rule: "kisit-ustu", .. }) => {}
                Err(e) => panic!("{e}"),
            }
            let marked = mesh.active_tets().any(|t| (0..4).any(|i| face_key(mesh.tet(t).face(i)) == key && mesh.tet(t).mark(i) == 0));
            assert!(marked, "the marked face is gone after {p:?}");
        }
    }

    #[test]
    fn brio_rounds_double_and_follow_the_hilbert_curve() {
        let points: Vec<Point> = (0..1000).map(|i| [Q * (1 + i % 97), Q * (1 + i % 89), Q * (1 + i % 83)]).collect();
        let order = brio_order(&points, 3);
        let mut sorted = order.clone();
        sorted.sort_unstable();
        let mut expected = points.clone();
        expected.sort_unstable();
        assert_eq!(sorted, expected, "a permutation");
        assert_eq!(order, brio_order(&points, 3));
        assert_ne!(order, brio_order(&points, 4));
        // The last round (500 points) is Hilbert-sorted.
        assert!(order[500..].windows(2).all(|w| hilbert_index(&w[0]) <= hilbert_index(&w[1])));
    }

    #[test]
    fn hilbert_keys_are_a_bijection_on_a_small_grid() {
        // At 16 bits per axis, a 4 x 4 x 4 block of top cells must get 64 distinct keys that are adjacent along the
        // curve within the block's key range.
        let cell = 1i64 << (S_BITS - HILBERT_BITS);
        let mut keys: Vec<u64> = (0..64).map(|m| hilbert_index(&[(m % 4) * cell, (m / 4 % 4) * cell, (m / 16) * cell])).collect();
        keys.sort_unstable();
        assert_eq!(keys, (0..64).collect::<Vec<u64>>());
        let _ = cube_corner(0);
    }
}
