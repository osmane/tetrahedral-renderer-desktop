//! Object placement (T3.2, T3.3): one sequence of operations with a rollback, the vertex step, constraint segments by
//! R0-R3 with edge Steiner points, facets by F0-F2 (`facet`) with their marks, the owner sets (`owner`), statistics,
//! and the diagnosis of a refusal (`Refusal`, `Stall`; T5.6). docs/mimari/yuzey-yerlestirme.md;
//! docs/mimari/ek-noktalar.md; docs/mimari/aitlik.md.
//!
//! Every decision is exact: the walk and the flips use `predicates`, segments are ordered by their exact squared
//! length. The work per segment and per facet is bounded (B_ÇEVİRME flips, D_EN_ÇOK splits); there is no global scan.

mod facet;

use std::collections::{BTreeMap, BTreeSet};

use crate::error::MeshError;
use crate::grid::{MAX_DEPTH, Point};
use crate::predicates::deep::{Pos, strictly_between};
use crate::intersect::{Arrangement, Components, PointKind, Representation};
use crate::mesh::{Facet, Mesh, MeshRead, MeshWrite, OpKind, Recovery, TetId, VertexId, VertexKind, VertexRecord, reason};
use crate::ops::{self, Inserter, Remover, brio_permutation, free_vertex_problem, mesh_op};
use crate::owner;
use crate::surface::{Surface, SurfaceSegment};
use crate::walk::{Endpoint, Visit, WalkEvent, Walker, edge_ring};

/// B_ÇEVİRME: most flips of the bounded flip attempt R2 (docs/mimari/ek-noktalar.md "Bütçeler").
pub const MAX_FLIPS: u32 = 16;

/// D_YOL: from this split depth on, the local update takes the free vertices next to a missing subsegment out of the way
/// before R3 splits it again (docs/mimari/yerel-guncelleme.md "5.", "9."; `Lifter`).
pub const LIFT_DEPTH: u32 = 8;

/// E_UYARI as a ratio: Steiner points per input vertex above numerator / denominator give a warning.
pub const STEINER_WARNING: (u32, u32) = (1, 2);

/// Placement statistics of one object (docs/mimari/yuzey-yerlestirme.md "5. İstatistik").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlacementStats {
    /// Input vertices of the object.
    pub vertices: u32,
    /// Original constraint segments.
    pub segments: u32,
    /// Originals that were edges right after the vertex step.
    pub natural: u32,
    /// Originals missing after the vertex step that the recovery of shorter segments brought in.
    pub later: u32,
    /// Originals recovered by R1 or by R2 without a split.
    pub by_flip: u32,
    pub by_flips: u32,
    /// Originals that needed R3.
    pub split: u32,
    /// Steps over all (sub)segments: R1 and R2 successes, R3 splits.
    pub r1: u32,
    pub r2: u32,
    pub r3: u32,
    /// Flips done by R1 and R2 (successful ones; R2 attempts that end in R3 included).
    pub flips: u32,
    /// Edge Steiner points (R3 and F2 on a (sub)segment).
    pub edge_steiner: u32,
    /// Deepest split level reached (edge and facet Steiner points).
    pub max_depth: u32,
    /// Facets of the object: those it recovers (natural, by flips or split) and its shared facets.
    pub facets: u32,
    /// Facets covered right after the segment step (F0 alone).
    pub facets_natural: u32,
    /// Facets covered after F1 flips, without a Steiner point.
    pub facets_by_flips: u32,
    /// Facets that needed F2.
    pub facets_split: u32,
    /// F1 flips and F2 Steiner points (on the facet or on one of its segments).
    pub f1: u32,
    pub f2: u32,
    pub facet_steiner: u32,
    /// Tets inside the object after filling.
    pub inside_tets: u32,
    /// Intersection points the object inserted, and those an earlier object had inserted (docs/mimari/ic-ice-gecme.md
    /// "6. Ağa yerleşme ve aitlik").
    pub intersection_points: u32,
    pub shared_points: u32,
    /// Segments of the object an earlier object had placed (subsegments of intersection curves and of contacts), found
    /// and recorded.
    pub shared_segments: u32,
    /// Facets of the object an earlier owner had registered and marked (docs/mimari/kesin-temas.md "6."): it joins
    /// their owners and does not recover them.
    pub shared_facets: u32,
    /// Local update (docs/mimari/yerel-guncelleme.md "5. Kalıntı ve soğurma"): vertices of the object that a free
    /// vertex already at their position became, free vertices its segments ran through and were split at, and free
    /// vertices at the midpoint of an inner edge of a facet's triangulation that F2 took instead of a new point.
    pub absorbed: u32,
    pub absorbed_on_segments: u32,
    pub absorbed_in_facets: u32,
    /// Local update: free vertices taken out of the way of a missing segment or a stuck facet (`Lifter`).
    pub lifted: u32,
}

impl PlacementStats {
    /// All Steiner points the placement added.
    pub fn steiner_points(&self) -> u32 {
        self.edge_steiner + self.facet_steiner
    }

    /// True if Steiner points per input vertex exceed E_UYARI (a warning, not an error).
    pub fn steiner_warning(&self) -> bool {
        self.steiner_points() as u64 * STEINER_WARNING.1 as u64 > self.vertices as u64 * STEINER_WARNING.0 as u64
    }
}

/// The step whose split ran out of budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StallStep {
    /// R3: the midpoint of a missing (sub)segment.
    R3,
    /// F2: the midpoint of the longest edge of the facet triangle holding the piercing point.
    F2,
}

/// Where a placement ran out of its Steiner budget (`ek-nokta-butcesi`; docs/mimari/ek-noktalar.md "Bütçeler"): the
/// step, the edge it could not split (a (sub)segment, or an inner edge of the facet's in-plane triangulation), and for
/// F2 the facet, the front edge it was stuck at and the mesh edge crossing the facet there (the last obstacle). The ids
/// are those of the mesh the refusal left (`Refusal::mesh`). The measurement of B-5 reads it (T5.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stall {
    pub step: StallStep,
    pub edge: [VertexId; 2],
    pub facet: Option<u32>,
    pub front: Option<[VertexId; 2]>,
    pub obstacle: Option<[VertexId; 2]>,
}

/// A refused placement: the error, the mesh as the failed operation left it (before the rollback; every operation
/// is whole, so it is a valid mesh) when the caller asked for it (`place_all_diagnosed`, the measurement of B-5), the
/// statistics so far and, for `ek-nokta-butcesi`, the stall.
#[derive(Clone, Debug)]
pub struct Refusal {
    pub error: MeshError,
    pub mesh: Option<Mesh>,
    pub stats: PlacementStats,
    pub stall: Option<Stall>,
}

/// A placed object: the mesh vertex of each surface vertex, the mesh facet of each surface facet (a shared facet an
/// earlier object registered among them), the statistics, and what its filling met (docs/mimari/ic-ice-gecme.md "7.
/// Örtüşme olayları").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub object: u32,
    pub vertices: Vec<VertexId>,
    pub facets: Vec<u32>,
    pub stats: PlacementStats,
    /// The earlier objects whose walls the filling crossed, ascending.
    pub crossed: Vec<u32>,
    /// The owner set just outside the object's surface (at the face its filling started from) when it was placed.
    pub outside: Vec<u32>,
}

impl Placement {
    /// The placement of an object that is not in the mesh (an empty representation): nothing.
    pub fn none(object: u32) -> Self {
        Self { object, vertices: Vec::new(), facets: Vec::new(), stats: PlacementStats::default(), crossed: Vec::new(), outside: Vec::new() }
    }
}

/// What the objects of a scene share as their representations are placed in id order (docs/mimari/ic-ice-gecme.md
/// "6.", docs/mimari/kesin-temas.md "6."): the arrangement's points with the objects whose representations hold them
/// and, once the first of these has inserted it, its mesh vertex; the shared facets with their mesh facet once their
/// first owner has registered it. The later objects find both there. A local update holds only the points and shared
/// facets of the objects its change wrote (`Shared::of`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    /// Each point held: its kind, its position, the objects whose representations hold it (ascending) and its mesh
    /// vertex once inserted; by point id.
    points: BTreeMap<u32, SharedPoint>,
    /// The point at each position: an object's own vertex there is that point (docs/mimari/kesin-temas.md "5.").
    at: BTreeMap<Point, u32>,
    /// The shared facet of each (object, facet of its representation), and whether that facet faces the first owner's
    /// way.
    facet_of: BTreeMap<(u32, u32), (usize, bool)>,
    /// Each shared facet held: the mesh facet once registered, and whether it faces the way of the shared facet's first
    /// owner (always so when that owner registered it; a facet kept from an earlier step, or one an object before its
    /// owners joined, faces its first mesh owner's); and its owners with whether each faces the first owner's way.
    facets: BTreeMap<usize, SharedFacetEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SharedPoint {
    kind: PointKind,
    position: Point,
    owners: Vec<u32>,
    vertex: Option<VertexId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SharedFacetEntry {
    facet: Option<(u32, bool)>,
    owners: Vec<(u32, bool)>,
}

impl Shared {
    /// Every point and shared facet of the arrangement (the rebuild).
    pub fn new(arrangement: &Arrangement) -> Self {
        let points: Vec<u32> = (0..arrangement.points.len() as u32).collect();
        let objects: Vec<u32> = (0..arrangement.representations.len() as u32).collect();
        Self::build(arrangement, &points, &objects, 0..arrangement.shared_facets.len())
    }

    /// The points and shared facets that the objects `written` hold (ascending), in an arrangement with kept ids
    /// (T6.5b; `components` are its components): the points of their representations with, as owners, the objects of
    /// `among` that hold them (ascending; every holder of such a point is among them: the written objects and those
    /// near them, `intersect::Applied`), and the shared facets they own. Costs the written objects' points and facets
    /// and the representation vertices of `among`.
    pub fn of(arrangement: &Arrangement, components: &Components, written: &[u32], among: &[u32]) -> Self {
        let mut points = BTreeSet::new();
        let mut facets = BTreeSet::new();
        for &o in written {
            let rep = &arrangement.representations[o as usize];
            for (k, &p) in rep.point_of.iter().enumerate() {
                match p {
                    u32::MAX => points.extend(components.point_at(&rep.surface.vertices[k])),
                    p => {
                        points.insert(p);
                    }
                }
            }
            facets.extend(components.facets_of(o).map(|k| k as usize));
        }
        let points: Vec<u32> = points.into_iter().collect();
        Self::build(arrangement, &points, among, facets)
    }

    fn build(arrangement: &Arrangement, points: &[u32], objects: &[u32], facets: impl IntoIterator<Item = usize>) -> Self {
        let list = &arrangement.points;
        let mut shared = Self {
            points: points.iter().map(|&p| (p, SharedPoint { kind: list[p as usize].kind, position: list[p as usize].position, owners: Vec::new(), vertex: None })).collect(),
            at: points.iter().map(|&p| (list[p as usize].position, p)).collect(),
            facet_of: BTreeMap::new(),
            facets: BTreeMap::new(),
        };
        if !shared.points.is_empty() {
            for &o in objects {
                let rep = &arrangement.representations[o as usize];
                for k in 0..rep.surface.vertices.len() {
                    // A point of an object that none of the written ones holds is not held here.
                    if let Some(p) = shared.point(rep, k)
                        && let Some(point) = shared.points.get_mut(&p)
                    {
                        point.owners.push(o);
                    }
                }
            }
        }
        for k in facets {
            let f = &arrangement.shared_facets[k];
            for &(o, facet, same) in &f.owners {
                shared.facet_of.insert((o, facet), (k, same));
            }
            shared.facets.insert(k, SharedFacetEntry { facet: None, owners: f.owners.iter().map(|&(o, _, same)| (o, same)).collect() });
        }
        shared
    }

    /// The mesh vertex of point p, once inserted.
    pub fn vertex(&self, p: u32) -> Option<VertexId> {
        self.points.get(&p).and_then(|x| x.vertex)
    }

    /// Records what an object already in the mesh holds (the local update, docs/mimari/yerel-guncelleme.md "6."): the
    /// mesh vertex of each point of its representation and the mesh facet of each of its shared facets, with the way
    /// that facet faces now (its first mesh owner's). The later objects find both there.
    pub fn keep<M: MeshRead>(&mut self, mesh: &M, arrangement: &Arrangement, object: u32, placement: &Placement) {
        let rep = &arrangement.representations[object as usize];
        if !self.points.is_empty() {
            for k in 0..rep.surface.vertices.len() {
                if let Some(p) = self.point(rep, k)
                    && let Some(point) = self.points.get_mut(&p)
                {
                    point.vertex.get_or_insert(placement.vertices[k]);
                }
            }
        }
        if self.facets.is_empty() {
            return;
        }
        for f in 0..rep.surface.facets.len() as u32 {
            let Some(&(k, _)) = self.facet_of.get(&(object, f)) else { continue };
            if self.facets[&k].facet.is_some() {
                continue;
            }
            let id = placement.facets[f as usize];
            let way = self.way(mesh, k, id);
            self.facets.get_mut(&k).expect("a shared facet held").facet = Some((id, way));
        }
    }

    /// Whether mesh facet `id` (shared facet k) faces the way of k's first owner: its first mesh owner's way in k.
    fn way<M: MeshRead>(&self, mesh: &M, k: usize, id: u32) -> bool {
        let first = mesh.facet(id).object();
        let way = self.facets[&k].owners.iter().find(|&&(o, _)| o == first).map(|&(_, same)| same);
        debug_assert!(way.is_some(), "the first owner {first} of facet {id} owns shared facet {k}");
        way.unwrap_or(true)
    }

    /// The point at a grid position, if the arrangement has one there among those held.
    pub fn point_at(&self, p: &Point) -> Option<u32> {
        self.at.get(p).copied()
    }

    /// The record and side table of owners the vertex of point p has when it is inserted (`insert_vertices`): an
    /// object's vertex naming that object and its vertex, the other holders in the side table; an intersection point
    /// naming the point and its first three objects, the others in the side table. `born` is as given, the hint -1.
    fn record(&self, p: u32, born: u32) -> (VertexRecord, Option<Vec<u32>>) {
        let point = &self.points[&p];
        let owners = &point.owners;
        match point.kind {
            PointKind::Vertex { object, vertex } => {
                let others: Vec<u32> = owners.iter().copied().filter(|&x| x != object).collect();
                (VertexRecord::new(VertexKind::Input.flags(), object as i32, vertex as i32, born), (!others.is_empty()).then_some(others))
            }
            _ => {
                let mut record = VertexRecord::new(VertexKind::Intersection.flags(), p as i32, -1, born);
                let named: Vec<i32> = (0..3).map(|k| owners.get(k).map_or(-1, |&o| o as i32)).collect();
                record.set_objects([named[0], named[1], named[2]]);
                let others: Vec<u32> = owners.iter().skip(3).copied().collect();
                (record, (!others.is_empty()).then_some(others))
            }
        }
    }

    /// Writes the record of every held point's vertex as its insertion would (`record`), where it differs: a point
    /// kept from an earlier step gets its id in this arrangement and every object that holds it now
    /// (docs/mimari/yerel-guncelleme.md "3." 4.). One constraint operation; returns the number of vertices written.
    pub fn write_records<M: MeshWrite>(&self, mesh: &mut M) -> u32 {
        let mut changes = Vec::new();
        for (&p, point) in &self.points {
            let Some(v) = point.vertex else { continue };
            let old = *mesh.vertex(v);
            let (mut record, owners) = self.record(p, old.born());
            record.0[0] = old.0[0];
            if record != old || mesh.owners_of(v) != owners.as_ref() {
                changes.push((v, record, owners));
            }
        }
        let n = changes.len() as u32;
        if n > 0 {
            mesh_op(
                mesh,
                OpKind::Constraint,
                &format!("{n} point records"),
                |_| Ok(()),
                |w, ()| {
                    for (v, record, owners) in changes {
                        w.vertex_rewrite(v, record, owners);
                    }
                },
            )
            .expect("a record write has no plan to fail");
        }
        n
    }

    /// The point at vertex k of a representation: the intersection point it is, or the point at an own vertex.
    fn point(&self, rep: &Representation, k: usize) -> Option<u32> {
        match rep.point_of[k] {
            u32::MAX => self.at.get(&rep.surface.vertices[k]).copied(),
            p => Some(p),
        }
    }
}

/// Places a prepared object in the mesh as one sequence (K9): vertices, constraint segments, facets (each marked as
/// soon as it is covered), then the owner sets of the tets inside. On any error the mesh returns to its state before
/// the object and the error names the rule: `kisit-cakismasi` (the object touches or crosses a constraint or a vertex,
/// K5), `ek-nokta-butcesi`, or a walk error. `ins` is the world's insertion workspace.
pub fn place_object(mesh: &mut Mesh, ins: &mut Inserter, object: u32, surface: &Surface) -> Result<Placement, MeshError> {
    placed(mesh, ins, object, surface, None, false).map(|(placement, _)| placement).map_err(|r| r.error)
}

/// Places an object's representation (docs/mimari/ic-ice-gecme.md "6. Ağa yerleşme ve aitlik",
/// docs/mimari/kesin-temas.md "6.") as `place_object` does, sharing what it holds with the other objects: a point an
/// earlier object inserted is found and used, the others are inserted (an input vertex of its object, or of kind
/// `Intersection`) and recorded in `shared`; a shared facet an earlier owner registered gets the object as an owner;
/// a segment an earlier object placed (a subsegment of their intersection curve or of a contact, possibly split since)
/// is found and gets the object's facets as wings. The filling crosses the walls of other objects. On an error the
/// mesh and `shared` are as before.
pub fn place_representation(mesh: &mut Mesh, ins: &mut Inserter, object: u32, rep: &Representation, shared: &mut Shared) -> Result<Placement, MeshError> {
    place_representation_diagnosed(mesh, ins, object, rep, shared, false).map_err(|r| r.error)
}

/// As `place_representation`; a refusal also gives the statistics, the stall and, with `keep_mesh`, a copy of the mesh
/// it left (the measurement of B-5, T5.6; only that call copies the mesh). The mesh and `shared` are as before on an
/// error, as there.
pub fn place_representation_diagnosed(
    mesh: &mut Mesh,
    ins: &mut Inserter,
    object: u32,
    rep: &Representation,
    shared: &mut Shared,
    keep_mesh: bool,
) -> Result<Placement, Box<Refusal>> {
    let (placement, registered) = placed(mesh, ins, object, &rep.surface, Some((rep, shared)), keep_mesh)?;
    shared.register(mesh, registered);
    Ok(placement)
}

/// Places an object's representation again in the local update (docs/mimari/yerel-guncelleme.md "5.", "6."), as
/// `place_representation` does but without a copy of the mesh: on an error the mesh is as the failed operation left
/// it (valid, every operation is whole) and the caller's undo journal takes the step back ("7."). A free vertex (no
/// owners, on no constraint: a scene point or a residual) at the position of a vertex of the object becomes that
/// vertex, one a segment of the object runs through is a vertex of the segment (the segment is split there), and one
/// at the midpoint F2 would insert is that facet Steiner point. Free vertices in the way of a missing segment or a stuck
/// facet are taken out before a Steiner point goes in (`Lifter`). `shared` holds the points and facets of the objects
/// already in the mesh (`Shared::keep`). A placement that runs out of its Steiner budget leaves where in `stall`, as a
/// refusal of the rebuild has it (`Refusal::stall`; its ids are those of the mesh as the error left it).
pub fn place_local<M: MeshWrite>(
    mesh: &mut M,
    ins: &mut Inserter,
    object: u32,
    rep: &Representation,
    shared: &mut Shared,
    lifter: &mut Lifter,
    stall: &mut Option<Stall>,
) -> Result<Placement, MeshError> {
    let mut stats = PlacementStats {
        vertices: rep.surface.vertices.len() as u32,
        segments: rep.surface.segments.len() as u32,
        facets: rep.surface.facets.len() as u32,
        ..Default::default()
    };
    let (placement, registered) = place(mesh, ins, object, &rep.surface, Some((rep, shared)), None, Some(lifter), &mut stats, stall)?;
    shared.register(mesh, registered);
    Ok(placement)
}

/// Places the surface of an open object (docs/mimari/yarik.md "5.", T6.19b) among what the mesh holds, as
/// `place_local` places a representation: free vertices at its vertices and on its segments are absorbed, those in
/// the way are taken out. The object shares nothing with the others (its surface is clear of theirs) and no inside is
/// filled; the mesh names it open (`Mesh::open_objects`). On an error the mesh is as the failed operation left it and
/// the caller's undo journal takes it back.
pub fn place_open<M: MeshWrite>(mesh: &mut M, ins: &mut Inserter, object: u32, surface: &Surface, lifter: &mut Lifter, stall: &mut Option<Stall>) -> Result<Placement, MeshError> {
    let mut stats = PlacementStats {
        vertices: surface.vertices.len() as u32,
        segments: surface.segments.len() as u32,
        facets: surface.facets.len() as u32,
        ..Default::default()
    };
    place(mesh, ins, object, surface, None, None, Some(lifter), &mut stats, stall).map(|(placement, _)| placement)
}

/// What of an open object's surface is in the mesh when only its other facets are placed (T1.26b of this repository;
/// docs/mimari/yerinde-tasima.md "3.3", "3.5"): the mesh vertex of each surface vertex that a facet in the mesh holds,
/// and the mesh facet of each surface facet in the mesh, by their indices in the surface.
pub struct Kept<'a> {
    pub vertices: &'a [Option<VertexId>],
    pub facets: &'a [Option<u32>],
}

/// Places the facets of an open object's surface that are not in the mesh yet (`kept` names those that are, with their
/// vertices), as `place_open` places a whole surface (docs/mimari/yerinde-tasima.md "3.5"): the vertices of the kept
/// facets are found, not inserted; a segment between two of them that runs along a placed chain (a seam with a kept
/// facet) gets the new facet as a wing and splits it at the chain's inner points; the facets in the mesh are not
/// registered again. The vertices of the kept facets then take their indices in `surface` (their records hold them).
/// The placement names the whole surface. On an error the mesh is as the failed operation left it and the caller's
/// undo journal takes it back.
pub fn place_open_part<M: MeshWrite>(
    mesh: &mut M,
    ins: &mut Inserter,
    object: u32,
    surface: &Surface,
    kept: &Kept,
    lifter: &mut Lifter,
    stall: &mut Option<Stall>,
) -> Result<Placement, MeshError> {
    debug_assert!(mesh.is_open(object), "only an open object takes facets beside those it has");
    debug_assert_eq!((kept.vertices.len(), kept.facets.len()), (surface.vertices.len(), surface.facets.len()));
    let placed = |f: u32| f != SurfaceSegment::OPEN && kept.facets[f as usize].is_none();
    let mut stats = PlacementStats {
        vertices: kept.vertices.iter().filter(|v| v.is_none()).count() as u32,
        segments: surface.segments.iter().filter(|s| s.facets.iter().any(|&f| placed(f))).count() as u32,
        facets: kept.facets.iter().filter(|f| f.is_none()).count() as u32,
        ..Default::default()
    };
    let (placement, _) = place(mesh, ins, object, surface, None, Some(kept), Some(lifter), &mut stats, stall)?;
    // The kept vertices name their indices in this surface: the view's keys read them (`visibility::edge_key`).
    let renamed: Vec<(VertexId, VertexRecord)> = kept
        .vertices
        .iter()
        .enumerate()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .filter_map(|(k, v)| {
            let r = *mesh.vertex(v);
            (r.kind() == VertexKind::Input as i32 && (r.source() != object as i32 || r.source_index() != k as i32)).then(|| {
                let mut new = VertexRecord::new(r.flags(), object as i32, k as i32, r.born());
                new.0[0] = r.0[0];
                (v, new)
            })
        })
        .collect();
    if !renamed.is_empty() {
        let owners: Vec<Option<Vec<u32>>> = renamed.iter().map(|&(v, _)| mesh.owners_of(v).cloned()).collect();
        mesh_op(mesh, OpKind::Constraint, &format!("object {object}: {} vertices renamed", renamed.len()), |_| Ok(()), |w, ()| {
            for (&(v, record), owners) in renamed.iter().zip(owners) {
                w.vertex_rewrite(v, record, owners);
            }
        })?;
    }
    Ok(placement)
}

/// The free vertices the local update takes out of the way of its placements (docs/mimari/yerel-guncelleme.md "5."):
/// the rebuild places the objects before the scene points, so none of these stands next to a constraint being
/// recovered there. When R3 runs out of the Steiner budget on a missing subsegment, the free vertices of the tets its
/// walk meets are removed, and when F2 does on a stuck facet, those of the ring around the stuck front; the step starts
/// again. A vertex that cannot be removed stays. The caller puts the scene points among the vertices taken out back
/// once every object is placed (those now on a constraint are skipped, as the rebuild skips them).
pub struct Lifter {
    remover: Remover,
    walker: Walker,
    /// The vertices taken out, in order, with their positions.
    pub lifted: Vec<(VertexId, Point)>,
}

impl Lifter {
    pub fn new(seed: u64) -> Self {
        Self { remover: Remover::new(seed), walker: Walker::new(seed), lifted: Vec::new() }
    }

    /// The random streams as `new(seed)` starts them; the vertices taken out stay listed (`Walker::reseed`).
    pub fn reseed(&mut self, seed: u64) {
        self.remover.reseed(seed);
        self.walker.reseed(seed);
    }

    /// Removes the free vertices among `vertices` (ascending, each once), as `lift` does those in the way of one
    /// constraint: the region an extended component clears before it is placed (docs/mimari/olcek.md "6."). One that
    /// cannot be removed stays. Returns how many went.
    pub(crate) fn lift_all<M: MeshWrite>(&mut self, mesh: &mut M, vertices: &[VertexId]) -> Result<u32, MeshError> {
        let mut gone = 0;
        for &v in vertices {
            if mesh.vertex(v).is_free() || !is_free(mesh, &mut self.walker, v) {
                continue;
            }
            let p = mesh.near(v);
            match self.remover.remove(mesh, v) {
                Ok(_) => {
                    self.lifted.push((v, p));
                    gone += 1;
                }
                Err(e) if e.rule == "silme-basarisiz" || e.rule == "kose-kisitli" => {}
                Err(e) => return Err(e),
            }
        }
        Ok(gone)
    }

    /// Removes the free vertices among `near` (in order, each once); true if one was removed.
    fn lift<M: MeshWrite>(&mut self, mesh: &mut M, near: &[VertexId], stats: &mut PlacementStats) -> Result<bool, MeshError> {
        let mut any = false;
        for (k, &v) in near.iter().enumerate() {
            if near[..k].contains(&v) || mesh.vertex(v).is_free() || !is_free(mesh, &mut self.walker, v) {
                continue;
            }
            let p = mesh.near(v);
            match self.remover.remove(mesh, v) {
                Ok(_) => {
                    self.lifted.push((v, p));
                    stats.lifted += 1;
                    any = true;
                }
                Err(e) if e.rule == "silme-basarisiz" || e.rule == "kose-kisitli" => {}
                Err(e) => return Err(e),
            }
        }
        Ok(any)
    }
}

impl Shared {
    /// Takes what a placement registered first (its points' vertices and its shared facets' mesh facets) and the way
    /// of the shared facets it joined: an object that came before their owners turned them over (`facet_join`).
    fn register<M: MeshRead>(&mut self, mesh: &M, registered: Registered) {
        for (p, v) in registered.points {
            self.points.get_mut(&p).expect("a point held").vertex = Some(v);
        }
        for (k, f) in registered.facets {
            self.facets.get_mut(&k).expect("a shared facet held").facet = Some((f, true));
        }
        for k in registered.joined {
            if let Some((id, _)) = self.facets[&k].facet {
                let way = self.way(mesh, k, id);
                self.facets.get_mut(&k).expect("a shared facet held").facet = Some((id, way));
            }
        }
    }
}

/// The representation being placed and what the objects placed so far share.
type Points<'a> = Option<(&'a Representation, &'a Shared)>;

/// What a placement puts in the mesh first for the later objects: the points it inserted with their mesh vertices, and
/// the shared facets it registered with their mesh facets.
#[derive(Default)]
struct Registered {
    points: Vec<(u32, VertexId)>,
    facets: Vec<(usize, u32)>,
    /// The shared facets the object joined.
    joined: Vec<usize>,
}

type Placed = (Placement, Registered);

/// The placement as one sequence (K9): on an error the undo journal takes it back (docs/mimari/ag-islemleri.md "Geri
/// alma günlüğü"; inside a running journal, back to a mark in it), so the mesh is not copied; with `keep_mesh` the
/// refusal takes a copy of the mesh the error left. Its cost is that of the writes, not of the mesh.
fn placed(mesh: &mut Mesh, ins: &mut Inserter, object: u32, surface: &Surface, points: Points, keep_mesh: bool) -> Result<Placed, Box<Refusal>> {
    let mark = mesh.journal_mark();
    if mark.is_none() {
        mesh.journal_begin();
    }
    let mut stats = PlacementStats {
        vertices: surface.vertices.len() as u32,
        segments: surface.segments.len() as u32,
        facets: surface.facets.len() as u32,
        ..Default::default()
    };
    let mut stall = None;
    match place(mesh, ins, object, surface, points, None, None, &mut stats, &mut stall) {
        Ok(placed) => {
            if mark.is_none() {
                mesh.journal_end();
            }
            Ok(placed)
        }
        Err(error) => {
            let left = keep_mesh.then(|| mesh.clone());
            match mark {
                Some(mark) => mesh.journal_undo_to(mark),
                None => mesh.journal_undo(),
            }
            Err(Box::new(Refusal { error, mesh: left, stats, stall }))
        }
    }
}

/// The placement's steps; with a `lifter` (the local update, `place_local`) free vertices are absorbed and taken out
/// of the way; with `kept` only the open object's facets not in the mesh are placed (`place_open_part`).
#[allow(clippy::too_many_arguments)]
fn place<M: MeshWrite>(
    mesh: &mut M,
    ins: &mut Inserter,
    object: u32,
    surface: &Surface,
    points: Points,
    kept: Option<&Kept>,
    mut lifter: Option<&mut Lifter>,
    stats: &mut PlacementStats,
    stall: &mut Option<Stall>,
) -> Result<Placed, MeshError> {
    if surface.facets.is_empty() {
        return Err(MeshError::new("bos-yuzey", "an object without facets"));
    }
    // An open surface is placed only as an open object's (docs/mimari/yarik.md "5."): nothing else can end without
    // a filling.
    let open = mesh.is_open(object);
    if !open && surface.segments.iter().any(|s| s.is_open()) {
        return Err(MeshError::new("acik-yuzey", format!("object {object}: the surface has an open boundary and the object is not open")));
    }
    let local = lifter.is_some();
    let mut walker = Walker::new(mesh.seed());
    let (vertices, found, inserted) = insert_vertices(mesh, ins, &mut walker, object, surface, points, kept, local, stats)?;
    let registration = register(mesh, &mut walker, object, surface, &vertices, &found, points.map(|(_, shared)| shared), kept, stats)?;
    let mut edges = EdgeRecovery { walker, events: Vec::new(), walked: 0, stack: Vec::new(), lifter: lifter.as_deref_mut(), stats, stall };
    edges.recover_all(mesh, ins, registration.own)?;
    let mut walker = edges.walker;
    let last = facet::FacetRecovery::new(mesh.seed(), lifter, stats, stall).recover_all(mesh, ins, &registration.new)?;
    if open {
        // An open shell is in no owner set: it is placed once its facets are marked.
        let placement = Placement { object, vertices, facets: registration.facets, stats: stats.clone(), crossed: Vec::new(), outside: Vec::new() };
        return Ok((placement, Registered { points: inserted, facets: registration.first, joined: registration.joined }));
    }
    // Every facet of the object may be shared and marked already: the filling then starts at one of them.
    let start = match last {
        Some(face) => face,
        None => marked_face(mesh, &mut walker, registration.facets[0])?,
    };
    let filled = owner::fill(mesh, object, start)?;
    stats.inside_tets = filled.tets;
    let placement = Placement { object, vertices, facets: registration.facets, stats: stats.clone(), crossed: filled.crossed, outside: filled.outside };
    Ok((placement, Registered { points: inserted, facets: registration.first, joined: registration.joined }))
}

/// A marked face of facet f: one beside a (sub)segment of its boundary.
fn marked_face<M: MeshRead>(mesh: &M, walker: &mut Walker, f: u32) -> Result<(TetId, usize), MeshError> {
    for (a, b, _) in mesh.facet(f).boundary_edges() {
        let Some(t) = walker.find_edge(mesh, a, b) else { continue };
        for u in edge_ring(mesh, t, a, b) {
            let r = mesh.tet(u);
            if let Some(i) = (0..4).find(|&i| r.vertex(i) != a && r.vertex(i) != b && r.mark(i) == f as i32) {
                return Ok((u, i));
            }
        }
    }
    Err(MeshError::new("sahip", format!("facet {f} has no marked face")))
}

/// The vertex step (docs/mimari/yuzey-yerlestirme.md "1. Köşeler"): constrained Bowyer-Watson in BRIO and Hilbert
/// order. A vertex on another vertex or on a constraint of a placed object means the objects touch. A point an earlier
/// object inserted (an intersection point, or a vertex that other surfaces hold) is used where it is; one inserted now
/// records every object whose representation holds it. With `local`, a free vertex at the position is absorbed: its
/// record becomes the one the insertion would write. Returns the mesh vertices, which of them were found, and the
/// points inserted (absorbed ones among them). A vertex `kept` names is in the mesh already: it is found.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn insert_vertices<M: MeshWrite>(
    mesh: &mut M,
    ins: &mut Inserter,
    walker: &mut Walker,
    object: u32,
    surface: &Surface,
    points: Points,
    kept: Option<&Kept>,
    local: bool,
    stats: &mut PlacementStats,
) -> Result<(Vec<VertexId>, Vec<bool>, Vec<(u32, VertexId)>), MeshError> {
    let mut vertices = vec![0; surface.vertices.len()];
    let mut found = vec![false; surface.vertices.len()];
    let mut inserted = Vec::new();
    let meets = |k: usize, e: MeshError| match e.rule {
        "ayni-konum" | "kisit-ustu" => conflict(format!("object {object}, vertex {k}: {}", e.message)),
        _ => e,
    };
    for k in brio_permutation(&surface.vertices, mesh.seed()) {
        let p = surface.vertices[k];
        if let Some(v) = kept.and_then(|kept| kept.vertices[k]) {
            debug_assert_eq!(*mesh.position(v), p, "a kept vertex keeps its position");
            vertices[k] = v;
            found[k] = true;
            continue;
        }
        let point = points.and_then(|(rep, shared)| shared.point(rep, k).map(|q| (q, shared, rep.point_of[k] == u32::MAX)));
        let v = match point {
            Some((q, shared, own)) => match shared.vertex(q) {
                Some(v) => {
                    debug_assert_eq!(*mesh.position(v), p, "a shared point keeps its position");
                    found[k] = true;
                    stats.shared_points += 1;
                    v
                }
                None => {
                    let point = &shared.points[&q];
                    debug_assert_eq!(point.position, p);
                    let owners = &point.owners;
                    let v = match point.kind {
                        PointKind::Vertex { object: o, vertex } => {
                            let others: Vec<u32> = owners.iter().copied().filter(|&x| x != o).collect();
                            ins.insert_input(mesh, p, None, o, vertex, &others)
                        }
                        _ => ins.insert_intersection(mesh, p, None, q, owners),
                    }
                    .map(|(v, _)| v)
                    .or_else(|e| absorb(mesh, ins, walker, local, &p, e, shared.record(q, 0), stats))
                    .map_err(|e| meets(k, e))?;
                    inserted.push((q, v));
                    if !own {
                        stats.intersection_points += 1;
                    }
                    v
                }
            },
            None => {
                let record = (VertexRecord::new(VertexKind::Input.flags(), object as i32, k as i32, 0), None);
                ins.insert_point(mesh, p, None, VertexKind::Input.flags(), object as i32, k as i32)
                    .map(|(v, _)| v)
                    .or_else(|e| absorb(mesh, ins, walker, local, &p, e, record, stats))
                    .map_err(|e| meets(k, e))?
            }
        };
        vertices[k] = v;
        if local {
            // The object's next vertex is near this one: its walk starts here, not at the mesh's newest vertex, which
            // the free slots of a local change leave anywhere (T6.8b).
            ins.set_near(u32::try_from(mesh.vertex(v).raw_tet()).ok());
        }
    }
    Ok((vertices, found, inserted))
}

/// What the registration of an object's constraints gives: the mesh facet of each surface facet, the facets it
/// registered (to recover), the segments it places itself, and the shared facets it registered first.
struct Registration {
    facets: Vec<u32>,
    new: Vec<u32>,
    own: Vec<(VertexId, VertexId)>,
    first: Vec<(usize, u32)>,
    joined: Vec<usize>,
}

/// Registers the object's constraints in one constraint operation. A shared facet an earlier owner registered gets the
/// object as an owner, facing its way or not (docs/mimari/kesin-temas.md "6."); the other facets are registered
/// unmarked, their triangles on mesh vertices. A segment between two found points that an earlier object placed (an
/// edge of it, or the chain of collinear subsegments it was split into) is shared: its records get the object's facets
/// as wings, those they do not have as often already, and the new facets' triangles on it are split at the chain's
/// inner points. The other original segments are registered missing. A shared segment one of whose wings the object
/// owns already is a conflict. With `kept` (`place_open_part`) the facets in the mesh are not registered again and a
/// segment of theirs alone is there; a seam of a new facet with one of them runs along a placed chain whose wing is
/// that facet: it is shared, as above.
#[allow(clippy::too_many_arguments)]
fn register<M: MeshWrite>(
    mesh: &mut M,
    walker: &mut Walker,
    object: u32,
    surface: &Surface,
    vertices: &[VertexId],
    found: &[bool],
    shared: Option<&Shared>,
    kept: Option<&Kept>,
    stats: &mut PlacementStats,
) -> Result<Registration, MeshError> {
    // The surface facets in the mesh already (`place_open_part`).
    let in_mesh = |f: u32| f != SurfaceSegment::OPEN && kept.is_some_and(|k| k.facets[f as usize].is_some());
    // The mesh facet of each surface facet: a shared facet registered before (with the way the object faces it), or the
    // id its registration takes.
    let mut facets = Vec::with_capacity(surface.facets.len());
    let mut joined: Vec<Option<bool>> = Vec::with_capacity(surface.facets.len());
    let mut first = Vec::new();
    let mut joined_facets = Vec::new();
    // The ids `facet_add` will give: free records last in first out, then the end of the array.
    let (mut free, mut end) = (mesh.free_facets().to_vec(), mesh.facet_slots() as u32);
    let mut next_id = || {
        free.pop().unwrap_or_else(|| {
            end += 1;
            end - 1
        })
    };
    for f in 0..surface.facets.len() as u32 {
        if let Some(id) = kept.and_then(|k| k.facets[f as usize]) {
            facets.push(id);
            joined.push(None);
            continue;
        }
        match shared.and_then(|s| s.facet_of.get(&(object, f)).map(|&(k, same)| (k, same, s.facets[&k].facet))) {
            Some((k, same, Some((id, way)))) => {
                facets.push(id);
                joined.push(Some(same == way));
                joined_facets.push(k);
                stats.shared_facets += 1;
            }
            registered_now => {
                let next = next_id();
                if let Some((k, _, None)) = registered_now {
                    first.push((k, next));
                }
                facets.push(next);
                joined.push(None);
            }
        }
    }
    let new: Vec<u32> = (0..surface.facets.len()).filter(|&f| joined[f].is_none() && !in_mesh(f as u32)).map(|f| facets[f]).collect();
    let mut own = Vec::new();
    // Per surface segment: the chain of the placed segment it shares, if any; a segment of facets in the mesh alone is
    // there already.
    let mut chains: Vec<Option<Vec<VertexId>>> = Vec::with_capacity(surface.segments.len());
    let there: Vec<bool> = surface.segments.iter().map(|s| s.facets.iter().all(|&f| f == SurfaceSegment::OPEN || in_mesh(f))).collect();
    for (s, &there) in surface.segments.iter().zip(&there) {
        if there {
            chains.push(None);
            continue;
        }
        let [a, b] = s.vertices.map(|v| vertices[v as usize]);
        let chain = if found[s.vertices[0] as usize] && found[s.vertices[1] as usize] { placed_chain(mesh, walker, a, b) } else { None };
        match &chain {
            Some(chain) => {
                // A seam's wing in the mesh is the object's kept facet beside it; any other of the object's is a conflict.
                let beside: Vec<u32> = s.facets.iter().filter(|&&f| in_mesh(f)).map(|&f| facets[f as usize]).collect();
                for w in chain.windows(2) {
                    let record = mesh.segment(w[0], w[1]).expect("a placed segment");
                    if s.is_open() || record.wings.iter().any(|&f| mesh.facet(f).owns(object) && !beside.contains(&f)) {
                        return Err(conflict(format!("object {object}: segment ({a}, {b}) is a constraint of the object already")));
                    }
                }
                stats.shared_segments += 1;
            }
            None => own.push((a, b)),
        }
        chains.push(chain);
    }
    let shared_facets = if stats.shared_facets > 0 { format!(" ({} shared)", stats.shared_facets) } else { String::new() };
    let text = format!(
        "object {object}: {} facets{shared_facets}, {} segments ({} shared)",
        surface.facets.len(),
        surface.segments.len(),
        stats.shared_segments
    );
    mesh_op(
        mesh,
        OpKind::Constraint,
        &text,
        |_| Ok(()),
        |w, ()| {
            for (f, sf) in surface.facets.iter().enumerate() {
                if in_mesh(f as u32) {
                    continue;
                }
                match joined[f] {
                    Some(same) => w.facet_join(facets[f], object, same),
                    None => {
                        let triangles = sf.triangles.iter().map(|&t| surface.triangles[t as usize].map(|v| vertices[v as usize])).collect();
                        let id = w.facet_add(Facet::of_object(object, sf.normal, sf.offset, triangles));
                        debug_assert_eq!(id, facets[f]);
                    }
                }
            }
            for ((s, chain), &there) in surface.segments.iter().zip(&chains).zip(&there) {
                if there {
                    continue;
                }
                let [a, b] = s.vertices.map(|v| vertices[v as usize]);
                if s.is_open() {
                    w.segment_add_open(a, b, facets[s.facets[0] as usize]);
                    continue;
                }
                let wings = s.facets.map(|f| facets[f as usize]);
                let Some(chain) = chain else {
                    w.segment_add(a, b, wings);
                    continue;
                };
                for piece in chain.windows(2) {
                    w.segment_share(piece[0], piece[1], wings);
                }
                // The new facets' triangles hold (a, b), twice across a slit: split them at the chain's inner points,
                // from a on. A shared facet registered before is split already, and so is a facet in the mesh.
                for (j, &f) in s.facets.iter().enumerate() {
                    if joined[f as usize].is_some() || in_mesh(f) || s.facets[..j].contains(&f) {
                        continue;
                    }
                    for k in 1..chain.len() - 1 {
                        w.facet_split_boundary(facets[f as usize], chain[k - 1], b, chain[k]);
                    }
                }
            }
        },
    )?;
    Ok(Registration { facets, new, own, first, joined: joined_facets })
}

/// The placed segment from a to b: the vertices of the chain of protected (sub)segment records that runs straight
/// from a to b (just a and b if (a, b) is one), or None. Each next piece is found in the star of the vertex reached:
/// an edge with a protected record whose other end lies strictly between that vertex and b on their line (exact).
fn placed_chain<M: MeshRead>(mesh: &M, walker: &mut Walker, a: VertexId, b: VertexId) -> Option<Vec<VertexId>> {
    let placed = |x: VertexId, y: VertexId| mesh.segment(x, y).is_some_and(|s| s.protected);
    let pb = mesh.pos(b);
    let mut chain = vec![a];
    let mut x = a;
    while !placed(x, b) {
        let px = mesh.pos(x);
        // A piece of the chain may end at a Steiner point below the grid.
        let between = |w: VertexId| match (px, mesh.pos(w), pb) {
            (Pos::Grid(px), Pos::Grid(pw), Pos::Grid(pb)) => {
                let d: [i128; 3] = [0, 1, 2].map(|k| (pb[k] - px[k]) as i128);
                let e: [i128; 3] = [0, 1, 2].map(|k| (pw[k] - px[k]) as i128);
                let cross = [e[1] * d[2] - e[2] * d[1], e[2] * d[0] - e[0] * d[2], e[0] * d[1] - e[1] * d[0]];
                let (along, length): (i128, i128) = ((0..3).map(|k| e[k] * d[k]).sum(), (0..3).map(|k| d[k] * d[k]).sum());
                cross == [0; 3] && along > 0 && along < length
            }
            (px, pw, pb) => strictly_between(px, pw, pb),
        };
        let next = walker.vertex_star(mesh, x).iter().flat_map(|&t| mesh.tet(t).vertices()).find(|&w| w != x && placed(x, w) && between(w))?;
        chain.push(next);
        x = next;
    }
    chain.push(b);
    Some(chain)
}

fn conflict(message: String) -> MeshError {
    MeshError::new("kisit-cakismasi", message)
}

/// The tet of a walk event.
fn event_tet(e: &WalkEvent) -> TetId {
    match *e {
        WalkEvent::Tet { tet } | WalkEvent::Face { tet, .. } | WalkEvent::Edge { tet, .. } | WalkEvent::Vertex { tet, .. } => tet,
    }
}

/// The local update's answer to an insertion that met a vertex at p (docs/mimari/yerel-guncelleme.md "5."): a free
/// vertex there takes `record` (its born field and hint kept) and its side table of owners in one constraint operation
/// and is the new vertex. Any other error, and every error outside the local update, stands.
#[allow(clippy::too_many_arguments)]
fn absorb<M: MeshWrite>(
    mesh: &mut M,
    ins: &mut Inserter,
    walker: &mut Walker,
    local: bool,
    p: &Point,
    e: MeshError,
    (mut record, owners): (VertexRecord, Option<Vec<u32>>),
    stats: &mut PlacementStats,
) -> Result<VertexId, MeshError> {
    if !local || e.rule != "ayni-konum" {
        return Err(e);
    }
    let Some(v) = ins.vertex_at(mesh, p, None)?.filter(|&v| is_free(mesh, walker, v)) else { return Err(e) };
    let old = mesh.vertex(v);
    record.0[0] = old.0[0];
    record.0[4] = old.0[4];
    mesh_op(mesh, OpKind::Constraint, &format!("vertex {v} absorbed"), |_| Ok(()), |w, ()| w.vertex_rewrite(v, record, owners))?;
    stats.absorbed += 1;
    Ok(v)
}

/// A vertex the local update may absorb or take out of the way (docs/mimari/yerel-guncelleme.md "5."): not a cube
/// corner, held by no object, no edge or facet Steiner point (one of a facet not marked yet is on no marked face), and
/// on no marked face or constraint segment: a scene point or a residual.
pub(super) fn is_free<M: MeshRead>(mesh: &M, walker: &mut Walker, v: VertexId) -> bool {
    let r = mesh.vertex(v);
    let steiner = r.kind() == VertexKind::EdgeSteiner as i32 || r.kind() == VertexKind::FacetSteiner as i32;
    !r.is_free()
        && !r.is_cube_corner()
        && !steiner
        && mesh.vertex_objects(v).is_empty()
        && free_vertex_problem(mesh, v, walker.vertex_star(mesh, v)).is_none()
}

/// The segment step (docs/mimari/yuzey-yerlestirme.md "2. Kısıt kenarları") with reused walk buffers.
struct EdgeRecovery<'s> {
    walker: Walker,
    events: Vec<WalkEvent>,
    /// The mesh's `op_seq` when `events` were walked.
    walked: u64,
    /// Subsegments still to place, the next one last.
    stack: Vec<(VertexId, VertexId)>,
    /// The local update (`place_local`): a free vertex on a segment is absorbed, those in its way are taken out.
    lifter: Option<&'s mut Lifter>,
    stats: &'s mut PlacementStats,
    stall: &'s mut Option<Stall>,
}

impl EdgeRecovery<'_> {
    /// R0 for every segment, then R1-R3 for the missing ones; both passes from the shortest segment to the longest
    /// (exact squared length, then the vertex pair). The first pass protects every edge the vertex step gave, so the
    /// flips and insertions of the second pass cannot take it away.
    fn recover_all<M: MeshWrite>(&mut self, mesh: &mut M, ins: &mut Inserter, mut segments: Vec<(VertexId, VertexId)>) -> Result<(), MeshError> {
        let length = |&(a, b): &(VertexId, VertexId)| -> i128 {
            let (p, q) = (mesh.position(a), mesh.position(b));
            (0..3).map(|i| ((p[i] - q[i]) as i128).pow(2)).sum()
        };
        segments.sort_by_cached_key(|s| (length(s), *s));
        let (present, missing): (Vec<_>, Vec<_>) = segments.into_iter().partition(|&(a, b)| self.walker.find_edge(mesh, a, b).is_some());
        self.stats.natural = present.len() as u32;
        protect(mesh, &present, Recovery::Natural, "R0")?;
        for (a, b) in missing {
            let (r1, r2, r3) = (self.stats.r1, self.stats.r2, self.stats.r3);
            self.recover(mesh, ins, a, b)?;
            if self.stats.r3 > r3 {
                self.stats.split += 1;
            } else if self.stats.r2 > r2 {
                self.stats.by_flips += 1;
            } else if self.stats.r1 > r1 {
                self.stats.by_flip += 1;
            } else {
                self.stats.later += 1;
            }
        }
        Ok(())
    }

    /// R1, R2 and R3 for the missing segment (a, b) and, after splits, for its subsegments (depth first, from a).
    fn recover<M: MeshWrite>(&mut self, mesh: &mut M, ins: &mut Inserter, a: VertexId, b: VertexId) -> Result<(), MeshError> {
        self.stack.clear();
        self.stack.push((a, b));
        while let Some((a, b)) = self.stack.pop() {
            if self.walker.find_edge(mesh, a, b).is_some() {
                protect(mesh, &[(a, b)], Recovery::Natural, "R0")?;
                continue;
            }
            // A free vertex on the segment (the local update) becomes a vertex of it: the halves start again from R0.
            if let Some(v) = self.walk(mesh, a, b)? {
                mesh_op(mesh, OpKind::Constraint, &format!("segment ({a}, {b}) absorbs vertex {v}"), |_| Ok(()), |w, ()| w.segment_split(a, b, v))?;
                self.stats.absorbed_on_segments += 1;
                self.stack.push((v, b));
                self.stack.push((a, v));
                continue;
            }
            // R1: the segment crosses one face whose two tets have a and b opposite it.
            if let Some((t, i)) = self.single_face()
                && ops::flip23(mesh, t, i).is_ok()
            {
                self.stats.flips += 1;
                if self.walker.find_edge(mesh, a, b).is_some() {
                    self.stats.r1 += 1;
                    protect(mesh, &[(a, b)], Recovery::Flip, "R1")?;
                    continue;
                }
                self.walk(mesh, a, b)?;
            }
            // R2: bounded flips of the crossed faces and edges.
            if self.flip_toward(mesh, a, b)? {
                self.stats.r2 += 1;
                protect(mesh, &[(a, b)], Recovery::Flips, "R2")?;
                continue;
            }
            // R3: split at the exact midpoint; the halves start again from R0. On a subsegment LIFT_DEPTH splits deep,
            // and out of budget, the local update first takes the free vertices of the tets the walk meets out of the way
            // and tries the subsegment again.
            let deep = mesh.segment(a, b).is_some_and(|s| s.depth >= LIFT_DEPTH);
            if deep && self.lift_near(mesh, a, b)? {
                self.stack.push((a, b));
                continue;
            }
            let mut split = ins.split_segment(mesh, a, b, reason::EDGE_RECOVERY);
            if matches!(&split, Err(e) if e.rule == "ek-nokta-butcesi") {
                if self.lift_near(mesh, a, b)? {
                    self.stack.push((a, b));
                    continue;
                }
                // Nothing is left within the grid's depth: with the deep fallback the split goes below it (K56).
                if ins.escalate() {
                    split = ins.split_segment(mesh, a, b, reason::EDGE_RECOVERY);
                }
            }
            let (m, _) = split.map_err(|e| match e.rule {
                "ayni-konum" | "kisit-ustu" => conflict(format!("segment ({a}, {b}): {}", e.message)),
                "ek-nokta-butcesi" => {
                    *self.stall = Some(Stall { step: StallStep::R3, edge: [a, b], facet: None, front: None, obstacle: None });
                    e
                }
                _ => e,
            })?;
            self.stats.r3 += 1;
            self.stats.edge_steiner += 1;
            let depth = mesh.segment(a, m).expect("a registered segment").depth;
            debug_assert!(depth <= MAX_DEPTH || ins.unbounded_depth());
            self.stats.max_depth = self.stats.max_depth.max(depth);
            self.stack.push((m, b));
            self.stack.push((a, m));
        }
        Ok(())
    }

    /// The local update: takes the free vertices of the tets the walk of (a, b) meets out of the way; true if one went.
    /// The walk is made again if the mesh changed since the last one (a removal that failed may have flipped).
    fn lift_near<M: MeshWrite>(&mut self, mesh: &mut M, a: VertexId, b: VertexId) -> Result<bool, MeshError> {
        if self.lifter.is_none() {
            return Ok(false);
        }
        if self.walked != mesh.op_seq() {
            self.walk(mesh, a, b)?;
        }
        let Some(lifter) = self.lifter.as_deref_mut() else { return Ok(false) };
        let near: Vec<VertexId> = self.events.iter().flat_map(|e| mesh.tet(event_tet(e)).vertices()).filter(|&v| v != a && v != b).collect();
        lifter.lift(mesh, &near, self.stats)
    }

    /// Walks the segment from a to b into `events`. A segment that runs through a vertex, crosses or runs along a
    /// marked face, or meets a protected segment is a constraint conflict (docs/mimari/yuzey-yerlestirme.md); in the
    /// local update the first free vertex it runs through (from a) is returned instead, to be absorbed.
    fn walk<M: MeshRead>(&mut self, mesh: &M, a: VertexId, b: VertexId) -> Result<Option<VertexId>, MeshError> {
        self.events.clear();
        self.walked = mesh.op_seq();
        let events = &mut self.events;
        self.walker.walk_segment(mesh, Endpoint::Vertex(a), Endpoint::Vertex(b), |e| {
            events.push(*e);
            Visit::Continue
        })?;
        let mut free = None;
        for k in 0..self.events.len() {
            match self.events[k] {
                WalkEvent::Vertex { v, .. } if v != a && v != b => {
                    if self.lifter.is_some() && is_free(mesh, &mut self.walker, v) {
                        free.get_or_insert(v);
                        continue;
                    }
                    return Err(conflict(format!("segment ({a}, {b}) runs through vertex {v}")));
                }
                WalkEvent::Face { mark, .. } if mark >= 0 => {
                    return Err(conflict(format!("segment ({a}, {b}) meets a face of facet {mark}")));
                }
                WalkEvent::Edge { edge: [x, y], .. } if mesh.segment(x, y).is_some_and(|s| s.protected) => {
                    return Err(conflict(format!("segment ({a}, {b}) meets protected segment ({x}, {y})")));
                }
                _ => {}
            }
        }
        Ok(free)
    }

    /// The face of the R1 case: the walk is a, one tet, one crossed face, one tet, b.
    fn single_face(&self) -> Option<(u32, usize)> {
        match self.events[..] {
            [WalkEvent::Vertex { .. }, WalkEvent::Tet { .. }, WalkEvent::Face { tet, face, along: false, .. }, WalkEvent::Tet { .. }, WalkEvent::Vertex { .. }] => {
                Some((tet, face))
            }
            _ => None,
        }
    }

    /// R2: up to MAX_FLIPS flips, each the first that succeeds along the walk in `events`: a 2-3 flip of a crossed
    /// face or the removal of a crossed edge (keeping (a, b) when its ring holds both ends). True if (a, b) became an
    /// edge.
    fn flip_toward<M: MeshWrite>(&mut self, mesh: &mut M, a: VertexId, b: VertexId) -> Result<bool, MeshError> {
        for _ in 0..MAX_FLIPS {
            let flipped = self.events.iter().any(|e| match *e {
                WalkEvent::Face { tet, face, along: false, .. } => ops::flip23(mesh, tet, face).is_ok(),
                WalkEvent::Edge { tet, edge: [x, y], along: false } => ops::remove_edge_keeping(mesh, tet, x, y, [a, b]).is_ok(),
                _ => false,
            });
            if !flipped {
                return Ok(false);
            }
            self.stats.flips += 1;
            if self.walker.find_edge(mesh, a, b).is_some() {
                return Ok(true);
            }
            self.walk(mesh, a, b)?;
        }
        Ok(false)
    }
}

/// Protects the given segments (edges now) in one constraint operation.
fn protect<M: MeshWrite>(mesh: &mut M, segments: &[(VertexId, VertexId)], how: Recovery, step: &str) -> Result<(), MeshError> {
    if segments.is_empty() {
        return Ok(());
    }
    let text = match segments {
        [(a, b)] => format!("{step}: segment ({a}, {b})"),
        _ => format!("{step}: {} segments", segments.len()),
    };
    mesh_op(
        mesh,
        OpKind::Constraint,
        &text,
        |_| Ok(()),
        |w, ()| {
            for &(a, b) in segments {
                w.segment_protect(a, b, how);
            }
        },
    )?;
    Ok(())
}
