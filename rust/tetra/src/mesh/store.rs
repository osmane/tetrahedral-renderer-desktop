//! The mesh as the code of a unit of its writing sees it (T1.22b of this repository; docs/mimari/ag-yazimi.md "3.5"):
//! `MeshRead` reads it and `MeshWrite` writes it. The mesh itself is one; a layer over it (`Layer`) is the other: what
//! a unit writes stays in the layer and what it reads is noted, so that the unit can be committed later (T1.22c). The
//! code of a unit is generic over the two: compiled for the mesh, it is the mesh's code as before.
//!
//! The writes are those of the operation container (`ops::OpWriter`) and its close, the journal of a placement and the
//! open objects. The writes every operation shares (a new tet, a freed tet, the linking of new tets, the hints, a tet's
//! owner set) are written once here, on the primitives.

use std::collections::BTreeMap;

use super::{
    ACTIVE_BIT, DEEP_MARK, F_BORN, F_GEN, F_MARK, F_N, F_NFACE, F_OWNER, F_V, Facet, FreeList, Mesh, OpLogEntry, Segment, TetId, TetRecord,
    Undo, VertexId, VertexKind, VertexRecord, face_key, frame_code, push_bounded,
};
use crate::audit::{self, Violation};
use crate::grid::{Point, S};
use crate::predicates::deep::{Deep, Pos};

/// What the code of a unit reads of the mesh.
pub trait MeshRead {
    /// The world's seed (`Mesh::seed`).
    fn seed(&self) -> u64;
    /// The number of the last operation (`Mesh::op_seq`).
    fn op_seq(&self) -> u64;
    /// The audit after each operation (`Mesh::check_level`).
    fn check_level(&self) -> u8;
    /// The slots of the tet array, active and free.
    fn tet_slots(&self) -> usize;
    /// The active tets.
    fn tet_count(&self) -> usize;
    fn tet(&self, t: TetId) -> &TetRecord;
    /// The slots of the vertex array, in use and free.
    fn vertex_slots(&self) -> usize;
    fn vertex(&self, v: VertexId) -> &VertexRecord;
    /// The position column of vertex v: its grid point, or `DEEP_MARK`.
    fn point(&self, v: VertexId) -> &Point;
    /// The point of a deep vertex (`Mesh::deep`).
    fn deep_point(&self, v: VertexId) -> Option<&Deep>;
    /// The slots of the facet array.
    fn facet_slots(&self) -> usize;
    fn facet(&self, f: u32) -> &Facet;
    /// The free facet records, last in first out: the ids the next facets take.
    fn free_facets(&self) -> &[u32];
    /// The (sub)segment record of the vertex pair, either way round.
    fn segment(&self, a: VertexId, b: VertexId) -> Option<&Segment>;
    /// Whether the mesh may have a segment record (false: it has none).
    fn has_segments(&self) -> bool;
    /// The slots of the owner set table (`Mesh::owner_sets`).
    fn owner_set_slots(&self) -> usize;
    fn owner_set(&self, s: u32) -> &[u32];
    /// The side table of vertex v's owners (`Mesh::vertex_owners`).
    fn owners_of(&self, v: VertexId) -> Option<&Vec<u32>>;
    /// Whether object o is open (`Mesh::open_objects`).
    fn is_open(&self, o: u32) -> bool;

    /// The position of vertex v (`Mesh::pos`).
    fn pos(&self, v: VertexId) -> Pos<'_> {
        let p = self.point(v);
        if p[0] != DEEP_MARK[0] { Pos::Grid(p) } else { Pos::Deep(self.deep_point(v).expect("a deep vertex has its point")) }
    }

    /// The grid point of vertex v; panics for a deep one (`Mesh::position`).
    fn position(&self, v: VertexId) -> &Point {
        let p = self.point(v);
        assert!(p[0] != DEEP_MARK[0], "vertex {v} is deep: it has no grid point");
        p
    }

    /// Whether vertex v lies below the grid (`Mesh::is_deep`).
    fn is_deep(&self, v: VertexId) -> bool {
        self.point(v)[0] == DEEP_MARK[0]
    }

    /// The grid point at or below vertex v (`Mesh::near`).
    fn near(&self, v: VertexId) -> Point {
        self.pos(v).near()
    }

    /// Whether t is a slot of the tet array holding an active tet.
    fn tet_active(&self, t: TetId) -> bool {
        (t as usize) < self.tet_slots() && self.tet(t).is_active()
    }

    /// Vertex v's record, if v is a slot of the vertex array.
    fn vertex_get(&self, v: VertexId) -> Option<&VertexRecord> {
        ((v as usize) < self.vertex_slots()).then(|| self.vertex(v))
    }

    /// Facet record f, if f is a slot of the facet array.
    fn facet_get(&self, f: u32) -> Option<&Facet> {
        ((f as usize) < self.facet_slots()).then(|| self.facet(f))
    }

    /// The objects whose surfaces hold vertex v (`Mesh::vertex_objects`).
    fn vertex_objects(&self, v: VertexId) -> Vec<u32> {
        let r = self.vertex(v);
        let mut out: Vec<u32> = match r.kind() {
            k if k == VertexKind::Input as i32 => u32::try_from(r.source()).ok().into_iter().collect(),
            k if k == VertexKind::Intersection as i32 => r.objects().into_iter().filter_map(|o| u32::try_from(o).ok()).collect(),
            _ => Vec::new(),
        };
        out.extend(self.owners_of(v).into_iter().flatten());
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The cube side holding all three points (`Mesh::frame_side`).
    fn frame_side(&self, f: [VertexId; 3]) -> Option<u8> {
        let p = f.map(|v| *self.point(v));
        for axis in 0..3 {
            for (bound, high) in [(0, 0u8), (S, 1)] {
                if p.iter().all(|q| q[axis] == bound) {
                    return Some(2 * axis as u8 + high);
                }
            }
        }
        None
    }

    /// The tet of the most recent vertex that has one: where a walk without a hint starts (`ops::default_hint`).
    fn newest_hint(&self) -> TetId {
        (0..self.vertex_slots() as VertexId).rev().map(|v| self.vertex(v).raw_tet()).find(|&t| t >= 0).expect("the cube corners have tets") as TetId
    }
}

/// What the code of a unit writes: records, slots, the close of an operation, the journal of a placement.
pub trait MeshWrite: MeshRead {
    /// Tet record t, to be overwritten (noted first in a journal).
    fn tet_mut(&mut self, t: TetId) -> &mut TetRecord;
    /// Vertex record v and its position column, to be overwritten (noted first).
    fn vertex_mut(&mut self, v: VertexId) -> (&mut VertexRecord, &mut Point);
    /// Facet record f, to be overwritten (noted first).
    fn facet_mut(&mut self, f: u32) -> &mut Facet;
    /// The segment record of key (a, b), a < b, to be overwritten (noted first).
    fn segment_mut(&mut self, key: (VertexId, VertexId)) -> Option<&mut Segment>;
    /// Writes the segment record of key (a, b), a < b (noted first); returns the one it replaces.
    fn segment_insert(&mut self, key: (VertexId, VertexId), segment: Segment) -> Option<Segment>;
    /// Deletes the segment record of key (a, b), a < b (noted first).
    fn segment_remove(&mut self, key: (VertexId, VertexId)) -> Option<Segment>;
    /// Writes vertex v's side table of owners (None: no entry), noting the old one if it changes.
    fn set_owners_of(&mut self, v: VertexId, owners: Option<Vec<u32>>);
    /// Writes the point of vertex v in the table of deep vertices (None: no entry), noting the old one.
    fn set_deep(&mut self, v: VertexId, point: Option<Deep>);
    /// Owner set s, to be overwritten (noted first).
    fn owner_set_mut(&mut self, s: u32) -> &mut Vec<u32>;
    /// A new owner set at the end of the table, its count zero.
    fn owner_set_push(&mut self, set: Vec<u32>) -> u32;
    /// Adds delta to the count of owner set s; a set other than 0 that falls to zero is freed when the operation (in a
    /// unit, the unit) closes.
    fn count_owner(&mut self, s: u32, delta: i32);
    /// Frees the owner sets that fell to zero (`Mesh::free_zeroed_sets`).
    fn free_zeroed_sets(&mut self);
    /// Takes the last free slot of a list (`Mesh::pop_free`).
    fn pop_free(&mut self, list: FreeList) -> Option<u32>;
    /// Puts a slot on a free list.
    fn push_free(&mut self, list: FreeList, slot: u32);
    /// A tet record added at the end of the array.
    fn tet_push(&mut self, record: TetRecord) -> TetId;
    /// A vertex record and its position added at the end of the arrays.
    fn vertex_push(&mut self, record: VertexRecord, p: Point) -> VertexId;
    /// A facet record added at the end of the array.
    fn facet_push(&mut self, facet: Facet) -> u32;
    /// The next segment id (`Mesh::take_segment_id`).
    fn take_segment_id(&mut self) -> u64;
    /// Closes an operation: its number, the mesh's version, its log line (`Mesh::trim_log`).
    fn close_op(&mut self, line: OpLogEntry);
    /// The L1 audit of the given tets after an operation (`audit::audit_local`).
    fn audit_local(&self, tets: &[TetId]) -> Vec<Violation>;
    /// Names object o open or not (`Mesh::open_objects`).
    fn set_open(&mut self, o: u32, open: bool);
    /// The undo journal of a placement (`Mesh::journal_begin`, `journal_end`, `journal_undo`).
    fn journal_begin(&mut self);
    fn journal_end(&mut self);
    fn journal_undo(&mut self);
}

impl MeshRead for Mesh {
    fn seed(&self) -> u64 {
        self.seed
    }

    fn op_seq(&self) -> u64 {
        self.op_seq
    }

    fn check_level(&self) -> u8 {
        self.check_level
    }

    #[inline]
    fn tet_slots(&self) -> usize {
        self.tets.len()
    }

    fn tet_count(&self) -> usize {
        Mesh::tet_count(self)
    }

    #[inline]
    fn tet(&self, t: TetId) -> &TetRecord {
        &self.tets[t as usize]
    }

    #[inline]
    fn vertex_slots(&self) -> usize {
        self.vertices.len()
    }

    #[inline]
    fn vertex(&self, v: VertexId) -> &VertexRecord {
        &self.vertices[v as usize]
    }

    #[inline]
    fn point(&self, v: VertexId) -> &Point {
        &self.positions[v as usize]
    }

    fn deep_point(&self, v: VertexId) -> Option<&Deep> {
        self.deep.get(&v)
    }

    fn facet_slots(&self) -> usize {
        self.facets.len()
    }

    fn facet(&self, f: u32) -> &Facet {
        &self.facets[f as usize]
    }

    fn free_facets(&self) -> &[u32] {
        &self.free_facets
    }

    #[inline]
    fn segment(&self, a: VertexId, b: VertexId) -> Option<&Segment> {
        self.segments.get(&(a.min(b), a.max(b)))
    }

    fn has_segments(&self) -> bool {
        !self.segments.is_empty()
    }

    fn owner_set_slots(&self) -> usize {
        self.owner_sets.len()
    }

    fn owner_set(&self, s: u32) -> &[u32] {
        &self.owner_sets[s as usize]
    }

    fn owners_of(&self, v: VertexId) -> Option<&Vec<u32>> {
        self.vertex_owners.get(&v)
    }

    fn is_open(&self, o: u32) -> bool {
        self.open_objects.contains(&o)
    }

    #[inline]
    fn pos(&self, v: VertexId) -> Pos<'_> {
        Mesh::pos(self, v)
    }

    fn position(&self, v: VertexId) -> &Point {
        Mesh::position(self, v)
    }

    #[inline]
    fn is_deep(&self, v: VertexId) -> bool {
        Mesh::is_deep(self, v)
    }

    fn near(&self, v: VertexId) -> Point {
        Mesh::near(self, v)
    }

    fn vertex_objects(&self, v: VertexId) -> Vec<u32> {
        Mesh::vertex_objects(self, v)
    }

    fn frame_side(&self, f: [VertexId; 3]) -> Option<u8> {
        Mesh::frame_side(self, f)
    }

    fn newest_hint(&self) -> TetId {
        self.vertices.iter().rev().map(|v| v.raw_tet()).find(|&t| t >= 0).expect("the cube corners have tets") as TetId
    }
}

impl MeshWrite for Mesh {
    #[inline]
    fn tet_mut(&mut self, t: TetId) -> &mut TetRecord {
        self.note_tet(t);
        &mut self.tets[t as usize]
    }

    #[inline]
    fn vertex_mut(&mut self, v: VertexId) -> (&mut VertexRecord, &mut Point) {
        self.note_vertex(v);
        (&mut self.vertices[v as usize], &mut self.positions[v as usize])
    }

    fn facet_mut(&mut self, f: u32) -> &mut Facet {
        self.note_facet(f);
        &mut self.facets[f as usize]
    }

    fn segment_mut(&mut self, key: (VertexId, VertexId)) -> Option<&mut Segment> {
        self.note_segment(key);
        self.segments.get_mut(&key)
    }

    fn segment_insert(&mut self, key: (VertexId, VertexId), segment: Segment) -> Option<Segment> {
        self.note_segment(key);
        self.segments.insert(key, segment)
    }

    fn segment_remove(&mut self, key: (VertexId, VertexId)) -> Option<Segment> {
        self.note_segment(key);
        self.segments.remove(&key)
    }

    fn set_owners_of(&mut self, v: VertexId, owners: Option<Vec<u32>>) {
        let old = self.vertex_owners.get(&v).cloned();
        if old != owners {
            self.note(|| Undo::VertexOwners(v, old));
            match owners {
                Some(objects) => self.vertex_owners.insert(v, objects),
                None => self.vertex_owners.remove(&v),
            };
        }
    }

    fn set_deep(&mut self, v: VertexId, point: Option<Deep>) {
        Mesh::set_deep(self, v, point);
    }

    fn owner_set_mut(&mut self, s: u32) -> &mut Vec<u32> {
        self.note_owner_set(s);
        &mut self.owner_sets[s as usize]
    }

    fn owner_set_push(&mut self, set: Vec<u32>) -> u32 {
        self.owner_sets.push(set);
        self.owner_counts.push(0);
        (self.owner_sets.len() - 1) as u32
    }

    #[inline]
    fn count_owner(&mut self, s: u32, delta: i32) {
        Mesh::count_owner(self, s, delta);
    }

    fn free_zeroed_sets(&mut self) {
        Mesh::free_zeroed_sets(self);
    }

    fn pop_free(&mut self, list: FreeList) -> Option<u32> {
        Mesh::pop_free(self, list)
    }

    fn push_free(&mut self, list: FreeList, slot: u32) {
        match list {
            FreeList::Tets => self.free.push(slot),
            FreeList::Vertices => self.free_vertices.push(slot),
            FreeList::Facets => self.free_facets.push(slot),
            FreeList::OwnerSets => self.free_owner_sets.push(slot),
        }
    }

    fn tet_push(&mut self, record: TetRecord) -> TetId {
        self.tets.push(record);
        (self.tets.len() - 1) as TetId
    }

    fn vertex_push(&mut self, record: VertexRecord, p: Point) -> VertexId {
        push_bounded(&mut self.vertices, record);
        push_bounded(&mut self.positions, p);
        (self.vertices.len() - 1) as VertexId
    }

    fn facet_push(&mut self, facet: Facet) -> u32 {
        self.facets.push(facet);
        (self.facets.len() - 1) as u32
    }

    fn take_segment_id(&mut self) -> u64 {
        Mesh::take_segment_id(self)
    }

    fn close_op(&mut self, line: OpLogEntry) {
        self.op_seq = line.seq;
        self.mesh_version += 1;
        push_bounded(&mut self.log, line);
        self.trim_log();
    }

    fn audit_local(&self, tets: &[TetId]) -> Vec<Violation> {
        audit::audit_local(self, tets)
    }

    fn set_open(&mut self, o: u32, open: bool) {
        if open {
            self.open_objects.insert(o);
        } else {
            self.open_objects.remove(&o);
        }
    }

    fn journal_begin(&mut self) {
        Mesh::journal_begin(self);
    }

    fn journal_end(&mut self) {
        Mesh::journal_end(self);
    }

    fn journal_undo(&mut self) {
        Mesh::journal_undo(self);
    }
}

/// Takes a slot from the free list (last in first out) or the end of the array and writes an active tet with no
/// neighbors yet. The slot's generation is raised.
pub(crate) fn alloc_tet<M: MeshWrite>(m: &mut M, v: [VertexId; 4], marks: [i32; 4], owner: u32, born: u32) -> TetId {
    let t = match m.pop_free(FreeList::Tets) {
        Some(t) => {
            m.tet_mut(t);
            t
        }
        None => m.tet_push(TetRecord::FREE),
    };
    m.count_owner(owner, 1);
    let record = m.tet_mut(t);
    let generation = record.0[F_GEN] + 1;
    let mut fields = [0i32; 16];
    for i in 0..4 {
        fields[F_V + i] = v[i] as i32;
        fields[F_N + i] = -1;
        fields[F_MARK + i] = marks[i];
    }
    fields[F_NFACE] = ACTIVE_BIT;
    fields[F_OWNER] = owner as i32;
    fields[F_GEN] = generation;
    fields[F_BORN] = born as i32;
    record.0 = fields;
    t
}

/// Clears a slot (keeping its generation) and puts it on the free list.
pub(crate) fn free_tet<M: MeshWrite>(m: &mut M, t: TetId) {
    m.tet_mut(t);
    let owner = m.tet(t).owner();
    m.count_owner(owner, -1);
    let record = m.tet_mut(t);
    let generation = record.0[F_GEN];
    *record = TetRecord::FREE;
    record.0[F_GEN] = generation;
    m.push_free(FreeList::Tets, t);
}

/// Links freshly created tets (docs/mimari/ag-islemleri.md "İlkeller"): faces shared by two of them are joined
/// through a face table keyed by the sorted triple; the remaining faces are joined to `outside` (sorted triple ->
/// outside tet and its face; the outside face's mark is copied) or, lying on a cube side, to the frame.
///
/// Panics if a face is left unlinked: the operation's plan must provide every boundary face.
pub(crate) fn link_new_tets<M: MeshWrite>(m: &mut M, created: &[TetId], outside: &BTreeMap<[VertexId; 3], (TetId, usize)>) {
    let mut open: BTreeMap<[VertexId; 3], (TetId, usize)> = BTreeMap::new();
    for &t in created {
        for i in 0..4 {
            let key = face_key(m.tet(t).face(i));
            match open.remove(&key) {
                Some((u, j)) => {
                    debug_assert_eq!(m.tet(t).mark(i), m.tet(u).mark(j), "marks of an inner face differ");
                    connect(m, t, i, u, j);
                }
                None => {
                    open.insert(key, (t, i));
                }
            }
        }
    }
    for (key, (t, i)) in open {
        if let Some(&(u, j)) = outside.get(&key) {
            let mark = m.tet(u).mark(j);
            m.tet_mut(t).set_mark(i, mark);
            connect(m, t, i, u, j);
        } else if let Some(side) = m.frame_side(key) {
            let r = m.tet_mut(t);
            r.set_neighbor(i, frame_code(side), 0);
            r.set_mark(i, -1);
        } else {
            panic!("face {key:?} of new tet {t} has no neighbor: the plan did not provide it");
        }
    }
}

fn connect<M: MeshWrite>(m: &mut M, t: TetId, i: usize, u: TetId, j: usize) {
    m.tet_mut(t);
    m.tet_mut(u);
    m.tet_mut(t).set_neighbor(i, u as i32, j);
    m.tet_mut(u).set_neighbor(j, t as i32, i);
}

/// Points the hint of every vertex of the given tets at one of them.
pub(crate) fn refresh_hints<M: MeshWrite>(m: &mut M, tets: &[TetId]) {
    for &t in tets {
        for v in m.tet(t).vertices() {
            if m.vertex(v).raw_tet() != t as i32 {
                m.vertex_mut(v).0.set_tet(t);
            }
        }
    }
}

/// Sets the owner set of tet t, keeping the counts.
pub(crate) fn set_tet_owner<M: MeshWrite>(m: &mut M, t: TetId, owner: u32) {
    let old = m.tet(t).owner();
    if old == owner {
        return;
    }
    m.tet_mut(t);
    m.count_owner(old, -1);
    m.count_owner(owner, 1);
    m.tet_mut(t).set_owner(owner);
}
