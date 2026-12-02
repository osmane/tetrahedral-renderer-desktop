//! Operation container and primitives (T1.2), constrained Bowyer-Watson insertion (T1.3, `insert`), flips and edge
//! removal (T1.5, `flip`). docs/mimari/ag-islemleri.md "İşlem kabı", "İlkeller", "İşlem kaydı".

use std::cell::Cell;
use std::collections::BTreeMap;

mod flip;
mod insert;
mod remove;
pub use flip::{MAX_RING, flip23, flip32, remove_edge, remove_edge_keeping, remove_edge_with_face};
pub use insert::{Inserter, brio_order, brio_permutation, hilbert_index};
pub(crate) use insert::default_hint;
pub use remove::{MAX_REMOVAL_FLIPS, Removal, Remover, free_vertex_problem};

use crate::error::MeshError;
use crate::grid::Point;
use crate::predicates::deep::Place;
use crate::mesh::{
    DEEP_MARK, Facet, FreeList, Mesh, MeshRead, MeshWrite, OpKind, OpLogEntry, Recovery, Segment, TetId, VertexId, VertexRecord, alloc_tet, free_tet,
    link_new_tets, refresh_hints, set_tet_owner,
};

/// The parts of a mesh operation a probe is told of (`set_op_probe`; the measurement of T1.19 of this repository, the
/// share of the read-only plan in the mesh's writing: docs/mimari/ag-yazimi.md). The core reads no clock: the probe's
/// caller does. A part lasts until the next one is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpPart {
    /// The plan reads the mesh (`mesh_op`'s `plan`).
    Plan,
    /// The plan is written and the operation closed.
    Write,
    /// The operation ended, written or refused by its plan.
    Done,
}

thread_local! {
    /// What the mesh operations of this thread tell their parts to (`set_op_probe`).
    static OP_PROBE: Cell<Option<fn(OpPart)>> = const { Cell::new(None) };
}

/// Tells the parts of the mesh operations of this thread to `probe` from now on, or to none (a measurement's hook,
/// T1.19 of this repository). It changes nothing of the mesh.
pub fn set_op_probe(probe: Option<fn(OpPart)>) {
    OP_PROBE.with(|p| p.set(probe));
}

/// Tells a part to this thread's probe, if it has one.
fn tell(part: OpPart) {
    if let Some(probe) = OP_PROBE.with(Cell::get) {
        probe(part);
    }
}

/// Result of a completed operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpSummary {
    pub seq: u64,
    pub created: Vec<TetId>,
    pub removed: Vec<TetId>,
}

/// Write access during an operation: the only way an operation changes the mesh (or the layer a unit of the mesh's
/// writing runs on; `MeshWrite`).
pub struct OpWriter<'m, M: MeshWrite = Mesh> {
    mesh: &'m mut M,
    seq: u64,
    created: Vec<TetId>,
    removed: Vec<TetId>,
    /// Tets changed in place (marks, owner sets): audited by L1 with the new tets.
    changed: Vec<TetId>,
    vertex: i32,
    linked: bool,
}

impl<M: MeshWrite> OpWriter<'_, M> {
    /// The mesh as it is at this point of the write.
    pub fn mesh(&self) -> &M {
        self.mesh
    }

    /// Adds a vertex (born in this operation) in a free slot (last in first out) or at the end. Its hint is set when
    /// a new tet containing it is linked.
    pub fn vertex_add(&mut self, p: Point, flags: i32, source: i32, source_index: i32) -> VertexId {
        let record = VertexRecord::new(flags, source, source_index, self.seq as u32);
        let v = match self.mesh.pop_free(FreeList::Vertices) {
            Some(v) => {
                let (r, q) = self.mesh.vertex_mut(v);
                *r = record;
                *q = p;
                v
            }
            None => self.mesh.vertex_push(record, p),
        };
        self.vertex = v as i32;
        v
    }

    /// `vertex_add` at a position that may lie below the grid: a deep vertex has `DEEP_MARK` in the position column
    /// and its point in the mesh's table of deep vertices (docs/mimari/sayisal-model.md "Derin noktalar").
    pub fn vertex_add_at(&mut self, p: Place, flags: i32, source: i32, source_index: i32) -> VertexId {
        match p {
            Place::Grid(p) => self.vertex_add(p, flags, source, source_index),
            Place::Deep(point) => {
                let v = self.vertex_add(DEEP_MARK, flags, source, source_index);
                self.mesh.set_deep(v, Some(*point));
                v
            }
        }
    }

    /// Frees the slot of vertex v, which no tet holds any more (docs/mimari/yerel-guncelleme.md "4. Köşe silme").
    pub fn vertex_free(&mut self, v: VertexId) {
        debug_assert!(self.mesh.owners_of(v).is_none(), "a vertex with owners is not free");
        self.mesh.vertex_mut(v);
        if self.mesh.is_deep(v) {
            self.mesh.set_deep(v, None);
        }
        let (r, q) = self.mesh.vertex_mut(v);
        *r = VertexRecord::FREE;
        *q = [-1; 3];
        self.mesh.push_free(FreeList::Vertices, v);
        self.vertex = v as i32;
    }

    /// Removes an active tet: its slot goes to the free list.
    pub fn tet_remove(&mut self, t: TetId) {
        debug_assert!(self.mesh.tet(t).is_active(), "tet {t} removed twice");
        free_tet(self.mesh, t);
        self.removed.push(t);
    }

    /// Creates a tet with the given vertices (positive orientation), face marks and owner set; neighbors are set by
    /// `link`.
    pub fn tet_create(&mut self, v: [VertexId; 4], marks: [i32; 4], owner: u32) -> TetId {
        let t = alloc_tet(self.mesh, v, marks, owner, self.seq as u32);
        self.created.push(t);
        t
    }

    /// Links all tets created so far: among themselves, to the given outside faces (sorted triple -> outside tet and
    /// face, typically the cavity boundary) and to the cube sides. Called once, after the last `tet_create`.
    pub fn link(&mut self, outside: &BTreeMap<[VertexId; 3], (TetId, usize)>) {
        debug_assert!(!self.linked, "link called twice");
        link_new_tets(self.mesh, &self.created, outside);
        self.linked = true;
    }

    /// Registers a facet in a free record (last in first out) or at the end; returns its id.
    pub fn facet_add(&mut self, facet: Facet) -> u32 {
        match self.mesh.pop_free(FreeList::Facets) {
            Some(f) => {
                *self.mesh.facet_mut(f) = facet;
                f
            }
            None => self.mesh.facet_push(facet),
        }
    }

    /// Frees facet record f: no face carries its mark and no segment has it as a wing any more
    /// (docs/mimari/yerel-guncelleme.md "3. Çıkarma").
    pub fn facet_remove(&mut self, f: u32) {
        *self.mesh.facet_mut(f) = Facet::free();
        self.mesh.push_free(FreeList::Facets, f);
    }

    /// Takes `object` out of the owner list of facet f (docs/mimari/yerel-guncelleme.md "3. Çıkarma"). If the first
    /// owner leaves and the next faces the other way, the plane, the triangles and every owner's way turn over, so the
    /// first owner faces the facet's way again (`parca-sahip`). A facet left without owners is unmarked.
    pub fn facet_leave(&mut self, f: u32, object: u32) {
        let facet = self.mesh.facet_mut(f);
        let at = facet.owners.iter().position(|&(o, _)| o == object).expect("the object owns the facet");
        facet.owners.remove(at);
        if facet.owners.is_empty() {
            facet.marked = false;
        } else if at == 0 && !facet.owners[0].1 {
            facet.normal = facet.normal.map(|c| -c);
            facet.offset = -facet.offset;
            for t in &mut facet.triangles {
                t.swap(1, 2);
            }
            for owner in &mut facet.owners {
                owner.1 = !owner.1;
            }
        }
    }

    /// Moves vertex v to point p (`OpKind::Move`): its record and the tets around it stay; the plan has tested them.
    pub fn vertex_move(&mut self, v: VertexId, p: Point) {
        *self.mesh.vertex_mut(v).1 = p;
    }

    /// Writes the plane of facet f (`OpKind::Move`).
    pub fn facet_set_plane(&mut self, f: u32, normal: [i128; 3], offset: i128) {
        let facet = self.mesh.facet_mut(f);
        (facet.normal, facet.offset) = (normal, offset);
    }

    /// Tets whose vertices moved (`OpKind::Move`): L1 audits them with the new tets.
    pub fn tets_changed(&mut self, tets: &[TetId]) {
        self.changed.extend_from_slice(tets);
    }

    /// Replaces the wings of segment (a, b) (not empty).
    pub fn segment_set_wings(&mut self, a: VertexId, b: VertexId, wings: Vec<u32>) {
        debug_assert!(!wings.is_empty());
        let key = (a.min(b), a.max(b));
        self.mesh.segment_mut(key).expect("the segment is registered").wings = wings;
    }

    /// Rewrites the record of vertex v (its hint as given) and its side table of owners (None: no entry).
    pub fn vertex_rewrite(&mut self, v: VertexId, record: VertexRecord, owners: Option<Vec<u32>>) {
        *self.mesh.vertex_mut(v).0 = record;
        self.mesh.set_owners_of(v, owners);
    }

    /// Deletes the record of segment (a, b) (docs/mimari/yerel-guncelleme.md "3. Çıkarma"); its id is not reused.
    pub fn segment_remove(&mut self, a: VertexId, b: VertexId) {
        let old = self.mesh.segment_remove((a.min(b), a.max(b)));
        debug_assert!(old.is_some(), "segment ({a}, {b}) is not registered");
    }

    /// Takes the next segment id (`Mesh::take_segment_id`).
    fn next_segment_id(&mut self) -> u64 {
        // The segment's start holds the counter (`Undo::Start`).
        self.mesh.take_segment_id()
    }

    /// Registers the original segment (a, b) between two facets, missing and unprotected; returns its id.
    pub fn segment_add(&mut self, a: VertexId, b: VertexId, facets: [u32; 2]) -> u64 {
        let id = self.next_segment_id();
        let segment = Segment { id, wings: facets.to_vec(), parent: -1, depth: 0, protected: false, recovery: None };
        let old = self.mesh.segment_insert((a.min(b), a.max(b)), segment);
        debug_assert!(old.is_none(), "segment ({a}, {b}) registered twice");
        id
    }

    /// Registers the original segment (a, b) of the open boundary of an open object's facet (docs/mimari/yarik.md
    /// "5."), missing and unprotected: it has that one wing. Returns its id.
    pub fn segment_add_open(&mut self, a: VertexId, b: VertexId, facet: u32) -> u64 {
        let id = self.next_segment_id();
        let segment = Segment { id, wings: vec![facet], parent: -1, depth: 0, protected: false, recovery: None };
        let old = self.mesh.segment_insert((a.min(b), a.max(b)), segment);
        debug_assert!(old.is_none(), "segment ({a}, {b}) registered twice");
        id
    }

    /// Records that the (sub)segment (a, b), placed by another object, is also a constraint edge of a later object
    /// between its facets `facets` (docs/mimari/ic-ice-gecme.md "6.", docs/mimari/kesin-temas.md "6."): each of them
    /// becomes a wing unless the segment has it there already as often (a facet the objects share, or both sides of a
    /// shared slit).
    pub fn segment_share(&mut self, a: VertexId, b: VertexId, facets: [u32; 2]) {
        let segment = self.mesh.segment_mut((a.min(b), a.max(b))).expect("the shared segment is registered");
        let wanted = |f: u32| facets.iter().filter(|&&g| g == f).count();
        for (k, &f) in facets.iter().enumerate() {
            if facets[..k].contains(&f) {
                continue;
            }
            let have = segment.wings.iter().filter(|&&g| g == f).count();
            segment.wings.extend(std::iter::repeat_n(f, wanted(f).saturating_sub(have)));
        }
    }

    /// Sets the objects of the intersection point v (ascending, -1 past the last).
    pub fn vertex_set_objects(&mut self, v: VertexId, objects: [i32; 3]) {
        self.mesh.vertex_mut(v).0.set_objects(objects);
    }

    /// Records the objects whose surfaces hold vertex v beyond those its record names (`Mesh::vertex_owners`;
    /// ascending, not empty).
    pub fn vertex_add_owners(&mut self, v: VertexId, objects: Vec<u32>) {
        debug_assert!(!objects.is_empty() && objects.windows(2).all(|w| w[0] < w[1]));
        debug_assert!(self.mesh.owners_of(v).is_none(), "the owners of vertex {v} are recorded twice");
        self.mesh.set_owners_of(v, Some(objects));
    }

    /// Adds `object` to the owners of the marked facet f that another object registered (docs/mimari/kesin-temas.md
    /// "6."), facing the facet's way if `same`. An object placed again by the local update may come before the owners
    /// (docs/mimari/yerel-guncelleme.md "6."): if it becomes the first owner and faces the other way, the plane, the
    /// triangles and every owner's way turn over, so the first owner faces the facet's way (`parca-sahip`), as
    /// `facet_leave` does.
    pub fn facet_join(&mut self, f: u32, object: u32, same: bool) {
        let facet = self.mesh.facet_mut(f);
        let at = facet.owners.partition_point(|&(o, _)| o < object);
        debug_assert!(facet.owners.get(at).is_none_or(|&(o, _)| o != object), "object {object} owns facet {f} already");
        facet.owners.insert(at, (object, same));
        if at == 0 && !same {
            facet.normal = facet.normal.map(|c| -c);
            facet.offset = -facet.offset;
            for t in &mut facet.triangles {
                t.swap(1, 2);
            }
            for owner in &mut facet.owners {
                owner.1 = !owner.1;
            }
        }
    }

    /// Splits the triangles of facet f that hold its segment (a, b) at m, a point already on the edge (a facet
    /// registered after an earlier object split a segment it shares): one, or two across a slit.
    pub fn facet_split_boundary(&mut self, f: u32, a: VertexId, b: VertexId, m: VertexId) {
        let split = self.mesh.facet_mut(f).split_edge(a, b, m);
        debug_assert!(split == 1 || split == 2, "a facet triangle holds each of its segments on each side");
    }

    /// Protects the segment (a, b), an edge now, and records how it became one.
    pub fn segment_protect(&mut self, a: VertexId, b: VertexId, recovery: Recovery) {
        let segment = self.mesh.segment_mut((a.min(b), a.max(b))).expect("the protected segment is registered");
        segment.protected = true;
        segment.recovery = Some(recovery);
    }

    /// Splits the triangles of facet f that hold its inner edge (a, b) at m, a facet Steiner point on the edge.
    pub fn facet_split(&mut self, f: u32, a: VertexId, b: VertexId, m: VertexId) {
        let split = self.mesh.facet_mut(f).split_edge(a, b, m);
        debug_assert_eq!(split, 2, "an inner edge of a facet lies in two of its triangles");
    }

    /// Marks face i of tet t and the same face of its neighbor (`isaret-ayna`).
    pub fn face_mark(&mut self, t: TetId, i: usize, mark: i32) {
        let r = *self.mesh.tet(t);
        let crate::mesh::Neighbor::Tet(u) = r.neighbor(i) else { panic!("face {i} of tet {t} is a cube face: it is never marked") };
        self.mesh.tet_mut(t);
        self.mesh.tet_mut(u);
        self.mesh.tet_mut(t).set_mark(i, mark);
        self.mesh.tet_mut(u).set_mark(r.nface(i), mark);
        self.changed.extend([t, u]);
    }

    /// Records that facet f is marked: its faces carry its id.
    pub fn facet_mark(&mut self, f: u32) {
        self.mesh.facet_mut(f).marked = true;
    }

    /// Sets the owner set of tet t.
    pub fn tet_set_owner(&mut self, t: TetId, owner: u32) {
        set_tet_owner(self.mesh, t, owner);
        self.changed.push(t);
    }

    /// Adds an owner set (sorted, not empty, not yet in the table) in a free slot (last in first out) or at the end;
    /// returns its index. Its count is zero until a tet takes it.
    pub fn owner_set_add(&mut self, set: Vec<u32>) -> u32 {
        debug_assert!(!set.is_empty() && set.windows(2).all(|w| w[0] < w[1]) && !(0..self.mesh.owner_set_slots() as u32).any(|s| self.mesh.owner_set(s) == set));
        match self.mesh.pop_free(FreeList::OwnerSets) {
            Some(s) => {
                *self.mesh.owner_set_mut(s) = set;
                s
            }
            None => self.mesh.owner_set_push(set),
        }
    }

    /// Replaces the segment (a, b) by its subsegments (a, m) and (m, b) (docs/mimari/ag-sozlesmesi.md "Kısıt
    /// kayıtları"): new ids, the ancestor and the wings of the parent, one level deeper; protection and recovery as the
    /// parent's. In each wing facet the triangles on (a, b) are split at m: one per time it is a wing.
    pub fn segment_split(&mut self, a: VertexId, b: VertexId, m: VertexId) {
        let key = (a.min(b), a.max(b));
        let parent = self.mesh.segment_remove(key).expect("the split segment is registered");
        for (x, y) in [(a, m), (m, b)] {
            let child = Segment {
                id: self.next_segment_id(),
                wings: parent.wings.clone(),
                parent: parent.root() as i64,
                depth: parent.depth + 1,
                protected: parent.protected,
                recovery: parent.recovery,
            };
            self.mesh.segment_insert((x.min(y), x.max(y)), child);
        }
        for (k, &f) in parent.wings.iter().enumerate() {
            if parent.wings[..k].contains(&f) {
                continue;
            }
            if (f as usize) < self.mesh.facet_slots() {
                let split = self.mesh.facet_mut(f).split_edge(a, b, m);
                debug_assert_eq!(split, parent.wings.iter().filter(|&&g| g == f).count(), "a facet triangle holds the segment on each side it is a wing");
            }
        }
    }
}

/// Runs one mesh operation (docs/mimari/ag-islemleri.md "İşlem kabı"):
/// 1. `plan` reads the mesh and returns a plan or an error; on error the mesh is untouched.
/// 2. `write` applies the plan through the writer's primitives and links the new tets; it does not fail.
/// 3. Closing: vertex hints are refreshed from the new tets, `op_seq` and `mesh_version` advance, a log line is
///    written (the log keeps its last lines, `Mesh::trim_log`), and with `check_level >= 1` the local audit (L1) runs on the new tets and their neighbors and on the
///    tets changed in place. An L1 violation is a core bug and panics.
///
/// The mesh may be a layer a unit of the mesh's writing runs on (`MeshWrite`; T1.22b of this repository).
pub fn mesh_op<M: MeshWrite, P>(
    mesh: &mut M,
    kind: OpKind,
    reason: &str,
    plan: impl FnOnce(&M) -> Result<P, MeshError>,
    write: impl FnOnce(&mut OpWriter<M>, P),
) -> Result<OpSummary, MeshError> {
    tell(OpPart::Plan);
    let planned = plan(mesh).inspect_err(|_| tell(OpPart::Done))?;
    tell(OpPart::Write);
    // The counters and the log need no note: the journal segment's start holds them (`Undo::Start`).
    let seq = mesh.op_seq() + 1;
    let mut writer = OpWriter { mesh, seq, created: Vec::new(), removed: Vec::new(), changed: Vec::new(), vertex: -1, linked: false };
    write(&mut writer, planned);
    let OpWriter { mesh, created, removed, changed, vertex, linked, .. } = writer;
    assert!(linked || created.is_empty(), "operation {seq} created tets without linking them");

    refresh_hints(mesh, &created);
    mesh.free_zeroed_sets();
    let line = OpLogEntry { seq, kind, vertex, created: created.len() as u32, removed: removed.len() as u32, reason: reason.to_string() };
    mesh.close_op(line);
    if mesh.check_level() >= 1 {
        let mut audited = touched(mesh, &created);
        audited.extend(changed.iter().filter(|&&t| mesh.tet(t).is_active()));
        audited.sort_unstable();
        audited.dedup();
        let violations = mesh.audit_local(&audited);
        if !violations.is_empty() {
            let lines: Vec<String> = violations.iter().map(|v| v.text()).collect();
            panic!("L1 audit failed after operation {seq} ({}):\n{}", kind.name(), lines.join("\n"));
        }
    }
    tell(OpPart::Done);
    Ok(OpSummary { seq, created, removed })
}

/// The new tets and their tet neighbors, sorted and without repeats.
fn touched<M: MeshRead>(mesh: &M, created: &[TetId]) -> Vec<TetId> {
    let mut tets: Vec<TetId> = created.to_vec();
    for &t in created {
        for i in 0..4 {
            if let crate::mesh::Neighbor::Tet(u) = mesh.tet(t).neighbor(i) {
                tets.push(u);
            }
        }
    }
    tets.sort_unstable();
    tets.dedup();
    tets
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::audit;
    use crate::mesh::Undo;
    use crate::grid::S;
    use crate::mesh::Neighbor;

    #[test]
    fn a_failing_plan_leaves_the_mesh_untouched() {
        let mut mesh = Mesh::new_cube(3);
        let before = mesh.clone();
        let result = mesh_op(
            &mut mesh,
            OpKind::Insert,
            "test",
            |_| Err::<(), _>(MeshError::new("ayni-konum", "test plan failure")),
            |_, _| unreachable!(),
        );
        assert_eq!(result.unwrap_err().rule, "ayni-konum");
        assert_eq!(mesh, before);
    }

    /// Splits tet t at a new vertex p into four tets linked to t's neighbors (a 1-4 split; not Delaunay in general).
    pub(crate) fn split_1_to_4(mesh: &mut Mesh, t: TetId, p: Point) -> OpSummary {
        mesh_op(
            mesh,
            OpKind::Insert,
            "1-4 split",
            |m| {
                let record = *m.tet(t);
                let mut outside = BTreeMap::new();
                for i in 0..4 {
                    if let Neighbor::Tet(u) = record.neighbor(i) {
                        outside.insert(crate::mesh::face_key(record.face(i)), (u, record.nface(i)));
                    }
                }
                Ok((record, outside))
            },
            |w, (record, outside)| {
                let v = w.vertex_add(p, 0, -1, -1);
                w.tet_remove(t);
                for i in 0..4 {
                    // Face i (outward) and p inside: (face, p) reversed is positive.
                    let [a, b, c] = record.face(i);
                    w.tet_create([a, c, b, v], [-1; 4], record.owner());
                }
                w.link(&outside);
            },
        )
        .unwrap()
    }

    #[test]
    fn a_split_writes_counters_log_hints_and_passes_l1() {
        let mut mesh = Mesh::new_cube(3);
        mesh.check_level = 1;
        let t = mesh.active_tets().next().unwrap();
        let v = mesh.tet(t).vertices().map(|k| *mesh.position(k));
        let p = [0, 1, 2].map(|i| (v[0][i] + v[1][i] + v[2][i] + v[3][i]) / 4);
        let summary = split_1_to_4(&mut mesh, t, p);
        assert_eq!(summary.seq, 1);
        assert_eq!(summary.removed, vec![t]);
        assert_eq!(summary.created.len(), 4);
        assert_eq!(summary.created[0], t, "the freed slot is reused first");
        assert_eq!(mesh.tet_count(), 9);
        assert_eq!((mesh.op_seq, mesh.mesh_version), (1, 1));
        assert_eq!(mesh.log[1].text(), "1 insert vertex 8 +4 -1 (1-4 split)");
        assert_eq!(mesh.vertices[8].born(), 1);
        for &c in &summary.created {
            assert_eq!(mesh.tet(c).born(), 1);
        }
        let hint = mesh.vertices[8].raw_tet() as TetId;
        assert!(mesh.tet(hint).vertices().contains(&8));
        assert!(audit::audit_global(&mesh).iter().all(|v| v.rule == "kisitli-delaunay"), "{:?}", audit::audit_global(&mesh));
        assert!(p.iter().all(|&c| 0 < c && c < S));
    }

    #[test]
    fn a_mark_in_a_running_journal_goes_back_to_it() {
        // T6.2a (docs/mimari/ag-islemleri.md "Geri alma günlüğü"): a placement inside a running journal goes back to a
        // mark in it. Records written before the mark and again after it are restored as they were at the mark, and
        // the writes after going back are noted again, so the whole journal still reaches its start.
        let mut mesh = Mesh::new_cube(3);
        let mut ins = Inserter::new(3);
        let point = |p: [i64; 3]| p.map(|c| c / crate::grid::Q * crate::grid::Q);
        assert_eq!(mesh.journal_mark(), None, "no journal, no mark");
        let start = mesh.clone();
        mesh.journal_begin();
        ins.insert_point(&mut mesh, point([S / 2; 3]), None, 0, -1, -1).unwrap();
        let at_mark = mesh.digest();
        let mark = mesh.journal_mark().unwrap();
        for p in [[S / 4, S / 3, S / 2], [S / 2 + S / 64, S / 5, S / 3], [3 * S / 4, 2 * S / 3, S / 4]] {
            ins.insert_point(&mut mesh, point(p), None, 0, -1, -1).unwrap();
        }
        assert_ne!(mesh.digest(), at_mark);
        mesh.journal_undo_to(mark);
        assert_eq!(mesh.digest(), at_mark, "back at the mark");
        assert!(mesh.journal.is_some(), "the journal goes on");
        ins.insert_point(&mut mesh, point([S / 4, S / 3, S / 2]), None, 0, -1, -1).unwrap();
        mesh.journal_undo();
        assert!(mesh == start, "the whole journal goes back to its start");
    }

    #[test]
    fn nested_segments_give_back_the_free_slots_they_took() {
        // T6.2d (docs/mimari/ag-islemleri.md "Geri alma günlüğü"): a segment notes only the free slots it takes below
        // the lowest length of a free list since its start, and not the records it adds. Removals before a mark fill
        // the free lists; inside the mark's segment insertions take those slots and more, removals give some back, a
        // second mark nests; going back to each mark and then to the journal's start gives the meshes back bit for bit.
        let mut mesh = Mesh::new_cube(5);
        let mut ins = Inserter::new(5);
        let mut remover = Remover::new(5);
        let mut rng = crate::rng::Rng::new(5);
        let mut point = || [0; 3].map(|_| crate::grid::Q * rng.range(1, S / crate::grid::Q - 1));
        let mut vertices = Vec::new();
        for _ in 0..60 {
            vertices.push(ins.insert_point(&mut mesh, point(), None, 0, -1, -1).unwrap().0);
        }
        // The meshes compared without their journals: a mark leaves the start of its segment there.
        let bare = |m: &Mesh| {
            let mut copy = m.clone();
            copy.journal = None;
            copy
        };
        let start = mesh.clone();
        mesh.journal_begin();
        for &v in &vertices[..20] {
            remover.remove(&mut mesh, v).unwrap();
        }
        assert!(!mesh.free.is_empty() && !mesh.free_vertices.is_empty());
        let at_first = bare(&mesh);
        let first = mesh.journal_mark().unwrap();
        let mut more = Vec::new();
        for _ in 0..30 {
            more.push(ins.insert_point(&mut mesh, point(), None, 0, -1, -1).unwrap().0);
        }
        for &v in &more[..10] {
            remover.remove(&mut mesh, v).unwrap();
        }
        let at_second = bare(&mesh);
        let second = mesh.journal_mark().unwrap();
        for &v in &vertices[20..40] {
            remover.remove(&mut mesh, v).unwrap();
        }
        for _ in 0..40 {
            ins.insert_point(&mut mesh, point(), None, 0, -1, -1).unwrap();
        }
        mesh.journal_undo_to(second);
        assert!(bare(&mesh) == at_second, "back at the second mark");
        for _ in 0..10 {
            ins.insert_point(&mut mesh, point(), None, 0, -1, -1).unwrap();
        }
        mesh.journal_undo_to(first);
        assert!(bare(&mesh) == at_first, "back at the first mark");
        for &v in &vertices[40..50] {
            remover.remove(&mut mesh, v).unwrap();
        }
        mesh.journal_undo();
        assert!(mesh == start, "back at the journal's start");
        assert_eq!(mesh.digest(), start.digest());
    }

    #[test]
    fn a_compacted_journal_still_undoes_all_of_it() {
        // T6.6 (docs/mimari/ag-islemleri.md "Geri alma günlüğü"): work kept under marks is compacted, mark after mark,
        // as a local change does for the components it has placed; a way back to a later mark still works, and the
        // whole journal's undo gives the mesh of its start bit for bit. The compacted journal is shorter: the notes of
        // records created since its start are gone (here about half of the entries; in a bulk load nearly all).
        let mut rng = crate::rng::Rng::new(23);
        let mut point = || [0; 3].map(|_| crate::grid::Q * rng.range(1, S / crate::grid::Q - 1));
        let mut mesh = Mesh::new_cube(7);
        let (mut ins, mut remover) = (Inserter::new(7), Remover::new(7));
        let mut vertices = Vec::new();
        for _ in 0..40 {
            vertices.push(ins.insert_point(&mut mesh, point(), None, 0, -1, -1).unwrap().0);
        }
        let start = mesh.clone();
        // An entry is no longer than a tet record and its id (T6.6e): not the two cache lines of an aligned record.
        assert!(std::mem::size_of::<Undo>() <= 72, "an entry is {} bytes", std::mem::size_of::<Undo>());
        mesh.journal_begin();
        let (mut entries, mut compacted) = (0, 0);
        let starts = |mesh: &Mesh| mesh.journal.as_ref().unwrap().iter().filter(|e| matches!(e, Undo::Start(_))).count();
        for round in 0..6 {
            let before = mesh.journal.as_ref().unwrap().len();
            let mark = mesh.journal_mark().unwrap();
            let mut more = Vec::new();
            for _ in 0..30 {
                more.push(ins.insert_point(&mut mesh, point(), None, 0, -1, -1).unwrap().0);
            }
            // Vertices of the start and of this round go: old records and new ones are written, and free slots of
            // the rounds before are taken.
            for &v in vertices[5 * round..5 * round + 5].iter().chain(&more[..10]) {
                remover.remove(&mut mesh, v).unwrap();
            }
            entries += mesh.journal.as_ref().unwrap().len() - before;
            mesh.journal_compact(mark);
            compacted += mesh.journal.as_ref().unwrap().len() - before;
            // The fold leaves no start but the journal's: the work since the mark is the first segment's.
            assert_eq!(starts(&mesh), 1, "round {round}");
            // Folding the same mark again changes nothing.
            let folded = mesh.journal.clone();
            mesh.journal_compact(mark);
            assert!(mesh.journal == folded, "round {round}: folded twice");
        }
        assert!(compacted * 2 < entries, "{compacted} of {entries} entries stay");
        // A mark after the compacted ones is still a way back.
        let kept = {
            let mut copy = mesh.clone();
            copy.journal = None;
            copy
        };
        let mark = mesh.journal_mark().unwrap();
        for _ in 0..20 {
            ins.insert_point(&mut mesh, point(), None, 0, -1, -1).unwrap();
        }
        mesh.journal_undo_to(mark);
        let mut back = mesh.clone();
        back.journal = None;
        assert!(back == kept, "back at the last mark");
        mesh.journal_undo();
        assert!(mesh == start, "back at the journal's start");
        assert_eq!(mesh.digest(), start.digest());
    }

    #[test]
    #[should_panic(expected = "goes back only as a whole")]
    fn a_folded_mark_is_no_way_back() {
        let mut mesh = Mesh::new_cube(7);
        let mut ins = Inserter::new(7);
        mesh.journal_begin();
        let mark = mesh.journal_mark().unwrap();
        ins.insert_point(&mut mesh, [crate::grid::Q * 5; 3], None, 0, -1, -1).unwrap();
        mesh.journal_compact(mark);
        mesh.journal_undo_to(mark);
    }

    #[test]
    fn the_log_keeps_its_last_lines_and_a_long_journal_trims_it() {
        use crate::mesh::LOG_KEEP;
        let mut mesh = Mesh::new_cube(3);
        let nothing = |mesh: &mut Mesh| mesh_op(mesh, OpKind::Constraint, "nothing", |_| Ok(()), |_, ()| {}).unwrap();
        for _ in 0..2 * LOG_KEEP + 10 {
            nothing(&mut mesh);
            assert!(mesh.log.len() < 2 * LOG_KEEP);
        }
        assert_eq!(mesh.log.len(), LOG_KEEP + 11);
        assert_eq!(mesh.log.last().unwrap().seq, mesh.op_seq);
        assert_eq!(mesh.log[0].seq as usize, 2 * LOG_KEEP + 10 - (LOG_KEEP + 10));
        // With the journal on the log grows up to 4 LOG_KEEP lines; the undo takes back the lines of the journal's
        // operations, the end trims it.
        let before = mesh.clone();
        mesh.journal_begin();
        for _ in 0..LOG_KEEP {
            nothing(&mut mesh);
        }
        assert_eq!(mesh.log.len(), 2 * LOG_KEEP + 11);
        mesh.journal_undo();
        assert!(mesh == before);
        mesh.journal_begin();
        for _ in 0..LOG_KEEP {
            nothing(&mut mesh);
        }
        mesh.journal_end();
        assert_eq!((mesh.log.len(), mesh.log.last().unwrap().seq), (LOG_KEEP, mesh.op_seq));
        // A journal of more operations does not hold a line for each (T6.6e): the log is trimmed at 4 LOG_KEEP, and
        // going back leaves it without the older lines trimmed meanwhile; the mesh is the one of the start otherwise.
        let before = mesh.clone();
        mesh.journal_begin();
        for _ in 0..3 * LOG_KEEP + 5 {
            nothing(&mut mesh);
            assert!(mesh.log.len() < 4 * LOG_KEEP);
        }
        assert_eq!(mesh.log.len(), LOG_KEEP + 5);
        assert!(mesh.log.capacity() <= 2 * LOG_KEEP + LOG_KEEP / 4, "the log holds room for {} lines", mesh.log.capacity());
        assert!(mesh.journal_bytes() < 1024, "a journal that has ended holds {} bytes", mesh.journal_bytes());
        mesh.journal_undo();
        assert!(mesh.log.is_empty() && mesh.digest() == before.digest());
        mesh.log = before.log.clone();
        assert!(mesh == before);
    }

    #[test]
    #[should_panic(expected = "has no neighbor")]
    fn an_unlinked_face_panics() {
        let mut mesh = Mesh::new_cube(3);
        let _ = mesh_op(
            &mut mesh,
            OpKind::Insert,
            "broken",
            |_| Ok(()),
            |w, ()| {
                let v = w.mesh().tet(0).vertices();
                w.tet_remove(0);
                w.tet_create(v, [-1; 4], 0);
                w.link(&BTreeMap::new());
            },
        );
    }
}
