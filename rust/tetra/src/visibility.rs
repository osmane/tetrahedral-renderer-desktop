//! Vertex-to-vertex visibility (T4.1a, T4.3a) and the vertices one vertex sees (T4.1b): the sight rule of K26 on the
//! segment walk. docs/mimari/gorunurluk.md "1. Sorgu", "2. Görüş kuralı", "3. Bir köşeden görünen köşeler". Visible
//! surfaces from a camera (T4.2): the frustum flood in `camera`, silhouette wedges in `wedge`, visible parts in `parts`.
//!
//! Objects are hollow shells (K26): a surface is an opaque two-sided wall, inside and outside are empty space. The walk
//! cuts the closed segment ab into open pieces (inside a tet, along a face, along an edge) and point events between
//! them. The regions of an open piece are the owner sets of the tets around it: the tet's set, the sets of the face's
//! two tets, or the distinct sets of the edge ring's tets. The sight is clear iff all open pieces share a region; it is
//! cut at the point event before the first piece that shares none with all the pieces before. Every decision comes from
//! the walk's exact events and the owner sets (K7); the query reads the mesh and keeps nothing (K21).
//!
//! Open walls (K65, T6.21b; docs/mimari/acik-yuzeyler.md "2."): an open object's surface is a wall too, but it parts
//! no regions, so its marks part the cells around a point event into slices instead. In a mesh with open objects the
//! sight carries the cells of its current piece that it can stay beside; at a point event it keeps the cells of the
//! next piece that share an owner set and a slice with a kept one, and it is cut where none is left. Without an open
//! wall through the point every slice is the whole, and the kept owner sets are the common regions above; a mesh
//! without open objects takes the owner set path alone.

use crate::error::MeshError;
use crate::grid::{Point, S};
use crate::mesh::{Marks, Mesh, Neighbor, TetId, VertexId};
use crate::predicates::deep::orient3d;
use crate::walk::{Endpoint, Visit, WalkEvent, Walker, edge_ring_into};
use std::collections::BTreeSet;

mod camera;
mod cone;
mod cover;
mod parts;
mod through;
mod wedge;
pub use camera::{CORNER_MAX, Camera, CameraView, Eye, FloodStats, FrontEdges, Frustum, Silhouette, SilhouetteJob, faces_eye};
pub use cone::{ConeStats, Cones, Keep};
pub use cover::{CoverJob, CoverScratch, CoverStats, ExactConeStats, Ray, Sorted, Verdict, Witness, exact_cone_flood};
pub use parts::{
    Alone, Arranged, ArrangementJob, Cell, Corner, CornerKey, Lend, LinkJob, OneThread, PartView, PlaneKey, RingJob, SectorArrangementJob, SectorPart, SectorView, SectorViewStats,
    SectorWedgeJob, SectorWork, Source, TraceSegment, ViewPhase, ViewStats, ViewWork, VisiblePart,
    WedgeJob, owner_sides, seen_owner,
};
pub use through::{FacetId, SectorCandidate, SectorFlood, SectorFloodStats, SectorMesh, SectorSilhouette, facet_ids, silhouette_key};
pub use wedge::{Beyond, Label, Run, SectionIndex, SectorWedge, SectorWedgeStats, Wedge, WedgeDir, WedgeFlood, WedgeStats};

/// The parts of a camera view of a single mesh a probe is told of (`set_view_probe`; the measurement of T1.25 of this
/// repository: docs/mimari/gorus-evreleri.md). The core reads no clock: the probe's caller does. A part lasts until the
/// next one is told on the same thread. A wedge and an arrangement tell their parts on the thread that does them; on
/// the calling thread alone (`OneThread`) every part of the view is told in order. A view through the membranes tells
/// the parts of its arrangements and joins alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewPart {
    /// The flood's start and its spread through the mesh (`CameraView::flood_with`).
    Spread,
    /// The cover's setup, on the calling thread (docs/mimari/ortme.md "3.").
    CoverSetup,
    /// The cover's units (`ViewWork::covers`) and their verdicts; each candidate's tells `Cover` as it begins.
    CoverUnits,
    Cover,
    /// The silhouettes of the candidates.
    Silhouettes,
    /// The wedges' section index (docs/mimari/kesit-dizini.md "3.").
    Index,
    /// The wedges (`ViewWork::wedges`); each wedge tells `Wedge` as it begins.
    Wedges,
    Wedge,
    /// The traces and runs gathered from the wedges, sorted.
    Traces,
    /// The arrangements (`ViewWork::arrangements`); each tells its parts from `Arrangement` to `Arranged`.
    Arrangements,
    /// An arrangement begins: its facet, the triangles of the facet and the traces and runs that cut it.
    Arrangement { facet: u32, triangles: u32, groups: u32 },
    /// Its boundary, keys and lines.
    Setup,
    /// A triangle clipped by the frustum.
    Frustum,
    /// The groups that touch a triangle (T1.5b).
    Touch,
    /// A crowded triangle split into regions and the groups that touch each (T1.23).
    Regions,
    /// The touching groups' lines cut a triangle's or a region's pieces.
    Cut,
    /// The conforming of the inner edges and the split lines.
    Conform,
    /// The labels' sources and the trace walls.
    Sources,
    /// The directed piece edges, the joins within the facet, its cells and its trace segments.
    Cells,
    /// An arrangement ends: its pieces, points, lines and split lines.
    Arranged { pieces: u32, points: u32, lines: u32, splits: u32 },
    /// The arrangements' results gathered in order (cells, joins).
    Gather,
    /// The joins across the shared edges of a facet (`link`), facet by facet.
    Link { facet: u32 },
    /// The components and the labels of those with a source.
    Labels,
    /// The witness rays of the components without a label or with conflicting ones.
    Witnesses,
    /// The rings of a facet's visible part, facet by facet.
    Ring { facet: u32 },
    /// The view ends.
    Done,
}

thread_local! {
    /// What the camera views of this thread tell their parts to (`set_view_probe`).
    static VIEW_PROBE: std::cell::Cell<Option<fn(ViewPart)>> = const { std::cell::Cell::new(None) };
}

/// Tells the parts of the camera views of this thread to `probe` from now on, or to none (a measurement's hook, T1.25 of
/// this repository). It changes nothing of a view.
pub fn set_view_probe(probe: Option<fn(ViewPart)>) {
    VIEW_PROBE.with(|p| p.set(probe));
}

/// Tells a part to this thread's probe, if it has one.
#[inline]
fn tell(part: ViewPart) {
    if let Some(probe) = VIEW_PROBE.with(std::cell::Cell::get) {
        probe(part);
    }
}

/// What cuts a sight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocker {
    /// The segment crosses the surface of `object` at the point event `at` (a face, an edge or a vertex): the open
    /// piece after it shares no region with all the pieces before.
    Surface { object: u32, at: WalkEvent },
}

/// The answer of a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sight {
    /// None if b is visible from a.
    pub blocker: Option<Blocker>,
    /// Walk events given until the answer (all of them for a visible pair).
    pub events: u32,
}

impl Sight {
    pub fn visible(&self) -> bool {
        self.blocker.is_none()
    }
}

/// Sizes of a `visible_from` query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FromStats {
    /// Tets the receding flood reached.
    pub reached: u32,
    /// Their vertices besides the observer: each is decided by a walk.
    pub candidates: u32,
    pub visible: u32,
}

/// Reusable workspace of visibility queries: the segment walker, a ring buffer, the regions common to the pieces so
/// far and those of the current piece (owner set indices, sorted); for `visible_from` the stamped reached tets and
/// seen vertices, the flood queue and the candidates. For open walls: a walker for vertex stars, the cells kept and
/// those of the current piece, and the slices at the last point event.
pub struct Visibility {
    walker: Walker,
    ring: Vec<TetId>,
    common: Vec<u32>,
    cur: Vec<u32>,
    reached: Marks,
    seen: Marks,
    queue: Vec<TetId>,
    candidates: Vec<VertexId>,
    stars: Walker,
    kept: Vec<TetId>,
    cells: Vec<TetId>,
    held: Vec<TetId>,
    around: Vec<(TetId, u32)>,
}

impl Visibility {
    pub fn new(seed: u64) -> Self {
        Self {
            walker: Walker::new(seed),
            ring: Vec::new(),
            common: Vec::new(),
            cur: Vec::new(),
            reached: Marks::default(),
            seen: Marks::default(),
            queue: Vec::new(),
            candidates: Vec::new(),
            stars: Walker::new(seed),
            kept: Vec::new(),
            cells: Vec::new(),
            held: Vec::new(),
            around: Vec::new(),
        }
    }

    /// The vertices visible from o, in the order the flood met them, into `out` (cleared first). Candidates come from
    /// the receding flood (docs/mimari/gorunurluk.md "3. Bir köşeden görünen köşeler"): from every tet of o's star, a
    /// tet is left through a face that is unmarked and whose plane does not have o strictly on the far side. The open
    /// pieces of a visible segment share a region (otherwise it would cross a surface) and an unmarked face never
    /// changes the owner set, so the flood needs no region test. The vertices of the tets reached are the candidates;
    /// each is decided by `visible`.
    pub fn visible_from(&mut self, mesh: &Mesh, o: VertexId, out: &mut Vec<VertexId>) -> Result<FromStats, MeshError> {
        out.clear();
        if o as usize >= mesh.vertices.len() {
            return Err(MeshError::new("kose-yok", format!("vertex {o} is not in the mesh")));
        }
        let po = mesh.pos(o);
        self.reached.begin(mesh.tets.len());
        self.seen.begin(mesh.vertices.len());
        self.queue.clear();
        self.queue.extend_from_slice(self.walker.vertex_star(mesh, o));
        for &t in &self.queue {
            self.reached.set(t);
        }
        self.seen.set(o);
        self.candidates.clear();
        let mut next = 0;
        while next < self.queue.len() {
            let t = self.queue[next];
            next += 1;
            let r = mesh.tet(t);
            for v in r.vertices() {
                if !self.seen.get(v) {
                    self.seen.set(v);
                    self.candidates.push(v);
                }
            }
            for i in 0..4 {
                let Neighbor::Tet(u) = r.neighbor(i) else { continue };
                if opaque(r.mark(i)).is_some() || self.reached.get(u) {
                    continue;
                }
                let f = r.face(i).map(|v| mesh.pos(v));
                if orient3d(f[0], f[1], f[2], po) <= 0 {
                    self.reached.set(u);
                    self.queue.push(u);
                }
            }
        }
        let candidates = std::mem::take(&mut self.candidates);
        for &v in &candidates {
            if self.visible(mesh, o, v)?.visible() {
                out.push(v);
            }
        }
        let stats = FromStats { reached: self.queue.len() as u32, candidates: candidates.len() as u32, visible: out.len() as u32 };
        self.candidates = candidates;
        Ok(stats)
    }

    /// Is vertex b visible from vertex a (K26)? The walk stops at the first blocker. Errors are the walk's (`kose-yok`
    /// for an unknown vertex, `yuruyus-tutarsiz` on a broken mesh). The answer does not depend on the direction.
    pub fn visible(&mut self, mesh: &Mesh, a: VertexId, b: VertexId) -> Result<Sight, MeshError> {
        self.sight(mesh, a, Endpoint::Vertex(b))
    }

    /// The sight from the end a towards the end b (each a vertex or a grid point of the cube) by the rule of K26: the
    /// first surface crossing, if any. The witness rays of camera visibility use a point end
    /// (docs/mimari/gorunen-yuzeyler.md "5. Parçanın görünen kısmı"), and a point start from a free eye
    /// (docs/mimari/gezer-kamera.md "2."): the walk's first piece is the region the sight leaves from.
    pub fn sight(&mut self, mesh: &Mesh, a: impl Into<Endpoint>, b: Endpoint) -> Result<Sight, MeshError> {
        let a = a.into();
        if !mesh.open_objects.is_empty() {
            return self.open_sight(mesh, a, b);
        }
        let Self { walker, ring, common, cur, .. } = self;
        let owner = |t: TetId| mesh.tet(t).owner();
        let mut started = false;
        let mut point: Option<WalkEvent> = None;
        let mut blocker = None;
        let result = walker.walk_segment(mesh, a, b, |e| {
            cur.clear();
            match *e {
                WalkEvent::Tet { tet } => cur.push(owner(tet)),
                WalkEvent::Face { tet, face, along: true, .. } => {
                    cur.push(owner(tet));
                    // Along a cube face the inner tet alone bounds the piece.
                    if let Neighbor::Tet(u) = mesh.tet(tet).neighbor(face) {
                        cur.push(owner(u));
                    }
                }
                WalkEvent::Edge { tet, edge: [x, y], along: true } => {
                    edge_ring_into(mesh, tet, x, y, ring);
                    cur.extend(ring.iter().map(|&t| owner(t)));
                }
                _ => {
                    point = Some(*e);
                    return Visit::Continue;
                }
            }
            cur.sort_unstable();
            cur.dedup();
            if !started {
                std::mem::swap(common, cur);
                started = true;
                return Visit::Continue;
            }
            let before = common[0];
            retain_common(common, cur);
            if common.is_empty() {
                let object = crossed(mesh, before, cur[0]);
                blocker = Some(Blocker::Surface { object, at: point.expect("two open pieces are separated by a point event") });
                return Visit::Stop;
            }
            Visit::Continue
        })?;
        Ok(Sight { blocker, events: result.events })
    }

    /// `sight` with open walls (docs/mimari/acik-yuzeyler.md "2."): the cells of the current piece the sight can stay
    /// beside are kept; at a point event, the next piece keeps its cells that share an owner set and a slice with a
    /// kept one. Cut where none is left: at a surface whose owner sets no cell shares (the smallest object of the
    /// difference, as `sight`), or else at the smallest open object whose wall parts the slices there.
    fn open_sight(&mut self, mesh: &Mesh, a: Endpoint, b: Endpoint) -> Result<Sight, MeshError> {
        let Self { walker, ring, stars, kept, cells, held, around, .. } = self;
        let owner = |t: TetId| mesh.tet(t).owner();
        let mut started = false;
        let mut point: Option<WalkEvent> = None;
        let mut parting: Option<u32> = None;
        let mut blocker = None;
        let result = walker.walk_segment(mesh, a, b, |e| {
            cells.clear();
            match *e {
                WalkEvent::Tet { tet } => cells.push(tet),
                WalkEvent::Face { tet, face, along: true, .. } => {
                    cells.push(tet);
                    if let Neighbor::Tet(u) = mesh.tet(tet).neighbor(face) {
                        cells.push(u);
                    }
                }
                WalkEvent::Edge { tet, edge: [x, y], along: true } => {
                    edge_ring_into(mesh, tet, x, y, ring);
                    cells.extend_from_slice(ring);
                }
                _ => {
                    point = Some(*e);
                    if started {
                        parting = slices_at(mesh, e, ring, stars, around);
                    }
                    return Visit::Continue;
                }
            }
            if !started {
                std::mem::swap(kept, cells);
                started = true;
                return Visit::Continue;
            }
            let slice = |t: TetId| {
                let s = around.iter().find(|p| p.0 == t).map(|p| p.1);
                debug_assert!(s.is_some(), "a cell of a piece lies around the point event beside it");
                s
            };
            held.clear();
            held.extend(cells.iter().copied().filter(|&c| kept.iter().any(|&k| owner(k) == owner(c) && slice(k) == slice(c))));
            if held.is_empty() {
                let at = point.expect("two open pieces are separated by a point event");
                let shared = kept.iter().any(|&k| cells.iter().any(|&c| owner(k) == owner(c)));
                let object = match parting {
                    Some(o) if shared => o,
                    _ => {
                        let first = |ts: &[TetId]| ts.iter().map(|&t| owner(t)).min().expect("a piece has cells");
                        crossed(mesh, first(kept), first(cells))
                    }
                };
                blocker = Some(Blocker::Surface { object, at });
                return Visit::Stop;
            }
            std::mem::swap(kept, held);
            Visit::Continue
        })?;
        Ok(Sight { blocker, events: result.events })
    }
}

/// The facet of a marked face as visibility reads it: every marked face is a wall, an open object's too (K65;
/// docs/mimari/acik-yuzeyler.md "2."). None for a face without a mark.
pub(crate) fn opaque(mark: i32) -> Option<u32> {
    u32::try_from(mark).ok()
}

/// The smallest open object owning the facet of a face's mark; None for a face without one.
pub(crate) fn open_wall(mesh: &Mesh, mark: i32) -> Option<u32> {
    let facet = mesh.facets.get(u32::try_from(mark).ok()? as usize)?;
    facet.owners.iter().map(|&(o, _)| o).find(|o| mesh.open_objects.contains(o))
}

/// The mark of the face tets t and u share; None if they share none.
fn shared_mark(mesh: &Mesh, t: TetId, u: TetId) -> Option<i32> {
    let r = mesh.tet(t);
    (0..4).find(|&i| matches!(r.neighbor(i), Neighbor::Tet(w) if w == u)).map(|i| r.mark(i))
}

/// The slices of the open rule at a point event (docs/mimari/acik-yuzeyler.md "2."): the tets around its point (the
/// face's two, the edge's ring, the vertex's star), each with its slice number, into `out`. Two of them are in one
/// slice iff faces through the point that are not open walls join them. Returns the smallest open object with a wall
/// through the point.
pub(crate) fn slices_at(mesh: &Mesh, e: &WalkEvent, ring: &mut Vec<TetId>, stars: &mut Walker, out: &mut Vec<(TetId, u32)>) -> Option<u32> {
    out.clear();
    let mut parting: BTreeSet<u32> = BTreeSet::new();
    let mut wall = |mark: Option<i32>| match mark.and_then(|m| open_wall(mesh, m)) {
        Some(o) => {
            parting.insert(o);
            true
        }
        None => false,
    };
    match *e {
        WalkEvent::Face { tet, face, mark, .. } => {
            out.push((tet, 0));
            if let Neighbor::Tet(u) = mesh.tet(tet).neighbor(face) {
                out.push((u, wall(Some(mark)) as u32));
            }
        }
        WalkEvent::Edge { tet, edge: [x, y], .. } => {
            edge_ring_into(mesh, tet, x, y, ring);
            let mut s = 0;
            out.push((ring[0], 0));
            for k in 1..ring.len() {
                s += wall(shared_mark(mesh, ring[k - 1], ring[k])) as u32;
                out.push((ring[k], s));
            }
            // A closed ring: the last arc is the first one unless an open wall lies between them.
            let n = ring.len();
            if n > 2
                && let Some(m) = shared_mark(mesh, ring[n - 1], ring[0])
                && !wall(Some(m))
                && s > 0
            {
                out.iter_mut().filter(|p| p.1 == s).for_each(|p| p.1 = 0);
            }
        }
        WalkEvent::Vertex { v, .. } => {
            let star = stars.vertex_star(mesh, v);
            out.extend(star.iter().map(|&t| (t, u32::MAX)));
            let mut next = 0;
            let mut stack = Vec::new();
            for i in 0..out.len() {
                if out[i].1 != u32::MAX {
                    continue;
                }
                out[i].1 = next;
                stack.push(out[i].0);
                while let Some(t) = stack.pop() {
                    let r = mesh.tet(t);
                    for f in (0..4).filter(|&f| r.vertex(f) != v) {
                        let Neighbor::Tet(u) = r.neighbor(f) else { continue };
                        if wall(Some(r.mark(f))) {
                            continue;
                        }
                        if let Some(p) = out.iter_mut().find(|p| p.0 == u && p.1 == u32::MAX) {
                            p.1 = next;
                            stack.push(u);
                        }
                    }
                }
                next += 1;
            }
        }
        _ => unreachable!("a point event"),
    }
    parting.first().copied()
}

/// The owner set of tet t.
fn owners(mesh: &Mesh, t: TetId) -> &[u32] {
    &mesh.owner_sets[mesh.tet(t).owner() as usize]
}

/// Keeps in the sorted set `set` the elements that are also in the sorted set `other`.
fn retain_common(set: &mut Vec<u32>, other: &[u32]) {
    set.retain(|o| other.binary_search(o).is_ok());
}

/// The object whose surface separates two regions, given by different owner set indices: the smallest object of the
/// symmetric difference of their sets. In the first scope (K5) the difference is that one object.
fn crossed(mesh: &Mesh, from: u32, to: u32) -> u32 {
    let (x, y) = (&mesh.owner_sets[from as usize], &mesh.owner_sets[to as usize]);
    let only = |p: &[u32], q: &[u32]| p.iter().copied().find(|o| q.binary_search(o).is_err());
    match (only(x, y), only(y, x)) {
        (Some(o), Some(p)) => o.min(p),
        (Some(o), None) | (None, Some(o)) => o,
        (None, None) => unreachable!("different owner set indices name different sets"),
    }
}

/// How far a free eye that walks into a surface stays from the surface's plane, in grid units (docs/mimari/gezer-kamera.md
/// "5."; K57): 2·10^-4 of the cube, twice the near plane of the window's camera at an eye, so that the wall it stops
/// before is drawn.
pub const EYE_GAP: i64 = S / 5000;

/// Where a free eye's step ends (`Visibility::step_eye`): the grid point; where it stopped before a surface it met
/// and slid on from (the end itself if the way was clear or it did not slide); whether the step met a surface. The
/// sight reaches `stop` from where the eye was, and `at` from `stop`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EyeStep {
    pub at: Point,
    pub stop: Point,
    pub stopped: bool,
}

/// How far a sight from a goes towards b (`Visibility::reach`): the grid point, whether a surface cut the way, and the
/// unit normal of the face it was cut at (none at an edge or a vertex).
struct Reach {
    at: Point,
    cut: bool,
    normal: Option<[f64; 3]>,
}

fn dot3(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The unit normal of the face a sight was cut at; none at an edge or a vertex, or for a face without area in f64.
fn wall_normal(mesh: &Mesh, at: &WalkEvent) -> Option<[f64; 3]> {
    let WalkEvent::Face { tet, face, .. } = *at else { return None };
    let [p, q, r] = mesh.tet(tet).face(face).map(|v| mesh.pos(v).to_f64());
    let (u, w) = ([0, 1, 2].map(|k| q[k] - p[k]), [0, 1, 2].map(|k| r[k] - p[k]));
    let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
    let length = dot3(&n, &n).sqrt();
    (length > 0.0 && length.is_finite()).then(|| n.map(|c| c / length))
}

impl Visibility {
    /// The step of a free eye from grid point a towards grid point b (docs/mimari/gezer-kamera.md "5."; K57): b if the
    /// sight from a to b crosses no surface (K26). Else the eye stops before the first surface: at the farthest grid
    /// point near the segment the sight from a reaches, drawn back towards a until it is `EYE_GAP` off the plane of
    /// the face it met (`EYE_GAP` along the step at an edge or a vertex), or at a if that is not reached; then it
    /// slides once along that plane by the rest of the step, and stops again before a surface. Every place the eye
    /// comes to is one the sight from where it was reaches (an exact walk); the search, the drawing back and the
    /// projection only choose the candidates (f64, basic operations).
    pub fn step_eye(&mut self, mesh: &Mesh, a: Point, b: Point) -> Result<EyeStep, MeshError> {
        let first = self.reach(mesh, a, b)?;
        let stop = first.at;
        if !first.cut {
            return Ok(EyeStep { at: stop, stop, stopped: false });
        }
        if let Some(n) = first.normal {
            let rest = [0, 1, 2].map(|k| (b[k] - stop[k]) as f64);
            let across = dot3(&rest, &n);
            let to = [0, 1, 2].map(|k| (stop[k] + (rest[k] - across * n[k]).round() as i64).clamp(0, S));
            if to != stop {
                return Ok(EyeStep { at: self.reach(mesh, stop, to)?.at, stop, stopped: true });
            }
        }
        Ok(EyeStep { at: stop, stop, stopped: true })
    }

    /// How far a free eye at grid point a gets towards grid point b (`step_eye`): the last point the sight from a
    /// reaches is found by halving the step's parameter (each half an exact walk), then drawn back off the wall.
    fn reach(&mut self, mesh: &Mesh, a: Point, b: Point) -> Result<Reach, MeshError> {
        if a == b {
            return Ok(Reach { at: a, cut: false, normal: None });
        }
        let Some(Blocker::Surface { at: wall, .. }) = self.sight(mesh, Endpoint::Point(a), Endpoint::Point(b))?.blocker else {
            return Ok(Reach { at: b, cut: false, normal: None });
        };
        let normal = wall_normal(mesh, &wall);
        let d = [0, 1, 2].map(|k| (b[k] - a[k]) as f64);
        let point = |t: f64| [0, 1, 2].map(|k| a[k] + (t * d[k]).round() as i64);
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        while point(lo) != point(hi) {
            let mid = 0.5 * (lo + hi);
            let q = point(mid);
            if q == point(lo) || q == point(hi) {
                break;
            }
            if self.sight(mesh, Endpoint::Point(a), Endpoint::Point(q))?.blocker.is_none() {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let across = normal.map_or(dot3(&d, &d).sqrt(), |n| dot3(&d, &n).abs());
        let t = lo - EYE_GAP as f64 / across.max(1.0);
        let q = point(t.max(0.0));
        let reached = t > 0.0 && q != a && self.sight(mesh, Endpoint::Point(a), Endpoint::Point(q))?.blocker.is_none();
        Ok(Reach { at: if reached { q } else { a }, cut: true, normal })
    }
}

/// `Visibility::visible` with a fresh workspace.
pub fn visible(mesh: &Mesh, a: VertexId, b: VertexId) -> Result<Sight, MeshError> {
    Visibility::new(mesh.seed).visible(mesh, a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::S;
    use crate::ops::Inserter;

    #[test]
    fn without_objects_every_pair_is_visible() {
        let mut mesh = Mesh::new_cube(4);
        let mut ins = Inserter::new(4);
        let mut rng = crate::rng::Rng::new(4);
        for _ in 0..200 {
            let p = [0; 3].map(|_| crate::grid::Q * rng.range(1, S / crate::grid::Q - 1));
            ins.insert_point(&mut mesh, p, None, 0, -1, -1).unwrap();
        }
        let mut vis = Visibility::new(4);
        let n = mesh.vertices.len() as VertexId;
        for a in (0..n).step_by(7) {
            for b in (0..n).step_by(5) {
                let sight = vis.visible(&mesh, a, b).unwrap();
                assert!(sight.visible() && sight.events >= 1, "{a} -> {b}: {sight:?}");
            }
        }
        assert_eq!(vis.visible(&mesh, 0, n).unwrap_err().rule, "kose-yok");
    }

    #[test]
    fn region_helpers() {
        let mut set = vec![1, 3, 5, 9];
        retain_common(&mut set, &[0, 3, 9, 12]);
        assert_eq!(set, vec![3, 9]);
        retain_common(&mut set, &[]);
        assert!(set.is_empty());
        // Owner sets 0: {}, 1: {4}, 2: {2, 4}.
        let mut mesh = Mesh::new_cube(4);
        mesh.owner_sets.extend([vec![4], vec![2, 4]]);
        assert_eq!(mesh.owner_sets.len(), 3);
        assert_eq!([crossed(&mesh, 0, 1), crossed(&mesh, 1, 0), crossed(&mesh, 1, 2), crossed(&mesh, 2, 0)], [4, 4, 2, 2]);
    }
}
