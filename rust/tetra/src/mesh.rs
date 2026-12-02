//! Mesh store: tet and vertex records, free list, face table, the cube's initial mesh, counters, constraint records.
//! docs/mimari/ag-sozlesmesi.md; K6, K10.
//!
//! This layer knows the records and how new tets are linked; operations (plan, write, close) are in `ops`.

mod blocks;
mod layer;
mod store;

use std::collections::{BTreeMap, BTreeSet};

pub use blocks::{BLOCK, Blocks};
pub use layer::{Layer, LayerOut, LayerSpace};
pub use store::{MeshRead, MeshWrite};
pub(crate) use store::{alloc_tet, free_tet, link_new_tets, refresh_hints, set_tet_owner};

use crate::grid::{Point, S};
use crate::predicates::deep::{Deep, Pos, plane_side};
use crate::predicates::orient3d;

pub type TetId = u32;
pub type VertexId = u32;

/// Outward vertex order of face i, the face opposite v[i] (docs/mimari/ag-sozlesmesi.md "Yüz numaralama").
/// In a positive tet orient3d(face, v[i]) < 0.
pub const FACE_VERTICES: [[usize; 3]; 4] = [[1, 2, 3], [0, 3, 2], [0, 1, 3], [0, 2, 1]];

/// Number of cube corners; vertices 0..8 are the corners (K10).
pub const CUBE_CORNERS: u32 = 8;

/// The entry of the position column of a deep vertex (docs/mimari/sayisal-model.md "Derin noktalar"): no grid point
/// (the cube lies in [0, S]^3); its point is in `Mesh::deep`.
pub const DEEP_MARK: Point = [i64::MIN; 3];

const F_V: usize = 0;
const F_N: usize = 4;
const F_MARK: usize = 8;
const F_NFACE: usize = 12;
const F_OWNER: usize = 13;
const F_GEN: usize = 14;
const F_BORN: usize = 15;
const ACTIVE_BIT: i32 = 1 << 8;

/// Tet record: one cache line (docs/mimari/ag-sozlesmesi.md "Tet").
#[repr(C, align(64))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TetRecord(pub [i32; 16]);

/// What lies across a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Neighbor {
    Tet(TetId),
    /// Cube side: 0 -x, 1 +x, 2 -y, 3 +y, 4 -z, 5 +z.
    Frame(u8),
}

/// Encoded neighbor of a cube side: -1 - side.
pub fn frame_code(side: u8) -> i32 {
    -1 - side as i32
}

impl TetRecord {
    /// A free slot: no vertices, no neighbors, inactive.
    pub const FREE: Self = Self([-1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, 0, 0, 0, 0]);

    pub fn vertex(&self, i: usize) -> VertexId {
        self.0[F_V + i] as VertexId
    }

    pub fn vertices(&self) -> [VertexId; 4] {
        [0, 1, 2, 3].map(|i| self.vertex(i))
    }

    /// Raw vertex field (an invalid record may hold negative values).
    pub fn raw_vertex(&self, i: usize) -> i32 {
        self.0[F_V + i]
    }

    /// Raw neighbor field: >= 0 a tet, < 0 a cube side (-1 - side).
    pub fn raw_neighbor(&self, i: usize) -> i32 {
        self.0[F_N + i]
    }

    pub fn neighbor(&self, i: usize) -> Neighbor {
        let n = self.raw_neighbor(i);
        if n >= 0 { Neighbor::Tet(n as TetId) } else { Neighbor::Frame((-1 - n) as u8) }
    }

    pub fn mark(&self, i: usize) -> i32 {
        self.0[F_MARK + i]
    }

    /// Index of this face in the neighbor tet.
    pub fn nface(&self, i: usize) -> usize {
        ((self.0[F_NFACE] >> (2 * i)) & 3) as usize
    }

    pub fn is_active(&self) -> bool {
        self.0[F_NFACE] & ACTIVE_BIT != 0
    }

    pub fn owner(&self) -> u32 {
        self.0[F_OWNER] as u32
    }

    pub fn generation(&self) -> u32 {
        self.0[F_GEN] as u32
    }

    /// The low 32 bits of the number of the operation that created the tet (`Mesh::op_seq`,
    /// docs/mimari/ag-sozlesmesi.md "Sayaçlar"): read as an age, the difference from the current number modulo 2^32.
    pub fn born(&self) -> u32 {
        self.0[F_BORN] as u32
    }

    /// Vertices of face i in outward order.
    pub fn face(&self, i: usize) -> [VertexId; 3] {
        FACE_VERTICES[i].map(|k| self.vertex(k))
    }

    /// Position of vertex v in this tet.
    pub fn index_of(&self, v: VertexId) -> Option<usize> {
        (0..4).find(|&i| self.0[F_V + i] == v as i32)
    }

    pub fn set_neighbor(&mut self, i: usize, raw: i32, nface: usize) {
        self.0[F_N + i] = raw;
        let shift = 2 * i;
        self.0[F_NFACE] = (self.0[F_NFACE] & !(3 << shift)) | ((nface as i32) << shift);
    }

    pub fn set_mark(&mut self, i: usize, mark: i32) {
        self.0[F_MARK + i] = mark;
    }

    pub fn set_owner(&mut self, owner: u32) {
        self.0[F_OWNER] = owner as i32;
    }

    pub fn set_vertex(&mut self, i: usize, v: VertexId) {
        self.0[F_V + i] = v as i32;
    }
}

const VF_TET: usize = 0;
const VF_FLAGS: usize = 1;
const VF_SOURCE: usize = 2;
const VF_SOURCE_INDEX: usize = 3;
const VF_BORN: usize = 4;
const VF_OBJECTS: usize = 5;

/// Vertex flag: cube corner.
pub const FLAG_CUBE_CORNER: i32 = 1;

/// Vertex kind (flag bits 1-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexKind {
    Input = 0,
    EdgeSteiner = 1,
    FacetSteiner = 2,
    VolumeSteiner = 3,
    /// Where the surfaces of two objects (three at a triple point) meet (docs/mimari/ic-ice-gecme.md "4. Temsil").
    Intersection = 4,
}

/// Number of vertex kinds: the values of flag bits 1-3 in use.
pub const VERTEX_KINDS: usize = 5;

impl VertexKind {
    pub fn flags(self) -> i32 {
        (self as i32) << 1
    }
}

/// Vertex record (docs/mimari/ag-sozlesmesi.md "Köşe"); the position is in `Mesh::positions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexRecord(pub [i32; 8]);

impl VertexRecord {
    /// A free slot (docs/mimari/ag-sozlesmesi.md "Köşe"): no tet, flags -1.
    pub const FREE: Self = Self([-1, -1, -1, -1, -1, 0, 0, 0]);

    pub fn new(flags: i32, source: i32, source_index: i32, born: u32) -> Self {
        Self([-1, flags, source, source_index, born as i32, 0, 0, 0])
    }

    /// Raw hint field: an active tet containing the vertex, or -1.
    pub fn raw_tet(&self) -> i32 {
        self.0[VF_TET]
    }

    pub fn set_tet(&mut self, t: TetId) {
        self.0[VF_TET] = t as i32;
    }

    pub fn flags(&self) -> i32 {
        self.0[VF_FLAGS]
    }

    /// A free slot: on `Mesh::free_vertices`, in no tet.
    pub fn is_free(&self) -> bool {
        self.flags() < 0
    }

    pub fn is_cube_corner(&self) -> bool {
        self.flags() >= 0 && self.flags() & FLAG_CUBE_CORNER != 0
    }

    pub fn source(&self) -> i32 {
        self.0[VF_SOURCE]
    }

    pub fn source_index(&self) -> i32 {
        self.0[VF_SOURCE_INDEX]
    }

    /// The low 32 bits of the number of the operation that added the vertex (as `TetRecord::born`).
    pub fn born(&self) -> u32 {
        self.0[VF_BORN] as u32
    }

    /// The kind field (flag bits 1-3), a `VertexKind` value.
    pub fn kind(&self) -> i32 {
        (self.flags() >> 1) & 7
    }

    /// The objects of an intersection point, ascending, -1 past the last (fields 5-7); zero for other vertices.
    pub fn objects(&self) -> [i32; 3] {
        [self.0[VF_OBJECTS], self.0[VF_OBJECTS + 1], self.0[VF_OBJECTS + 2]]
    }

    pub fn set_objects(&mut self, objects: [i32; 3]) {
        self.0[VF_OBJECTS..VF_OBJECTS + 3].copy_from_slice(&objects);
    }
}

/// Planar facet of one or more objects (docs/mimari/ag-sozlesmesi.md "Kısıt kayıtları"). Registered when its first
/// owner is placed (T3.2); marked by facet recovery (T3.3). A later owner finds it marked and joins its owner list
/// (docs/mimari/kesin-temas.md "6.").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facet {
    /// The owners, objects ascending: each object and whether its outward normal is the facet's (true for the first
    /// owner, which registered the facet).
    pub owners: Vec<(u32, bool)>,
    /// Integer outward normal of the first owner, reduced by its gcd.
    pub normal: [i128; 3],
    /// Plane constant: normal . p == offset for points of the plane.
    pub offset: i128,
    /// In-plane triangulation of the facet's region (from the glb triangles, split at edge and facet Steiner points),
    /// outward order.
    pub triangles: Vec<[VertexId; 3]>,
    /// The faces covering the facet carry its mark (docs/mimari/yuzey-yerlestirme.md "4. İşaret ve aitlik").
    pub marked: bool,
}

impl Facet {
    /// The facet of one object, facing its way.
    pub fn of_object(object: u32, normal: [i128; 3], offset: i128, triangles: Vec<[VertexId; 3]>) -> Self {
        Self { owners: vec![(object, true)], normal, offset, triangles, marked: false }
    }

    /// A free record (docs/mimari/ag-sozlesmesi.md "Kısıt kayıtları"): no owners, no triangles, unmarked.
    pub fn free() -> Self {
        Self { owners: Vec::new(), normal: [0; 3], offset: 0, triangles: Vec::new(), marked: false }
    }

    /// A free record, on `Mesh::free_facets`.
    pub fn is_free(&self) -> bool {
        self.owners.is_empty()
    }

    /// The first owner: it registered the facet and its outward normal is the facet's.
    pub fn object(&self) -> u32 {
        self.owners[0].0
    }

    /// Whether `object` owns the facet.
    pub fn owns(&self, object: u32) -> bool {
        self.owners.iter().any(|&(o, _)| o == object)
    }

    /// Side of position p: the sign of normal . p - offset; 0 in the plane, +1 on the outer side of the first owner
    /// (the normal points out of it). Exact: in i128 for a grid point (|value| < 2^124), in integers of any size for a
    /// deep one (`predicates::deep::plane_side`).
    pub fn side<'a>(&self, p: impl Into<Pos<'a>>) -> i32 {
        plane_side(&self.normal, self.offset, p)
    }

    /// Side of position p for owner `object`: +1 on its outer side, -1 on its inner side, 0 in the plane; None if
    /// it does not own the facet.
    pub fn side_of<'a>(&self, object: u32, p: impl Into<Pos<'a>>) -> Option<i32> {
        let &(_, same) = self.owners.iter().find(|&&(o, _)| o == object)?;
        let side = self.side(p);
        Some(if same { side } else { -side })
    }

    /// Splits every triangle of the in-plane triangulation that holds the edge (a, b) at m, a point strictly inside the
    /// edge: one triangle for a boundary edge (a subsegment), two for an inner edge. Orientation is kept. Returns the
    /// number of triangles split. The scan is over this facet's triangles only.
    pub fn split_edge(&mut self, a: VertexId, b: VertexId, m: VertexId) -> usize {
        let mut split = 0;
        for k in 0..self.triangles.len() {
            let t = self.triangles[k];
            if !(t.contains(&a) && t.contains(&b)) {
                continue;
            }
            let r = (0..3).find(|&r| t[r] != a && t[r] != b).unwrap();
            // Cyclic order (u, v, c) with c the far vertex: (u, m, c) and (m, v, c) keep the orientation.
            let (u, v, c) = (t[(r + 1) % 3], t[(r + 2) % 3], t[r]);
            self.triangles[k] = [u, m, c];
            self.triangles.push([m, v, c]);
            split += 1;
        }
        split
    }

    /// The edges of the in-plane triangulation that lie in one triangle only: the facet's boundary, its (sub)segments.
    /// Each comes with the triangle's third vertex, which lies on the region's side of the edge.
    pub fn boundary_edges(&self) -> Vec<(VertexId, VertexId, VertexId)> {
        let mut uses: BTreeMap<(VertexId, VertexId), (u32, VertexId)> = BTreeMap::new();
        for t in &self.triangles {
            for k in 0..3 {
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                let entry = uses.entry((a.min(b), a.max(b))).or_insert((0, c));
                entry.0 += 1;
            }
        }
        uses.into_iter().filter(|(_, (n, _))| *n == 1).map(|((a, b), (_, c))| (a, b, c)).collect()
    }
}

/// How a constraint (sub)segment became a mesh edge (docs/mimari/yuzey-yerlestirme.md "2. Kısıt kenarları").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    /// R0: already an edge.
    Natural = 0,
    /// R1: one 2-3 flip.
    Flip = 1,
    /// R2: a bounded sequence of flips.
    Flips = 2,
}

/// Constraint edge (sub)segment (docs/mimari/ag-sozlesmesi.md "Kısıt kayıtları"). Filled by T3.2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Unique among all segments ever registered (`Mesh::next_segment`).
    pub id: u64,
    /// The wings: the facets around the segment, the two of the object that registered it first, then those the later
    /// objects that found it placed added (docs/mimari/kesin-temas.md "6."). Every owner of a wing has exactly two
    /// wings; a facet on both sides of a slit is there twice, and a facet several objects share once per side.
    pub wings: Vec<u32>,
    /// Id of the original segment this one was split from (its ancestor), or -1 for an original segment.
    pub parent: i64,
    /// Number of splits from the original segment.
    pub depth: u32,
    /// A mesh edge that no operation may remove (docs/mimari/ag-islemleri.md "Korunan kenarlar").
    pub protected: bool,
    /// How the segment (or the subsegment it was split from) became an edge; None while it is missing.
    pub recovery: Option<Recovery>,
}

impl Segment {
    /// The id of the original segment: its own for an original, its ancestor's for a subsegment.
    pub fn root(&self) -> u64 {
        if self.parent >= 0 { self.parent as u64 } else { self.id }
    }

    /// The wings that `object` owns (docs/mimari/kesin-temas.md "6."): two for an owner of the segment.
    pub fn wings_of(&self, facets: &Blocks<Facet>, object: u32) -> Vec<u32> {
        self.wings.iter().copied().filter(|&f| facets.get(f as usize).is_some_and(|x| x.owns(object))).collect()
    }

    /// The other wing of `object` beside its wing f: the facet across the segment from f on the object's surface (f
    /// itself across a slit). None if f is not one of the object's two wings.
    pub fn other_wing(&self, facets: &Blocks<Facet>, object: u32, f: u32) -> Option<u32> {
        match self.wings_of(facets, object)[..] {
            [x, y] if x == f => Some(y),
            [x, y] if y == f => Some(x),
            _ => None,
        }
    }
}

/// Reason codes of Steiner points (`source_index`, docs/mimari/ek-noktalar.md "Türler").
pub mod reason {
    /// Edge recovery (R3).
    pub const EDGE_RECOVERY: i32 = 0;
    /// Facet recovery (F2).
    pub const FACET_RECOVERY: i32 = 1;
    pub const SKELETON: i32 = 2;
    pub const QUALITY: i32 = 3;
    /// A vertex that could not be removed (docs/mimari/yerel-guncelleme.md "5. Kalıntı ve soğurma").
    pub const RESIDUAL: i32 = 4;
}

/// Kind of a mesh operation (docs/mimari/ag-islemleri.md "İşlem kaydı").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Cube,
    Insert,
    Flip23,
    Flip32,
    Flip44,
    EdgeRemoval,
    ConstraintInsert,
    /// Writes constraint records only (facets and segments registered, segments protected); no tet changes.
    Constraint,
    /// Marks the faces covering a facet (both sides) and the facet record (docs/mimari/yuzey-yerlestirme.md "4. İşaret
    /// ve aitlik"); no tet is created or removed.
    Mark,
    /// Adds an object to the owner sets of the tets inside it (docs/mimari/aitlik.md "Doldurma").
    Fill,
    /// Removes a free vertex: its star is replaced by tets on its link (docs/mimari/yerel-guncelleme.md "4.").
    Remove,
    /// Takes an object out of the owner sets of its inside and the owner lists of its facets; unmarks the faces of
    /// facets left without owners (docs/mimari/yerel-guncelleme.md "3.").
    Unfill,
    /// Moves the vertices of an open object's shell in place and writes the planes of its facets (T1.27 of this
    /// repository; docs/mimari/yerinde-tasima-tasarim.md "4."); no tet is created or removed.
    Move,
}

impl OpKind {
    pub fn name(self) -> &'static str {
        match self {
            OpKind::Cube => "cube",
            OpKind::Insert => "insert",
            OpKind::Flip23 => "flip-2-3",
            OpKind::Flip32 => "flip-3-2",
            OpKind::Flip44 => "flip-4-4",
            OpKind::EdgeRemoval => "edge-removal",
            OpKind::ConstraintInsert => "constraint-insert",
            OpKind::Constraint => "constraint",
            OpKind::Mark => "mark",
            OpKind::Fill => "fill",
            OpKind::Remove => "remove",
            OpKind::Unfill => "unfill",
            OpKind::Move => "move",
        }
    }
}

/// The operation log keeps at least this many of its last lines and fewer than twice as many (`Mesh::trim_log`,
/// docs/mimari/ag-sozlesmesi.md "Sayaçlar"); a long run of local updates would otherwise grow it without bound.
pub const LOG_KEEP: usize = 1 << 10;

/// One line of the operation log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpLogEntry {
    pub seq: u64,
    pub kind: OpKind,
    /// Inserted vertex, or -1.
    pub vertex: i32,
    pub created: u32,
    pub removed: u32,
    pub reason: String,
}

impl OpLogEntry {
    pub fn text(&self) -> String {
        let vertex = if self.vertex >= 0 { format!(" vertex {}", self.vertex) } else { String::new() };
        let reason = if self.reason.is_empty() { String::new() } else { format!(" ({})", self.reason) };
        format!("{} {}{} +{} -{}{}", self.seq, self.kind.name(), vertex, self.created, self.removed, reason)
    }
}

/// The mesh of the cube (docs/mimari/ag-sozlesmesi.md).
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    /// The tet records by id, in blocks: the array grows without a copy (`Blocks`).
    pub tets: Blocks<TetRecord>,
    /// Free slots, last in first out.
    pub free: Vec<TetId>,
    /// The vertex records and positions by id: plain arrays (every predicate reads a position), grown without
    /// doubling (`push_bounded`).
    pub vertices: Vec<VertexRecord>,
    pub positions: Vec<Point>,
    /// The points of the deep vertices by id (T5.17a; docs/mimari/ag-sozlesmesi.md "Köşe"): a vertex below the grid has
    /// `DEEP_MARK` in `positions` and its point here. Empty in a mesh whose Steiner points all lie on the grid.
    pub deep: BTreeMap<VertexId, Deep>,
    /// The facet records by id, in blocks.
    pub facets: Blocks<Facet>,
    /// Constraint (sub)segments keyed by the sorted vertex pair.
    pub segments: BTreeMap<(VertexId, VertexId), Segment>,
    /// Id of the next segment to be registered (ids are never reused: 64 bits, as the two counters below, for a
    /// world that steps for days; docs/mimari/ag-sozlesmesi.md "Sayaçlar").
    pub next_segment: u64,
    /// Owner sets, each sorted; index 0 is the empty set (docs/mimari/aitlik.md).
    pub owner_sets: Vec<Vec<u32>>,
    /// The objects whose surfaces hold a vertex beyond those its record names (docs/mimari/ag-sozlesmesi.md "Köşe"):
    /// besides the source of an input vertex, past the three objects of an intersection point; ascending.
    pub vertex_owners: BTreeMap<VertexId, Vec<u32>>,
    pub log: Vec<OpLogEntry>,
    /// Sequence number of the last operation.
    pub op_seq: u64,
    /// Raised by every operation; the viewer refreshes its packet when it changes.
    pub mesh_version: u64,
    pub seed: u64,
    /// Audit run after each operation: 0 none, 1 local (L1). L1 is on in debug builds and tests.
    pub check_level: u8,
    /// Free vertex slots, last in first out (docs/mimari/ag-sozlesmesi.md "Köşe").
    pub free_vertices: Vec<VertexId>,
    /// Free facet records, last in first out.
    pub free_facets: Vec<u32>,
    /// Number of active tets per owner set (docs/mimari/aitlik.md "Sahip kümesi"); a set other than 0 whose count
    /// falls to zero during an operation is freed when the operation closes.
    pub owner_counts: Vec<u32>,
    /// Free owner sets (empty, count zero), last in first out.
    pub free_owner_sets: Vec<u32>,
    /// Owner sets whose count fell to zero in the running operation (empty between operations).
    pub(crate) zeroed_sets: Vec<u32>,
    /// The open objects (docs/mimari/yarik.md "5.", T6.19b): an object placed with a gap is an open shell. It is in
    /// no owner set, its facets change no owner set and are no wall to a filling or to sight (`wall`), and an edge of
    /// its open boundary has one wing. Whoever places such an object names it here before, and takes it out after it
    /// has left; the undo journal does not hold the set. Empty unless the world's gap mode is on.
    pub open_objects: BTreeSet<u32>,
    /// A unit of the mesh's writing is running (`unit_begin`; T1.22 of this repository): its slots and segment ids come
    /// from its pool, and the owner sets that fall to zero are freed when it ends, not when each operation closes.
    pub unit: Option<UnitIds>,
    /// Undo journal (docs/mimari/yerel-guncelleme.md "7."): while on, every write notes what it overwrites. In blocks:
    /// it holds what its entries need while it runs and nothing once it has ended (T6.6e).
    pub journal: Option<Blocks<Undo>>,
    /// The journal's storage and what it noted already (`JournalScratch`); not part of the mesh.
    journal_scratch: JournalScratch,
}

/// One entry of the undo journal: what a write overwrote, restored in reverse order (`Mesh::journal_undo`). The
/// journal is a run of segments, each opened by its `Start` (`journal_begin`, `journal_mark`); a segment notes the
/// first old state of the records that were there at its start, and the free slots it took below the free lists'
/// lowest length since its start. Records it adds at the ends of the arrays and free-list traffic above that length
/// are not noted: going back cuts the arrays and the free lists to their lengths at the start.
#[derive(Clone, Debug, PartialEq)]
pub enum Undo {
    /// A tet's fields: the record itself is aligned to a cache line, which would make every entry two lines long.
    Tet(TetId, [i32; 16]),
    Vertex(VertexId, VertexRecord, Point),
    /// Boxed: a facet record is twice as large as the other entries.
    Facet(u32, Box<Facet>),
    Segment((VertexId, VertexId), Option<Segment>),
    OwnerSet(u32, Vec<u32>),
    OwnerCount(u32, u32),
    VertexOwners(VertexId, Option<Vec<u32>>),
    /// The point a vertex had in the table of deep vertices before a write of it (None: no entry), as `VertexOwners`.
    Deep(VertexId, Option<Box<Deep>>),
    /// A free slot taken from a free list below its lowest length in the segment.
    Popped(FreeList, u32),
    /// The start of a segment.
    Start(Box<Start>),
}

/// The free lists of the mesh, as the undo journal names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreeList {
    Tets = 0,
    Vertices = 1,
    Facets = 2,
    OwnerSets = 3,
}

/// The start of a journal segment: the lengths of the tet, vertex, facet and owner set arrays (in that order), the
/// counters, the lowest lengths of the free lists that the segment before it had reached when it started (what going
/// back past this start cuts them to before the earlier entries are restored) and the lengths of the free lists at
/// this start (`journal_compact` tells from them which of the segment's free-list notes the segment before would
/// have made). The log needs no length: its lines after the start are those of later operations (`op_seq`).
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    lengths: [usize; 4],
    water: [usize; 4],
    free: [usize; 4],
    op_seq: u64,
    mesh_version: u64,
    next_segment: u64,
}


/// What the undo journal keeps beside the mesh (docs/mimari/ag-islemleri.md "Geri alma günlüğü"): the storage of
/// the last journal, kept empty for the next one; which tet records, vertices, facets and owner sets (and counts) the
/// running segment noted already; the array lengths at its start; and the lowest length of each free list since its
/// start. The undo needs only the first old state of a record, and a local step writes the same few thousand tets and
/// vertices again and again (~2·10⁵ notes of ~6.500 tets): noting each once keeps the journal small. A placement
/// creates most of the records it writes: those are not noted at all (`Undo`). Not part of the mesh: it compares equal
/// and clones empty.
#[derive(Debug, Default)]
pub struct JournalScratch {
    /// The running segment's stamp; `tets[t] == stamp` means tet t is noted (likewise the others).
    stamp: u32,
    tets: Vec<u32>,
    vertices: Vec<u32>,
    facets: Vec<u32>,
    sets: Vec<u32>,
    counts: Vec<u32>,
    /// The array lengths at the segment's start: records from there on are new in it (`Start::lengths`).
    limit: [usize; 4],
    /// The lowest length of each free list since the segment's start (`FreeList` order).
    water: [usize; 4],
    /// The journal's length after its last fold (`Mesh::journal_compact`), 0 without one: the entries before it are
    /// the folded part, which goes back only as a whole.
    folded: usize,
    /// The keys of the segments the folded part added: going back removes them (their notes are not kept).
    added: Blocks<(VertexId, VertexId)>,
    /// The records that were there at the journal's start and have a note in the folded part: tets, vertices,
    /// facets, owner sets and owner counts. A later fold does not keep another note of them. Filled from the second
    /// fold on: a change of one component folds once and needs no index.
    kept: [BTreeSet<u32>; 5],
    /// The entries the first fold kept, not yet in `kept`.
    unindexed: std::ops::Range<usize>,
}

impl Clone for JournalScratch {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for JournalScratch {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl JournalScratch {
    /// A new segment: nothing noted yet.
    fn begin(&mut self) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            for marks in [&mut self.tets, &mut self.vertices, &mut self.facets, &mut self.sets, &mut self.counts] {
                marks.iter_mut().for_each(|m| *m = 0);
            }
            self.stamp = 1;
        }
    }

    /// True the first time record i is asked for in this journal.
    fn first(marks: &mut Vec<u32>, stamp: u32, i: usize) -> bool {
        if marks.len() <= i {
            // Grown by an eighth, not doubled: the marks are as many as the mesh's records.
            let len = (i + 1).max(marks.len() + marks.len() / 8);
            marks.reserve_exact(len - marks.len());
            marks.resize(len, 0);
        }
        std::mem::replace(&mut marks[i], stamp) != stamp
    }

    /// No fold: a journal starts or has ended.
    fn unfold(&mut self) {
        self.folded = 0;
        self.added = Blocks::new();
        self.kept.iter_mut().for_each(BTreeSet::clear);
        self.unindexed = 0..0;
    }

    /// The set of `kept` that holds an entry's record, with the record: for the notes of records.
    fn kept_of(entry: &Undo) -> Option<(usize, u32)> {
        match entry {
            Undo::Tet(t, _) => Some((0, *t)),
            Undo::Vertex(v, _, _) => Some((1, *v)),
            Undo::Facet(f, _) => Some((2, *f)),
            Undo::OwnerSet(s, _) => Some((3, *s)),
            Undo::OwnerCount(s, _) => Some((4, *s)),
            _ => None,
        }
    }
}

/// Adds a record to an array that grows without doubling (T6.6d, docs/mimari/bellek.md "1."): a full array grows by
/// an eighth of its length (at least `GROW_MIN` records), so that its unused capacity stays below an eighth and a
/// local step never doubles it.
pub(crate) fn push_bounded<T>(array: &mut Vec<T>, value: T) {
    if array.len() == array.capacity() {
        array.reserve_exact((array.len() / 8).max(GROW_MIN));
    }
    array.push(value);
}

const GROW_MIN: usize = 16;

/// Position of cube corner k: (k & 1, k >> 1 & 1, k >> 2 & 1) * S (K10).
pub fn cube_corner(k: u32) -> Point {
    [(k & 1) as i64 * S, (k >> 1 & 1) as i64 * S, (k >> 2 & 1) as i64 * S]
}

/// Sorted vertex triple: the key of a face regardless of orientation.
pub fn face_key(f: [VertexId; 3]) -> [VertexId; 3] {
    let mut k = f;
    k.sort_unstable();
    k
}

impl Mesh {
    /// The initial mesh: the 8 cube corners and the 6 tets of the Kuhn subdivision around the main diagonal 0-7,
    /// one per ordering of the axes (K10). Logged as operation 0.
    pub fn new_cube(seed: u64) -> Mesh {
        let mut mesh = Mesh {
            tets: Blocks::new(),
            free: Vec::new(),
            vertices: Vec::new(),
            positions: Vec::new(),
            deep: BTreeMap::new(),
            facets: Blocks::new(),
            segments: BTreeMap::new(),
            next_segment: 0,
            owner_sets: vec![Vec::new()],
            vertex_owners: BTreeMap::new(),
            log: Vec::new(),
            op_seq: 0,
            mesh_version: 0,
            seed,
            check_level: if cfg!(debug_assertions) { 1 } else { 0 },
            free_vertices: Vec::new(),
            free_facets: Vec::new(),
            owner_counts: vec![0],
            free_owner_sets: Vec::new(),
            zeroed_sets: Vec::new(),
            open_objects: BTreeSet::new(),
            unit: None,
            journal: None,
            journal_scratch: JournalScratch::default(),
        };
        for k in 0..CUBE_CORNERS {
            mesh.vertices.push(VertexRecord::new(FLAG_CUBE_CORNER, -1, -1, 0));
            mesh.positions.push(cube_corner(k));
        }
        let mut created = Vec::new();
        for axes in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            let mut v = [0u32; 4];
            for (step, axis) in axes.iter().enumerate() {
                v[step + 1] = v[step] | 1 << axis;
            }
            let p = v.map(cube_corner);
            if orient3d(&p[0], &p[1], &p[2], &p[3]) < 0 {
                v.swap(2, 3);
            }
            created.push(alloc_tet(&mut mesh, v, [-1; 4], 0, 0));
        }
        link_new_tets(&mut mesh, &created, &BTreeMap::new());
        refresh_hints(&mut mesh, &created);
        mesh.log.push(OpLogEntry { seq: 0, kind: OpKind::Cube, vertex: -1, created: 6, removed: 0, reason: "Kuhn".into() });
        mesh
    }

    /// The objects whose surfaces hold vertex v, ascending (docs/mimari/kesin-temas.md "6."): an input vertex's
    /// object or an intersection point's objects, with those of the side table. Empty for other vertices.
    pub fn vertex_objects(&self, v: VertexId) -> Vec<u32> {
        let r = &self.vertices[v as usize];
        let mut out: Vec<u32> = match r.kind() {
            k if k == VertexKind::Input as i32 => u32::try_from(r.source()).ok().into_iter().collect(),
            k if k == VertexKind::Intersection as i32 => r.objects().into_iter().filter_map(|o| u32::try_from(o).ok()).collect(),
            _ => Vec::new(),
        };
        out.extend(self.vertex_owners.get(&v).into_iter().flatten());
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Number of active tets.
    pub fn tet_count(&self) -> usize {
        self.tets.len() - self.free.len()
    }

    /// Ids of the active tets in slot order.
    pub fn active_tets(&self) -> impl Iterator<Item = TetId> + '_ {
        self.tets.iter().enumerate().filter(|(_, t)| t.is_active()).map(|(i, _)| i as TetId)
    }

    pub fn tet(&self, t: TetId) -> &TetRecord {
        &self.tets[t as usize]
    }

    /// The grid point of vertex v. A deep vertex has none and panics here, in every build: a use that decides takes
    /// `pos` and the predicates on positions, one that decides nothing may take `near`.
    #[inline]
    pub fn position(&self, v: VertexId) -> &Point {
        let p = &self.positions[v as usize];
        assert!(p[0] != DEEP_MARK[0], "vertex {v} is deep: it has no grid point");
        p
    }

    /// The position of vertex v: its grid point, or its deep point (docs/mimari/sayisal-model.md "Derin noktalar").
    #[inline]
    pub fn pos(&self, v: VertexId) -> Pos<'_> {
        let p = &self.positions[v as usize];
        if p[0] != DEEP_MARK[0] { Pos::Grid(p) } else { Pos::Deep(self.deep.get(&v).expect("a deep vertex has its point")) }
    }

    /// Whether vertex v lies below the grid.
    #[inline]
    pub fn is_deep(&self, v: VertexId) -> bool {
        self.positions[v as usize][0] == DEEP_MARK[0]
    }

    /// Whether the records give vertex v a position: a grid point, or the deep mark with its point in the table. The
    /// audit asks before it reads a position (`pos` panics on a mark without a point).
    pub fn has_position(&self, v: VertexId) -> bool {
        !self.is_deep(v) || self.deep.contains_key(&v)
    }

    /// The grid point at or below vertex v on every axis: its position, or for a deep vertex the corner of its grid
    /// cell (`Deep::near`). For uses that decide nothing: boxes, hints, drawing.
    pub fn near(&self, v: VertexId) -> Point {
        self.pos(v).near()
    }

    /// Writes the point of vertex v in the table of deep vertices (None: no entry), noting the old one.
    pub(crate) fn set_deep(&mut self, v: VertexId, point: Option<Deep>) {
        let old = match point {
            Some(point) => self.deep.insert(v, point),
            None => self.deep.remove(&v),
        };
        self.note(|| Undo::Deep(v, old.map(Box::new)));
    }

    /// Cube side holding all three points, if any (the lowest such side).
    pub fn frame_side(&self, f: [VertexId; 3]) -> Option<u8> {
        let p = f.map(|v| self.positions[v as usize]);
        for axis in 0..3 {
            for (bound, high) in [(0, 0u8), (S, 1)] {
                if p.iter().all(|q| q[axis] == bound) {
                    return Some(2 * axis as u8 + high);
                }
            }
        }
        None
    }

    /// Notes an undo entry if the journal is on.
    #[inline]
    pub(crate) fn note(&mut self, entry: impl FnOnce() -> Undo) {
        if let Some(journal) = &mut self.journal {
            journal.push(entry());
        }
    }

    /// Notes tet record t before it is overwritten (once per segment; not a tet new in it).
    #[inline]
    pub(crate) fn note_tet(&mut self, t: TetId) {
        let scratch = &mut self.journal_scratch;
        if let Some(journal) = &mut self.journal
            && (t as usize) < scratch.limit[0]
            && JournalScratch::first(&mut scratch.tets, scratch.stamp, t as usize)
        {
            journal.push(Undo::Tet(t, self.tets[t as usize].0));
        }
    }

    /// Notes vertex v (record and position) before it is overwritten (once per segment; not a vertex new in it).
    #[inline]
    pub(crate) fn note_vertex(&mut self, v: VertexId) {
        let scratch = &mut self.journal_scratch;
        if let Some(journal) = &mut self.journal
            && (v as usize) < scratch.limit[1]
            && JournalScratch::first(&mut scratch.vertices, scratch.stamp, v as usize)
        {
            journal.push(Undo::Vertex(v, self.vertices[v as usize], self.positions[v as usize]));
        }
    }

    /// Notes facet f before it is overwritten (once per segment; not a facet new in it).
    pub(crate) fn note_facet(&mut self, f: u32) {
        let scratch = &mut self.journal_scratch;
        if let Some(journal) = &mut self.journal
            && (f as usize) < scratch.limit[2]
            && JournalScratch::first(&mut scratch.facets, scratch.stamp, f as usize)
        {
            journal.push(Undo::Facet(f, Box::new(self.facets[f as usize].clone())));
        }
    }

    /// Notes owner set s before it is overwritten (once per segment; not a set new in it).
    pub(crate) fn note_owner_set(&mut self, s: u32) {
        let scratch = &mut self.journal_scratch;
        if let Some(journal) = &mut self.journal
            && (s as usize) < scratch.limit[3]
            && JournalScratch::first(&mut scratch.sets, scratch.stamp, s as usize)
        {
            journal.push(Undo::OwnerSet(s, self.owner_sets[s as usize].clone()));
        }
    }

    /// Takes the last free slot of a list (last in first out). Below the list's lowest length in the running segment
    /// the slot is noted: going back cuts the list to that length and gives these back.
    pub(crate) fn pop_free(&mut self, list: FreeList) -> Option<u32> {
        let slots = match list {
            FreeList::Tets => &mut self.free,
            FreeList::Vertices => &mut self.free_vertices,
            FreeList::Facets => &mut self.free_facets,
            FreeList::OwnerSets => &mut self.free_owner_sets,
        };
        let slot = slots.pop()?;
        let water = &mut self.journal_scratch.water[list as usize];
        if let Some(journal) = &mut self.journal
            && slots.len() < *water
        {
            *water = slots.len();
            journal.push(Undo::Popped(list, slot));
        }
        Some(slot)
    }

    /// The lengths of the free lists (`FreeList` order).
    fn free_lengths(&self) -> [usize; 4] {
        [self.free.len(), self.free_vertices.len(), self.free_facets.len(), self.free_owner_sets.len()]
    }

    /// Cuts the free lists to the given lengths.
    fn cut_free_lists(&mut self, lengths: [usize; 4]) {
        self.free.truncate(lengths[0]);
        self.free_vertices.truncate(lengths[1]);
        self.free_facets.truncate(lengths[2]);
        self.free_owner_sets.truncate(lengths[3]);
    }

    /// The start of a new segment, the segment before having reached `water`; the scratch starts the segment.
    fn segment_start(&mut self, water: [usize; 4]) -> Undo {
        let lengths = [self.tets.len(), self.vertices.len(), self.facets.len(), self.owner_sets.len()];
        let free = self.free_lengths();
        let scratch = &mut self.journal_scratch;
        scratch.begin();
        scratch.limit = lengths;
        scratch.water = [0; 4];
        Undo::Start(Box::new(Start { lengths, water, free, op_seq: self.op_seq, mesh_version: self.mesh_version, next_segment: self.next_segment }))
    }

    /// The arrays and the counters as at a segment's start.
    fn restore_start(&mut self, start: &Start) {
        let [tets, vertices, facets, sets] = start.lengths;
        self.tets.truncate(tets);
        self.vertices.truncate(vertices);
        self.positions.truncate(vertices);
        self.facets.truncate(facets);
        self.owner_sets.truncate(sets);
        self.owner_counts.truncate(sets);
        self.op_seq = start.op_seq;
        self.mesh_version = start.mesh_version;
        // The lines of the operations after the start go; an older line that was trimmed since does not come back.
        while self.log.last().is_some_and(|line| line.seq > start.op_seq) {
            self.log.pop();
        }
        self.next_segment = start.next_segment;
    }

    /// Notes the segment record at `key` (or its absence) before it is written.
    pub(crate) fn note_segment(&mut self, key: (VertexId, VertexId)) {
        if let Some(journal) = &mut self.journal {
            journal.push(Undo::Segment(key, self.segments.get(&key).cloned()));
        }
    }

    /// Adds `delta` to the count of owner set s; a set other than 0 that falls to zero is freed when the operation
    /// closes (`free_zeroed_sets`).
    fn count_owner(&mut self, s: u32, delta: i32) {
        let Some(&old) = self.owner_counts.get(s as usize) else { return };
        let scratch = &mut self.journal_scratch;
        if let Some(journal) = &mut self.journal
            && (s as usize) < scratch.limit[3]
            && JournalScratch::first(&mut scratch.counts, scratch.stamp, s as usize)
        {
            journal.push(Undo::OwnerCount(s, old));
        }
        let new = old.checked_add_signed(delta).expect("owner set counts stay non-negative");
        self.owner_counts[s as usize] = new;
        if new == 0 && s != 0 {
            self.zeroed_sets.push(s);
        }
    }

    /// Frees the owner sets that fell to zero in this operation and are still unused (docs/mimari/aitlik.md, "Sahip
    /// kümesi"); in a unit, when it ends (`unit_end`).
    pub(crate) fn free_zeroed_sets(&mut self) {
        if self.zeroed_sets.is_empty() || self.unit.is_some() {
            return;
        }
        let mut zeroed = std::mem::take(&mut self.zeroed_sets);
        zeroed.sort_unstable();
        zeroed.dedup();
        for s in zeroed {
            if self.owner_counts[s as usize] == 0 && !self.owner_sets[s as usize].is_empty() {
                self.note_owner_set(s);
                self.owner_sets[s as usize].clear();
                self.free_owner_sets.push(s);
            }
        }
    }

    /// Starts the undo journal (docs/mimari/yerel-guncelleme.md "7. Geri alma ve hata basamakları"); a running one is
    /// replaced.
    pub fn journal_begin(&mut self) {
        let mut journal = Blocks::new();
        self.journal_scratch.unfold();
        let start = self.segment_start(self.free_lengths());
        self.journal_scratch.water = self.free_lengths();
        journal.push(start);
        self.journal = Some(journal);
    }

    /// Ends the journal and keeps every write since `journal_begin`.
    pub fn journal_end(&mut self) {
        if self.journal.take().is_some() {
            self.journal_scratch.unfold();
        }
        self.trim_log();
    }

    /// Bounds the operation log: with 2 LOG_KEEP lines the oldest go and the last LOG_KEEP stay. While the undo
    /// journal is on the bound is 4 LOG_KEEP: a change of fewer operations than 2 LOG_KEEP goes back to the very log
    /// it started with, and a larger one (a bulk load) does not hold a line for each of its operations; going back
    /// such a change leaves the log without the lines trimmed meanwhile (T6.6e).
    pub(crate) fn trim_log(&mut self) {
        // A unit of the mesh's writing trims once, when it ends (`unit_end`): what it keeps does not depend on how long
        // the log was when it started.
        if self.unit.is_some() {
            return;
        }
        let most = if self.journal.is_some() { 4 * LOG_KEEP } else { 2 * LOG_KEEP };
        if self.log.len() >= most {
            self.log.drain(..self.log.len() - LOG_KEEP);
            self.log.shrink_to(2 * LOG_KEEP);
        }
    }

    /// Ends the journal and restores every record it noted, in reverse order: the mesh is bit-identical to what it
    /// was at `journal_begin`.
    pub fn journal_undo(&mut self) {
        let Some(mut journal) = self.journal.take() else { return };
        self.cut_free_lists(self.journal_scratch.water);
        let folded = self.journal_scratch.folded;
        while journal.len() > folded {
            let entry = journal.pop().expect("longer than the folded part");
            self.restore(entry);
        }
        if folded > 0 {
            // What the folded part holds no note of (`journal_compact`): the segments it added, and the side-table
            // entries of the vertices created since the journal's start.
            for key in std::mem::take(&mut self.journal_scratch.added).iter() {
                self.segments.remove(key);
            }
            if let Some(Undo::Start(first)) = journal.first() {
                self.vertex_owners.split_off(&(first.lengths[1] as VertexId));
                self.deep.split_off(&(first.lengths[1] as VertexId));
            }
        }
        while let Some(entry) = journal.pop() {
            self.restore(entry);
        }
        self.journal_scratch.unfold();
        self.keep_zeroed_sets();
    }

    /// After going back in the journal: of the owner sets that fell to zero, those whose count is zero again. Outside a
    /// unit the list is empty between operations; in one it holds the sets of its earlier operations (T1.22 of this
    /// repository), which stay at zero.
    fn keep_zeroed_sets(&mut self) {
        let counts = &self.owner_counts;
        self.zeroed_sets.retain(|&s| counts.get(s as usize) == Some(&0));
    }

    /// Frees what the journal keeps between journals (the marks of the records noted; `JournalScratch`); the next
    /// journal allocates them again. For a mesh whose later work is not journalled step after step (a rebuilt base).
    pub fn journal_release(&mut self) {
        if self.journal.is_none() {
            self.journal_scratch = JournalScratch::default();
        }
    }

    /// The bytes the undo journal holds: the running journal's entries and what its folds keep, and between journals
    /// the stamps of the records noted (`JournalScratch`). For the measurement of memory (docs/mimari/bellek.md "2.").
    pub fn journal_bytes(&self) -> usize {
        use std::mem::size_of;
        let scratch = &self.journal_scratch;
        let entries = self.journal.as_ref().map_or(0, Blocks::capacity);
        let stamps = scratch.tets.capacity() + scratch.vertices.capacity() + scratch.facets.capacity() + scratch.sets.capacity() + scratch.counts.capacity();
        // A set's element is weighed as three words of its tree.
        let folded = scratch.added.capacity() * size_of::<(VertexId, VertexId)>() + scratch.kept.iter().map(BTreeSet::len).sum::<usize>() * 3 * size_of::<u32>();
        entries * size_of::<Undo>() + stamps * size_of::<u32>() + folded
    }

    /// A point in the running journal to go back to (`journal_undo_to`), or None without a journal: it starts a new
    /// segment. The records written from here on are noted again, so that going back restores them as they are now.
    pub fn journal_mark(&mut self) -> Option<usize> {
        self.journal.as_ref()?;
        let start = self.segment_start(self.journal_scratch.water);
        self.journal_scratch.water = self.free_lengths();
        let journal = self.journal.as_mut().expect("checked");
        journal.push(start);
        Some(journal.len())
    }

    /// Folds the work since `mark` (`journal_mark`) into the journal before it: called once that work is kept within
    /// this journal, so that `journal_undo` alone still takes it back. What stays is what the whole journal's way back
    /// needs, as if no mark had been taken since:
    /// - of the records that were there at `journal_begin` (tets, vertices, facets, owner sets and counts), the first
    ///   note in the folded part; the notes of records created since go (going back cuts their arrays);
    /// - of a segment key, the oldest note since the mark if it holds a segment that was there at `journal_begin`
    ///   (an id below the first start's `next_segment`); a key that was absent goes to the list of added keys, eight
    ///   bytes instead of an entry, and a note of a segment registered since goes;
    /// - of a vertex's side-table entry, the oldest note since the mark if the vertex was there at `journal_begin`;
    /// - of the free-list notes, those the segment before the mark would have made: the slots taken below the
    ///   lowest length that segment had reached (`Start::free` gives each later segment's lengths);
    /// - no start: the mark's own and the later ones go, and the segment before the mark goes on.
    ///
    /// After a fold only `journal_undo` and the ways back to later marks are valid. Costs the entries since the mark.
    ///
    /// A local change calls it for each sharing component it has placed (T6.4a, T6.6e;
    /// docs/mimari/ag-islemleri.md "Geri alma günlüğü"): a segment notes the records that were there at its start, so
    /// without this a bulk load would note every tet a later component replaces of an earlier one, and with the
    /// notes kept as they were it held an entry for each constraint segment and several for each component.
    pub fn journal_compact(&mut self, mark: usize) {
        let Some(mut journal) = self.journal.take() else { return };
        let scratch = &mut self.journal_scratch;
        // The mark's own start is the entry before it; a mark inside the folded part was folded already.
        let own = mark.wrapping_sub(1);
        let (Some(Undo::Start(first)), Some(Undo::Start(start))) = (journal.first(), journal.get(own)) else {
            self.journal = Some(journal);
            return;
        };
        if own == 0 || own < scratch.folded {
            self.journal = Some(journal);
            return;
        }
        let (limit, old_segments) = (first.lengths, first.next_segment);
        // The first fold keeps its notes of old records as they are; a later one keeps one note a record, and
        // starts by taking in those the first kept.
        let index = scratch.folded > 0;
        for i in std::mem::replace(&mut scratch.unindexed, 0..0) {
            if let Some((set, record)) = JournalScratch::kept_of(&journal[i]) {
                scratch.kept[set].insert(record);
            }
        }
        // The lowest lengths of the free lists in the segment before the mark; the running segment's lengths at its
        // start and how many slots it noted of each list.
        let (mut water, mut free, mut popped) = (start.water, start.free, [0usize; 4]);
        let (mut keys, mut owners, mut deeps) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let mut kept = own;
        for i in mark..journal.len() {
            let keep = match &journal[i] {
                Undo::Tet(t, _) => (*t as usize) < limit[0] && (!index || scratch.kept[0].insert(*t)),
                Undo::Vertex(v, _, _) => (*v as usize) < limit[1] && (!index || scratch.kept[1].insert(*v)),
                Undo::Facet(f, _) => (*f as usize) < limit[2] && (!index || scratch.kept[2].insert(*f)),
                Undo::OwnerSet(s, _) => (*s as usize) < limit[3] && (!index || scratch.kept[3].insert(*s)),
                Undo::OwnerCount(s, _) => (*s as usize) < limit[3] && (!index || scratch.kept[4].insert(*s)),
                Undo::Segment(key, old) => match old {
                    _ if !keys.insert(*key) => false,
                    Some(segment) => segment.id < old_segments,
                    None => {
                        scratch.added.push(*key);
                        false
                    }
                },
                Undo::VertexOwners(v, _) => (*v as usize) < limit[1] && owners.insert(*v),
                Undo::Deep(v, _) => (*v as usize) < limit[1] && deeps.insert(*v),
                Undo::Popped(list, _) => {
                    // The segment's k-th note of a list took it to k below its length at the segment's start.
                    let list = *list as usize;
                    popped[list] += 1;
                    let length = free[list] - popped[list];
                    let lower = length < water[list];
                    if lower {
                        water[list] = length;
                    }
                    lower
                }
                Undo::Start(later) => {
                    (free, popped) = (later.free, [0; 4]);
                    false
                }
            };
            if keep {
                journal.swap(kept, i);
                kept += 1;
            }
        }
        journal.truncate(kept);
        // The segment before the mark goes on: nothing is taken as noted in it, and the records created since the
        // journal's start are not noted (no way back to an earlier mark is taken).
        scratch.begin();
        scratch.limit = limit;
        scratch.water = water;
        scratch.folded = journal.len();
        if !index {
            scratch.unindexed = own..journal.len();
        }
        self.journal = Some(journal);
    }

    /// Restores every record the running journal noted since `mark` (`journal_mark`), in reverse order: the mesh is
    /// bit-identical to what it was at the mark, and the journal goes on.
    pub fn journal_undo_to(&mut self, mark: usize) {
        let Some(mut journal) = self.journal.take() else { return };
        assert!(mark > self.journal_scratch.folded, "a folded part of the journal goes back only as a whole");
        self.cut_free_lists(self.journal_scratch.water);
        while journal.len() > mark {
            let entry = journal.pop().expect("longer than the mark");
            self.restore(entry);
        }
        // The mark's segment goes on from its start, which stays in the journal.
        let Some(Undo::Start(start)) = journal.last() else { panic!("a mark follows the start of its segment") };
        let start = start.clone();
        self.restore_start(&start);
        let water = self.free_lengths();
        let scratch = &mut self.journal_scratch;
        scratch.begin();
        scratch.limit = start.lengths;
        scratch.water = water;
        self.journal = Some(journal);
        self.keep_zeroed_sets();
    }

    /// Writes back what one journal entry noted. A segment's start cuts the arrays to their lengths at it and the
    /// free lists to the lowest lengths the segment before had reached, whose entries come next.
    fn restore(&mut self, entry: Undo) {
        match entry {
            Undo::Tet(t, fields) => self.tets[t as usize] = TetRecord(fields),
            Undo::Vertex(v, r, p) => {
                self.vertices[v as usize] = r;
                self.positions[v as usize] = p;
            }
            Undo::Facet(f, facet) => self.facets[f as usize] = *facet,
            Undo::Segment(key, old) => {
                match old {
                    Some(segment) => self.segments.insert(key, segment),
                    None => self.segments.remove(&key),
                };
            }
            Undo::OwnerSet(s, set) => self.owner_sets[s as usize] = set,
            Undo::OwnerCount(s, c) => self.owner_counts[s as usize] = c,
            Undo::VertexOwners(v, old) => {
                match old {
                    Some(objects) => self.vertex_owners.insert(v, objects),
                    None => self.vertex_owners.remove(&v),
                };
            }
            Undo::Deep(v, old) => {
                match old {
                    Some(point) => self.deep.insert(v, *point),
                    None => self.deep.remove(&v),
                };
            }
            Undo::Popped(list, slot) => match list {
                FreeList::Tets => self.free.push(slot),
                FreeList::Vertices => self.free_vertices.push(slot),
                FreeList::Facets => self.free_facets.push(slot),
                FreeList::OwnerSets => self.free_owner_sets.push(slot),
            },
            Undo::Start(start) => {
                self.restore_start(&start);
                self.cut_free_lists(start.water);
            }
        }
    }
}

/// The slots a unit of the mesh's writing takes its new tets, vertices and facets from, and the ids of its new
/// segments (T1.22 of this repository; docs/mimari/ag-yazimi.md "3.2"): handed out at the start of a batch of units
/// (`Mesh::pools`), so that what a unit writes where does not depend on the units before it. Slots last in first out,
/// as the free lists; ids ascending.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pool {
    pub tets: Vec<TetId>,
    pub vertices: Vec<VertexId>,
    pub facets: Vec<u32>,
    pub segments: std::ops::Range<u64>,
}

/// The segment ids of a running unit (`Mesh::unit`): the end of its own range, and the next id past the ranges of its
/// batch, which it takes once its own are used up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitIds {
    pub segments_end: u64,
    pub segments_late: u64,
}

impl Mesh {
    /// The pools of a batch of units, in their order (T1.22 of this repository): `sizes` gives the tets, vertices,
    /// facets and segment ids of each. A unit takes its share of slots from the top of the free lists; once they are
    /// empty, from free records added at the ends of the arrays. A pool gives the slots in the order the free list
    /// would have. The ids are the next ones; those a unit leaves are not used.
    pub fn pools(&mut self, sizes: &[[usize; 4]]) -> Vec<Pool> {
        sizes
            .iter()
            .map(|&[tets, vertices, facets, segments]| {
                let start = self.next_segment;
                self.next_segment += segments as u64;
                Pool {
                    tets: self.take_slots(FreeList::Tets, tets),
                    vertices: self.take_slots(FreeList::Vertices, vertices),
                    facets: self.take_slots(FreeList::Facets, facets),
                    segments: start..self.next_segment,
                }
            })
            .collect()
    }

    /// n slots of a list: the top of its free list, then free records added at the end of its array (taken last).
    fn take_slots(&mut self, list: FreeList, n: usize) -> Vec<u32> {
        let free = match list {
            FreeList::Tets => &mut self.free,
            FreeList::Vertices => &mut self.free_vertices,
            FreeList::Facets => &mut self.free_facets,
            FreeList::OwnerSets => unreachable!("a unit adds no owner set"),
        };
        let from_list = n.min(free.len());
        let mut out: Vec<u32> = Vec::with_capacity(n);
        let top = free.len() - from_list;
        let listed: Vec<u32> = free.drain(top..).collect();
        let len = match list {
            FreeList::Tets => self.tets.len(),
            FreeList::Vertices => self.vertices.len(),
            _ => self.facets.len(),
        };
        let added = n - from_list;
        out.extend((len..len + added).rev().map(|s| s as u32));
        out.extend(listed);
        for _ in 0..added {
            match list {
                FreeList::Tets => self.tets.push(TetRecord::FREE),
                FreeList::Vertices => {
                    push_bounded(&mut self.vertices, VertexRecord::FREE);
                    push_bounded(&mut self.positions, [-1; 3]);
                }
                _ => self.facets.push(Facet::free()),
            }
        }
        out
    }

    /// A unit starts (T1.22 of this repository): its new records take the slots of `pool`, and those it frees go there
    /// (last in first out), until `unit_end`; past the pool they are added at the ends of the arrays. Its new segments
    /// take the pool's ids, then the next ones past the batch's. The owner sets that fall to zero are freed and the log
    /// is trimmed when it ends. Returns the free lists of the mesh, kept aside meanwhile.
    pub fn unit_begin(&mut self, mut pool: Pool) -> Pool {
        assert!(self.unit.is_none(), "a unit runs already");
        self.unit = Some(UnitIds { segments_end: pool.segments.end, segments_late: self.next_segment });
        self.next_segment = pool.segments.start;
        std::mem::swap(&mut self.free, &mut pool.tets);
        std::mem::swap(&mut self.free_vertices, &mut pool.vertices);
        std::mem::swap(&mut self.free_facets, &mut pool.facets);
        pool
    }

    /// Takes the next segment id (`Segment::id`): in a unit, from its pool's range and past it from the ids after the
    /// batch's ranges.
    pub(crate) fn take_segment_id(&mut self) -> u64 {
        if let Some(ids) = &mut self.unit
            && self.next_segment >= ids.segments_end
        {
            ids.segments_late += 1;
            return ids.segments_late - 1;
        }
        self.next_segment += 1;
        self.next_segment - 1
    }

    /// The unit ends: the owner sets that fell to zero in it are freed, the log is trimmed and the free lists are those
    /// `unit_begin` kept aside. Returns what is left of its pool with the slots it freed.
    pub fn unit_end(&mut self, mut lists: Pool) -> Pool {
        let ids = self.unit.take().expect("a unit runs");
        self.next_segment = ids.segments_late;
        self.free_zeroed_sets();
        self.trim_log();
        std::mem::swap(&mut self.free, &mut lists.tets);
        std::mem::swap(&mut self.free_vertices, &mut lists.vertices);
        std::mem::swap(&mut self.free_facets, &mut lists.facets);
        lists
    }

    /// What the units of a batch left of their pools goes back to the free lists, unit after unit.
    pub fn pools_return(&mut self, left: Vec<Pool>) {
        for pool in left {
            self.free.extend(pool.tets);
            self.free_vertices.extend(pool.vertices);
            self.free_facets.extend(pool.facets);
        }
    }
}

impl Mesh {
    /// Mesh digest: FNV-1a over every record, the free list, positions, facets, segments, owner sets and the counters
    /// (docs/mimari/sayisal-model.md "Belirlenimcilik"). Equal digests mean bit-identical meshes in practice.
    pub fn digest(&self) -> u64 {
        let mut h = Fnv::new();
        for t in &self.tets {
            for &x in &t.0 {
                h.word(x as u64);
            }
        }
        for &x in &self.free {
            h.word(x as u64);
        }
        for v in &self.vertices {
            for &x in &v.0 {
                h.word(x as u64);
            }
        }
        for p in &self.positions {
            for &x in p {
                h.word(x as u64);
            }
        }
        for f in &self.facets {
            h.word(f.owners.first().map_or(u64::MAX, |&(o, _)| o as u64));
            for &x in f.normal.iter().chain([&f.offset]) {
                h.word(x as u64).word((x >> 64) as u64);
            }
            for &v in f.triangles.iter().flatten() {
                h.word(v as u64);
            }
            h.word(f.marked as u64);
            // The later owners are hashed only when present, so that meshes without shared facets keep their digests.
            for &(o, same) in f.owners.iter().skip(1) {
                h.word(o as u64).word(same as u64);
            }
        }
        for (&(a, b), s) in &self.segments {
            h.word(a as u64).word(b as u64).word(s.id).word(s.parent as u64).word(s.depth as u64);
            let wing = |k: usize| s.wings.get(k).map_or(u64::MAX, |&f| f as u64);
            h.word(wing(0)).word(wing(1)).word(s.protected as u64);
            h.word(s.recovery.map_or(u64::MAX, |r| r as u64));
            // The wings past the first two are hashed only when present, so that meshes without intersection curves
            // keep their digests (and those with them their digests from before the wing list, K33).
            for &f in s.wings.iter().skip(2) {
                h.word(f as u64);
            }
        }
        // next_segment is not hashed: the segments' ids are (a split's children get the newest ids; a unit of the
        // mesh's writing leaves the ids of its pool it did not use, T1.22 of this repository).
        for set in &self.owner_sets {
            h.word(set.len() as u64);
            for &o in set {
                h.word(o as u64);
            }
        }
        // Empty without contacts, so that those meshes keep their digests.
        for (&v, objects) in &self.vertex_owners {
            h.word(v as u64).word(objects.len() as u64);
            for &o in objects {
                h.word(o as u64);
            }
        }
        // Empty without deep vertices, so that those meshes keep their digests (T5.17a): the exponent and each
        // numerator's sign and limbs.
        for (&v, point) in &self.deep {
            h.word(v as u64).word(point.exponent() as u64);
            for c in point.numerators() {
                h.word(c.is_negative() as u64).word(c.limbs().len() as u64);
                for &limb in c.limbs() {
                    h.word(limb);
                }
            }
        }
        // The free lists of vertices, facets and owner sets are hashed only when not empty, so that meshes from
        // before vertex removal keep their digests (T5.3a).
        for list in [&self.free_vertices, &self.free_facets, &self.free_owner_sets] {
            if !list.is_empty() {
                h.word(list.len() as u64);
                for &x in list {
                    h.word(x as u64);
                }
            }
        }
        // Empty without the gap mode, so that those meshes keep their digests (T6.19b).
        if !self.open_objects.is_empty() {
            h.word(self.open_objects.len() as u64);
            for &o in &self.open_objects {
                h.word(o as u64);
            }
        }
        h.word(self.op_seq).word(self.mesh_version).word(self.seed);
        h.0
    }
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn word(&mut self, x: u64) -> &mut Self {
        for byte in x.to_le_bytes() {
            self.0 = (self.0 ^ byte as u64).wrapping_mul(0x0100_0000_01b3);
        }
        self
    }
}

/// Stamped marks over slots (tets, vertices or facets; docs/kod-kurallari.md "Sıcak yolda ayırma yok"): `begin` starts
/// a new round in O(1); a slot is marked if it carries the current stamp.
///
/// The marks are dense (a stamp per slot) only once the marks set so far are as many as the slots (at once over
/// `MARK_DENSE_AT_ONCE` slots or fewer). Until then a round's marks are in an open-addressing table whose entries
/// carry the round's stamp too (T6.3e, docs/mimari/olcek.md "5."). So marks made anew for a few rounds on a large
/// mesh (the inserter, remover and walkers of a local step) cost what they mark and not the mesh, and those that
/// live on (the inserter of a bulk load, a camera's flood) become dense after work of the mesh's size. Which slots
/// are marked is the same either way.
#[derive(Clone, Debug, Default)]
pub struct Marks {
    stamp: u32,
    /// When dense: the stamp of the round that marked each slot.
    marks: Vec<u32>,
    dense: bool,
    /// When not dense: the marks of this round, each entry the round's stamp (high half) and a slot, or `GONE_MARK`
    /// where a mark was cleared; an entry of another round is free. A power of two long and at most half used.
    table: Vec<u64>,
    /// The table's entries of this round.
    used: usize,
    /// The marks set since these marks were made (while not dense), and the slots of this round.
    set_so_far: usize,
    len: usize,
}

/// In the table, the slot of a mark that was cleared: the probes go on past it.
const GONE_MARK: u32 = u32::MAX;
/// The shortest table of a round's marks.
const MARK_TABLE_MIN: usize = 16;
/// Marks over at most this many slots are dense from their first mark: the array is small, the table gains nothing.
const MARK_DENSE_AT_ONCE: usize = 1 << 12;

impl Marks {
    /// Starts a new round covering `len` slots; all marks are cleared.
    pub fn begin(&mut self, len: usize) {
        self.len = len;
        self.used = 0;
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.marks.iter_mut().for_each(|m| *m = 0);
            self.table.iter_mut().for_each(|e| *e = 0);
            self.stamp = 1;
        }
        if self.dense && self.marks.len() < len {
            self.marks.resize(len, 0);
        }
    }

    pub fn set(&mut self, t: TetId) {
        if self.dense {
            self.marks[t as usize] = self.stamp;
            return;
        }
        self.set_so_far += 1;
        if (self.set_so_far >= self.len || self.len <= MARK_DENSE_AT_ONCE) && (t as usize) < self.len {
            self.densify();
            self.marks[t as usize] = self.stamp;
            return;
        }
        if (self.used + 1) * 2 > self.table.len() {
            self.grow();
        }
        let mask = self.table.len() - 1;
        let mut i = Self::home(t, mask);
        let mut gone = None;
        while let Some(x) = self.slot_at(i) {
            if x == t {
                return;
            }
            if x == GONE_MARK && gone.is_none() {
                gone = Some(i);
            }
            i = (i + 1) & mask;
        }
        let entry = self.entry(t);
        match gone {
            Some(g) => self.table[g] = entry,
            None => {
                self.table[i] = entry;
                self.used += 1;
            }
        }
    }

    pub fn clear(&mut self, t: TetId) {
        if self.dense {
            self.marks[t as usize] = 0;
        } else if let Some(i) = self.find(t) {
            self.table[i] = self.entry(GONE_MARK);
        }
    }

    pub fn get(&self, t: TetId) -> bool {
        if self.dense { self.marks.get(t as usize) == Some(&self.stamp) } else { self.find(t).is_some() }
    }

    /// The table's entry of a slot in this round.
    fn entry(&self, slot: u32) -> u64 {
        (self.stamp as u64) << 32 | slot as u64
    }

    /// The slot of the table's entry i if it is of this round (`GONE_MARK` for a cleared mark); None for a free one.
    fn slot_at(&self, i: usize) -> Option<u32> {
        let e = self.table[i];
        ((e >> 32) as u32 == self.stamp).then_some(e as u32)
    }

    /// Where the table holds slot t, if it does. Less than the whole table is used, so the probe ends.
    fn find(&self, t: TetId) -> Option<usize> {
        if self.table.is_empty() {
            return None;
        }
        let mask = self.table.len() - 1;
        let mut i = Self::home(t, mask);
        while let Some(x) = self.slot_at(i) {
            if x == t {
                return Some(i);
            }
            i = (i + 1) & mask;
        }
        None
    }

    /// The entry a slot's probe starts at in a table of `mask + 1` entries (a power of two): its Fibonacci hash.
    fn home(t: TetId, mask: usize) -> usize {
        (t.wrapping_mul(0x9e37_79b1) >> (32 - mask.count_ones())) as usize & mask
    }

    /// The marks of this round in a table with room for one more (twice as long when they need it); the cleared ones
    /// and the entries of other rounds go.
    fn grow(&mut self) {
        let old = std::mem::take(&mut self.table);
        let live: Vec<u32> = old.iter().filter(|&&e| (e >> 32) as u32 == self.stamp && e as u32 != GONE_MARK).map(|&e| e as u32).collect();
        let mut n = MARK_TABLE_MIN.max(old.len());
        while (live.len() + 1) * 2 > n {
            n *= 2;
        }
        self.table = old;
        self.table.clear();
        self.table.resize(n, 0);
        let mask = n - 1;
        for &x in &live {
            let mut i = Self::home(x, mask);
            while self.slot_at(i).is_some() {
                i = (i + 1) & mask;
            }
            self.table[i] = self.entry(x);
        }
        self.used = live.len();
    }

    /// The marks of this round moved to a stamp per slot; dense from here on.
    fn densify(&mut self) {
        let table = std::mem::take(&mut self.table);
        let stamp = self.stamp;
        let live = |e: &&u64| (**e >> 32) as u32 == stamp && **e as u32 != GONE_MARK;
        // A slot marked beyond the round's length keeps its mark (the table took any slot).
        let len = table.iter().filter(live).map(|&e| e as u32 as usize + 1).fold(self.len, usize::max);
        if self.marks.len() < len {
            self.marks.resize(len, 0);
        }
        for &e in table.iter().filter(live) {
            self.marks[e as u32 as usize] = self.stamp;
        }
        self.used = 0;
        self.dense = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_changes_with_any_record() {
        let a = Mesh::new_cube(1);
        let mut b = a.clone();
        assert_eq!(a.digest(), b.digest());
        b.tets[3].set_mark(0, 4);
        assert_ne!(a.digest(), b.digest());
        assert_ne!(a.digest(), Mesh::new_cube(2).digest());
    }

    #[test]
    fn marks_rounds_clear_in_constant_time() {
        let mut m = Marks::default();
        m.begin(4);
        m.set(2);
        assert!(m.get(2) && !m.get(1) && !m.get(9));
        m.begin(4);
        assert!(!m.get(2));
        m.set(3);
        m.clear(3);
        assert!(!m.get(3));
    }

    /// The marks are those of a plain set through the table's growth, its cleared entries and the move to the dense
    /// array (T6.3e): rounds of random marks, clears and questions over few slots (dense at once), over many (the
    /// table all along) and over a number the marks reach in the middle of a round.
    #[test]
    fn marks_are_a_set_whether_sparse_or_dense() {
        use std::collections::BTreeSet;
        let mut rng = crate::rng::Rng::new(7);
        for (len, rounds, per_round) in [(8usize, 40, 30), (1 << 20, 60, 400), (3_000, 60, 400), (500, 5, 2_000)] {
            let mut m = Marks::default();
            assert!(!m.get(0), "marks without a round hold nothing");
            for round in 0..rounds {
                m.begin(len);
                let mut set: BTreeSet<u32> = BTreeSet::new();
                // Slots from a narrow range collide in the table; a wide one spreads them.
                let span = if round % 2 == 0 { len.min(64) } else { len } as u64;
                for _ in 0..rng.below(per_round as u64 + 1) {
                    let t = rng.below(span) as u32;
                    match rng.below(4) {
                        0 => {
                            m.clear(t);
                            set.remove(&t);
                        }
                        1 => assert_eq!(m.get(t), set.contains(&t), "len {len}, round {round}, slot {t}"),
                        _ => {
                            m.set(t);
                            set.insert(t);
                        }
                    }
                }
                assert!(set.iter().all(|&t| m.get(t)), "len {len}, round {round}: every marked slot");
                for _ in 0..200 {
                    let t = rng.below(span) as u32;
                    assert_eq!(m.get(t), set.contains(&t), "len {len}, round {round}, slot {t} at the end");
                }
                assert!(!m.get(len as u32 + 5), "a slot out of the round is not marked");
            }
            // Dense only after as many marks as slots: the large round stays in its table.
            assert_eq!(m.dense, len < (1 << 20), "len {len}");
        }
    }

    #[test]
    fn cube_has_six_positive_tets_around_the_diagonal() {
        let mesh = Mesh::new_cube(1);
        assert_eq!(mesh.tet_count(), 6);
        assert_eq!(mesh.vertices.len(), 8);
        for t in mesh.active_tets() {
            let v = mesh.tet(t).vertices();
            assert!(v.contains(&0) && v.contains(&7), "{v:?}");
            let p = v.map(|k| *mesh.position(k));
            assert_eq!(orient3d(&p[0], &p[1], &p[2], &p[3]), 1);
            for (i, inner) in p.iter().enumerate() {
                let f = mesh.tet(t).face(i).map(|k| *mesh.position(k));
                assert_eq!(orient3d(&f[0], &f[1], &f[2], inner), -1, "face {i} must face outward");
            }
        }
        assert_eq!(mesh.op_seq, 0);
        assert_eq!(mesh.log[0].text(), "0 cube +6 -0 (Kuhn)");
    }

    #[test]
    fn cube_faces_link_to_twelve_frame_faces_and_six_inner_pairs() {
        let mesh = Mesh::new_cube(1);
        let (mut frame, mut inner) = (0, 0);
        for t in mesh.active_tets() {
            for i in 0..4 {
                match mesh.tet(t).neighbor(i) {
                    Neighbor::Frame(side) => {
                        frame += 1;
                        assert_eq!(mesh.frame_side(mesh.tet(t).face(i)), Some(side));
                    }
                    Neighbor::Tet(u) => {
                        inner += 1;
                        let j = mesh.tet(t).nface(i);
                        assert_eq!(mesh.tet(u).neighbor(j), Neighbor::Tet(t));
                    }
                }
            }
        }
        assert_eq!((frame, inner / 2), (12, 6));
    }

    #[test]
    fn free_slots_are_reused_last_in_first_out_with_a_new_generation() {
        let mut mesh = Mesh::new_cube(1);
        free_tet(&mut mesh, 2);
        free_tet(&mut mesh, 4);
        assert_eq!(mesh.free, vec![2, 4]);
        let t = alloc_tet(&mut mesh, [0, 1, 3, 7], [-1; 4], 0, 1);
        assert_eq!(t, 4);
        assert_eq!(mesh.tet(t).generation(), 2);
        assert!(mesh.tet(t).is_active() && !mesh.tet(2).is_active());
    }

    #[test]
    fn record_fields_round_trip() {
        let mut r = TetRecord::FREE;
        r.set_neighbor(2, 17, 3);
        r.set_neighbor(0, frame_code(5), 0);
        r.set_mark(1, 9);
        assert_eq!(r.neighbor(2), Neighbor::Tet(17));
        assert_eq!(r.nface(2), 3);
        assert_eq!(r.neighbor(0), Neighbor::Frame(5));
        assert_eq!(r.mark(1), 9);
        assert!(!r.is_active());
        assert_eq!(std::mem::size_of::<TetRecord>(), 64);
        assert_eq!(std::mem::align_of::<TetRecord>(), 64);
    }
}
