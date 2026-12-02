//! A private layer over the mesh (T1.22b of this repository; docs/mimari/ag-yazimi.md "3.1", "3.5"): a unit of the
//! mesh's writing runs on it as on the mesh (`MeshRead`, `MeshWrite`). What the unit writes stays in the layer; its new
//! records take the slots of its pool and its segment ids those of its range, as on the mesh (`Mesh::unit_begin`); what
//! it reads of the mesh is noted. `Mesh::commit_layer` writes the layer into the mesh as the unit would have written
//! it there and ends the unit as `Mesh::unit_end` does: the numbers of its operations (`op_seq`, the creation numbers
//! of its new records, its log lines) follow the mesh's at the commit.
//!
//! A unit whose reads the mesh does not change between the layer's start and its commit gives the mesh the unit gives
//! on the mesh itself (T1.22c commits the units of a round in id order and runs again on the mesh a unit whose reads
//! were written). The reads the layer does not note decide nothing a valid mesh reaches: the array lengths and the
//! active tet count only bound the walks (`walk::locate`), and whether the mesh has segments is a shortcut.
//!
//! A unit that needs a slot past its pool, an id past its range or a new owner set takes what the units before it left
//! (`LayerOut::late`): it is not committed but run again on the mesh.
//!
//! The work areas are a thread's (`LayerSpace`) and kept between units: a slot's entry carries the unit's stamp, so a
//! new unit starts in O(1).

use std::cell::RefCell;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::collections::{BTreeMap, BTreeSet};

use super::store::{MeshRead, MeshWrite};
use super::{Facet, FreeList, Mesh, OpLogEntry, Pool, Segment, TetId, TetRecord, VertexId, VertexRecord, push_bounded};
use crate::audit::{self, Violation};
use crate::grid::Point;
use crate::predicates::deep::Deep;

/// The entries of a slot array: the unit's stamp (high half), the index of the slot's record in the layer plus one (0:
/// not written; bits 1-31) and whether the unit read the slot in the mesh (bit 0).
/// Atomic so that a world holding a thread's storage is shared between threads; a layer is one thread's, and relaxed
/// loads and stores are plain ones.
#[derive(Debug, Default)]
struct Slots {
    entries: Vec<AtomicU64>,
}

impl Slots {
    /// The record index plus one (0: none) and the read bit of slot i in the unit with `stamp`.
    #[inline]
    fn get(&self, stamp: u32, i: usize) -> (usize, bool) {
        match self.entries.get(i).map(|e| e.load(Relaxed)) {
            Some(e) if (e >> 32) as u32 == stamp => (((e & 0xffff_ffff) >> 1) as usize, e & 1 != 0),
            _ => (0, false),
        }
    }

    #[inline]
    fn set(&self, stamp: u32, i: usize, index: usize, read: bool) {
        self.entries[i].store((stamp as u64) << 32 | (index as u64) << 1 | read as u64, Relaxed);
    }

    fn cover(&mut self, len: usize) {
        if self.entries.len() < len {
            self.entries.resize_with(len, AtomicU64::default);
        }
    }
}

/// A thread's storage of layers (`Layer`), kept between units: the stamped entries of the tet and vertex slots.
#[derive(Debug, Default)]
pub struct LayerSpace {
    stamp: u32,
    tets: Slots,
    vertices: Slots,
}

impl LayerSpace {
    /// A new unit: nothing written, nothing read.
    fn begin(&mut self, tets: usize, vertices: usize) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            for e in self.tets.entries.iter().chain(&self.vertices.entries) {
                e.store(0, Relaxed);
            }
            self.stamp = 1;
        }
        self.tets.cover(tets);
        self.vertices.cover(vertices);
    }
}

/// What a unit wrote on its layer and read of the mesh (`Layer::finish`): its records, its writes of the other parts
/// of the mesh, its reads, its pool, its log, and whether it took what the units before it left.
#[derive(Debug, Default)]
pub struct LayerOut {
    tet_records: Vec<(TetId, TetRecord)>,
    vertex_records: Vec<(VertexId, VertexRecord, Point)>,
    /// The tet and vertex slots the unit read in the mesh, each once.
    pub tet_reads: Vec<TetId>,
    pub vertex_reads: Vec<VertexId>,
    base_op_seq: u64,
    lengths: [usize; 4],
    pool: Pool,
    next_segment: u64,
    segments_end: u64,
    /// The next id past the batch's ranges when the unit started, and after it (`UnitIds::segments_late`).
    segments_late_start: u64,
    segments_late: u64,
    facets: BTreeMap<u32, Facet>,
    segments: BTreeMap<(VertexId, VertexId), Option<Segment>>,
    owners: BTreeMap<VertexId, Option<Vec<u32>>>,
    deep: BTreeMap<VertexId, Option<Deep>>,
    open: BTreeMap<u32, bool>,
    owner_sets: BTreeMap<u32, Vec<u32>>,
    counts: BTreeMap<u32, i64>,
    /// The tet and vertex slots the unit took from its pool or added (their records were born in it).
    born_tets: BTreeSet<TetId>,
    born_vertices: BTreeSet<VertexId>,
    log: Vec<OpLogEntry>,
    /// The reads of the parts other than tets and vertices.
    pub facet_reads: BTreeSet<u32>,
    pub segment_reads: BTreeSet<(VertexId, VertexId)>,
    pub owner_reads: BTreeSet<VertexId>,
    pub deep_reads: BTreeSet<VertexId>,
    pub open_reads: BTreeSet<u32>,
    pub owner_set_reads: BTreeSet<u32>,
    /// The unit took a slot past its pool, an id past its range or a new owner set: what the units before it left.
    pub late: bool,
}

impl LayerOut {
    /// The tets and vertices the unit wrote.
    pub fn written_tets(&self) -> impl Iterator<Item = TetId> + '_ {
        self.tet_records.iter().map(|&(t, _)| t)
    }

    pub fn written_vertices(&self) -> impl Iterator<Item = VertexId> + '_ {
        self.vertex_records.iter().map(|&(v, _, _)| v)
    }

    /// The facets, segment keys, side-table vertices, deep vertices, open objects and owner sets the unit wrote.
    pub fn written_facets(&self) -> impl Iterator<Item = u32> + '_ {
        self.facets.keys().copied()
    }

    pub fn written_segments(&self) -> impl Iterator<Item = (VertexId, VertexId)> + '_ {
        self.segments.keys().copied()
    }

    pub fn written_owners(&self) -> impl Iterator<Item = VertexId> + '_ {
        self.owners.keys().copied()
    }

    pub fn written_deep(&self) -> impl Iterator<Item = VertexId> + '_ {
        self.deep.keys().copied()
    }

    pub fn written_open(&self) -> impl Iterator<Item = u32> + '_ {
        self.open.keys().copied()
    }

    pub fn written_owner_sets(&self) -> impl Iterator<Item = u32> + '_ {
        self.owner_sets.keys().copied()
    }

    /// The owner sets whose counts the unit changed: one may be freed when it is committed.
    pub fn counted_owner_sets(&self) -> impl Iterator<Item = u32> + '_ {
        self.counts.keys().copied()
    }
}

/// What a layer's journal goes back to (`MeshWrite::journal_undo`): its state at `journal_begin`.
#[derive(Debug)]
struct Snapshot {
    tet_records: Vec<(TetId, TetRecord)>,
    vertex_records: Vec<(VertexId, VertexRecord, Point)>,
    lengths: [usize; 4],
    pool: Pool,
    next_segment: u64,
    facets: BTreeMap<u32, Facet>,
    segments: BTreeMap<(VertexId, VertexId), Option<Segment>>,
    owners: BTreeMap<VertexId, Option<Vec<u32>>>,
    deep: BTreeMap<VertexId, Option<Deep>>,
    open: BTreeMap<u32, bool>,
    owner_sets: BTreeMap<u32, Vec<u32>>,
    counts: BTreeMap<u32, i64>,
    born_tets: BTreeSet<TetId>,
    born_vertices: BTreeSet<VertexId>,
    log: usize,
}

/// A unit of the mesh's writing over the mesh `base` (module docs).
pub struct Layer<'a> {
    base: &'a Mesh,
    space: &'a mut LayerSpace,
    tet_records: Vec<(TetId, TetRecord)>,
    vertex_records: Vec<(VertexId, VertexRecord, Point)>,
    tet_reads: RefCell<Vec<TetId>>,
    vertex_reads: RefCell<Vec<VertexId>>,
    out: LayerOut,
    facet_reads: RefCell<BTreeSet<u32>>,
    segment_reads: RefCell<BTreeSet<(VertexId, VertexId)>>,
    owner_reads: RefCell<BTreeSet<VertexId>>,
    deep_reads: RefCell<BTreeSet<VertexId>>,
    open_reads: RefCell<BTreeSet<u32>>,
    owner_set_reads: RefCell<BTreeSet<u32>>,
    journal: Option<Snapshot>,
}

impl<'a> Layer<'a> {
    /// A unit with `pool` (`Mesh::pools`) starts over `base`, which no unit runs on (`Mesh::unit`).
    pub fn new(base: &'a Mesh, space: &'a mut LayerSpace, pool: Pool) -> Self {
        assert!(base.unit.is_none(), "a layer starts over a mesh no unit runs on");
        space.begin(base.tets.len(), base.vertices.len());
        let out = LayerOut {
            base_op_seq: base.op_seq,
            lengths: [base.tets.len(), base.vertices.len(), base.facets.len(), base.owner_sets.len()],
            next_segment: pool.segments.start,
            segments_end: pool.segments.end,
            segments_late_start: base.next_segment,
            segments_late: base.next_segment,
            pool,
            ..LayerOut::default()
        };
        Self {
            base,
            space,
            tet_records: Vec::new(),
            vertex_records: Vec::new(),
            tet_reads: RefCell::default(),
            vertex_reads: RefCell::default(),
            out,
            facet_reads: RefCell::default(),
            segment_reads: RefCell::default(),
            owner_reads: RefCell::default(),
            deep_reads: RefCell::default(),
            open_reads: RefCell::default(),
            owner_set_reads: RefCell::default(),
            journal: None,
        }
    }

    /// The unit ends: what it wrote and read, for `Mesh::commit_layer`.
    pub fn finish(self) -> LayerOut {
        assert!(self.journal.is_none(), "a unit ends without a running journal");
        let mut out = self.out;
        out.tet_records = self.tet_records;
        out.vertex_records = self.vertex_records;
        out.tet_reads = self.tet_reads.into_inner();
        out.vertex_reads = self.vertex_reads.into_inner();
        out.facet_reads = self.facet_reads.into_inner();
        out.segment_reads = self.segment_reads.into_inner();
        out.owner_reads = self.owner_reads.into_inner();
        out.deep_reads = self.deep_reads.into_inner();
        out.open_reads = self.open_reads.into_inner();
        out.owner_set_reads = self.owner_set_reads.into_inner();
        out
    }

    #[inline]
    fn read_tet(&self, t: TetId) {
        let stamp = self.space.stamp;
        let (index, read) = self.space.tets.get(stamp, t as usize);
        if !read {
            self.space.tets.set(stamp, t as usize, index, true);
            self.tet_reads.borrow_mut().push(t);
        }
    }

    #[inline]
    fn read_vertex(&self, v: VertexId) {
        let stamp = self.space.stamp;
        let (index, read) = self.space.vertices.get(stamp, v as usize);
        if !read {
            self.space.vertices.set(stamp, v as usize, index, true);
            self.vertex_reads.borrow_mut().push(v);
        }
    }

    /// The index of tet t's record in the layer, copied from the mesh (a read) the first time.
    fn tet_index(&mut self, t: TetId) -> usize {
        let stamp = self.space.stamp;
        match self.space.tets.get(stamp, t as usize) {
            (0, _) => {
                self.read_tet(t);
                self.tet_records.push((t, self.base.tets[t as usize]));
                let index = self.tet_records.len();
                self.space.tets.set(stamp, t as usize, index, true);
                index - 1
            }
            (index, _) => index - 1,
        }
    }

    fn vertex_index(&mut self, v: VertexId) -> usize {
        let stamp = self.space.stamp;
        match self.space.vertices.get(stamp, v as usize) {
            (0, _) => {
                self.read_vertex(v);
                self.vertex_records.push((v, self.base.vertices[v as usize], self.base.positions[v as usize]));
                let index = self.vertex_records.len();
                self.space.vertices.set(stamp, v as usize, index, true);
                index - 1
            }
            (index, _) => index - 1,
        }
    }

    /// The segment record of key (a, b), a < b, in the layer: copied from the mesh (a read) the first time.
    fn segment_entry(&mut self, key: (VertexId, VertexId)) -> &mut Option<Segment> {
        if !self.out.segments.contains_key(&key) {
            self.segment_reads.get_mut().insert(key);
            self.out.segments.insert(key, self.base.segments.get(&key).cloned());
        }
        self.out.segments.get_mut(&key).expect("just written")
    }
}

impl MeshRead for Layer<'_> {
    fn seed(&self) -> u64 {
        self.base.seed
    }

    fn op_seq(&self) -> u64 {
        self.out.base_op_seq + self.out.log.len() as u64
    }

    fn check_level(&self) -> u8 {
        self.base.check_level
    }

    fn tet_slots(&self) -> usize {
        self.out.lengths[0]
    }

    fn tet_count(&self) -> usize {
        // As the mesh counts in a unit: the slots that are not on its pool (`Mesh::tet_count`).
        self.out.lengths[0] - self.out.pool.tets.len()
    }

    #[inline]
    fn tet(&self, t: TetId) -> &TetRecord {
        match self.space.tets.get(self.space.stamp, t as usize).0 {
            0 => {
                self.read_tet(t);
                &self.base.tets[t as usize]
            }
            index => &self.tet_records[index - 1].1,
        }
    }

    fn vertex_slots(&self) -> usize {
        self.out.lengths[1]
    }

    #[inline]
    fn vertex(&self, v: VertexId) -> &VertexRecord {
        match self.space.vertices.get(self.space.stamp, v as usize).0 {
            0 => {
                self.read_vertex(v);
                &self.base.vertices[v as usize]
            }
            index => &self.vertex_records[index - 1].1,
        }
    }

    #[inline]
    fn point(&self, v: VertexId) -> &Point {
        match self.space.vertices.get(self.space.stamp, v as usize).0 {
            0 => {
                self.read_vertex(v);
                &self.base.positions[v as usize]
            }
            index => &self.vertex_records[index - 1].2,
        }
    }

    fn deep_point(&self, v: VertexId) -> Option<&Deep> {
        match self.out.deep.get(&v) {
            Some(point) => point.as_ref(),
            None => {
                self.deep_reads.borrow_mut().insert(v);
                self.base.deep.get(&v)
            }
        }
    }

    fn facet_slots(&self) -> usize {
        self.out.lengths[2]
    }

    fn facet(&self, f: u32) -> &Facet {
        match self.out.facets.get(&f) {
            Some(facet) => facet,
            None => {
                self.facet_reads.borrow_mut().insert(f);
                &self.base.facets[f as usize]
            }
        }
    }

    fn free_facets(&self) -> &[u32] {
        &self.out.pool.facets
    }

    fn segment(&self, a: VertexId, b: VertexId) -> Option<&Segment> {
        let key = (a.min(b), a.max(b));
        match self.out.segments.get(&key) {
            Some(segment) => segment.as_ref(),
            None => {
                self.segment_reads.borrow_mut().insert(key);
                self.base.segments.get(&key)
            }
        }
    }

    fn has_segments(&self) -> bool {
        // A shortcut only (`Inserter::keep_protected_edges`): true may be said of a mesh without segments.
        !self.base.segments.is_empty() || self.out.segments.values().any(Option::is_some)
    }

    fn owner_set_slots(&self) -> usize {
        self.out.lengths[3]
    }

    fn owner_set(&self, s: u32) -> &[u32] {
        match self.out.owner_sets.get(&s) {
            Some(set) => set,
            None => {
                self.owner_set_reads.borrow_mut().insert(s);
                &self.base.owner_sets[s as usize]
            }
        }
    }

    fn owners_of(&self, v: VertexId) -> Option<&Vec<u32>> {
        match self.out.owners.get(&v) {
            Some(owners) => owners.as_ref(),
            None => {
                self.owner_reads.borrow_mut().insert(v);
                self.base.vertex_owners.get(&v)
            }
        }
    }

    fn is_open(&self, o: u32) -> bool {
        match self.out.open.get(&o) {
            Some(&open) => open,
            None => {
                self.open_reads.borrow_mut().insert(o);
                self.base.open_objects.contains(&o)
            }
        }
    }
}

impl MeshWrite for Layer<'_> {
    fn tet_mut(&mut self, t: TetId) -> &mut TetRecord {
        let index = self.tet_index(t);
        &mut self.tet_records[index].1
    }

    fn vertex_mut(&mut self, v: VertexId) -> (&mut VertexRecord, &mut Point) {
        let index = self.vertex_index(v);
        let (_, r, p) = &mut self.vertex_records[index];
        (r, p)
    }

    fn facet_mut(&mut self, f: u32) -> &mut Facet {
        if !self.out.facets.contains_key(&f) {
            self.facet_reads.get_mut().insert(f);
            self.out.facets.insert(f, self.base.facets[f as usize].clone());
        }
        self.out.facets.get_mut(&f).expect("just written")
    }

    fn segment_mut(&mut self, key: (VertexId, VertexId)) -> Option<&mut Segment> {
        self.segment_entry(key).as_mut()
    }

    fn segment_insert(&mut self, key: (VertexId, VertexId), segment: Segment) -> Option<Segment> {
        self.segment_entry(key).replace(segment)
    }

    fn segment_remove(&mut self, key: (VertexId, VertexId)) -> Option<Segment> {
        self.segment_entry(key).take()
    }

    fn set_owners_of(&mut self, v: VertexId, owners: Option<Vec<u32>>) {
        if !self.out.owners.contains_key(&v) {
            self.owner_reads.get_mut().insert(v);
        }
        self.out.owners.insert(v, owners);
    }

    fn set_deep(&mut self, v: VertexId, point: Option<Deep>) {
        if !self.out.deep.contains_key(&v) {
            self.deep_reads.get_mut().insert(v);
        }
        self.out.deep.insert(v, point);
    }

    fn owner_set_mut(&mut self, s: u32) -> &mut Vec<u32> {
        if !self.out.owner_sets.contains_key(&s) {
            self.owner_set_reads.get_mut().insert(s);
            self.out.owner_sets.insert(s, self.base.owner_sets[s as usize].clone());
        }
        self.out.owner_sets.get_mut(&s).expect("just written")
    }

    fn owner_set_push(&mut self, set: Vec<u32>) -> u32 {
        self.out.late = true;
        let s = self.out.lengths[3] as u32;
        self.out.lengths[3] += 1;
        self.out.owner_sets.insert(s, set);
        s
    }

    fn count_owner(&mut self, s: u32, delta: i32) {
        *self.out.counts.entry(s).or_insert(0) += delta as i64;
    }

    fn free_zeroed_sets(&mut self) {
        // In a unit the sets that fell to zero are freed when it ends (`Mesh::commit_layer`).
    }

    fn pop_free(&mut self, list: FreeList) -> Option<u32> {
        let slot = match list {
            FreeList::Tets => self.out.pool.tets.pop(),
            FreeList::Vertices => self.out.pool.vertices.pop(),
            FreeList::Facets => self.out.pool.facets.pop(),
            FreeList::OwnerSets => None,
        };
        match (list, slot) {
            (FreeList::Tets, Some(t)) => {
                self.out.born_tets.insert(t);
            }
            (FreeList::Vertices, Some(v)) => {
                self.out.born_vertices.insert(v);
            }
            _ => {}
        }
        slot
    }

    fn push_free(&mut self, list: FreeList, slot: u32) {
        match list {
            FreeList::Tets => self.out.pool.tets.push(slot),
            FreeList::Vertices => self.out.pool.vertices.push(slot),
            FreeList::Facets => self.out.pool.facets.push(slot),
            FreeList::OwnerSets => unreachable!("a unit frees owner sets when it is committed"),
        }
    }

    fn tet_push(&mut self, record: TetRecord) -> TetId {
        self.out.late = true;
        let t = self.out.lengths[0] as TetId;
        self.out.lengths[0] += 1;
        self.space.tets.cover(t as usize + 1);
        self.tet_records.push((t, record));
        self.space.tets.set(self.space.stamp, t as usize, self.tet_records.len(), false);
        self.out.born_tets.insert(t);
        t
    }

    fn vertex_push(&mut self, record: VertexRecord, p: Point) -> VertexId {
        self.out.late = true;
        let v = self.out.lengths[1] as VertexId;
        self.out.lengths[1] += 1;
        self.space.vertices.cover(v as usize + 1);
        self.vertex_records.push((v, record, p));
        self.space.vertices.set(self.space.stamp, v as usize, self.vertex_records.len(), false);
        self.out.born_vertices.insert(v);
        v
    }

    fn facet_push(&mut self, facet: Facet) -> u32 {
        self.out.late = true;
        let f = self.out.lengths[2] as u32;
        self.out.lengths[2] += 1;
        self.out.facets.insert(f, facet);
        f
    }

    fn take_segment_id(&mut self) -> u64 {
        if self.out.next_segment < self.out.segments_end {
            self.out.next_segment += 1;
            return self.out.next_segment - 1;
        }
        self.out.late = true;
        self.out.segments_late += 1;
        self.out.segments_late - 1
    }

    fn close_op(&mut self, line: OpLogEntry) {
        debug_assert_eq!(line.seq, self.op_seq() + 1);
        self.out.log.push(line);
    }

    fn audit_local(&self, _tets: &[TetId]) -> Vec<Violation> {
        // Audited once committed (`Mesh::commit_layer`): every tet the unit wrote, the new ones and their neighbors
        // among them.
        Vec::new()
    }

    fn set_open(&mut self, o: u32, open: bool) {
        if !self.out.open.contains_key(&o) {
            self.open_reads.get_mut().insert(o);
        }
        self.out.open.insert(o, open);
    }

    fn journal_begin(&mut self) {
        self.journal = Some(Snapshot {
            tet_records: self.tet_records.clone(),
            vertex_records: self.vertex_records.clone(),
            lengths: self.out.lengths,
            pool: self.out.pool.clone(),
            next_segment: self.out.next_segment,
            facets: self.out.facets.clone(),
            segments: self.out.segments.clone(),
            owners: self.out.owners.clone(),
            deep: self.out.deep.clone(),
            open: self.out.open.clone(),
            owner_sets: self.out.owner_sets.clone(),
            counts: self.out.counts.clone(),
            born_tets: self.out.born_tets.clone(),
            born_vertices: self.out.born_vertices.clone(),
            log: self.out.log.len(),
        });
    }

    fn journal_end(&mut self) {
        self.journal = None;
    }

    fn journal_undo(&mut self) {
        let Some(snapshot) = self.journal.take() else { return };
        let stamp = self.space.stamp;
        // The slots first written since the start: no record in the layer now, their reads kept.
        for &(t, _) in &self.tet_records[snapshot.tet_records.len()..] {
            let (_, read) = self.space.tets.get(stamp, t as usize);
            self.space.tets.set(stamp, t as usize, 0, read);
        }
        for &(v, _, _) in &self.vertex_records[snapshot.vertex_records.len()..] {
            let (_, read) = self.space.vertices.get(stamp, v as usize);
            self.space.vertices.set(stamp, v as usize, 0, read);
        }
        self.tet_records = snapshot.tet_records;
        self.vertex_records = snapshot.vertex_records;
        let out = &mut self.out;
        out.lengths = snapshot.lengths;
        out.pool = snapshot.pool;
        out.next_segment = snapshot.next_segment;
        out.facets = snapshot.facets;
        out.segments = snapshot.segments;
        out.owners = snapshot.owners;
        out.deep = snapshot.deep;
        out.open = snapshot.open;
        out.owner_sets = snapshot.owner_sets;
        out.counts = snapshot.counts;
        out.born_tets = snapshot.born_tets;
        out.born_vertices = snapshot.born_vertices;
        out.log.truncate(snapshot.log);
    }
}

impl Mesh {
    /// Writes a unit's layer into the mesh (module docs) and ends the unit as `unit_end` does: the owner sets that
    /// fell to zero in it are freed and the log is trimmed. Its operations are numbered after the mesh's. With the
    /// audit on (`check_level`), the tets the unit wrote are audited (L1); a violation is a core bug and panics.
    /// Returns what is left of its pool with the slots it freed. The unit must not be late (`LayerOut::late`) unless
    /// the mesh is the one it ran over.
    pub fn commit_layer(&mut self, out: LayerOut) -> Pool {
        assert!(self.unit.is_none(), "a layer is committed into a mesh no unit runs on");
        let delta = self.op_seq.wrapping_sub(out.base_op_seq);
        let renumber = |born: i32| (born as u32).wrapping_add(delta as u32) as i32;
        // The arrays grow to the layer's lengths: what the unit added at their ends.
        let [tets, vertices, facets, sets] = out.lengths;
        while self.tets.len() < tets {
            self.tets.push(TetRecord::FREE);
        }
        while self.vertices.len() < vertices {
            push_bounded(&mut self.vertices, VertexRecord::FREE);
            push_bounded(&mut self.positions, [-1; 3]);
        }
        while self.facets.len() < facets {
            self.facets.push(Facet::free());
        }
        while self.owner_sets.len() < sets {
            self.owner_sets.push(Vec::new());
            self.owner_counts.push(0);
        }
        for &(t, mut record) in &out.tet_records {
            if record.is_active() && out.born_tets.contains(&t) {
                record.0[super::F_BORN] = renumber(record.0[super::F_BORN]);
            }
            self.tets[t as usize] = record;
        }
        for &(v, mut record, p) in &out.vertex_records {
            if !record.is_free() && out.born_vertices.contains(&v) {
                record.0[super::VF_BORN] = renumber(record.0[super::VF_BORN]);
            }
            self.vertices[v as usize] = record;
            self.positions[v as usize] = p;
        }
        for (f, facet) in out.facets {
            self.facets[f as usize] = facet;
        }
        for (key, segment) in out.segments {
            match segment {
                Some(segment) => self.segments.insert(key, segment),
                None => self.segments.remove(&key),
            };
        }
        for (v, owners) in out.owners {
            match owners {
                Some(objects) => self.vertex_owners.insert(v, objects),
                None => self.vertex_owners.remove(&v),
            };
        }
        for (v, point) in out.deep {
            match point {
                Some(point) => self.deep.insert(v, point),
                None => self.deep.remove(&v),
            };
        }
        for (o, open) in out.open {
            if open {
                self.open_objects.insert(o);
            } else {
                self.open_objects.remove(&o);
            }
        }
        for (s, set) in out.owner_sets {
            self.owner_sets[s as usize] = set;
        }
        // The counts take the unit's changes; a set other than 0 at zero now fell to zero in it (`unit_end`).
        for (&s, &change) in &out.counts {
            let count = self.owner_counts[s as usize] as i64 + change;
            self.owner_counts[s as usize] = u32::try_from(count).expect("owner set counts stay non-negative");
            if count == 0 && s != 0 {
                self.zeroed_sets.push(s);
            }
        }
        for mut line in out.log {
            line.seq = line.seq.wrapping_add(delta);
            self.op_seq = line.seq;
            self.mesh_version += 1;
            push_bounded(&mut self.log, line);
        }
        // The ids past the batch's ranges the unit took (none unless it is late).
        self.next_segment += out.segments_late - out.segments_late_start;
        self.free_zeroed_sets();
        self.trim_log();
        if self.check_level >= 1 {
            let mut audited: Vec<TetId> = out.tet_records.iter().map(|&(t, _)| t).filter(|&t| self.tets[t as usize].is_active()).collect();
            audited.sort_unstable();
            audited.dedup();
            let violations = audit::audit_local(self, &audited);
            if !violations.is_empty() {
                let lines: Vec<String> = violations.iter().map(|v| v.text()).collect();
                panic!("L1 audit failed after a unit was committed:\n{}", lines.join("\n"));
            }
        }
        out.pool
    }
}
