//! Facet recovery (T3.3): F0 coverage propagation, F1 bounded flips, F2 facet Steiner points by Rivara bisection,
//! marking. docs/mimari/yuzey-yerlestirme.md "3. Parçalar", "4. İşaret ve aitlik"; docs/mimari/ek-noktalar.md.
//!
//! Every decision is exact: a vertex is in the facet plane when normal . p == offset, sides within the plane are
//! `orient2d_in_plane`, and the side of a plane crossing is an orient3d. The work per facet is its faces times the ring
//! length (F0), MAX_FLIPS flips between two Steiner points (F1) and one insertion per Steiner point (F2).

use std::collections::BTreeSet;

use super::{Lifter, MAX_FLIPS, PlacementStats, Stall, StallStep, conflict, is_free};
use crate::error::MeshError;
use crate::mesh::{MeshRead, MeshWrite, OpKind, TetId, VertexId, VertexKind, VertexRecord, face_key, reason};
use crate::ops::{Inserter, mesh_op, remove_edge_with_face};
use crate::predicates::deep::{self, Pos, Sum, area2_along, cmp_scaled, length2, orient2d_in_plane, orient3d, plane_side};
use crate::predicates::{PlaneFrame, Point, triangle_normal};
use crate::walk::{Walker, edge_ring_into};

/// The plane of a facet and its projection frame.
struct Plane {
    normal: [i128; 3],
    offset: i128,
    frame: PlaneFrame,
}

impl Plane {
    /// Sign of normal . p - offset: 0 in the plane, > 0 on the outer side (the normal points out of the object).
    fn side(&self, p: Pos) -> i32 {
        plane_side(&self.normal, self.offset, p)
    }

    /// Adds the doubled in-plane area of the triangle along the dropped axis to a sum (exact): in i128 for grid
    /// corners, as an integer over a power of two when a corner lies below the grid.
    fn add_area(&self, sum: &mut Sum, p: [Pos; 3]) {
        let axis = self.frame.dropped_axis();
        match p {
            [Pos::Grid(a), Pos::Grid(b), Pos::Grid(c)] => sum.add_grid(triangle_normal(a, b, c)[axis].abs()),
            [a, b, c] => sum.add(&area2_along(axis, a, b, c)),
        }
    }
}

/// An edge of the propagation front: the mesh edge (x, y) in the facet plane and the side of it still to cover, the
/// side of the in-plane vertex `reference` if `toward`, the other side otherwise. `tet` is a hint containing the edge.
#[derive(Clone, Copy, Debug)]
struct Front {
    x: VertexId,
    y: VertexId,
    reference: VertexId,
    toward: bool,
    tet: TetId,
}

/// How a propagation ended.
enum Coverage {
    Covered,
    /// No face continues the front edge on its side.
    Stuck(Front),
}

/// The facet step with reused buffers.
pub(super) struct FacetRecovery<'s> {
    walker: Walker,
    ring: Vec<TetId>,
    /// Sorted triples of the faces reached, and each face as (tet, face index).
    seen: BTreeSet<[VertexId; 3]>,
    faces: Vec<(TetId, usize)>,
    work: Vec<Front>,
    /// The facet's (sub)segments: the boundary edges of its in-plane triangulation.
    boundary: BTreeSet<(VertexId, VertexId)>,
    covered: Sum,
    region: Sum,
    /// The local update (`super::place_local`): F2 takes a free vertex at its midpoint (`absorbed` marks the last F2
    /// that did), and the free vertices around a stuck front are taken out of the way first.
    lifter: Option<&'s mut Lifter>,
    absorbed: bool,
    stats: &'s mut PlacementStats,
    stall: &'s mut Option<Stall>,
}

impl<'s> FacetRecovery<'s> {
    pub(super) fn new(seed: u64, lifter: Option<&'s mut Lifter>, stats: &'s mut PlacementStats, stall: &'s mut Option<Stall>) -> Self {
        Self {
            walker: Walker::new(seed),
            ring: Vec::new(),
            seen: BTreeSet::new(),
            faces: Vec::new(),
            work: Vec::new(),
            boundary: BTreeSet::new(),
            covered: Sum::ZERO,
            region: Sum::ZERO,
            lifter,
            absorbed: false,
            stats,
            stall,
        }
    }

    /// Recovers and marks the given facets in order. Returns a marked face of the last one (its records are current:
    /// no operation follows its marking), or None for no facet.
    pub(super) fn recover_all<M: MeshWrite>(&mut self, mesh: &mut M, ins: &mut Inserter, facets: &[u32]) -> Result<Option<(TetId, usize)>, MeshError> {
        let mut last = None;
        for &f in facets {
            last = Some(self.recover(mesh, ins, f)?);
        }
        Ok(last)
    }

    /// F0, F1 and F2 for facet f until it is covered, then its marking (one `mark` operation).
    fn recover<M: MeshWrite>(&mut self, mesh: &mut M, ins: &mut Inserter, f: u32) -> Result<(TetId, usize), MeshError> {
        let facet = &mesh.facet(f);
        let frame = PlaneFrame::from_normal(facet.normal).ok_or_else(|| MeshError::new("kisit-parca", format!("facet {f} has a zero normal")))?;
        let plane = Plane { normal: facet.normal, offset: facet.offset, frame };
        let (mut flipped, mut split) = (false, false);
        let mut flips_left = MAX_FLIPS;
        self.start(mesh, &plane, f)?;
        loop {
            match self.propagate(mesh, &plane, f)? {
                Coverage::Covered => break,
                Coverage::Stuck(front) => {
                    let crossing = self.crossing(mesh, &plane, f, &front)?;
                    if flips_left > 0 && self.flip(mesh, &plane, &front, crossing)? {
                        flips_left -= 1;
                        flipped = true;
                        self.stats.f1 += 1;
                        self.work.push(front);
                        continue;
                    }
                    // Out of budget, the local update takes the free vertices around the stuck front out of the way and
                    // starts the facet again. Where nothing is left within the grid's depth, the deep fallback lets the
                    // splits go below it (K56) and the facet starts again too: a failed lift may have flipped faces.
                    match self.steiner(mesh, ins, f, &front, crossing) {
                        Err(e) if e.rule == "ek-nokta-butcesi" => {
                            let mut lifted = false;
                            if self.lifter.is_some() {
                                self.ring(mesh, &front)?;
                                let near: Vec<VertexId> =
                                    self.ring.iter().flat_map(|&t| mesh.tet(t).vertices()).filter(|&v| v != front.x && v != front.y).collect();
                                lifted = self.lifter.as_deref_mut().unwrap().lift(mesh, &near, self.stats)?;
                            }
                            if !lifted && !ins.escalate() {
                                return Err(e);
                            }
                            *self.stall = None;
                            flips_left = MAX_FLIPS;
                            self.start(mesh, &plane, f)?;
                            continue;
                        }
                        result => result?,
                    }
                    split = true;
                    flips_left = MAX_FLIPS;
                    self.start(mesh, &plane, f)?;
                }
            }
        }
        if self.covered != self.region {
            return Err(MeshError::new("kisit-parca", format!("facet {f}: the faces reached cover {:?} of {:?}", self.covered, self.region)));
        }
        match (flipped, split) {
            (_, true) => self.stats.facets_split += 1,
            (true, false) => self.stats.facets_by_flips += 1,
            (false, false) => self.stats.facets_natural += 1,
        }
        let faces = &self.faces;
        debug_assert!(faces.iter().all(|&(t, i)| mesh.tet(t).is_active() && self.seen.contains(&face_key(mesh.tet(t).face(i)))));
        mesh_op(
            mesh,
            OpKind::Mark,
            &format!("facet {f}: {} faces", faces.len()),
            |_| Ok(()),
            |w, ()| {
                for &(t, i) in faces {
                    w.face_mark(t, i, f as i32);
                }
                w.facet_mark(f);
            },
        )?;
        Ok(self.faces[0])
    }

    /// Starts a propagation from every (sub)segment of facet f: each one's front looks for the face on the side of the
    /// facet triangle holding it. A slit (docs/mimari/kesin-temas.md "5."), a segment with the facet on both sides,
    /// lies in two of its triangles and starts a front on each side; like the boundary, the propagation never crosses
    /// it.
    fn start<M: MeshRead>(&mut self, mesh: &M, plane: &Plane, f: u32) -> Result<(), MeshError> {
        let facet = &mesh.facet(f);
        self.seen.clear();
        self.faces.clear();
        self.work.clear();
        self.boundary.clear();
        self.covered = Sum::ZERO;
        self.region = Sum::ZERO;
        for t in &facet.triangles {
            plane.add_area(&mut self.region, t.map(|v| mesh.pos(v)));
        }
        for (a, b, c) in facet.boundary_edges().into_iter().rev() {
            debug_assert!(mesh.segment(a, b).is_some_and(|s| s.protected && s.wings.contains(&f)), "({a}, {b}) of facet {f}");
            let tet = self.walker.find_edge(mesh, a, b).ok_or_else(|| MeshError::new("kisit-kenar", format!("segment ({a}, {b}) of facet {f} is not an edge")))?;
            self.boundary.insert((a, b));
            self.work.push(Front { x: a, y: b, reference: c, toward: true, tet });
        }
        for t in &facet.triangles {
            for k in 0..3 {
                let (a, b, c) = (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]), t[(k + 2) % 3]);
                let slit = mesh.segment(a, b).is_some_and(|s| s.wings.iter().filter(|&&g| g == f).count() == 2);
                if !slit {
                    continue;
                }
                debug_assert!(mesh.segment(a, b).expect("a registered segment").protected, "slit ({a}, {b}) of facet {f}");
                let tet = self.walker.find_edge(mesh, a, b).ok_or_else(|| MeshError::new("kisit-kenar", format!("slit ({a}, {b}) of facet {f} is not an edge")))?;
                self.boundary.insert((a, b));
                self.work.push(Front { x: a, y: b, reference: c, toward: true, tet });
            }
        }
        Ok(())
    }

    /// F0: takes fronts until none is left (covered) or one has no continuation (stuck). A face reached is added
    /// with its area; its other edges become fronts unless they are the facet's segments. A marked face or a
    /// protected segment inside the facet means that the object crosses a constraint: `kisit-cakismasi`.
    fn propagate<M: MeshRead>(&mut self, mesh: &M, plane: &Plane, f: u32) -> Result<Coverage, MeshError> {
        while let Some(front) = self.work.pop() {
            let Some((t, z)) = self.continuation(mesh, plane, &front)? else {
                return Ok(Coverage::Stuck(front));
            };
            let (x, y) = (front.x, front.y);
            if !self.seen.insert(face_key([x, y, z])) {
                continue;
            }
            let r = mesh.tet(t);
            let i = (0..4).find(|&i| ![x, y, z].contains(&r.vertex(i))).unwrap();
            if r.mark(i) >= 0 {
                return Err(conflict(format!("facet {f} overlaps a face of facet {}", r.mark(i))));
            }
            self.faces.push((t, i));
            plane.add_area(&mut self.covered, [x, y, z].map(|v| mesh.pos(v)));
            for (p, q, opposite) in [(x, z, y), (z, y, x)] {
                let key = (p.min(q), p.max(q));
                if self.boundary.contains(&key) {
                    continue;
                }
                if mesh.segment(key.0, key.1).is_some_and(|s| s.protected) {
                    return Err(conflict(format!("segment ({p}, {q}) lies inside facet {f}")));
                }
                self.work.push(Front { x: p, y: q, reference: opposite, toward: false, tet: t });
            }
        }
        Ok(Coverage::Covered)
    }

    /// The ring of the front edge from a tet that contains it (the hint if still valid).
    fn ring<M: MeshRead>(&mut self, mesh: &M, front: &Front) -> Result<(), MeshError> {
        let r = mesh.tet(front.tet);
        let tet = if r.is_active() && r.index_of(front.x).is_some() && r.index_of(front.y).is_some() {
            front.tet
        } else {
            self.walker
                .find_edge(mesh, front.x, front.y)
                .ok_or_else(|| MeshError::new("yuruyus-tutarsiz", format!("front edge ({}, {}) is not an edge", front.x, front.y)))?
        };
        edge_ring_into(mesh, tet, front.x, front.y, &mut self.ring);
        Ok(())
    }

    /// Sign of the side to cover, as `orient2d_in_plane(x, y, ·)` gives it.
    fn side_to_cover<M: MeshRead>(mesh: &M, plane: &Plane, front: &Front) -> i32 {
        let s = orient2d_in_plane(&plane.frame, mesh.pos(front.x), mesh.pos(front.y), mesh.pos(front.reference));
        debug_assert!(s != 0, "the reference of a front is off its line");
        if front.toward { s } else { -s }
    }

    /// The face (x, y, z) continuing the front: z in the plane on the side to cover; with a ring tet holding it.
    fn continuation<M: MeshRead>(&mut self, mesh: &M, plane: &Plane, front: &Front) -> Result<Option<(TetId, VertexId)>, MeshError> {
        self.ring(mesh, front)?;
        let h = Self::side_to_cover(mesh, plane, front);
        let (px, py) = (mesh.pos(front.x), mesh.pos(front.y));
        for &t in &self.ring {
            for z in mesh.tet(t).vertices() {
                if z == front.x || z == front.y {
                    continue;
                }
                let pz = mesh.pos(z);
                if plane.side(pz) == 0 && orient2d_in_plane(&plane.frame, px, py, pz) == h {
                    return Ok(Some((t, z)));
                }
            }
        }
        Ok(None)
    }

    /// The mesh edge de that crosses the facet plane next to the stuck front (x, y), on the side to cover: the edge of
    /// the ring tet (x, y, d, e) whose d and e lie strictly on both sides of the plane with the crossing point on that
    /// side. Returns the tet and d, e. A protected de means that a constraint crosses the facet: `kisit-cakismasi`.
    fn crossing<M: MeshRead>(&mut self, mesh: &M, plane: &Plane, f: u32, front: &Front) -> Result<(TetId, VertexId, VertexId), MeshError> {
        self.ring(mesh, front)?;
        let (x, y) = (front.x, front.y);
        let (px, py, pr) = (mesh.pos(x), mesh.pos(y), mesh.pos(front.reference));
        for &t in &self.ring {
            let mut others = mesh.tet(t).vertices().into_iter().filter(|&v| v != x && v != y);
            let (d, e) = (others.next().unwrap(), others.next().unwrap());
            let (pd, pe) = (mesh.pos(d), mesh.pos(e));
            if plane.side(pd) * plane.side(pe) >= 0 {
                continue;
            }
            // The plane through x, y and d meets the facet plane in the line xy: the crossing point of de lies on e's
            // side of it, the reference on its own side.
            if (orient3d(px, py, pd, pe) == orient3d(px, py, pd, pr)) == front.toward {
                if mesh.segment(d, e).is_some_and(|s| s.protected) {
                    return Err(conflict(format!("segment ({d}, {e}) crosses facet {f}")));
                }
                return Ok((t, d, e));
            }
        }
        Err(MeshError::new("yuruyus-tutarsiz", format!("facet {f}: no edge crosses the plane next to stuck edge ({x}, {y})")))
    }

    /// F1 at a stuck front (x, y) whose crossing edge is de (in tet t): de is removed so that a face (x, y, z) with z in
    /// the plane on the side to cover takes its place, a 3-2 flip when de's ring is (x, y, z), an edge removal holding
    /// the face otherwise. True if a flip was done.
    fn flip<M: MeshWrite>(&mut self, mesh: &mut M, plane: &Plane, front: &Front, (t, d, e): (TetId, VertexId, VertexId)) -> Result<bool, MeshError> {
        let (x, y) = (front.x, front.y);
        let (px, py) = (mesh.pos(x), mesh.pos(y));
        let h = Self::side_to_cover(mesh, plane, front);
        edge_ring_into(mesh, t, d, e, &mut self.ring);
        let mut targets: Vec<VertexId> = Vec::new();
        for &u in &self.ring {
            for z in mesh.tet(u).vertices() {
                let pz = mesh.pos(z);
                if ![x, y, d, e].contains(&z) && !targets.contains(&z) && plane.side(pz) == 0 && orient2d_in_plane(&plane.frame, px, py, pz) == h {
                    targets.push(z);
                }
            }
        }
        for z in targets {
            if remove_edge_with_face(mesh, t, d, e, [x, y, z]).is_ok() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The local update's F2 at an inner edge (a, b) of facet f whose midpoint is a vertex already
    /// (docs/mimari/yerel-guncelleme.md "5."): a free one (a residual or a scene point) is taken as the Steiner point:
    /// its record becomes that of a facet Steiner point of f (so it is not free while f is unmarked) and the facet's two
    /// triangles on (a, b) split at it, in one constraint operation. Returns its depth; any other error stands.
    fn absorb<M: MeshWrite>(&mut self, mesh: &mut M, ins: &mut Inserter, f: u32, a: VertexId, b: VertexId, e: MeshError) -> Result<u32, MeshError> {
        if self.lifter.is_none() || e.rule != "ayni-konum" {
            return Err(e);
        }
        let m = deep::midpoint(mesh.pos(a), mesh.pos(b));
        let hint = Some(mesh.vertex(a).raw_tet() as TetId);
        let Some(v) = ins.vertex_at(mesh, &m, hint)?.filter(|&v| is_free(mesh, &mut self.walker, v)) else { return Err(e) };
        let old = mesh.vertex(v);
        let mut record = VertexRecord::new(VertexKind::FacetSteiner.flags(), f as i32, reason::FACET_RECOVERY, old.born());
        record.0[0] = old.0[0];
        mesh_op(mesh, OpKind::Constraint, &format!("facet {f} ({a}, {b}) absorbs vertex {v}"), |_| Ok(()), |w, ()| {
            w.vertex_rewrite(v, record, None);
            w.facet_split(f, a, b, v);
        })?;
        self.stats.absorbed_in_facets += 1;
        self.absorbed = true;
        Ok(m.pos().depth())
    }

    /// F2 at the crossing edge de of a stuck front (in tet t): the facet triangle holding the point where de pierces the
    /// plane is bisected at the exact midpoint of its longest edge (Rivara): an edge Steiner point if that edge is a
    /// (sub)segment (R3's split, reason F2), a facet Steiner point otherwise. Refining around the piercing point, a
    /// fixed point of the plane while de lives, brings vertices close enough to it that de leaves the mesh. A point on
    /// another constraint or a vertex means that the object meets it. A split out of budget is recorded as the stall.
    fn steiner<M: MeshWrite>(&mut self, mesh: &mut M, ins: &mut Inserter, f: u32, front: &Front, (_, d, e): (TetId, VertexId, VertexId)) -> Result<(), MeshError> {
        let (pd, pe) = (mesh.pos(d), mesh.pos(e));
        // The piercing point X lies on r's side of line pq iff orient3d(p, q, d, e) and orient3d(p, q, d, r) agree (the
        // plane through p, q and d meets the facet plane in pq); 0 puts X on the line.
        let facet = &mesh.facet(f);
        let triangle = facet
            .triangles
            .iter()
            .find(|t| {
                (0..3).all(|k| {
                    let [p, q, r] = [t[k], t[(k + 1) % 3], t[(k + 2) % 3]].map(|v| mesh.pos(v));
                    let s = orient3d(p, q, pd, pe);
                    s == 0 || s == orient3d(p, q, pd, r)
                })
            })
            .copied()
            .ok_or_else(|| MeshError::new("yuruyus-tutarsiz", format!("facet {f}: edge ({d}, {e}) pierces the plane outside the facet")))?;
        // Whether edge (p, q) is at least as long as (a, b): in i128 among grid points.
        let as_long = |(p, q): (VertexId, VertexId), (a, b): (VertexId, VertexId)| match [p, q, a, b].map(|v| mesh.pos(v)) {
            [Pos::Grid(p), Pos::Grid(q), Pos::Grid(a), Pos::Grid(b)] => {
                let length = |x: &Point, y: &Point| (0..3).map(|i| ((x[i] - y[i]) as i128).pow(2)).sum::<i128>();
                length(p, q) >= length(a, b)
            }
            [p, q, a, b] => cmp_scaled(&length2(p, q), &length2(a, b)).is_ge(),
        };
        // The longest edge; the first of equal ones in the triangle's order.
        let (a, b) = (0..3)
            .map(|k| (triangle[k], triangle[(k + 1) % 3]))
            .fold(None, |best: Option<(VertexId, VertexId)>, edge| match best {
                Some(longest) if as_long(longest, edge) => best,
                _ => Some(edge),
            })
            .unwrap();
        let on_segment = self.boundary.contains(&(a.min(b), a.max(b)));
        let split = if on_segment {
            ins.split_segment(mesh, a, b, reason::FACET_RECOVERY).map(|(m, _)| mesh.segment(a, m).expect("a registered segment").depth)
        } else {
            ins.split_facet_edge(mesh, f, a, b, reason::FACET_RECOVERY).map(|(_, depth)| depth).or_else(|e| self.absorb(mesh, ins, f, a, b, e))
        };
        let depth = split.map_err(|err| match err.rule {
            "ayni-konum" | "kisit-ustu" => conflict(format!("facet {f}, edge ({a}, {b}): {}", err.message)),
            "ek-nokta-butcesi" => {
                *self.stall = Some(Stall { step: StallStep::F2, edge: [a, b], facet: Some(f), front: Some([front.x, front.y]), obstacle: Some([d, e]) });
                err
            }
            _ => err,
        })?;
        if on_segment {
            self.stats.edge_steiner += 1;
        } else if !self.absorbed {
            self.stats.facet_steiner += 1;
        }
        self.absorbed = false;
        self.stats.f2 += 1;
        self.stats.max_depth = self.stats.max_depth.max(depth);
        Ok(())
    }
}
