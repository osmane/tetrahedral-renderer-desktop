//! The view through the membranes (T1.6; docs/mimari/sahne-hucreleri.md "6."): the flood of a scene split into
//! cells (`crate::sectors`; T1.6b1) and the wedges of its silhouettes (`SectorFlood::wedge`, traced by
//! `WedgeFlood`; T1.6b2).
//!
//! Names that do not depend on a mesh ("6.3"): an object by its global id, a facet by its first owner and its place in
//! that object's representation (`FacetId`), a plane through an original edge by the global id of its ends' object
//! (`silhouette_key`), a region by the global ids of its owner set, numbered by the view. In a single world every
//! translation is the identity.
//!
//! The flood ("6.4") goes wave by wave from the cells whose closed sub-boxes hold the eye. Each cell's flood is bounded
//! by its sub-box (a tet all of whose corners lie strictly outside one of its planes is not taken) and starts at the
//! eye (the eye's star in the mesh where it is a vertex, else the tets that hold its position) or at its gates: the
//! tets of its mesh that touch a membrane where the flood of the cell before it touched it. Each cell's flood is the
//! single mesh's (`CameraView`) and carries its cones (T1.9b): a tet that holds the eye without the eye being its
//! vertex, and a tet at a gate, starts with the frustum's cone whole. The candidates are joined
//! by facet id; their silhouettes are found in the meshes of their components' homes. The view reads the ledger and the
//! cells' meshes and placements; it starts no thread and changes no mesh. A single mesh does not come here: its flood
//! is `CameraView::flood`.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use super::camera::{Bound, CameraView, Frustum, Silhouette};
use super::cone::{Cone, Cones};
use super::cover::{CoverItem, CoverJob, CoverScratch, CoverSetup, CoverSource, CoverStats, Verdict, Witness};
use super::parts::{OneThread, PlaneKey, SectorWork, edge_key};
use super::wedge::{CellsView, SectionIndex, SectorWedge, WedgeFlood};
use super::slices_at;
use crate::error::MeshError;
use crate::grid::{Point, in_cube};
use crate::intersect::{Aabb, Bvh};
use crate::mesh::{Marks, Mesh, Neighbor, TetId, VertexId};
use crate::predicates::deep::{Int, Pos, orient3d_det};
use crate::recover::Placement;
use crate::rng::Rng;
use crate::sectors::{GridSplit, Ledger};
use crate::walk::{Endpoint, Location, Visit, WalkEvent, Walker, edge_ring_into, locate};

const NONE: u32 = u32::MAX;

/// A facet named independently of the mesh (docs/mimari/sahne-hucreleri.md "6.3"): the global id of its first owner
/// and the facet's place in that object's representation (`Placement::facets`). The representation is the same in
/// every cell that holds the object, and so is the first owner of a shared facet: within a component a cell's local
/// ids keep the global order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FacetId {
    pub object: u32,
    pub index: u32,
}

impl FacetId {
    /// The id of a facet record that no placed object registered (a free record).
    pub const NONE: FacetId = FacetId { object: NONE, index: NONE };
}

/// The facet id of each facet record of a mesh, by record (`FacetId::NONE` for a free one): each placement names the
/// facets whose first owner it is. `global` gives the global id of a local object id (the identity in a single world).
pub fn facet_ids(mesh: &Mesh, placements: &[Placement], global: impl Fn(u32) -> u32) -> Vec<FacetId> {
    let mut out = vec![FacetId::NONE; mesh.facets.len()];
    for p in placements {
        for (i, &f) in p.facets.iter().enumerate() {
            if mesh.facets.get(f as usize).is_some_and(|r| !r.is_free() && r.object() == p.object) {
                out[f as usize] = FacetId { object: global(p.object), index: i as u32 };
            }
        }
    }
    out
}

/// The key of a silhouette's wedge plane with global ids ("6.3"): the plane through its original edge, named by the
/// object and the welded vertex indices of its ends (`PlaneKey::Edge`) when both are input vertices of one object, else
/// by its segment id, which names it in this mesh only. `global` gives the global id of a local object id.
pub fn silhouette_key(mesh: &Mesh, s: &Silhouette, global: impl Fn(u32) -> u32) -> PlaneKey {
    match edge_key(mesh, s.ends[0], s.ends[1], s.segment) {
        PlaneKey::Edge { object, ends } => PlaneKey::Edge { object: global(object), ends },
        key => key,
    }
}

/// What the view reads of a cell (docs/mimari/sahne-hucreleri.md "6.2"): its mesh, the placements of its objects by
/// local id, and the global id of each local id (`Ledger::ids`).
#[derive(Clone, Copy)]
pub struct SectorMesh<'a> {
    pub mesh: &'a Mesh,
    pub placements: &'a [Placement],
    pub ids: &'a [u32],
}

/// A candidate facet of a view through the membranes: its id, the region it is seen through (a number of the view,
/// `SectorFlood::region_set`), the home of its component and the facet record in the home's mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectorCandidate {
    pub id: FacetId,
    pub region: u32,
    pub home: u32,
    pub facet: u32,
}

/// A silhouette of a view through the membranes, found in the mesh of its front's home: the silhouette there, its front
/// and its back by facet id, and the key of its wedge plane with global ids (`silhouette_key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectorSilhouette {
    pub home: u32,
    pub silhouette: Silhouette,
    pub front: FacetId,
    pub back: Option<FacetId>,
    pub key: PlaneKey,
}

/// Sizes of a flood through the membranes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectorFloodStats {
    /// The cells that hold the eye (wave 0), and one more than the largest wave number.
    pub eye_cells: u32,
    pub waves: u32,
    /// The cells' floods together: tets taken, marked faces met, candidates found (a facet two cells find counts
    /// twice).
    pub reached: u32,
    pub walls: u32,
    pub found: u32,
    /// Tets the gates started the floods at.
    pub gates: u32,
    /// The candidates joined by facet id, and their silhouettes.
    pub candidates: u32,
    pub silhouettes: u32,
}

/// A cell's closed sub-box as the bound of its flood (docs/mimari/sahne-hucreleri.md "6.4"): a tet all of whose corners
/// lie strictly outside one plane of the sub-box is not taken. A deep corner counts as the unit box of the grid around
/// it (`corner_box`): a tet that meets the sub-box is never excluded.
#[derive(Default)]
struct SubBox {
    lo: Point,
    hi: Point,
    known: Marks,
    codes: Vec<u8>,
}

impl SubBox {
    fn begin(&mut self, mesh: &Mesh, (lo, hi): (Point, Point)) {
        (self.lo, self.hi) = (lo, hi);
        self.known.begin(mesh.vertices.len());
        if self.codes.len() < mesh.vertices.len() {
            self.codes.resize(mesh.vertices.len(), 0);
        }
    }

    /// Bit 2k: the corner lies strictly below the sub-box on axis k; bit 2k + 1: strictly above it.
    fn code(&mut self, mesh: &Mesh, v: VertexId) -> u8 {
        if !self.known.get(v) {
            self.known.set(v);
            let (a, b) = corner_box(mesh, v);
            let mut code = 0;
            for k in 0..3 {
                if b[k] < self.lo[k] {
                    code |= 1 << (2 * k);
                }
                if a[k] > self.hi[k] {
                    code |= 2 << (2 * k);
                }
            }
            self.codes[v as usize] = code;
        }
        self.codes[v as usize]
    }
}

impl Bound for SubBox {
    fn excludes(&mut self, mesh: &Mesh, t: TetId) -> bool {
        mesh.tet(t).vertices().iter().fold(0x3F, |acc, &v| acc & self.code(mesh, v)) != 0
    }
}

/// The grid box of a vertex: its grid point, or for a deep vertex the unit box from the grid point at or below it.
pub(super) fn corner_box(mesh: &Mesh, v: VertexId) -> (Point, Point) {
    match mesh.pos(v) {
        Pos::Grid(p) => (*p, *p),
        Pos::Deep(d) => {
            let n = d.near();
            (n, n.map(|x| x + 1))
        }
    }
}

/// The grid box of a tet's corners (`corner_box`).
fn tet_box(mesh: &Mesh, t: TetId) -> Aabb {
    let mut b = Aabb { lo: [i64::MAX; 3], hi: [i64::MIN; 3] };
    for v in mesh.tet(t).vertices() {
        let (lo, hi) = corner_box(mesh, v);
        b.add(&lo);
        b.add(&hi);
    }
    b
}

/// A tet to start a walk in: one of cube corner 0's tets.
pub(super) fn any_tet(mesh: &Mesh) -> TetId {
    let raw = mesh.vertices[0].raw_tet();
    if raw >= 0 && (raw as usize) < mesh.tets.len() && mesh.tet(raw as TetId).is_active() {
        raw as TetId
    } else {
        mesh.active_tets().next().expect("a mesh has tets")
    }
}

/// The regions of a view (docs/mimari/sahne-hucreleri.md "6.3"): owner sets by the global ids of their objects,
/// numbered in the order the view meets them; each owner set of a cell is translated once.
#[derive(Default)]
struct Regions {
    sets: Vec<Vec<u32>>,
    numbers: BTreeMap<Vec<u32>, u32>,
    /// Per cell, the number of each of its owner sets; NONE until asked.
    local: Vec<Vec<u32>>,
}

impl Regions {
    fn begin(&mut self, cells: usize) {
        self.sets.clear();
        self.numbers.clear();
        self.local.resize(cells, Vec::new());
        self.local.iter_mut().for_each(Vec::clear);
    }

    /// The number of owner set `set` of cell c.
    fn number(&mut self, c: usize, cell: &SectorMesh, set: u32) -> u32 {
        let Self { sets, numbers, local } = self;
        let local = &mut local[c];
        if local.len() <= set as usize {
            local.resize(cell.mesh.owner_sets.len().max(set as usize + 1), NONE);
        }
        if local[set as usize] == NONE {
            let mut global: Vec<u32> = cell.mesh.owner_sets[set as usize].iter().map(|&o| cell.ids[o as usize]).collect();
            global.sort_unstable();
            let next = sets.len() as u32;
            let n = *numbers.entry(global.clone()).or_insert(next);
            if n == next {
                sets.push(global);
            }
            local[set as usize] = n;
        }
        local[set as usize]
    }
}

/// The boxes a cell's flood leaves on a membrane for the cell after it (docs/mimari/sahne-hucreleri.md "6.4"): the grid
/// boxes of the tets it took that touch the membrane, flat on the membrane's axis.
struct Gate {
    to: u32,
    axis: usize,
    at: i64,
    boxes: Vec<Aabb>,
    /// What the gate hands over (T1.9c): the hull of what its tets hand over.
    handed: Handed,
}

/// What a gate hands over to the cell after it (T1.9c; docs/mimari/sahne-hucreleri.md "6.4"): the hull, over its tets,
/// of their cones clipped by the directions to the rectangles their boxes leave on the cells' common face.
#[derive(Clone, Copy, Debug)]
enum Handed {
    /// The frustum's cone whole: the flood carries no cones, or the gates do not hand them over.
    Whole,
    Cone(Cone),
    /// No direction its tets hold crosses the membrane on the face.
    Empty,
}

/// The corners in order of the rectangle `[lu, hu] x [lw, hw]` on the plane x_k = m, the other two axes taken in turn
/// after k.
fn rectangle(k: usize, m: i64, [lu, hu, lw, hw]: [i64; 4]) -> [[i64; 3]; 4] {
    let [u, w] = [(k + 1) % 3, (k + 2) % 3];
    let at = |pu: i64, pw: i64| {
        let mut q = [0i64; 3];
        (q[k], q[u], q[w]) = (m, pu, pw);
        q
    };
    [at(lu, lw), at(hu, lw), at(hu, hw), at(lu, hw)]
}

/// The rectangle a box leaves on the plane x_k of the face of the sub-box `[lo, hi]`: the box and the face meet in it;
/// its bounds on the other two axes taken in turn after k.
fn on_face(b: &Aabb, k: usize, lo: &Point, hi: &Point) -> [i64; 4] {
    let [u, w] = [(k + 1) % 3, (k + 2) % 3];
    [b.lo[u].max(lo[u]), b.hi[u].min(hi[u]), b.lo[w].max(lo[w]), b.hi[w].min(hi[w])]
}

/// Reusable workspace of the flood through the membranes: a flood workspace per cell, the bound, the gates, the
/// regions, the facet ids of every cell's mesh, and the results of the last flood with what its wedges read: the eye
/// and the frustum, the eye's location in every cell's mesh and the view's number of every owner set of every cell.
pub struct SectorFlood {
    seed: u64,
    cones: Option<Cones>,
    /// Whether the gates hand their cones over (T1.9c); without, a gate's tets start with the frustum's cone whole (a
    /// measurement and oracle path).
    hand_over: bool,
    views: Vec<CameraView>,
    bound: SubBox,
    rng: Rng,
    hits: Vec<u32>,
    gates: Vec<Gate>,
    regions: Regions,
    facets: Vec<Vec<FacetId>>,
    candidates: Vec<SectorCandidate>,
    silhouettes: Vec<SectorSilhouette>,
    eye: Point,
    frustum: Option<Frustum>,
    eyes: Vec<Location>,
    split: GridSplit,
    /// Whether the candidates are sorted by the cover (`set_cover`; T1.11c), its setup and the scratch of the calling
    /// thread, the candidates before it with their verdicts, and its sizes.
    covered: bool,
    cover: CoverSetup,
    scratch: CoverScratch,
    items: Vec<CoverItem>,
    flooded: Vec<SectorCandidate>,
    verdicts: Vec<Verdict>,
    witnesses: Vec<(FacetId, Witness)>,
    cover_stats: CoverStats,
}

impl SectorFlood {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            cones: Some(Cones::DEFAULT),
            hand_over: true,
            views: Vec::new(),
            bound: SubBox::default(),
            rng: Rng::new(seed ^ 0x5ec7_0000_0000),
            hits: Vec::new(),
            gates: Vec::new(),
            regions: Regions::default(),
            facets: Vec::new(),
            candidates: Vec::new(),
            silhouettes: Vec::new(),
            eye: [0; 3],
            frustum: None,
            eyes: Vec::new(),
            split: GridSplit::default(),
            covered: true,
            cover: CoverSetup::default(),
            scratch: CoverScratch::new(),
            items: Vec::new(),
            flooded: Vec::new(),
            verdicts: Vec::new(),
            witnesses: Vec::new(),
            cover_stats: CoverStats::default(),
        }
    }

    /// Whether the joined candidates are sorted by the cover from now on (docs/mimari/ortme.md "3.", "5."; T1.11c); true
    /// unless set otherwise. Off, the flood is that of T1.9c (a measurement and oracle path).
    pub fn set_cover(&mut self, on: bool) {
        self.covered = on;
    }

    /// The candidates of the last flood before the cover and the cover's verdict on each, in their order; empty if the
    /// flood was not covered.
    pub fn cover_verdicts(&self) -> (&[SectorCandidate], &[Verdict]) {
        if self.covered { (&self.flooded, &self.verdicts) } else { (&[], &[]) }
    }

    /// For each thin candidate of the last cover, what is left of it (`CameraView::cover_witnesses`).
    pub fn cover_witnesses(&self) -> &[(FacetId, Witness)] {
        if self.covered { &self.witnesses } else { &[] }
    }

    /// The sizes of the cover of the last flood (zero if it was not covered).
    pub fn cover_stats(&self) -> CoverStats {
        if self.covered { self.cover_stats } else { CoverStats::default() }
    }

    /// What the cells' floods carry from now on (`CameraView::set_cones`): cones of a representation
    /// (`Cones::DEFAULT` unless set otherwise), or None for the frustum flood (a measurement path; T1.9).
    pub fn set_cones(&mut self, cones: Option<Cones>) {
        self.cones = cones;
    }

    /// Whether the gates hand their cones over from now on (T1.9c; docs/mimari/sahne-hucreleri.md "6.4"); true unless
    /// set otherwise. Without, a gate's tets start with the frustum's cone whole: the flood of T1.9b, a measurement and
    /// oracle path.
    pub fn set_hand_over(&mut self, hand_over: bool) {
        self.hand_over = hand_over;
    }

    /// The wedge of silhouette i of the last flood (docs/mimari/sahne-hucreleri.md "6.5"), traced in `workspace` on the
    /// calling thread. `cells` are the flood's; the ledger's split is the flood's copy. A wedge only reads them and the flood, and its result is a
    /// value: a caller may trace the wedges on threads of its own, each with its own workspace, in any order. Errors as
    /// `WedgeFlood::trace`'s; `yuruyus-tutarsiz` also if a ray handed over to a cell comes alive there in another region.
    pub fn wedge(&self, cells: &[SectorMesh], i: usize, workspace: &mut WedgeFlood) -> Result<SectorWedge, MeshError> {
        self.wedge_with(cells, None, i, workspace)
    }

    /// `wedge`, its candidate sections found through `index`, the candidates' triangles by home (`SectionIndex`, built
    /// for this flood) or, without, among all of them: the same wedge either way (T1.10b).
    pub fn wedge_with(&self, cells: &[SectorMesh], index: Option<&[SectionIndex]>, i: usize, workspace: &mut WedgeFlood) -> Result<SectorWedge, MeshError> {
        let frustum = self.frustum.as_ref().expect("a wedge of a flood");
        let view = CellsView {
            split: &self.split,
            cells,
            eye: &self.eye,
            frustum,
            eyes: &self.eyes,
            regions: &self.regions.local,
            facets: &self.facets,
            candidates: &self.candidates,
            index,
        };
        workspace.trace_cells(&view, &self.silhouettes[i])
    }

    /// The candidates of the last flood, by facet id.
    pub fn candidates(&self) -> &[SectorCandidate] {
        &self.candidates
    }

    /// The silhouettes of the last flood, by front, key and segment.
    pub fn silhouettes(&self) -> &[SectorSilhouette] {
        &self.silhouettes
    }

    /// The owner set of region number r of the last flood, by global ids ascending.
    pub fn region_set(&self, r: u32) -> &[u32] {
        &self.regions.sets[r as usize]
    }

    /// The flood of cell c in the last view: the candidates it found in that cell's mesh, with their regions there.
    pub fn cell(&self, c: u32) -> &CameraView {
        &self.views[c as usize]
    }

    /// The facet ids of cell c's mesh in the last view (`facet_ids`).
    pub fn facet_ids(&self, c: u32) -> &[FacetId] {
        &self.facets[c as usize]
    }

    /// The flood of a split scene from the grid point `eye` (docs/mimari/sahne-hucreleri.md "6.1", "6.2", "6.4"), with
    /// the cones of `set_cones`. `cells` are the cells' meshes in the ledger's order. Cells are flooded by waves: on each axis the wave
    /// counts the slabs between the cell's and the eye's (two on a membrane); the cells holding the eye are wave 0 and
    /// the rest come after the cells before them, those across each membrane that leaves the eye strictly on their
    /// side. In wave 0 a flood starts at the eye: its star where it is a vertex of the cell's mesh, else the closed
    /// tets that hold its position (`CameraView::start_at_location`; a free eye, docs/mimari/gezer-kamera.md "2."). After it a flood starts at its gates: the
    /// tets that touch the membrane, whose grid boxes meet the cell's face on it and the box of a tet the flood before
    /// took that touches the membrane; with cones every tet of a start that the eye is not a vertex of carries the
    /// frustum's cone whole. Every flood is bounded by its cell's sub-box (`SubBox`). The candidates of every
    /// flood are joined by facet id, each with the region it is seen through, the same wherever it is found; the
    /// silhouettes of each are found in its component's home. Open objects (the envelope's shells) are walls as in a
    /// single mesh (T1.24; docs/mimari/zarda-acik-duvar.md). `kamera-gecersiz` for an eye outside the cube;
    /// `yuruyus-tutarsiz` if two cells see a candidate through different regions; the errors of the walks and of the
    /// silhouettes.
    pub fn flood(&mut self, ledger: &Ledger, cells: &[SectorMesh], eye: &Point, frustum: &Frustum) -> Result<SectorFloodStats, MeshError> {
        self.flood_with(ledger, cells, eye, frustum, &mut OneThread)
    }

    /// `flood` with the cover's units of work done by the caller (`SectorWork::covers`; T1.11c): on any of its
    /// threads, the verdicts given back in the order of the candidates. The flood is the same whoever does them.
    pub fn flood_with(&mut self, ledger: &Ledger, cells: &[SectorMesh], eye: &Point, frustum: &Frustum, work: &mut dyn SectorWork) -> Result<SectorFloodStats, MeshError> {
        let Self {
            seed,
            cones,
            hand_over,
            views,
            bound,
            rng,
            hits,
            gates,
            regions,
            facets,
            candidates,
            silhouettes,
            eye: own_eye,
            frustum: own_frustum,
            eyes,
            split,
            covered,
            cover,
            scratch,
            items,
            flooded,
            verdicts,
            witnesses,
            cover_stats,
        } = self;
        candidates.clear();
        silhouettes.clear();
        gates.clear();
        eyes.clear();
        *own_frustum = None;
        let n = ledger.cells();
        assert_eq!(cells.len(), n, "a mesh for every cell");
        if !in_cube(eye) {
            return Err(MeshError::new("kamera-gecersiz", format!("the eye {eye:?} is outside the cube")));
        }
        while views.len() < n {
            views.push(CameraView::new(*seed));
        }
        for view in views.iter_mut() {
            view.set_cones(*cones);
        }
        regions.begin(n);
        facets.resize(n, Vec::new());
        // The eye in every cell's mesh: the floods of the cells that hold it start there, every wedge's beams too.
        *rng = Rng::new(*seed ^ 0x5ec7_0000_0000);
        for cell in cells {
            eyes.push(locate(cell.mesh, Pos::Grid(eye), any_tet(cell.mesh), rng)?);
        }
        let planes = ledger.membranes();
        let span: [(usize, usize); 3] = [0, 1, 2].map(|k| (planes[k].partition_point(|&m| m < eye[k]), planes[k].partition_point(|&m| m <= eye[k])));
        let wave = |c: u32| -> u32 {
            let s = ledger.slabs(c);
            (0..3).map(|k| if s[k] < span[k].0 { span[k].0 - s[k] } else { s[k].saturating_sub(span[k].1) }).sum::<usize>() as u32
        };
        let mut order: Vec<u32> = (0..n as u32).collect();
        order.sort_by_key(|&c| (wave(c), c));
        let e = Pos::Grid(eye);
        let mut stats = SectorFloodStats::default();

        for &c in &order {
            let mesh = cells[c as usize].mesh;
            let view = &mut views[c as usize];
            let (lo, hi) = ledger.sub_box(c);
            view.begin(mesh, frustum, e);
            bound.begin(mesh, (lo, hi));
            let w = wave(c);
            stats.waves = stats.waves.max(w + 1);
            if w == 0 {
                stats.eye_cells += 1;
                view.start_at_location(mesh, frustum, e, eyes[c as usize], bound);
            } else {
                let own: Vec<(usize, i64, Bvh, Handed)> =
                    gates.iter_mut().filter(|g| g.to == c).map(|g| (g.axis, g.at, Bvh::new(std::mem::take(&mut g.boxes)), g.handed)).collect();
                // Whether each gate's membrane gives a tet boxes (at most one gate an axis).
                let mut met: Vec<bool> = vec![false; own.len()];
                for t in mesh.active_tets() {
                    let b = tet_box(mesh, t);
                    // The tet touches the membrane, its box meets the cell's face on it and boxes the floods before left
                    // there. With cones it starts with the cones handed over (T1.9c): a direction that reaches the tet
                    // through the membrane crosses it at a point x of the face and of a tet before it, whose cone holds
                    // the direction; x lies in the rectangles both boxes leave on the face. The gate hands over the hull
                    // of its tets' cones clipped by their rectangles (`Handed`); the tet starts with it clipped by the
                    // directions to its own rectangle, and is not opened if nothing is left. A gate without cones gives
                    // the frustum's cone whole. The cone is made only for a tet that may start: one outside the frustum
                    // or that the bound excludes the flood would not take either.
                    let mut any = false;
                    for ((k, m, tree, _), met) in own.iter().zip(met.iter_mut()) {
                        let (k, m) = (*k, *m);
                        *met = false;
                        if !(b.lo[k]..=b.hi[k]).contains(&m) || (0..3).any(|u| u != k && (b.hi[u] < lo[u] || b.lo[u] > hi[u])) {
                            continue;
                        }
                        let mut flat = b;
                        (flat.lo[k], flat.hi[k]) = (0, 0);
                        hits.clear();
                        tree.query(&flat, hits);
                        *met = !hits.is_empty();
                        any |= *met;
                    }
                    if !any || !view.may_start(mesh, frustum, e, t, bound) {
                        continue;
                    }
                    let (mut cone, mut whole) = (None::<Cone>, false);
                    for ((k, m, _, handed), _) in own.iter().zip(&met).filter(|(_, met)| **met) {
                        match handed {
                            Handed::Whole => whole = true,
                            Handed::Empty => {}
                            Handed::Cone(h) => {
                                if let Some(x) = view.clip_to_quad(h, rectangle(*k, *m, on_face(&b, *k, &lo, &hi))) {
                                    match &mut cone {
                                        None => cone = Some(x),
                                        Some(c) => view.join_cones(c, &x),
                                    }
                                }
                            }
                        }
                    }
                    if (whole || cone.is_some()) && view.start_with(mesh, frustum, e, t, if whole { None } else { cone }, bound) {
                        stats.gates += 1;
                    }
                }
            }
            stats.walls += view.spread(mesh, frustum, e, bound);
            stats.reached += view.taken().len() as u32;
            stats.found += view.candidates().len() as u32;

            // The gates towards the cells after this one.
            let s = ledger.slabs(c);
            for k in 0..3 {
                for up in [false, true] {
                    let (next, at) = if up {
                        if s[k] >= planes[k].len() || s[k] < span[k].1 {
                            continue;
                        }
                        (s[k] + 1, planes[k][s[k]])
                    } else {
                        if s[k] == 0 || s[k] > span[k].0 {
                            continue;
                        }
                        (s[k] - 1, planes[k][s[k] - 1])
                    };
                    let mut slabs = s;
                    slabs[k] = next;
                    // Each tet at the membrane hands over its cone clipped by the directions to the rectangle its box
                    // leaves on the face (T1.9c): the points it hands over directions to. The gate keeps their hull.
                    let mut boxes = Vec::new();
                    let mut handed = Handed::Empty;
                    let taken: Vec<TetId> = view.taken().to_vec();
                    for t in taken {
                        let mut b = tet_box(mesh, t);
                        if (b.lo[k]..=b.hi[k]).contains(&at) {
                            let clipped = match view.cone_of(t).filter(|_| *hand_over) {
                                None => Some(Handed::Whole),
                                Some(cone) => view.clip_to_quad(&cone, rectangle(k, at, on_face(&b, k, &lo, &hi))).map(Handed::Cone),
                            };
                            handed = match (handed, clipped) {
                                (Handed::Whole, _) | (_, Some(Handed::Whole)) => Handed::Whole,
                                (h, None) => h,
                                (Handed::Empty, Some(x)) => x,
                                (Handed::Cone(mut h), Some(Handed::Cone(x))) => {
                                    view.join_cones(&mut h, &x);
                                    Handed::Cone(h)
                                }
                                (_, Some(Handed::Empty)) => unreachable!("a clip is a cone or none"),
                            };
                            (b.lo[k], b.hi[k]) = (0, 0);
                            boxes.push(b);
                        }
                    }
                    gates.push(Gate { to: ledger.cell(slabs), axis: k, at, boxes, handed });
                }
            }
        }

        // The candidates by facet id, each seen through one region.
        let mut joined: BTreeMap<FacetId, u32> = BTreeMap::new();
        for &c in &order {
            let cell = &cells[c as usize];
            facets[c as usize] = facet_ids(cell.mesh, cell.placements, |o| cell.ids[o as usize]);
            let view = &views[c as usize];
            for &f in view.candidates() {
                let id = facets[c as usize][f as usize];
                assert_ne!(id, FacetId::NONE, "cell {c}: candidate {f} is a facet of a placed object");
                let region = regions.number(c as usize, cell, view.region(f).expect("a candidate has a region"));
                match joined.entry(id) {
                    Entry::Vacant(x) => {
                        x.insert(region);
                    }
                    Entry::Occupied(x) if *x.get() != region => {
                        let (a, b) = (&regions.sets[*x.get() as usize], &regions.sets[region as usize]);
                        return Err(MeshError::new("yuruyus-tutarsiz", format!("facet {id:?} is seen through the regions {a:?} and {b:?}")));
                    }
                    Entry::Occupied(_) => {}
                }
            }
        }
        for (&id, &region) in &joined {
            let home = ledger.home(id.object).expect("an object with a facet has a home");
            let local = ledger.local(id.object, home).expect("the home holds the component");
            let facet = cells[home as usize].placements[local as usize].facets[id.index as usize];
            candidates.push(SectorCandidate { id, region, home, facet });
        }
        // Every owner set of every cell numbered, for the cover's regions and the wedges'.
        for (c, cell) in cells.iter().enumerate() {
            for set in 0..cell.mesh.owner_sets.len() as u32 {
                regions.number(c, cell, set);
            }
        }

        // The cover (docs/mimari/ortme.md "5."): the joined candidates sorted at once, each unit of a candidate made of
        // its facet in its home's mesh, the crossings at its edges and vertices found there, the regions compared by
        // the view's numbers. The hidden ones are dropped.
        if *covered {
            flooded.clone_from(candidates);
            items.clear();
            items.extend(candidates.iter().map(|x| CoverItem { source: x.home, facet: x.facet, region: x.region }));
            verdicts.clear();
            witnesses.clear();
            *cover_stats = CoverStats::default();
            let sources: Vec<CoverSource> = cells.iter().enumerate().map(|(c, cell)| CoverSource { mesh: cell.mesh, regions: Some(&regions.local[c]) }).collect();
            if cover.begin(&sources, frustum, e, items) {
                let job = CoverJob { sources: &sources, setup: cover, items };
                let sorted = work.covers(&job, scratch);
                assert_eq!(sorted.len(), items.len(), "a verdict for every candidate");
                for (x, c) in sorted.iter().zip(candidates.iter()) {
                    x.count(cover_stats);
                    verdicts.push(x.verdict);
                    if let Some(w) = x.witness {
                        witnesses.push((c.id, w));
                    }
                }
                (cover_stats.units, cover_stats.triangles) = cover.sizes();
            } else {
                verdicts.resize(items.len(), Verdict::Unknown);
                cover_stats.unknown = items.len() as u32;
            }
            let mut k = 0;
            candidates.retain(|_| {
                k += 1;
                verdicts[k - 1] != Verdict::Hidden
            });
        }

        // The silhouettes in the homes.
        let mut fronts: Vec<u32> = Vec::new();
        for h in 0..n as u32 {
            fronts.clear();
            fronts.extend(candidates.iter().filter(|x| x.home == h).map(|x| x.facet));
            if fronts.is_empty() {
                continue;
            }
            let cell = &cells[h as usize];
            let view = &mut views[h as usize];
            view.find_silhouettes(cell.mesh, frustum, e, &fronts)?;
            let ids = &facets[h as usize];
            for s in view.silhouettes() {
                let key = silhouette_key(cell.mesh, s, |o| cell.ids[o as usize]);
                silhouettes.push(SectorSilhouette { home: h, silhouette: *s, front: ids[s.front as usize], back: s.back.map(|b| ids[b as usize]), key });
            }
        }
        silhouettes.sort_by_key(|x| (x.front, x.key, x.silhouette.segment));
        (*own_eye, *own_frustum) = (*eye, Some(*frustum));
        split.clone_from(ledger.grid_split());
        stats.candidates = candidates.len() as u32;
        stats.silhouettes = silhouettes.len() as u32;
        Ok(stats)
    }
}

/// A parameter along a witness segment e + t d: a fraction with a positive denominator.
type Ratio = (Int, Int);

/// A cell a witness segment meets and its closed part there, [t_in, t_out] as fractions with positive denominators.
type ClosedPart = (u32, (i128, i128), (i128, i128));

fn ratio(n: i128, d: i128) -> Ratio {
    (Int::from_i128(n), Int::from_i128(d))
}

fn cmp_ratio(x: &Ratio, y: &Ratio) -> Ordering {
    x.0.mul(&y.1).cmp(&y.0.mul(&x.1))
}

/// A fraction n / d with d not zero, its denominator made positive.
fn positive(n: Int, d: Int) -> Ratio {
    if d.is_negative() { (n.neg(), d.neg()) } else { (n, d) }
}

/// The parameter t of a point event of a walk from p0 = e + j0 d to p1 = e + j1 d along e + t d
/// (docs/mimari/sahne-hucreleri.md "6.6"); None for an open piece. A vertex by its coordinate on the axis d moves most
/// along. A crossing of a face by the orient3d values A and B of the walk's ends: the walk meets the face's plane at
/// s = A / (A - B) of its way, so t = j0 + s (j1 - j0). A crossing of an edge as one of a face that holds the edge but
/// not the walk.
fn point_param(mesh: &Mesh, event: &WalkEvent, e: &Point, d: &[i64; 3], (p0, p1): (&Point, &Point), (j0, j1): (i64, i64)) -> Option<Ratio> {
    let plane = |f: [VertexId; 3]| -> Option<Ratio> {
        let q = f.map(|v| mesh.pos(v));
        let (a, _) = orient3d_det(q[0], q[1], q[2], Pos::Grid(p0));
        let (b, _) = orient3d_det(q[0], q[1], q[2], Pos::Grid(p1));
        let den = a.sub(&b);
        if den.is_zero() {
            return None;
        }
        let num = Int::from_i64(j0).mul(&den).add(&a.mul(&Int::from_i64(j1 - j0)));
        Some(positive(num, den))
    };
    match *event {
        WalkEvent::Vertex { v, .. } => {
            let k = (0..3).max_by_key(|&k| d[k].unsigned_abs()).expect("an axis");
            Some(match mesh.pos(v) {
                Pos::Grid(p) => positive(Int::from_i64(p[k] - e[k]), Int::from_i64(d[k])),
                Pos::Deep(x) => {
                    let s = x.exponent() as u64;
                    positive(x.numerators()[k].sub(&Int::from_i64(e[k]).shl(s)), Int::from_i64(d[k]).shl(s))
                }
            })
        }
        WalkEvent::Face { tet, face, along: false, .. } => plane(mesh.tet(tet).face(face)),
        WalkEvent::Edge { tet, edge, along: false } => {
            let r = mesh.tet(tet);
            (0..4).filter(|&i| !edge.contains(&r.vertex(i))).find_map(|i| plane(r.face(i)))
        }
        _ => None,
    }
}

/// The tets around an open piece of a walk (`Visibility::open_sight`'s cells): the tet; the two tets of a face it runs
/// along (the inner tet alone at the cube); the ring of an edge it runs along.
fn piece_cells(mesh: &Mesh, event: &WalkEvent, out: &mut Vec<TetId>) {
    out.clear();
    match *event {
        WalkEvent::Tet { tet } => out.push(tet),
        WalkEvent::Face { tet, face, .. } => {
            out.push(tet);
            if let Neighbor::Tet(u) = mesh.tet(tet).neighbor(face) {
                out.push(u);
            }
        }
        WalkEvent::Edge { tet, edge: [x, y], .. } => edge_ring_into(mesh, tet, x, y, out),
        WalkEvent::Vertex { .. } => unreachable!("an open piece"),
    }
}

/// The regions of an open piece of a walk (`Visibility::sight`) by the view's numbers, sorted: the tet's; the two tets'
/// of a face it runs along (the inner tet alone at the cube); the ring's of an edge it runs along.
fn piece_regions(mesh: &Mesh, event: &WalkEvent, numbers: &[u32], ring: &mut Vec<TetId>, out: &mut Vec<u32>) {
    out.clear();
    let owner = |t: TetId| numbers[mesh.tet(t).owner() as usize];
    match *event {
        WalkEvent::Tet { tet } => out.push(owner(tet)),
        WalkEvent::Face { tet, face, .. } => {
            out.push(owner(tet));
            if let Neighbor::Tet(u) = mesh.tet(tet).neighbor(face) {
                out.push(owner(u));
            }
        }
        WalkEvent::Edge { tet, edge: [x, y], .. } => {
            edge_ring_into(mesh, tet, x, y, ring);
            out.extend(ring.iter().map(|&t| owner(t)));
        }
        WalkEvent::Vertex { .. } => unreachable!("an open piece"),
    }
    out.sort_unstable();
    out.dedup();
}

impl SectorFlood {
    /// `first_cut` with open walls (T1.24; docs/mimari/zarda-acik-duvar.md "4."; `Visibility::open_sight`,
    /// kaynak:docs/mimari/acik-yuzeyler.md "2."): in each cell's mesh the tets the sight can stay beside are kept, piece
    /// by piece, by owner set and slice at every point event; across a membrane the regions of the kept tets are
    /// carried (by the view's numbers) and the next cell keeps the tets of its first piece in them. A point event on the
    /// membrane is decided by the cell before it, with its own piece after the event: near the point the cell's mesh
    /// holds every surface. A segment that crosses a membrane along a face or an edge is undecided (a region does not
    /// say the side of an open wall there): its first piece in the next cell is returned, which is no face's crossing.
    fn first_open_cut(&self, cells: &[SectorMesh], d: [i64; 3], lambda: i64, parts: &[ClosedPart], walker: &mut Walker) -> Result<Option<(u32, WalkEvent)>, MeshError> {
        let e = &self.eye;
        let mut events: Vec<WalkEvent> = Vec::new();
        // The tets of the current piece, those kept, those the next piece keeps, and the slices at a point event.
        let (mut ring, mut piece, mut kept, mut held): (Vec<TetId>, Vec<TetId>, Vec<TetId>, Vec<TetId>) = Default::default();
        let mut around: Vec<(TetId, u32)> = Vec::new();
        let mut carried: Option<Vec<u32>> = None;
        for (i, &(c, t_in, t_out)) in parts.iter().enumerate() {
            let mesh = cells[c as usize].mesh;
            let last_part = i + 1 == parts.len();
            // The walk goes strictly past t_out (but at the segment's end): the piece after an event on the membrane.
            let j0 = t_in.0.div_euclid(t_in.1) as i64;
            let j1 = if last_part { -((-t_out.0).div_euclid(t_out.1)) as i64 } else { (t_out.0.div_euclid(t_out.1) as i64 + 1).min(lambda) };
            let at = |j: i64| [0, 1, 2].map(|k| e[k] + j * d[k]);
            let (p0, p1) = (at(j0), at(j1));
            events.clear();
            walker.walk_segment(mesh, Endpoint::Point(p0), Endpoint::Point(p1), |x| {
                events.push(*x);
                Visit::Continue
            })?;
            let (t_in, t_out) = (ratio(t_in.0, t_in.1), ratio(t_out.0, t_out.1));
            let rank = |t: &Ratio| match (cmp_ratio(t, &t_in), cmp_ratio(t, &t_out)) {
                (Ordering::Less, _) => 0u8,
                (Ordering::Equal, _) => 1,
                (_, Ordering::Less) => 2,
                (_, Ordering::Equal) => 3,
                _ => 4,
            };
            let ranks: Vec<Option<u8>> = events.iter().map(|x| point_param(mesh, x, e, &d, (&p0, &p1), (j0, j1)).map(|t| rank(&t))).collect();
            let (first, last) = (rank(&ratio(j0 as i128, 1)), rank(&ratio(j1 as i128, 1)));
            let numbers = &self.regions.local[c as usize];
            let owner = |t: TetId| mesh.tet(t).owner();
            // Whether this cell's pieces have started (the first is kept by the regions carried), the point event before
            // the next piece (its slices in `around`), and whether it was on the membrane at t_out.
            let mut started = false;
            let mut point: Option<WalkEvent> = None;
            let mut on_exit = false;
            for (k, x) in events.iter().enumerate() {
                if let Some(r) = ranks[k] {
                    // The cell before decides an event at t_in; an event before t_in or after t_out is not this cell's.
                    let first_cell = i == 0;
                    if (2..=3).contains(&r) || (r == 1 && first_cell) {
                        if started {
                            // The walk is over: its walker finds the stars of the vertex events.
                            slices_at(mesh, x, &mut ring, walker, &mut around);
                            point = Some(*x);
                        }
                        on_exit = r == 3;
                    }
                    continue;
                }
                let before = ranks[..k].iter().rev().find_map(|&r| r).unwrap_or(first);
                let after = ranks[k + 1..].iter().find_map(|&r| r).unwrap_or(last);
                // The pieces that overlap the closed part, and the piece after an event on the membrane at t_out.
                let exit_piece = before == 3 && on_exit && point.is_some();
                if !exit_piece && (before > 2 || after < 2) {
                    continue;
                }
                piece_cells(mesh, x, &mut piece);
                if !started {
                    started = true;
                    match &carried {
                        None => kept.clone_from(&piece),
                        Some(_) if !matches!(x, WalkEvent::Tet { .. }) => return Ok(Some((c, *x))),
                        Some(regions) => {
                            kept.clear();
                            kept.extend(piece.iter().copied().filter(|&t| regions.binary_search(&numbers[owner(t) as usize]).is_ok()));
                            if kept.is_empty() {
                                return Err(MeshError::new("yuruyus-tutarsiz", format!("the witness segment to {:?} enters cell {c} in none of the regions it left the cell before in", at(lambda))));
                            }
                        }
                    }
                    point = None;
                    if exit_piece {
                        break;
                    }
                    continue;
                }
                let Some(at_point) = point.take() else {
                    return Err(MeshError::new("yuruyus-tutarsiz", format!("the witness segment to {:?}: two pieces without a point event", at(lambda))));
                };
                let slice = |t: TetId| around.iter().find(|p| p.0 == t).map(|p| p.1);
                held.clear();
                held.extend(piece.iter().copied().filter(|&t| kept.iter().any(|&k| owner(k) == owner(t) && slice(k) == slice(t))));
                if held.is_empty() {
                    return Ok(Some((c, at_point)));
                }
                std::mem::swap(&mut kept, &mut held);
                if exit_piece {
                    break;
                }
            }
            let mut regions: Vec<u32> = kept.iter().map(|&t| numbers[owner(t) as usize]).collect();
            regions.sort_unstable();
            regions.dedup();
            carried = Some(regions);
        }
        Ok(None)
    }

    /// The eye of the last flood.
    pub fn eye(&self) -> &Point {
        &self.eye
    }

    /// The first surface crossing on the segment from the eye of the last flood to e + λ d, through the cells
    /// (docs/mimari/sahne-hucreleri.md "6.6"; the witness ray, as `Visibility::sight` in a single mesh, K26). The
    /// segment meets each cell's closed sub-box in a closed part [t_in, t_out] of e + t d; the cells it meets with
    /// positive length are taken in the order of t_in (a segment in a membrane's plane is the lower cell's). In each
    /// cell's mesh the grid segment from e + floor(t_in) d to e + ceil(t_out) d is walked; of its events, the point
    /// events in the closed part and the open pieces that overlap it with positive length are taken. The regions common
    /// to every piece so far are carried by the view's numbers from cell to cell; the segment is cut at the point event
    /// before the first piece that shares none. Returns None if nothing cuts it, else the cell whose mesh the cut was
    /// found in and its point event. `cells` are the flood's; e + λ d lies in the cube, λ >= 1. Errors are the walks';
    /// `yuruyus-tutarsiz` if two pieces with no common region meet without a point event between them. With open
    /// objects in a cell the open rule is walked instead (`first_open_cut`; T1.24).
    pub fn first_cut(&self, cells: &[SectorMesh], d: [i64; 3], lambda: i64, walker: &mut Walker) -> Result<Option<(u32, WalkEvent)>, MeshError> {
        let (e, split) = (&self.eye, &self.split);
        assert!(lambda >= 1 && d != [0; 3], "a segment");
        // The cells the segment meets with positive length, with their closed parts.
        let mut parts: Vec<ClosedPart> = Vec::new();
        for c in 0..cells.len() as u32 {
            let (lo, hi) = split.sub_box(c);
            let s = split.slabs(c);
            let (mut t_in, mut t_out) = ((0i128, 1i128), (lambda as i128, 1i128));
            let mut meets = true;
            for k in 0..3 {
                if d[k] == 0 {
                    meets &= lo[k] <= e[k] && e[k] <= hi[k] && !(s[k] > 0 && e[k] == lo[k]);
                    continue;
                }
                let (a, b) = ((lo[k] - e[k]) as i128, (hi[k] - e[k]) as i128);
                let den = d[k].unsigned_abs() as i128;
                let (a, b) = if d[k] > 0 { (a, b) } else { (-b, -a) };
                if a * t_in.1 > t_in.0 * den {
                    t_in = (a, den);
                }
                if b * t_out.1 < t_out.0 * den {
                    t_out = (b, den);
                }
            }
            if meets && t_in.0 * t_out.1 < t_out.0 * t_in.1 {
                parts.push((c, t_in, t_out));
            }
        }
        parts.sort_by(|x, y| (x.1.0 * y.1.1).cmp(&(y.1.0 * x.1.1)));
        if cells.iter().any(|c| !c.mesh.open_objects.is_empty()) {
            return self.first_open_cut(cells, d, lambda, &parts, walker);
        }

        let (mut events, mut ring, mut cur, mut common): (Vec<WalkEvent>, Vec<TetId>, Vec<u32>, Vec<u32>) = Default::default();
        let mut started = false;
        let mut point: Option<(u32, WalkEvent)> = None;
        for &(c, t_in, t_out) in &parts {
            let mesh = cells[c as usize].mesh;
            let (j0, j1) = (t_in.0.div_euclid(t_in.1) as i64, -((-t_out.0).div_euclid(t_out.1)) as i64);
            let at = |j: i64| [0, 1, 2].map(|k| e[k] + j * d[k]);
            let (p0, p1) = (at(j0), at(j1));
            events.clear();
            walker.walk_segment(mesh, Endpoint::Point(p0), Endpoint::Point(p1), |x| {
                events.push(*x);
                Visit::Continue
            })?;
            // Where each point event lies against the closed part: 0 before it, 1 at t_in, 2 inside, 3 at t_out, 4 after.
            let (t_in, t_out) = (ratio(t_in.0, t_in.1), ratio(t_out.0, t_out.1));
            let rank = |t: &Ratio| match (cmp_ratio(t, &t_in), cmp_ratio(t, &t_out)) {
                (Ordering::Less, _) => 0u8,
                (Ordering::Equal, _) => 1,
                (_, Ordering::Less) => 2,
                (_, Ordering::Equal) => 3,
                _ => 4,
            };
            let ranks: Vec<Option<u8>> = events.iter().map(|x| point_param(mesh, x, e, &d, (&p0, &p1), (j0, j1)).map(|t| rank(&t))).collect();
            let (first, last) = (rank(&ratio(j0 as i128, 1)), rank(&ratio(j1 as i128, 1)));
            let numbers = &self.regions.local[c as usize];
            for (i, x) in events.iter().enumerate() {
                if let Some(r) = ranks[i] {
                    if (1..=3).contains(&r) {
                        point = Some((c, *x));
                    }
                    continue;
                }
                // An open piece overlaps the closed part with positive length iff it begins before t_out and ends
                // after t_in.
                let before = ranks[..i].iter().rev().find_map(|&r| r).unwrap_or(first);
                let after = ranks[i + 1..].iter().find_map(|&r| r).unwrap_or(last);
                if before > 2 || after < 2 {
                    continue;
                }
                piece_regions(mesh, x, numbers, &mut ring, &mut cur);
                if !started {
                    std::mem::swap(&mut common, &mut cur);
                    started = true;
                    continue;
                }
                common.retain(|r| cur.binary_search(r).is_ok());
                if common.is_empty() {
                    return point.map(Some).ok_or_else(|| MeshError::new("yuruyus-tutarsiz", format!("the witness segment to {:?} changes its region without a point event", at(lambda))));
                }
            }
        }
        Ok(None)
    }
}
