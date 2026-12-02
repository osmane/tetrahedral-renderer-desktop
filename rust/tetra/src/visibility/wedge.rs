//! Silhouette wedges (T4.2b, T4.3b): 2D visibility in the wedge plane of a silhouette edge, by a flood over the
//! plane's section of the mesh. docs/mimari/gorunen-yuzeyler.md "4. Silüet kaması", "6. Kesinlik"; K24, K26.
//!
//! The wedge plane Π passes through the eye e and the silhouette s = (s1, s2); its normal is n = (s1 - e) x (s2 - e).
//! A direction in Π from e is written n x m (`WedgeDir`), m being the normal of a second plane through e: for the
//! point where an edge (a, b) with a above Π and b below crosses it, m = (b - e) x (a - e); for a vertex v in Π,
//! m = (v - e) x w with w the coordinate axis of n's largest component, signed like it. Two directions are ordered by
//! the direction predicate: plane_det(n, m1, m2) > 0 if the second is counterclockwise of the first around n within
//! 180°. Every direction towards s lies in the open half-plane m . (s2 - s1) < 0 (the side of s), where this order is
//! total; a span that reaches outside it is cut at its boundary.
//!
//! The section of the mesh by Π has cells: tets with vertices strictly on both sides, and faces lying in Π. A beam is
//! an open interval of directions in a cell. It leaves the cell through the sides that have the eye strictly on the
//! cell's side, clipped to each side's span. Through an unmarked face it enters the next tet; at a marked face it
//! stops. Through an edge lying in Π it enters the cell on the other side of the edge, or stops if no flank keeps its
//! region there (K26: crossing a surface; below); crossing the silhouette itself turns the beam from "towards s" to
//! "beyond s". No depth is compared and no order of tets is used.
//!
//! The eye, the ends of s and the vertices of the mesh may lie below the grid: a direction with a deep point among its
//! makers is wide (`predicates::deep::Dir`), and the order of two directions is then the same determinant in integers
//! of any size. Among grid points every vector and every predicate is the grid's, as before.
//!
//! Regions (K26): a beam stands for the rays in Π and those just above and just below it (its flanks), each flank in
//! one region, an owner set index. A cell's regions are its tet's set on both sides, or for a face in Π the sets of
//! its two tets, one per side (two for a marked face). A flank that enters a cell whose region on its side differs has
//! crossed a surface and is cut; the beam ends when both are (docs/mimari/kesin-temas.md "8."). Along a surface eye's
//! own facet the flanks are in two regions. A run towards s that sees s carries its arrival region (the region common
//! to its live flanks, none if they differ) and the region of its flank on the front's side, which reaches the front's
//! cells beside s. Past s only the flank on the other side matters: the front hides the rest.
//!
//! Open walls (K65, T6.21b; docs/mimari/acik-yuzeyler.md "3."): an open object's marks stop beams too, and
//! since they part no regions a flank that turns about an edge lying in Π past an open wall on its side is cut there.
//! An open front is seen beside s only if turning from the rays' side of Π towards the front the first wall is the
//! front; such a wedge is not pruned before s.
//!
//! Through the membranes (T1.6b2; docs/mimari/sahne-hucreleri.md "6.5"): in a split scene a mesh decides only within
//! its cell's closed sub-box, whose section by Π is a convex polygon bounded by membrane lines. The cells are walked in
//! waves. A cell that holds the eye floods its own sector of the directions from the eye, alive. A beam is split where
//! the points it crosses a side at pass a membrane line (`deep::membrane_cut`): the part strictly past an exit
//! membrane left the sub-box inside the last section cell and is handed over, with its flanks and its state at s, to
//! the cell across the membrane it crossed first. The cell that takes it walks it from the eye as a ghost, which reads
//! no mark and no region, until it is strictly past the cell's entry membranes; there it comes alive in the section
//! cell it is in, whose regions must be the flanks' (the membrane's two sides lie in the same regions in both meshes).
//! The pieces of every cell tile the directions; labels name facets by facet id and regions by the view's numbers.

use std::cmp::Ordering;

use super::camera::{Camera, CameraView, Eye, Frustum, Silhouette};
use super::through::{FacetId, SectorCandidate, SectorMesh, SectorSilhouette, corner_box};
use super::{opaque, open_wall};
use crate::error::MeshError;
use crate::grid::Point;
use crate::intersect::{Aabb, Bvh};
use crate::mesh::{Marks, Mesh, Neighbor, TetId, VertexId, face_key};
use crate::predicates::PlaneFrame;
use crate::predicates::deep::{BoxForm, Dir, Pos, cmp_coordinate, dot_sign, membrane_cut, orient2d_in_plane, orient3d, plane_det};
use crate::sectors::GridSplit;
use crate::walk::{LocKind, Location, Walker, edge_ring_into};

/// A direction in a wedge plane: n x m from the eye (the components of a grid m are below 2^82).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WedgeDir {
    pub m: Dir,
}

/// What the rays just on the visible side of Π (away from the front) meet beyond the silhouette. A facet is named by
/// its record in a single mesh, by its id through the membranes (`FacetId`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beyond<F = u32> {
    /// They cross a marked face of this facet first: a trace on the facet. Where they cross a surface at an edge lying
    /// in Π, it is the facet they meet first turning about the edge towards their side (docs/mimari/kesin-temas.md
    /// "8.").
    Facet(F),
    /// They reach the cube.
    Open,
    /// They enter an opaque region right at the silhouette (concave there), or were cut before it: no trace.
    Closed,
}

/// What a ray towards the silhouette finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label<F = u32> {
    /// The silhouette is not visible: the ray is cut before it.
    Hidden,
    /// The silhouette is visible; what lies beyond it.
    Visible(Beyond<F>),
}

impl<F> Label<F> {
    /// The label with its facet renamed.
    pub fn map<G>(self, f: impl FnOnce(F) -> G) -> Label<G> {
        match self {
            Label::Hidden => Label::Hidden,
            Label::Visible(Beyond::Facet(x)) => Label::Visible(Beyond::Facet(f(x))),
            Label::Visible(Beyond::Open) => Label::Visible(Beyond::Open),
            Label::Visible(Beyond::Closed) => Label::Visible(Beyond::Closed),
        }
    }
}

/// An open interval of directions with one label, from `from` to `to` counterclockwise around n.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run<F = u32> {
    pub from: WedgeDir,
    pub to: WedgeDir,
    pub label: Label<F>,
    /// For a visible run, the region its rays reach s in (an owner set index; K26): the region common to its live
    /// flanks; None if they differ (along the eye's own facet), and for a hidden run.
    pub arrival: Option<u32>,
    /// For a visible run, the region in which the rays just on the front's side of Π (those that reach the front's
    /// cells beside s) reach s; None if they were cut before s, and for a hidden run (docs/mimari/kesin-temas.md "8.").
    pub front: Option<u32>,
}

/// Sizes of one wedge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WedgeStats {
    /// Beams the flood moved through a cell.
    pub beams: u32,
    /// Labelled intervals before merging.
    pub pieces: u32,
    pub runs: u32,
    /// Beams ended because no candidate facet's section lies in their directions.
    pub pruned: u32,
    /// Beams moved that had passed s.
    pub beyond: u32,
    /// Candidate triangles examined for their sections with the wedge plane, and the sections in the wedge's
    /// directions that the pruning tests each beam against.
    pub examined: u32,
    pub sections: u32,
}

/// The wedge of one silhouette as a value (`WedgeFlood::wedge`): it follows from the mesh, the camera, the flood and
/// the silhouette alone, whichever workspace and thread traced it (T1.1a; docs/mimari/paralellik.md P1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wedge {
    /// The wedge plane's normal n = (s1 - e) x (s2 - e) (`WedgeFlood::normal`).
    pub normal: Dir,
    /// The hidden side of its traces (`WedgeFlood::hidden_side`).
    pub hidden: i32,
    /// Its runs in order around n (`WedgeFlood::runs`).
    pub runs: Vec<Run>,
    pub stats: WedgeStats,
}

/// Sizes of one wedge through the membranes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectorWedgeStats {
    /// Cells whose meshes the wedge walked.
    pub cells: u32,
    /// Beams moved through a section cell, the ghosts among them, and the intervals handed over to a next cell.
    pub beams: u32,
    pub ghosts: u32,
    pub handed: u32,
    pub pieces: u32,
    pub runs: u32,
    pub pruned: u32,
    pub beyond: u32,
    pub examined: u32,
    pub sections: u32,
}

/// The wedge of a silhouette through the membranes (`SectorFlood::wedge`; docs/mimari/sahne-hucreleri.md "6.5"): as
/// `Wedge`, with the facets beyond the silhouette named by facet id and the regions at s by the view's numbers
/// (`SectorFlood::region_set`). The normal is that of the silhouette's ends in its front's home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectorWedge {
    pub normal: Dir,
    pub hidden: i32,
    pub runs: Vec<Run<FacetId>>,
    pub stats: SectorWedgeStats,
}

/// What a wedge through the membranes reads (docs/mimari/sahne-hucreleri.md "6.2", "6.5"): the ledger's split, the
/// cells' meshes, the eye and the frustum, and of the flood the eye's location in every cell's mesh, the view's
/// number of every owner set of every cell, the facet ids of every cell's mesh and the candidates.
pub(crate) struct CellsView<'a> {
    pub split: &'a GridSplit,
    pub cells: &'a [SectorMesh<'a>],
    pub eye: &'a Point,
    pub frustum: &'a Frustum,
    pub eyes: &'a [Location],
    pub regions: &'a [Vec<u32>],
    pub facets: &'a [Vec<FacetId>],
    pub candidates: &'a [SectorCandidate],
    /// The candidates' triangles by home (`SectionIndex`); None for the path without it.
    pub index: Option<&'a [SectionIndex]>,
}

/// A membrane line of a cell's sub-box in Π: the membrane x_axis = at, whether the eye lies strictly outside it (an
/// entry membrane: the rays cross it into the cell) or not (an exit membrane), and `far`, the sign of x_axis - at on
/// the side away from the eye. Membranes through the eye and parallel to Π are not lines: no ray crosses them.
#[derive(Clone, Copy, Debug)]
struct Line {
    axis: usize,
    at: i64,
    far: i32,
    entry: bool,
}

/// At most two membranes per axis.
const MAX_LINES: usize = 6;

/// What becomes of the rays that cross a side within an interval of directions, by where they cross it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    /// Not strictly past every entry membrane: a ghost goes on.
    Before,
    /// In the closed sub-box: the mesh decides.
    Inside,
    /// Strictly past the exit membranes of this mask (bit j for line j): they left the sub-box in the cell before the
    /// side and are handed over.
    Out(u8),
}

/// Rays handed over to the cell across the membranes they crossed first: slab steps by axis.
#[derive(Clone, Debug)]
struct Handover {
    lo: WedgeDir,
    hi: WedgeDir,
    rays: Rays,
    steps: [i32; 3],
}

/// A cell's sub-box as the bound of a wedge: the view's number of each owner set of the cell's mesh, the membrane
/// lines, the eye.
#[derive(Clone, Copy)]
struct SectorBound<'a> {
    regions: &'a [u32],
    lines: &'a [Line],
    eye: &'a Point,
}

/// What one flood counts.
#[derive(Clone, Copy, Default)]
struct Counts {
    moved: u32,
    pruned: u32,
    beyond: u32,
    ghosts: u32,
    handed: u32,
}

/// A cell of the section: a tet cut by Π, or face `i` of a tet lying in Π.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    Tet(TetId),
    Face(TetId, usize),
}

impl Cell {
    fn tet(self) -> TetId {
        match self {
            Cell::Tet(t) | Cell::Face(t, _) => t,
        }
    }
}

/// A side through which a beam leaves a cell: a face crossing Π (of the cell's tet) or an edge lying in Π.
#[derive(Clone, Copy, Debug)]
enum Exit {
    Face(TetId, usize),
    Edge(VertexId, VertexId),
}

/// The directions a side covers, cut to the side of s: None is beyond the half-plane's boundary.
#[derive(Clone, Debug)]
struct Span {
    lo: Option<WedgeDir>,
    hi: Option<WedgeDir>,
}

/// What a beam stands for besides its directions: its flanks, the rays just above Π (index 0, n . (p - e) > 0) and just
/// below it (index 1), each with its region or None once it crossed a surface; whether it crossed the silhouette; and
/// the regions it reached s with. A ghost (through the membranes) carries the state it was handed over with and reads
/// no mark and no region until it comes alive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rays {
    flanks: [Option<u32>; 2],
    past: bool,
    /// The region common to the live flanks when the beam crossed s; None if they differed.
    arrival: Option<u32>,
    /// The region of the flank on the front's side when the beam crossed s; None if it was cut before.
    front: Option<u32>,
    ghost: bool,
}

impl Rays {
    fn new(flanks: [Option<u32>; 2]) -> Self {
        Self { flanks, past: false, arrival: None, front: None, ghost: false }
    }

    /// The region common to the live flanks; None if they differ.
    fn region(&self) -> Option<u32> {
        match self.flanks {
            [Some(a), Some(b)] => (a == b).then_some(a),
            [Some(a), None] | [None, Some(a)] => Some(a),
            [None, None] => None,
        }
    }
}

#[derive(Clone, Debug)]
struct Beam {
    cell: Cell,
    lo: WedgeDir,
    hi: WedgeDir,
    rays: Rays,
}

/// The wedge plane of one silhouette.
#[derive(Clone)]
struct Plane<'a> {
    e: Pos<'a>,
    s: [Pos<'a>; 2],
    n: Dir,
    /// s2 - s1: the side of s is m . a < 0.
    a: Dir,
    /// The signed axis of n's largest component.
    w: Dir,
    frame: PlaneFrame,
}

impl Plane<'_> {
    fn vertex_dir(&self, p: Pos) -> WedgeDir {
        WedgeDir { m: Dir::between(self.e, p).cross(&self.w) }
    }

    /// The point where the edge from `above` (side > 0) to `below` (side < 0) crosses Π.
    fn crossing_dir(&self, above: Pos, below: Pos) -> WedgeDir {
        WedgeDir { m: Dir::between(self.e, below).cross(&Dir::between(self.e, above)) }
    }

    fn towards_s(&self, d: &WedgeDir) -> bool {
        d.m.dot_sign(&self.a) < 0
    }

    fn order(&self, x: &WedgeDir, y: &WedgeDir) -> i32 {
        plane_det(&self.n, &x.m, &y.m)
    }

    fn before(&self, x: &WedgeDir, y: &WedgeDir) -> bool {
        self.order(x, y) > 0
    }

    /// The span of a side with ends p and q (as seen from e it is narrower than 180°).
    fn span(&self, p: WedgeDir, q: WedgeDir) -> Option<Span> {
        let (ip, iq) = (self.towards_s(&p), self.towards_s(&q));
        if !ip && !iq {
            return None;
        }
        let o = self.order(&p, &q);
        debug_assert!(o != 0, "a side seen edge-on is not an exit");
        let ((first, in_first), (second, in_second)) = if o > 0 { ((p, ip), (q, iq)) } else { ((q, iq), (p, ip)) };
        Some(Span { lo: in_first.then_some(first), hi: in_second.then_some(second) })
    }

    /// True if p lies on the silhouette's line.
    fn on_s_line(&self, p: Pos) -> bool {
        Dir::between(self.s[0], p).cross(&self.a).is_zero()
    }

    /// The part of the open interval (lo, hi) inside the frustum. Side plane i passes through e; its line in Π has the
    /// directions ±(n x n_i), and a direction n x m is inside iff (n x m) . n_i = plane_det(n, m, n_i) > 0. An interval
    /// narrower than 180° with both ends outside an open half-plane lies outside it.
    fn frustum_clip(&self, lo: WedgeDir, hi: WedgeDir, normals: &[[i128; 3]; 4]) -> Option<(WedgeDir, WedgeDir)> {
        self.half_clip(lo, hi, normals)
    }

    /// The part of the open interval (lo, hi) inside every open half-plane (n x m) . n_i > 0 of Π (`frustum_clip`).
    fn half_clip(&self, mut lo: WedgeDir, mut hi: WedgeDir, normals: &[[i128; 3]]) -> Option<(WedgeDir, WedgeDir)> {
        for ni in normals {
            let c = WedgeDir { m: Dir::Grid(*ni) };
            let inside = |d: &WedgeDir| plane_det(&self.n, &d.m, &c.m) > 0;
            match (inside(&lo), inside(&hi)) {
                (true, true) => {}
                (false, false) => return None,
                (lo_inside, _) => {
                    let c = if self.towards_s(&c) { c } else { WedgeDir { m: c.m.neg() } };
                    if lo_inside {
                        hi = c;
                    } else {
                        lo = c;
                    }
                }
            }
        }
        self.before(&lo, &hi).then_some((lo, hi))
    }

    /// The part of the open interval (lo, hi) of directions towards s that the span covers.
    fn clip(&self, lo: &WedgeDir, hi: &WedgeDir, span: &Span) -> Option<(WedgeDir, WedgeDir)> {
        let l = match &span.lo {
            Some(x) if self.before(lo, x) => x,
            _ => lo,
        };
        let h = match &span.hi {
            Some(y) if self.before(y, hi) => y,
            _ => hi,
        };
        self.before(l, h).then(|| (l.clone(), h.clone()))
    }
}

/// Sides of vertices with respect to Π, once per vertex and wedge.
#[derive(Default)]
struct Sides {
    known: Marks,
    sides: Vec<i8>,
}

impl Sides {
    /// Forgets the sides known, for a wedge in `mesh`.
    fn begin(&mut self, mesh: &Mesh) {
        self.known.begin(mesh.vertices.len());
        if self.sides.len() < mesh.vertices.len() {
            self.sides.resize(mesh.vertices.len(), 0);
        }
    }

    fn get(&mut self, mesh: &Mesh, plane: &Plane, v: VertexId) -> i32 {
        if !self.known.get(v) {
            self.known.set(v);
            self.sides[v as usize] = orient3d(plane.e, plane.s[0], plane.s[1], mesh.pos(v)) as i8;
        }
        self.sides[v as usize] as i32
    }
}

/// One wedge's flood in one mesh: the mesh, the plane, the silhouette's segment and the buffers; through the membranes
/// also the cell's bound and the handovers.
struct Flood<'a, 'm> {
    mesh: &'m Mesh,
    plane: Plane<'m>,
    /// The silhouette's original segment (in the front's home through the membranes).
    segment: u64,
    sides: &'a mut Sides,
    ring: &'a mut Vec<TetId>,
    beams: &'a mut Vec<Beam>,
    pieces: &'a mut Vec<Run>,
    /// The flank on the front's side of Π (0 above, 1 below); None if the front's side is unknown.
    front_flank: Option<usize>,
    /// The directions of the candidate facets' sections (those along s left out), within the wedge.
    sections: &'a [(WedgeDir, WedgeDir)],
    /// The mesh has open objects: open walls are read (docs/mimari/acik-yuzeyler.md "3.").
    open: bool,
    /// The silhouette's front facet, and whether it is an open object's.
    front: u32,
    front_open: bool,
    /// Beams whose directions meet no candidate's section end, before s only if every wing of s lies on one side.
    prune: bool,
    one_side: bool,
    /// Through the membranes, the cell's bound; None in a single mesh.
    sector: Option<SectorBound<'a>>,
    handed: &'a mut Vec<Handover>,
    parts: &'a mut Vec<(WedgeDir, WedgeDir, Fate)>,
    counts: Counts,
    /// The section that met the last beam found not free (`Flood::free`); u32::MAX before.
    hit: u32,
}

/// The section of triangle f by Π when it is a segment: the directions of its ends (crossing points or vertices in
/// Π). None if the triangle misses Π, touches it at a vertex or lies in it.
fn section(mesh: &Mesh, plane: &Plane, sides: &mut Sides, f: [VertexId; 3]) -> Option<(WedgeDir, WedgeDir)> {
    let s = f.map(|v| sides.get(mesh, plane, v));
    let zeros = s.iter().filter(|&&x| x == 0).count();
    if !(s.contains(&1) && s.contains(&-1) || zeros == 2) {
        return None;
    }
    let mut ends: [Option<WedgeDir>; 2] = [None, None];
    let mut k = 0;
    for j in 0..3 {
        let (u, v) = (f[j], f[(j + 1) % 3]);
        if s[j] == 0 {
            ends[k] = Some(plane.vertex_dir(mesh.pos(u)));
            k += 1;
        } else if s[j] * s[(j + 1) % 3] < 0 {
            let (above, below) = if s[j] > 0 { (u, v) } else { (v, u) };
            ends[k] = Some(plane.crossing_dir(mesh.pos(above), mesh.pos(below)));
            k += 1;
        }
    }
    debug_assert_eq!(k, 2, "a segment section has two ends");
    let [first, second] = ends;
    Some((first?, second?))
}

/// A triangle of `facet` with an edge on a subsegment of s (`root`), and the index k of that edge (t[k], t[k + 1]). A
/// facet may have other edges on s's line (an open boundary in steps, or a facet with a notch): only s's own counts.
fn s_triangle(mesh: &Mesh, plane: &Plane, sides: &mut Sides, facet: u32, root: u64) -> Option<([VertexId; 3], usize)> {
    mesh.facets[facet as usize].triangles.iter().find_map(|t| {
        let on = t.map(|v| sides.get(mesh, plane, v) == 0 && plane.on_s_line(mesh.pos(v)));
        (0..3).find_map(|k| {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let of_s = on[k] && on[(k + 1) % 3] && mesh.segments.get(&(a.min(b), a.max(b))).is_some_and(|g| g.root() == root);
            of_s.then_some((*t, k))
        })
    })
}

/// The third vertex of the triangle of `facet` with an edge on a subsegment of s.
fn beside_s(mesh: &Mesh, plane: &Plane, sides: &mut Sides, facet: u32, root: u64) -> Option<VertexId> {
    s_triangle(mesh, plane, sides, facet, root).map(|(t, k)| t[(k + 2) % 3])
}

/// The wings of the subsegment of s that bounds a triangle of `facet` (every owner's; docs/mimari/kesin-temas.md "6.").
fn wings_of_s(mesh: &Mesh, plane: &Plane, sides: &mut Sides, facet: u32, root: u64) -> Vec<u32> {
    s_triangle(mesh, plane, sides, facet, root).map_or_else(Vec::new, |(t, k)| {
        let (a, b) = (t[k], t[(k + 1) % 3]);
        mesh.segments[&(a.min(b), a.max(b))].wings.clone()
    })
}

fn broken(message: String) -> MeshError {
    MeshError::new("yuruyus-tutarsiz", message)
}

/// Adds to `out` the section of triangle t with the wedge plane within (lo, hi), unless it runs along s.
fn add_section(mesh: &Mesh, plane: &Plane, sides: &mut Sides, t: [VertexId; 3], (lo, hi): (&WedgeDir, &WedgeDir), out: &mut Vec<(WedgeDir, WedgeDir)>) {
    let Some((p, q)) = section(mesh, plane, sides, t) else { return };
    let along_s = t.iter().filter(|&&v| sides.get(mesh, plane, v) == 0 && plane.on_s_line(mesh.pos(v))).count() == 2;
    if let Some(part) = plane.span(p, q).filter(|_| !along_s).and_then(|span| plane.clip(lo, hi, &span)) {
        out.push(part);
    }
}

/// Adds to `out` the sections of the triangles of `facets` with the wedge plane within (lo, hi), those along s left
/// out (`WedgeFlood::trace`); returns the triangles examined.
fn add_sections(
    mesh: &Mesh,
    plane: &Plane,
    sides: &mut Sides,
    facets: impl Iterator<Item = u32>,
    (lo, hi): (&WedgeDir, &WedgeDir),
    out: &mut Vec<(WedgeDir, WedgeDir)>,
) -> u32 {
    let mut examined = 0u32;
    for c in facets {
        for t in &mesh.facets[c as usize].triangles {
            examined += 1;
            add_section(mesh, plane, sides, *t, (lo, hi), out);
        }
    }
    examined
}

/// The candidates' triangles of a view in a box tree (T1.10b; docs/mimari/kesit-dizini.md "3."): built once per view
/// (per home through the membranes), read by every wedge. A triangle's box is the grid box of its corners (a deep corner
/// as the unit box around it, `corner_box`), so it holds the triangle.
#[derive(Default)]
pub struct SectionIndex {
    /// In the order of the candidates and of their triangles.
    triangles: Vec<[VertexId; 3]>,
    tree: Bvh,
}

impl SectionIndex {
    /// The index of the triangles of `facets` of `mesh`, in their order.
    pub fn build(&mut self, mesh: &Mesh, facets: impl Iterator<Item = u32>) {
        self.triangles.clear();
        let mut boxes = Vec::new();
        for f in facets {
            for t in &mesh.facets[f as usize].triangles {
                self.triangles.push(*t);
                let mut b = Aabb { lo: [i64::MAX; 3], hi: [i64::MIN; 3] };
                for &v in t {
                    let (lo, hi) = corner_box(mesh, v);
                    b.add(&lo);
                    b.add(&hi);
                }
                boxes.push(b);
            }
        }
        self.tree = Bvh::new(boxes);
    }

    /// The triangles indexed.
    pub fn len(&self) -> usize {
        self.triangles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }
}

/// The boxes a wedge's sections cannot lie in (docs/mimari/kesit-dizini.md "3."). With m_x = (x - e) x w the direction
/// of a point x of the plane (`Plane::vertex_dir`), plane_det(n, m_x, m) = u . (x - e) for u = w x (m x n): a linear
/// form in x, zero on the plane through e along the direction n x m and along w. That plane meets the wedge plane in
/// the line of the direction, so at a point of the wedge plane the form's sign tells the side of the direction it lies
/// on. A box is out if every point of it lies strictly on one side of the wedge plane (its triangles do not cross it),
/// or strictly before lo, or strictly past hi (the interval is narrower than 180 degrees: no point of the box in the
/// plane has a direction within it). Exact (`BoxForm`).
struct Excluded<'a> {
    side: BoxForm<'a>,
    lo: BoxForm<'a>,
    hi: BoxForm<'a>,
}

impl<'a> Excluded<'a> {
    fn new(plane: &Plane<'a>, (lo, hi): (&WedgeDir, &WedgeDir)) -> Self {
        let form = |m: &Dir| BoxForm::new(&plane.w.cross_wide(&m.cross_wide(&plane.n)), plane.e);
        Self { side: BoxForm::new(&plane.n, plane.e), lo: form(&lo.m), hi: form(&hi.m) }
    }

    fn excludes(&self, b: &Aabb) -> bool {
        self.lo.positive_on(&b.lo, &b.hi) || self.hi.negative_on(&b.lo, &b.hi) || self.side.positive_on(&b.lo, &b.hi) || self.side.negative_on(&b.lo, &b.hi)
    }
}

/// `add_sections` through the index: the same sections in the same order, of the triangles the index does not exclude
/// (`Excluded`); returns the triangles examined.
#[allow(clippy::too_many_arguments)]
fn add_indexed_sections(
    mesh: &Mesh,
    plane: &Plane,
    sides: &mut Sides,
    index: &SectionIndex,
    excluded: &Excluded,
    (lo, hi): (&WedgeDir, &WedgeDir),
    found: &mut Vec<u32>,
    out: &mut Vec<(WedgeDir, WedgeDir)>,
) -> u32 {
    found.clear();
    index.tree.visit(|b| !excluded.excludes(b), found);
    found.sort_unstable();
    for &i in found.iter() {
        add_section(mesh, plane, sides, index.triangles[i as usize], (lo, hi), out);
    }
    found.len() as u32
}

/// The unit vector of axis k.
fn axis(k: usize) -> [i128; 3] {
    let mut v = [0; 3];
    v[k] = 1;
    v
}

impl Flood<'_, '_> {
    fn side(&mut self, v: VertexId) -> i32 {
        self.sides.get(self.mesh, &self.plane, v)
    }

    /// The region of an owner set of the mesh: the set's index in a single mesh, the view's number through the
    /// membranes.
    fn region(&self, owner: u32) -> u32 {
        match &self.sector {
            Some(bound) => bound.regions[owner as usize],
            None => owner,
        }
    }

    /// True if edge (a, b), lying in Π, is a subsegment of s: one of its original segment in a single mesh; in a cell's
    /// mesh, where segment ids are the mesh's own, a constraint edge on s's line between its ends ("6.5").
    fn is_s(&self, a: VertexId, b: VertexId) -> bool {
        let Some(g) = self.mesh.segments.get(&(a.min(b), a.max(b))) else { return false };
        if self.sector.is_none() {
            return g.root() == self.segment;
        }
        let [s0, s1] = self.plane.s;
        [a, b].iter().all(|&v| {
            let p = self.mesh.pos(v);
            self.plane.on_s_line(p) && dot_sign(s0, p, s0, s1) >= 0 && dot_sign(s1, p, s1, s0) >= 0
        })
    }

    fn vertex_dir(&self, v: VertexId) -> WedgeDir {
        self.plane.vertex_dir(self.mesh.pos(v))
    }

    /// A labelled piece; a hidden one carries no regions.
    fn piece(&mut self, (from, to): (WedgeDir, WedgeDir), label: Label, rays: &Rays) {
        let (arrival, front) = if label == Label::Hidden { (None, None) } else { (rays.arrival, rays.front) };
        self.pieces.push(Run { from, to, label, arrival, front });
    }

    /// The rays of a beam that crosses s: their regions at s recorded; past s only the flank away from the front goes
    /// on (the front hides the other).
    fn at_s(&self, rays: &Rays) -> Rays {
        let mut out = Rays { past: true, arrival: rays.region(), front: rays.region(), ..*rays };
        if let Some(k) = self.front_flank {
            out.front = rays.flanks[k];
            out.flanks[k] = None;
        }
        out
    }

    /// The span of face f (vertices in any order) crossing Π: its two section points.
    fn face_span(&mut self, f: [VertexId; 3]) -> Option<Span> {
        let (p, q) = section(self.mesh, &self.plane, self.sides, f)?;
        self.plane.span(p, q)
    }

    /// No candidate facet's section lies in the directions (lo, hi). The section that met the last beam found not free
    /// is tried first (T1.10c; docs/mimari/kesit-dizini.md "4."): the beams of a flood lie near each other, and most
    /// that are not free meet it. The answer does not depend on it.
    fn free(&mut self, lo: &WedgeDir, hi: &WedgeDir) -> bool {
        let meets = |(a, b): &(WedgeDir, WedgeDir)| self.plane.before(a, hi) && self.plane.before(lo, b);
        if self.sections.get(self.hit as usize).is_some_and(meets) {
            return false;
        }
        match self.sections.iter().position(meets) {
            Some(j) => {
                self.hit = j as u32;
                false
            }
            None => true,
        }
    }

    /// The regions of a cell above and below Π, with its tets there: a tet's set on both sides; a face in Π has its
    /// two tets', one per side (the inner tet's on both at the cube).
    fn cell_sides(&mut self, cell: Cell) -> [(u32, TetId); 2] {
        let mesh = self.mesh;
        let tets = match cell {
            Cell::Tet(t) => [t; 2],
            Cell::Face(t, i) => match mesh.tet(t).neighbor(i) {
                Neighbor::Frame(_) => [t; 2],
                Neighbor::Tet(u) => {
                    if self.side(mesh.tet(t).vertex(i)) > 0 { [t, u] } else { [u, t] }
                }
            },
        };
        tets.map(|t| (self.region(mesh.tet(t).owner()), t))
    }

    /// The flanks of a beam entering `cell` (K26): a flank whose side of the cell is in another region crossed a
    /// surface and is cut. None if both are.
    fn enter(&mut self, rays: &Rays, cell: Cell) -> Option<Rays> {
        let sides = self.cell_sides(cell);
        let flanks = [0, 1].map(|k| rays.flanks[k].filter(|&r| r == sides[k].0));
        (flanks != [None, None]).then_some(Rays { flanks, ..*rays })
    }

    /// The sides a beam in `cell` leaves through, with their spans (at most four).
    fn exits(&mut self, cell: Cell, out: &mut Vec<(Exit, Span)>) {
        out.clear();
        let mesh = self.mesh;
        match cell {
            Cell::Tet(t) => {
                let r = mesh.tet(t);
                for i in 0..4 {
                    let f = r.face(i);
                    let p = f.map(|v| mesh.pos(v));
                    if orient3d(p[0], p[1], p[2], self.plane.e) >= 0 {
                        continue;
                    }
                    let s = f.map(|v| self.side(v));
                    if s.contains(&1) && s.contains(&-1) {
                        if let Some(span) = self.face_span(f) {
                            out.push((Exit::Face(t, i), span));
                        }
                    } else if s.iter().filter(|&&x| x == 0).count() == 2 {
                        // An edge of the tet lying in Π is in two of its faces; it is one side.
                        let mut z = f.iter().zip(s).filter(|(_, x)| *x == 0).map(|(&v, _)| v);
                        let (x, y) = (z.next().unwrap(), z.next().unwrap());
                        let known = out.iter().any(|(exit, _)| matches!(*exit, Exit::Edge(p, q) if (p, q) == (x, y) || (q, p) == (x, y)));
                        if known {
                            continue;
                        }
                        if let Some(span) = self.plane.span(self.vertex_dir(x), self.vertex_dir(y)) {
                            out.push((Exit::Edge(x, y), span));
                        }
                    }
                }
            }
            Cell::Face(t, i) => {
                let f = mesh.tet(t).face(i);
                let frame = &self.plane.frame;
                for k in 0..3 {
                    let (x, y, z) = (f[k], f[(k + 1) % 3], f[(k + 2) % 3]);
                    let (px, py) = (mesh.pos(x), mesh.pos(y));
                    let o = orient2d_in_plane(frame, px, py, self.plane.e);
                    if o != 0
                        && o == orient2d_in_plane(frame, px, py, mesh.pos(z))
                        && let Some(span) = self.plane.span(self.vertex_dir(x), self.vertex_dir(y))
                    {
                        out.push((Exit::Edge(x, y), span));
                    }
                }
            }
        }
    }

    /// A beam of a tet cell leaving through face i, which crosses Π: a marked face ends it (a surface crossing), an
    /// unmarked one leads into the next tet in the same region.
    fn cross_face(&mut self, t: TetId, i: usize, beam: (WedgeDir, WedgeDir), rays: Rays) {
        let r = self.mesh.tet(t);
        if let Some(facet) = opaque(r.mark(i)) {
            self.piece(beam, if rays.past { Label::Visible(Beyond::Facet(facet)) } else { Label::Hidden }, &rays);
            return;
        }
        match r.neighbor(i) {
            Neighbor::Frame(_) => {
                debug_assert!(rays.past, "the triangle of the eye and s lies in the cube");
                self.piece(beam, if rays.past { Label::Visible(Beyond::Open) } else { Label::Hidden }, &rays);
            }
            Neighbor::Tet(u) => {
                let rays = self.enter(&rays, Cell::Tet(u)).expect("an unmarked face keeps the region");
                let (lo, hi) = beam;
                self.beams.push(Beam { cell: Cell::Tet(u), lo, hi, rays });
            }
        }
    }

    /// A beam of `cell` leaving through edge (a, b) lying in Π, into the cell on the other side. Crossing a
    /// subsegment of s before s turns the beam past s and records its regions at s (`at_s`).
    fn cross_edge(&mut self, cell: Cell, a: VertexId, b: VertexId, beam: (WedgeDir, WedgeDir), rays: Rays) -> Result<(), MeshError> {
        let reaches_s = !rays.past && self.is_s(a, b);
        let next = self.across(cell, a, b)?;
        let cut = if self.open { self.open_arcs(a, b) } else { [false; 2] };
        let mut after = if reaches_s { self.at_s(&rays) } else { rays };
        // An open front is seen beside s by the rays on its side only if they meet it first turning about s.
        if reaches_s
            && self.front_open
            && after.front.is_some()
            && let Some(k) = self.front_flank
            && self.flank_wall_on(cell, k, a, b)? != self.front
        {
            after.front = None;
        }
        // A flank that turns past an open wall on its side crosses it (docs/mimari/acik-yuzeyler.md "3.").
        let live = after;
        for (flank, cut) in after.flanks.iter_mut().zip(cut) {
            if cut {
                *flank = None;
            }
        }
        if after.flanks == [None, None] {
            let label = if reaches_s || live.flanks == [None, None] {
                // The flank away from the front was cut before s or at it: nothing beyond s is seen past this front.
                Label::Visible(Beyond::Closed)
            } else if after.past {
                let k = if live.flanks[0].is_some() { 0 } else { 1 };
                Label::Visible(Beyond::Facet(self.flank_wall_on(cell, k, a, b)?))
            } else {
                Label::Hidden
            };
            self.piece(beam, label, &after);
            return Ok(());
        }
        let entered = next.map(|y| (y, self.enter(&after, y)));
        match entered {
            None => self.piece(beam, if after.past { Label::Visible(Beyond::Open) } else { Label::Hidden }, &after),
            Some((y, Some(rays))) => {
                let (lo, hi) = beam;
                self.beams.push(Beam { cell: y, lo, hi, rays });
            }
            Some((_, None)) => {
                let label = if reaches_s {
                    Label::Visible(Beyond::Closed)
                } else if after.past {
                    Label::Visible(Beyond::Facet(self.flank_wall(cell, &after, a, b)?))
                } else {
                    Label::Hidden
                };
                self.piece(beam, label, &after);
            }
        }
        Ok(())
    }

    /// The cell on the other side of edge (a, b) of Π from `cell`: of the tets around the edge, the ones cut by Π and
    /// the faces lying in Π are on the two half-planes of Π at the edge, one on each. None at the cube's boundary.
    fn across(&mut self, cell: Cell, a: VertexId, b: VertexId) -> Result<Option<Cell>, MeshError> {
        let mesh = self.mesh;
        edge_ring_into(mesh, cell.tet(), a, b, self.ring);
        let mut found: [Option<Cell>; 2] = [None; 2];
        let mut count = 0;
        for k in 0..self.ring.len() {
            let t = self.ring[k];
            let r = mesh.tet(t);
            let mut others = (0..4).filter(|&i| r.vertex(i) != a && r.vertex(i) != b);
            let (ic, id) = (others.next().unwrap(), others.next().unwrap());
            let (sc, sd) = (self.side(r.vertex(ic)), self.side(r.vertex(id)));
            let mut add = |c: Cell| -> Result<(), MeshError> {
                if found[..count].iter().any(|f| same_cell(mesh, f.unwrap(), c)) {
                    return Ok(());
                }
                if count == 2 {
                    return Err(broken(format!("edge ({a}, {b}) meets the wedge plane on more than two half-planes")));
                }
                found[count] = Some(c);
                count += 1;
                Ok(())
            };
            if sc * sd < 0 {
                add(Cell::Tet(t))?;
            }
            if sc == 0 {
                add(Cell::Face(t, id))?;
            }
            if sd == 0 {
                add(Cell::Face(t, ic))?;
            }
        }
        let mut others = found[..count].iter().map(|c| c.unwrap()).filter(|&c| !same_cell(mesh, c, cell));
        match (count, others.next(), others.next()) {
            (2, Some(y), None) => Ok(Some(y)),
            (1, None, None) => Ok(None),
            _ => Err(broken(format!("edge ({a}, {b}): {count} cells in the wedge plane around it"))),
        }
    }

    /// The facet the live flank of a beam in `cell` meets at edge (a, b) lying in Π when its side of the next cell is in
    /// another region (docs/mimari/kesin-temas.md "8."): turning about the edge from the flank's tet in the cell towards
    /// the flank's side, the first marked face. One lies before the next cell, since the region changes.
    fn flank_wall(&mut self, cell: Cell, rays: &Rays, a: VertexId, b: VertexId) -> Result<u32, MeshError> {
        let k = if rays.flanks[0].is_some() { 0 } else { 1 };
        self.flank_wall_on(cell, k, a, b)
    }

    /// Which flanks turn past an open wall about edge (a, b) lying in Π, whose ring `across` left in the buffer: an
    /// open wall through the edge with its third vertex strictly on a flank's side lies between the two cells there.
    fn open_arcs(&mut self, a: VertexId, b: VertexId) -> [bool; 2] {
        let mut cut = [false; 2];
        for k in 0..self.ring.len() {
            let r = self.mesh.tet(self.ring[k]);
            let mut others = (0..4).filter(|&i| r.vertex(i) != a && r.vertex(i) != b);
            let (c, d) = (others.next().unwrap(), others.next().unwrap());
            // The face opposite d holds the edge and c, the one opposite c holds the edge and d.
            for (face, third) in [(d, c), (c, d)] {
                if open_wall(self.mesh, r.mark(face)).is_some() {
                    match self.side(r.vertex(third)) {
                        1 => cut[0] = true,
                        -1 => cut[1] = true,
                        _ => {}
                    }
                }
            }
        }
        cut
    }

    /// `flank_wall` for the flank on side k (0 above Π, 1 below).
    fn flank_wall_on(&mut self, cell: Cell, k: usize, a: VertexId, b: VertexId) -> Result<u32, MeshError> {
        let side = if k == 0 { 1 } else { -1 };
        let mesh = self.mesh;
        let mut t = self.cell_sides(cell)[k].1;
        // The face of t holding the edge whose third vertex is on the flank's side: the one opposite the other vertex.
        let mut others = (0..4).filter(|&i| mesh.tet(t).vertex(i) != a && mesh.tet(t).vertex(i) != b);
        let (c, d) = (others.next().unwrap(), others.next().unwrap());
        let mut f = if self.side(mesh.tet(t).vertex(c)) == side { d } else { c };
        for _ in 0..mesh.tets.len() {
            let r = mesh.tet(t);
            if let Some(facet) = opaque(r.mark(f)) {
                return Ok(facet);
            }
            let Neighbor::Tet(u) = r.neighbor(f) else { break };
            let entered = r.nface(f);
            let ru = mesh.tet(u);
            f = (0..4).find(|&i| i != entered && ru.vertex(i) != a && ru.vertex(i) != b).unwrap();
            t = u;
        }
        Err(broken(format!("the region changes at edge ({a}, {b}) without a marked face")))
    }

    /// Moves the beams until none is left (`WedgeFlood::trace`). Before s only a beam whose live flanks share a region
    /// is pruned: they reach s in that region.
    fn run(&mut self, exits: &mut Vec<(Exit, Span)>, limit: u32) -> Result<(), MeshError> {
        while let Some(beam) = self.beams.pop() {
            if self.prune && (beam.rays.past || self.one_side && beam.rays.region().is_some()) && self.free(&beam.lo, &beam.hi) {
                let rays = if beam.rays.past { beam.rays } else { self.at_s(&beam.rays) };
                self.piece((beam.lo, beam.hi), Label::Visible(Beyond::Open), &rays);
                self.counts.pruned += 1;
                continue;
            }
            self.counts.moved += 1;
            self.counts.beyond += beam.rays.past as u32;
            self.counts.ghosts += beam.rays.ghost as u32;
            if self.counts.moved > limit {
                return Err(broken(format!("the wedge of segment {} does not end", self.segment)));
            }
            self.exits(beam.cell, exits);
            for (exit, span) in exits.iter() {
                let Some(part) = self.plane.clip(&beam.lo, &beam.hi, span) else { continue };
                self.cross(beam.cell, *exit, part, beam.rays)?;
            }
        }
        Ok(())
    }

    /// The rays of a beam in `cell` within `part` cross the side `exit`: in a single mesh by the rules above; through
    /// the membranes by where they cross it (`fates`): a ghost not yet strictly past the entry membranes goes on as a
    /// ghost, rays in the closed sub-box go on by the rules above (a ghost comes alive first), and rays strictly past
    /// an exit membrane are handed over.
    fn cross(&mut self, cell: Cell, exit: Exit, part: (WedgeDir, WedgeDir), rays: Rays) -> Result<(), MeshError> {
        if self.sector.is_none() {
            return self.cross_plain(cell, exit, part, rays);
        }
        let mut parts = std::mem::take(self.parts);
        self.fates(cell, exit, part, rays.ghost, &mut parts)?;
        for (lo, hi, fate) in parts.drain(..) {
            match fate {
                Fate::Before => self.ghost_cross(cell, exit, (lo, hi), rays)?,
                Fate::Inside => {
                    let rays = self.come_alive(cell, rays)?;
                    self.cross_plain(cell, exit, (lo, hi), rays)?;
                }
                Fate::Out(mask) => {
                    let rays = self.come_alive(cell, rays)?;
                    self.hand_over((lo, hi), rays, mask);
                }
            }
        }
        *self.parts = parts;
        Ok(())
    }

    fn cross_plain(&mut self, cell: Cell, exit: Exit, part: (WedgeDir, WedgeDir), rays: Rays) -> Result<(), MeshError> {
        match exit {
            Exit::Face(t, i) => {
                self.cross_face(t, i, part, rays);
                Ok(())
            }
            Exit::Edge(a, b) => self.cross_edge(cell, a, b, part, rays),
        }
    }

    /// Three corners spanning the plane of a side: a face's own; for an edge lying in Π, the edge and a corner of the
    /// cell's tet off Π.
    fn side_plane(&mut self, cell: Cell, exit: Exit) -> [VertexId; 3] {
        let mesh = self.mesh;
        match exit {
            Exit::Face(t, i) => mesh.tet(t).face(i),
            Exit::Edge(a, b) => {
                let r = mesh.tet(cell.tet());
                let off = match cell {
                    Cell::Face(_, i) => r.vertex(i),
                    Cell::Tet(_) => r.vertices().into_iter().find(|&v| v != a && v != b && self.side(v) != 0).expect("a cut tet has corners off Π"),
                };
                [a, b, off]
            }
        }
    }

    /// The parts of the open interval (lo, hi) by where its rays cross the side `exit` of `cell`, against the lines of
    /// the cell's sub-box (every line for a ghost, the exit lines for a live beam), each with its fate; adjacent parts
    /// of one fate are joined. The points a face is crossed at lie in its triangle and those of an edge on it: if its
    /// corners lie on one side of a line, so do they. Otherwise the side x_k - at of the point direction n x m crosses
    /// at is the sign of μ . (n x m) (`deep::membrane_cut`, for the plane of the side), which changes once in an
    /// interval narrower than 180°, at the direction n x μ.
    fn fates(&mut self, cell: Cell, exit: Exit, (lo, hi): (WedgeDir, WedgeDir), ghost: bool, out: &mut Vec<(WedgeDir, WedgeDir, Fate)>) -> Result<(), MeshError> {
        out.clear();
        let bound = self.sector.expect("fates are through the membranes");
        let mesh = self.mesh;
        let (corners, count) = match exit {
            Exit::Face(t, i) => (mesh.tet(t).face(i), 3),
            Exit::Edge(a, b) => ([a, b, b], 2),
        };
        // Per line, the signs of x_k - at before and after its split (the same if it has none).
        let mut signs = [(0i32, 0i32); MAX_LINES];
        let mut splits: Vec<(WedgeDir, usize)> = Vec::new();
        for (j, line) in bound.lines.iter().enumerate() {
            if line.entry && !ghost {
                continue;
            }
            let (mut below, mut on, mut above) = (false, false, false);
            for &v in &corners[..count] {
                match cmp_coordinate(mesh.pos(v), line.axis, line.at) {
                    Ordering::Less => below = true,
                    Ordering::Equal => on = true,
                    Ordering::Greater => above = true,
                }
            }
            let sign = match (below, on, above) {
                (true, false, false) => -1,
                (false, true, false) => 0,
                (false, false, true) => 1,
                _ => {
                    let f = self.side_plane(cell, exit).map(|v| mesh.pos(v));
                    let mu = membrane_cut(f, bound.eye, line.axis, line.at)
                        .ok_or_else(|| broken(format!("the eye lies in the plane of a side in the wedge of segment {}", self.segment)))?;
                    let (a, b) = (plane_det(&mu, &self.plane.n, &lo.m), plane_det(&mu, &self.plane.n, &hi.m));
                    if a * b < 0 {
                        let q = WedgeDir { m: mu };
                        let q = if self.plane.before(&lo, &q) { q } else { WedgeDir { m: q.m.neg() } };
                        debug_assert!(self.plane.before(&lo, &q) && self.plane.before(&q, &hi), "the split lies in the interval");
                        signs[j] = (a, b);
                        splits.push((q, j));
                        continue;
                    }
                    if a != 0 { a } else { b }
                }
            };
            signs[j] = (sign, sign);
        }
        let lines = bound.lines;
        if splits.is_empty() {
            out.push((lo, hi, fate(lines, &signs.map(|x| x.0)[..lines.len()], ghost)));
            return Ok(());
        }
        let (ends, at) = parts(&self.plane, lo, hi, splits);
        for i in 0..ends.len() - 1 {
            let s: [i32; MAX_LINES] = std::array::from_fn(|j| if i < at[j] { signs[j].0 } else { signs[j].1 });
            let f = fate(lines, &s[..lines.len()], ghost);
            match out.last_mut() {
                Some(last) if last.2 == f => last.1 = ends[i + 1].clone(),
                _ => out.push((ends[i].clone(), ends[i + 1].clone(), f)),
            }
        }
        Ok(())
    }

    /// A ghost crosses a side whatever marks it, into the next cell of the section.
    fn ghost_cross(&mut self, cell: Cell, exit: Exit, (lo, hi): (WedgeDir, WedgeDir), rays: Rays) -> Result<(), MeshError> {
        let next = match exit {
            Exit::Face(t, i) => match self.mesh.tet(t).neighbor(i) {
                Neighbor::Tet(u) => Some(Cell::Tet(u)),
                Neighbor::Frame(_) => None,
            },
            Exit::Edge(a, b) => self.across(cell, a, b)?,
        };
        let Some(cell) = next else {
            return Err(broken(format!("a ghost in the wedge of segment {} reaches the cube before its cell", self.segment)));
        };
        self.beams.push(Beam { cell, lo, hi, rays });
        Ok(())
    }

    /// A ghost strictly past the entry membranes in `cell` comes alive there. The cell's region on each live flank's
    /// side must be the flank's: the two sides of a membrane lie in the same regions in every mesh ("6.1").
    fn come_alive(&mut self, cell: Cell, rays: Rays) -> Result<Rays, MeshError> {
        if !rays.ghost {
            return Ok(rays);
        }
        let sides = self.cell_sides(cell);
        if let Some(k) = (0..2).find(|&k| rays.flanks[k].is_some_and(|r| r != sides[k].0)) {
            return Err(broken(format!(
                "in the wedge of segment {}, a flank handed over in region {:?} comes alive in region {}",
                self.segment, rays.flanks[k], sides[k].0
            )));
        }
        Ok(Rays { ghost: false, ..rays })
    }

    /// Rays that left the sub-box through the exit membranes of `mask` in the cell before a side: pruned as open if no
    /// candidate's section lies in their directions (as a beam is), else handed over to the cell across the membranes
    /// they crossed first. Of two membranes x_k = a and x_l = b, a ray in direction d crosses x_k first iff
    /// (a - e_k) / d_k < (b - e_l) / d_l: the sign of g . d with g = (a - e_k) x̂_l - (b - e_l) x̂_k, times the signs
    /// of d_k and d_l. That changes where the ray passes the sub-box's corner line, at the direction n x g; the two are
    /// crossed at once if g lies along n (Π holds the corner line).
    fn hand_over(&mut self, (lo, hi): (WedgeDir, WedgeDir), rays: Rays, mask: u8) {
        if self.prune && (rays.past || self.one_side && rays.region().is_some()) && self.free(&lo, &hi) {
            let rays = if rays.past { rays } else { self.at_s(&rays) };
            self.piece((lo, hi), Label::Visible(Beyond::Open), &rays);
            self.counts.pruned += 1;
            return;
        }
        let bound = self.sector.expect("a handover leaves a cell");
        let crossed: Vec<Line> = bound.lines.iter().enumerate().filter(|(j, _)| mask >> j & 1 == 1).map(|(_, l)| *l).collect();
        let e = bound.eye;
        // Per pair of crossed lines: the lines and the signs of g . d before and after its split.
        let mut pairs: Vec<(usize, usize, (i32, i32))> = Vec::new();
        let mut splits: Vec<(WedgeDir, usize)> = Vec::new();
        for x in 0..crossed.len() {
            for y in x + 1..crossed.len() {
                let (p, q) = (crossed[x], crossed[y]);
                let mut g = [0i128; 3];
                g[q.axis] = (p.at - e[p.axis]) as i128;
                g[p.axis] = -((q.at - e[q.axis]) as i128);
                let g = Dir::Grid(g);
                let (a, b) = (plane_det(&g, &self.plane.n, &lo.m), plane_det(&g, &self.plane.n, &hi.m));
                if a * b < 0 {
                    let w = WedgeDir { m: g };
                    let w = if self.plane.before(&lo, &w) { w } else { WedgeDir { m: w.m.neg() } };
                    splits.push((w, pairs.len()));
                    pairs.push((x, y, (a, b)));
                } else {
                    let s = if a != 0 { a } else { b };
                    pairs.push((x, y, (s, s)));
                }
            }
        }
        let (ends, at) = parts(&self.plane, lo, hi, splits);
        let mut last: Option<Handover> = None;
        for i in 0..ends.len() - 1 {
            // A line crossed after another is not first.
            let mut later = [false; 3];
            for (k, &(x, y, (before, after))) in pairs.iter().enumerate() {
                let s = if i < at[k] { before } else { after };
                match (s * crossed[x].far * crossed[y].far).signum() {
                    1 => later[x] = true,
                    -1 => later[y] = true,
                    _ => {}
                }
            }
            let mut steps = [0i32; 3];
            for (x, l) in crossed.iter().enumerate() {
                if !later[x] {
                    steps[l.axis] = l.far;
                }
            }
            match &mut last {
                Some(h) if h.steps == steps => h.hi = ends[i + 1].clone(),
                _ => {
                    if let Some(h) = last.take() {
                        self.handed.push(h);
                        self.counts.handed += 1;
                    }
                    last = Some(Handover { lo: ends[i].clone(), hi: ends[i + 1].clone(), rays, steps });
                }
            }
        }
        if let Some(h) = last {
            self.handed.push(h);
            self.counts.handed += 1;
        }
    }

    /// The cells of the section that hold the eye, of the tets that hold it: each tet cut by Π, and each face of the
    /// others lying in Π.
    fn start_cells(&mut self, tets: &[TetId], out: &mut Vec<Cell>) {
        out.clear();
        let mesh = self.mesh;
        for &t in tets {
            let s = mesh.tet(t).vertices().map(|v| self.side(v));
            if s.contains(&1) && s.contains(&-1) {
                out.push(Cell::Tet(t));
                continue;
            }
            for j in 0..4 {
                let face = Cell::Face(t, j);
                if (0..4).all(|i| i == j || s[i] == 0) && !out.iter().any(|&c| same_cell(mesh, c, face)) {
                    out.push(face);
                }
            }
        }
    }

    /// Beams over (lo, hi) from the section cells that hold the eye, through their sides: alive in the cells' regions,
    /// or ghosts with the state handed over.
    fn start_at(&mut self, cells: &[Cell], (lo, hi): (&WedgeDir, &WedgeDir), ghost: Option<Rays>, exits: &mut Vec<(Exit, Span)>) -> Result<(), MeshError> {
        for &cell in cells {
            let rays = match ghost {
                Some(rays) => rays,
                None => Rays::new(self.cell_sides(cell).map(|(region, _)| Some(region))),
            };
            self.exits(cell, exits);
            for (exit, span) in exits.iter() {
                let Some(part) = self.plane.clip(lo, hi, span) else { continue };
                self.cross(cell, *exit, part, rays)?;
            }
        }
        Ok(())
    }
}

/// The fate of rays that cross a side at points with these signs of x_k - at, line by line (`Flood::fates`): a ghost
/// short of an entry membrane goes on; past every exit membrane they are in the sub-box; else they left it.
fn fate(lines: &[Line], signs: &[i32], ghost: bool) -> Fate {
    if ghost && lines.iter().zip(signs).any(|(l, &s)| l.entry && s != l.far) {
        return Fate::Before;
    }
    let mut mask = 0u8;
    for (j, (l, &s)) in lines.iter().zip(signs).enumerate() {
        if !l.entry && s == l.far {
            mask |= 1 << j;
        }
    }
    if mask == 0 { Fate::Inside } else { Fate::Out(mask) }
}

/// The parts of the open interval (lo, hi) between the directions of `splits` (each strictly inside it, with the index
/// of what it splits): their ends in order, equal splits once, and per split index the part its after-side begins
/// with (`usize::MAX` for an index without a split).
fn parts(plane: &Plane, lo: WedgeDir, hi: WedgeDir, mut splits: Vec<(WedgeDir, usize)>) -> (Vec<WedgeDir>, [usize; MAX_LINES]) {
    splits.sort_by(|x, y| 0.cmp(&plane.order(&x.0, &y.0)));
    let mut ends = vec![lo];
    let mut at = [usize::MAX; MAX_LINES];
    for (q, j) in splits {
        if plane.order(ends.last().expect("lo"), &q) != 0 {
            ends.push(q);
        }
        at[j] = ends.len() - 1;
    }
    ends.push(hi);
    (ends, at)
}

fn same_cell(mesh: &Mesh, x: Cell, y: Cell) -> bool {
    match (x, y) {
        (Cell::Tet(t), Cell::Tet(u)) => t == u,
        (Cell::Face(t, i), Cell::Face(u, j)) => face_key(mesh.tet(t).face(i)) == face_key(mesh.tet(u).face(j)),
        _ => false,
    }
}

/// Reusable workspace of the wedge flood and the runs of the last wedge; through the membranes also the section cells
/// at the eye, the handovers, each cell's intervals to take and the pieces of every cell.
pub struct WedgeFlood {
    stars: Walker,
    star: Vec<TetId>,
    sides: Sides,
    ring: Vec<TetId>,
    beams: Vec<Beam>,
    exits: Vec<(Exit, Span)>,
    plane_faces: Vec<[VertexId; 3]>,
    sections: Vec<(WedgeDir, WedgeDir)>,
    found: Vec<u32>,
    pieces: Vec<Run>,
    runs: Vec<Run>,
    normal: Dir,
    hidden: i32,
    prune: bool,
    handed: Vec<Handover>,
    parts: Vec<(WedgeDir, WedgeDir, Fate)>,
    starts: Vec<Cell>,
    inbox: Vec<Vec<Handover>>,
    joined: Vec<Run<FacetId>>,
}

impl WedgeFlood {
    pub fn new(seed: u64) -> Self {
        Self {
            stars: Walker::new(seed),
            star: Vec::new(),
            sides: Sides::default(),
            ring: Vec::new(),
            beams: Vec::new(),
            exits: Vec::new(),
            plane_faces: Vec::new(),
            sections: Vec::new(),
            found: Vec::new(),
            pieces: Vec::new(),
            runs: Vec::new(),
            normal: Dir::Grid([0; 3]),
            hidden: 0,
            prune: true,
            handed: Vec::new(),
            parts: Vec::new(),
            starts: Vec::new(),
            inbox: Vec::new(),
            joined: Vec::new(),
        }
    }

    /// The wedge of a silhouette of the last flood of `view` as a value (`trace`), its candidate sections found
    /// through `index` (the view's candidates, `SectionIndex`) or, without, among all of them: the same wedge either way.
    /// With `setup_only` the wedge ends after its candidate sections, without a flood and without runs: for the
    /// measurement of what the sections cost (docs/mimari/gorus-hizi.md).
    pub fn wedge(
        &mut self,
        mesh: &Mesh,
        camera: &Camera,
        view: &CameraView,
        silhouette: &Silhouette,
        index: Option<&SectionIndex>,
        setup_only: bool,
    ) -> Result<Wedge, MeshError> {
        let stats = self.trace_as(mesh, camera, view, silhouette, index, setup_only)?;
        Ok(Wedge { normal: self.normal.clone(), hidden: self.hidden, runs: self.runs.clone(), stats })
    }

    /// The candidate sections of the last wedge within its directions, in the order of the candidates and of their
    /// triangles (by home through the membranes), those along s left out.
    pub fn sections(&self) -> &[(WedgeDir, WedgeDir)] {
        &self.sections
    }

    /// Turns the pruning by candidate sections off (for tests: the full flood must give the same runs).
    pub fn set_pruning(&mut self, on: bool) {
        self.prune = on;
    }

    /// The runs of the last wedge, in order around n: open intervals of directions with their labels, adjacent runs
    /// differing. They tile the silhouette's directions inside the frustum.
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// The wedge plane's normal n = (s1 - e) x (s2 - e) of the last wedge.
    pub fn normal(&self) -> &Dir {
        &self.normal
    }

    /// The hidden side of the last wedge's traces (docs/mimari/gorunen-yuzeyler.md "4. Silüet kaması"): the sign
    /// n . (p - e) of the side of Π the silhouette's front facet lies on; 0 if it was not found.
    pub fn hidden_side(&self) -> i32 {
        self.hidden
    }

    /// The visible sub-intervals of a silhouette of the last flood of `view` and their traces
    /// (docs/mimari/gorunen-yuzeyler.md "4. Silüet kaması"): the directions from the eye towards s inside the
    /// frustum, split where what a ray meets changes. A ray strictly inside the frustum that is cut or hit first meets
    /// a candidate facet (the flood is complete, T4.2a), so a beam none of whose directions meets a candidate facet's
    /// section is visible and open to the cube; it is not flooded further. Before the silhouette this needs all of its
    /// wings, every owner's, strictly on one side of Π (the rays then go on past s in their region). `kama-yok` if the
    /// silhouette's line passes through the eye; `yuruyus-tutarsiz` if the section is inconsistent (a broken mesh):
    /// the pieces must tile the directions. The result depends on the arguments and the pruning switch alone, not on
    /// what the workspace traced before.
    pub fn trace(&mut self, mesh: &Mesh, camera: &Camera, view: &CameraView, silhouette: &Silhouette) -> Result<WedgeStats, MeshError> {
        self.trace_as(mesh, camera, view, silhouette, None, false)
    }

    fn trace_as(
        &mut self,
        mesh: &Mesh,
        camera: &Camera,
        view: &CameraView,
        silhouette: &Silhouette,
        index: Option<&SectionIndex>,
        setup_only: bool,
    ) -> Result<WedgeStats, MeshError> {
        // The eye as the flood took it: a free eye on a vertex is that vertex (docs/mimari/gezer-kamera.md "2.").
        let eye = view.eye();
        let e = eye.pos(mesh);
        let s = silhouette.ends.map(|v| mesh.pos(v));
        let n = Dir::between(e, s[0]).cross(&Dir::between(e, s[1]));
        let Some(frame) = n.frame() else {
            return Err(MeshError::new("kama-yok", format!("the line of silhouette {} passes through the eye", silhouette.segment)));
        };
        self.normal = n.clone();
        let plane = Plane { e, s, n, a: Dir::between(s[0], s[1]), w: Dir::Grid(frame.axis()), frame };
        self.hidden = 0;
        self.runs.clear();
        self.pieces.clear();
        self.beams.clear();
        self.plane_faces.clear();
        self.sections.clear();
        let Some((lo, hi)) = plane.frustum_clip(plane.vertex_dir(s[0]), plane.vertex_dir(s[1]), camera.frustum.normals()) else {
            return Ok(WedgeStats::default());
        };
        self.sides.begin(mesh);
        let examined = match index {
            Some(index) => {
                let excluded = Excluded::new(&plane, (&lo, &hi));
                add_indexed_sections(mesh, &plane, &mut self.sides, index, &excluded, (&lo, &hi), &mut self.found, &mut self.sections)
            }
            None => add_sections(mesh, &plane, &mut self.sides, view.candidates().iter().copied(), (&lo, &hi), &mut self.sections),
        };
        let sections = self.sections.len() as u32;
        if setup_only {
            return Ok(WedgeStats { examined, sections, ..WedgeStats::default() });
        }
        // Every wing of s, of every owner, strictly on the front's side of Π (docs/mimari/kesin-temas.md "8.").
        let root = silhouette.segment;
        let front = beside_s(mesh, &plane, &mut self.sides, silhouette.front, root).map_or(0, |v| self.sides.get(mesh, &plane, v));
        let wings = wings_of_s(mesh, &plane, &mut self.sides, silhouette.front, root);
        let open = !mesh.open_objects.is_empty();
        let front_open = open && mesh.facets[silhouette.front as usize].owners.iter().any(|(o, _)| mesh.open_objects.contains(o));
        // An open front is checked where each beam reaches s: no pruning before s.
        let one_side = front != 0
            && !front_open
            && !wings.is_empty()
            && wings.iter().all(|&g| beside_s(mesh, &plane, &mut self.sides, g, root).is_some_and(|v| self.sides.get(mesh, &plane, v) == front));
        self.hidden = front;
        self.star.clear();
        match *eye {
            Eye::Vertex(v) => self.star.extend_from_slice(self.stars.vertex_star(mesh, v)),
            Eye::Point(_) => self.star.extend_from_slice(view.eye_tets()),
        }
        let mut flood = Flood {
            mesh,
            plane,
            segment: silhouette.segment,
            sides: &mut self.sides,
            ring: &mut self.ring,
            beams: &mut self.beams,
            pieces: &mut self.pieces,
            front_flank: front_flank(front),
            sections: &self.sections,
            open,
            front: silhouette.front,
            front_open,
            prune: self.prune,
            one_side,
            sector: None,
            handed: &mut self.handed,
            parts: &mut self.parts,
            counts: Counts::default(),
            hit: u32::MAX,
        };

        match *eye {
            // A free eye starts as the wedges through the membranes start: from the section cells of the tets that
            // hold it, alive in their regions, unbounded.
            Eye::Point(_) => {
                flood.start_cells(&self.star, &mut self.starts);
                flood.start_at(&self.starts, (&lo, &hi), None, &mut self.exits)?;
            }
            Eye::Vertex(eye) => {
                // The eye's star, in both regions for a surface eye (K26): the cut tets leave through the face opposite the
                // eye in their region, the faces lying in Π through the edge opposite it (two regions along a marked one,
                // the eye's own facet).
                for &t in &self.star {
                    let r = mesh.tet(t);
                    let ie = r.index_of(eye).expect("a star tet holds its vertex");
                    let opposite = r.face(ie);
                    let s3 = opposite.map(|v| flood.side(v));
                    if s3.contains(&1)
                        && s3.contains(&-1)
                        && let Some(beam) = flood.face_span(opposite).and_then(|span| flood.plane.clip(&lo, &hi, &span))
                    {
                        flood.cross(Cell::Tet(t), Exit::Face(t, ie), beam, Rays::new([Some(r.owner()); 2]))?;
                    }
                    for j in (0..4).filter(|&j| j != ie) {
                        let f = r.face(j);
                        let mut ab = f.iter().copied().filter(|&v| v != eye);
                        let (a, b) = (ab.next().unwrap(), ab.next().unwrap());
                        if flood.side(a) != 0 || flood.side(b) != 0 || self.plane_faces.contains(&face_key(f)) {
                            continue;
                        }
                        self.plane_faces.push(face_key(f));
                        let cell = Cell::Face(t, j);
                        let Some(beam) = flood.plane.span(flood.vertex_dir(a), flood.vertex_dir(b)).and_then(|span| flood.plane.clip(&lo, &hi, &span)) else {
                            continue;
                        };
                        let flanks = flood.cell_sides(cell).map(|(region, _)| Some(region));
                        flood.cross(cell, Exit::Edge(a, b), beam, Rays::new(flanks))?;
                    }
                }
            }
        }
        flood.run(&mut self.exits, 32 * mesh.tets.len() as u32 + 4096)?;
        let Counts { moved, pruned, beyond, .. } = flood.counts;
        let plane = flood.plane;

        // The pieces tile (lo, hi); adjacent pieces with one label and the same regions at s merge into runs.
        if !join(&plane, &mut self.pieces, (&lo, &hi), &mut self.runs) {
            return Err(broken(format!("the wedge of segment {} does not tile its directions", silhouette.segment)));
        }
        Ok(WedgeStats { beams: moved, pieces: self.pieces.len() as u32, runs: self.runs.len() as u32, pruned, beyond, examined, sections })
    }

    /// The wedge of silhouette `sil` through the membranes (docs/mimari/sahne-hucreleri.md "6.5"; `SectorFlood::wedge`).
    /// Its plane holds the eye and the silhouette's ends; the candidates' sections are taken in their homes, the front's
    /// side of Π and the wings of s in the front's home. The cells are walked in waves, as the flood's. A cell that holds
    /// the eye floods its sector of the directions, alive: its side of every membrane through the eye (the rays in a
    /// membrane's plane are the lower cell's, "6.1"). A later cell floods the intervals handed to it, from the eye as
    /// ghosts. Each cell's mesh decides within its closed sub-box only (`Flood::cross`). The pieces of every cell, with
    /// their facets by id, tile the directions and merge into runs. Open walls take the rules of a single mesh in every
    /// cell (T1.24; docs/mimari/zarda-acik-duvar.md "4."): an open wall cuts a flank, an open front is checked at s by
    /// its facet id. Errors as `trace`'s; `yuruyus-tutarsiz` also if a ghost comes alive in a region other than the one
    /// it was handed over in.
    pub(crate) fn trace_cells(&mut self, view: &CellsView, sil: &SectorSilhouette) -> Result<SectorWedge, MeshError> {
        let (split, cells, eye) = (view.split, view.cells, view.eye);
        let hm = cells[sil.home as usize].mesh;
        let e = Pos::Grid(eye);
        let s = sil.silhouette.ends.map(|v| hm.pos(v));
        let n = Dir::between(e, s[0]).cross(&Dir::between(e, s[1]));
        let root = sil.silhouette.segment;
        let Some(frame) = n.frame() else {
            return Err(MeshError::new("kama-yok", format!("the line of silhouette {root} of cell {} passes through the eye", sil.home)));
        };
        let plane = Plane { e, s, n: n.clone(), a: Dir::between(s[0], s[1]), w: Dir::Grid(frame.axis()), frame };
        let mut wedge = SectorWedge { normal: n, hidden: 0, runs: Vec::new(), stats: SectorWedgeStats::default() };
        let Some((lo, hi)) = plane.frustum_clip(plane.vertex_dir(s[0]), plane.vertex_dir(s[1]), view.frustum.normals()) else {
            return Ok(wedge);
        };
        let mut stats = SectorWedgeStats::default();
        // The candidates' sections, each in its home's mesh.
        self.sections.clear();
        let excluded = view.index.map(|_| Excluded::new(&plane, (&lo, &hi)));
        for (h, cell) in cells.iter().enumerate() {
            self.sides.begin(cell.mesh);
            stats.examined += match (view.index, &excluded) {
                (Some(index), Some(excluded)) => {
                    add_indexed_sections(cell.mesh, &plane, &mut self.sides, &index[h], excluded, (&lo, &hi), &mut self.found, &mut self.sections)
                }
                _ => {
                    let facets = view.candidates.iter().filter(|c| c.home as usize == h).map(|c| c.facet);
                    add_sections(cell.mesh, &plane, &mut self.sides, facets, (&lo, &hi), &mut self.sections)
                }
            };
        }
        stats.sections = self.sections.len() as u32;
        // The front's side of Π and every wing of s, in the front's home.
        self.sides.begin(hm);
        let front = beside_s(hm, &plane, &mut self.sides, sil.silhouette.front, root).map_or(0, |v| self.sides.get(hm, &plane, v));
        let wings = wings_of_s(hm, &plane, &mut self.sides, sil.silhouette.front, root);
        // An open front (T1.24; docs/mimari/zarda-acik-duvar.md "4."): its facet by id, found again in every cell
        // (a shell is the same in every cell holding it); no pruning before s.
        let front_id = view.facets[sil.home as usize][sil.silhouette.front as usize];
        let front_open = hm.facets[sil.silhouette.front as usize].owners.iter().any(|(o, _)| hm.open_objects.contains(o));
        let one_side = front != 0
            && !front_open
            && !wings.is_empty()
            && wings.iter().all(|&g| beside_s(hm, &plane, &mut self.sides, g, root).is_some_and(|v| self.sides.get(hm, &plane, v) == front));
        wedge.hidden = front;

        // The cells in waves: on each axis the slabs between the cell's and the eye's (two on a membrane).
        let planes = split.membranes();
        let span: [(usize, usize); 3] = [0, 1, 2].map(|k| (planes[k].partition_point(|&m| m < eye[k]), planes[k].partition_point(|&m| m <= eye[k])));
        let wave = |c: u32| -> usize {
            let s = split.slabs(c);
            (0..3).map(|k| if s[k] < span[k].0 { span[k].0 - s[k] } else { s[k].saturating_sub(span[k].1) }).sum()
        };
        let mut order: Vec<u32> = (0..cells.len() as u32).collect();
        order.sort_by_key(|&c| (wave(c), c));
        // The axes whose membranes are parallel to Π: no ray crosses them.
        let flat: [bool; 3] = [0, 1, 2].map(|k| plane.n.along(k));
        self.inbox.resize_with(cells.len(), Vec::new);
        self.inbox.iter_mut().for_each(Vec::clear);
        self.joined.clear();
        let mut lines: Vec<Line> = Vec::new();
        for &c in &order {
            let slabs = split.slabs(c);
            if (0..3).any(|k| flat[k] && span[k].0 < span[k].1 && slabs[k] == span[k].1) {
                continue;
            }
            let holds_eye = (0..3).all(|k| (span[k].0..=span[k].1).contains(&slabs[k]));
            let mut inbound = std::mem::take(&mut self.inbox[c as usize]);
            let sector = if holds_eye {
                // Its side of each membrane through the eye: d_k < 0 in the lower cell, d_k > 0 in the upper one.
                let normals: Vec<[i128; 3]> = (0..3)
                    .filter(|&k| !flat[k] && span[k].0 < span[k].1)
                    .map(|k| axis(k).map(|x| if slabs[k] == span[k].0 { -x } else { x }))
                    .collect();
                match plane.half_clip(lo.clone(), hi.clone(), &normals) {
                    Some(x) => Some(x),
                    None => continue,
                }
            } else if inbound.is_empty() {
                continue;
            } else {
                None
            };
            // The membrane lines of the sub-box: those through the eye or parallel to Π are crossed by no ray.
            let (blo, bhi) = split.sub_box(c);
            lines.clear();
            for k in (0..3).filter(|&k| !flat[k]) {
                if slabs[k] > 0 && blo[k] != eye[k] {
                    lines.push(Line { axis: k, at: blo[k], far: if blo[k] > eye[k] { 1 } else { -1 }, entry: blo[k] > eye[k] });
                }
                if slabs[k] < planes[k].len() && bhi[k] != eye[k] {
                    lines.push(Line { axis: k, at: bhi[k], far: if bhi[k] > eye[k] { 1 } else { -1 }, entry: bhi[k] < eye[k] });
                }
            }
            // The tets that hold the eye in the cell's mesh.
            let mesh = cells[c as usize].mesh;
            let at = view.eyes[c as usize];
            let r = mesh.tet(at.tet);
            self.star.clear();
            match at.kind {
                LocKind::Vertex(i) => self.star.extend_from_slice(self.stars.vertex_star(mesh, r.vertex(i))),
                LocKind::Inside => self.star.push(at.tet),
                LocKind::Face(i) => {
                    self.star.push(at.tet);
                    if let Neighbor::Tet(u) = r.neighbor(i) {
                        self.star.push(u);
                    }
                }
                LocKind::Edge(a, b) => {
                    edge_ring_into(mesh, at.tet, r.vertex(a), r.vertex(b), &mut self.ring);
                    self.star.extend_from_slice(&self.ring);
                }
            }
            // The intervals handed over, adjacent ones with one state joined.
            inbound.sort_by(|x, y| 0.cmp(&plane.order(&x.lo, &y.lo)));
            let mut taken: Vec<Handover> = Vec::new();
            for h in inbound.drain(..) {
                match taken.last_mut() {
                    Some(last) if last.rays == h.rays && plane.order(&last.hi, &h.lo) == 0 => last.hi = h.hi,
                    _ => taken.push(h),
                }
            }
            self.inbox[c as usize] = inbound;

            self.sides.begin(mesh);
            self.beams.clear();
            self.pieces.clear();
            self.handed.clear();
            let mut flood = Flood {
                mesh,
                plane: plane.clone(),
                segment: root,
                sides: &mut self.sides,
                ring: &mut self.ring,
                beams: &mut self.beams,
                pieces: &mut self.pieces,
                front_flank: front_flank(front),
                sections: &self.sections,
                open: !mesh.open_objects.is_empty(),
                front: if front_open { view.facets[c as usize].iter().position(|&id| id == front_id).map_or(u32::MAX, |f| f as u32) } else { sil.silhouette.front },
                front_open,
                prune: self.prune,
                one_side,
                sector: Some(SectorBound { regions: &view.regions[c as usize], lines: &lines, eye }),
                handed: &mut self.handed,
                parts: &mut self.parts,
                counts: Counts::default(),
            hit: u32::MAX,
            };
            flood.start_cells(&self.star, &mut self.starts);
            match &sector {
                Some((l, h)) => flood.start_at(&self.starts, (l, h), None, &mut self.exits)?,
                None => {
                    for x in &taken {
                        flood.start_at(&self.starts, (&x.lo, &x.hi), Some(Rays { ghost: true, ..x.rays }), &mut self.exits)?;
                    }
                }
            }
            flood.run(&mut self.exits, 32 * mesh.tets.len() as u32 + 4096)?;
            let counts = flood.counts;
            stats.cells += 1;
            stats.beams += counts.moved;
            stats.ghosts += counts.ghosts;
            stats.handed += counts.handed;
            stats.pruned += counts.pruned;
            stats.beyond += counts.beyond;
            // The pieces with their facets by id; the handovers to the cells across the membranes.
            let ids = &view.facets[c as usize];
            for p in self.pieces.drain(..) {
                let label = p.label.map(|f| ids[f as usize]);
                debug_assert!(label != Label::Visible(Beyond::Facet(FacetId::NONE)), "a trace on a placed object's facet");
                self.joined.push(Run { from: p.from, to: p.to, label, arrival: p.arrival, front: p.front });
            }
            for h in self.handed.drain(..) {
                let to = split.cell([0, 1, 2].map(|k| slabs[k].checked_add_signed(h.steps[k] as isize).expect("a slab across a membrane")));
                debug_assert!(wave(to) > wave(c), "a handover goes to a later wave");
                self.inbox[to as usize].push(h);
            }
        }
        if let Some(c) = self.inbox.iter().position(|x| !x.is_empty()) {
            return Err(broken(format!("the wedge of segment {root} of cell {} hands over to cell {c}, which it does not walk", sil.home)));
        }

        // The pieces tile (lo, hi); adjacent pieces with one label and the same regions at s merge into runs.
        stats.pieces = self.joined.len() as u32;
        if !join(&plane, &mut self.joined, (&lo, &hi), &mut wedge.runs) {
            return Err(broken(format!("the wedge of segment {root} of cell {} does not tile its directions", sil.home)));
        }
        stats.runs = wedge.runs.len() as u32;
        wedge.stats = stats;
        Ok(wedge)
    }
}

/// The flank on the front's side of Π for the front's side (`WedgeFlood::hidden_side`).
fn front_flank(front: i32) -> Option<usize> {
    match front {
        1 => Some(0),
        -1 => Some(1),
        _ => None,
    }
}

/// Sorts the pieces of a wedge by direction and merges adjacent ones with one label and the same regions at s into
/// `runs`; false if they do not tile (lo, hi).
fn join<F: Copy + PartialEq>(plane: &Plane, pieces: &mut [Run<F>], (lo, hi): (&WedgeDir, &WedgeDir), runs: &mut Vec<Run<F>>) -> bool {
    pieces.sort_by(|x, y| 0.cmp(&plane.order(&x.from, &y.from)));
    let same = |x: &WedgeDir, y: &WedgeDir| plane.order(x, y) == 0;
    let tiled = !pieces.is_empty()
        && same(&pieces[0].from, lo)
        && pieces.windows(2).all(|w| same(&w[0].to, &w[1].from))
        && same(&pieces[pieces.len() - 1].to, hi);
    if !tiled {
        return false;
    }
    for p in pieces.iter() {
        match runs.last_mut() {
            Some(last) if (last.label, last.arrival, last.front) == (p.label, p.arrival, p.front) => last.to = p.to.clone(),
            _ => runs.push(p.clone()),
        }
    }
    true
}
