//! Visible parts of facets from a camera (T4.2c, T4.3b): for each candidate facet an arrangement in direction space,
//! its labels and its polygons. docs/mimari/gorunen-yuzeyler.md "5. Parçanın görünen kısmı"; K24, K25, K26.
//!
//! A facet F facing the eye maps one to one onto the directions from e that hit its plane; a plane through e is a line
//! there. A point is a vertex of F or the meeting of two planes through e with F's plane: for normals q1, q2 its
//! direction is ±(q1 x q2), the sign chosen so that it hits F's plane ahead. Its side of a third plane q is then
//! ±plane_det(q, q1, q2), so every decision is the direction predicate (K7) and no depth is compared. The eye and the
//! vertices may lie below the grid: the normal of a plane through a deep point is wide (`predicates::deep::Dir`) and
//! the predicate is then evaluated in integers of any size.
//!
//! Each triangle of F's in-plane triangulation is clipped by the frustum and cut by the lines of the traces and runs
//! that touch it (T1.5; docs/mimari/gorus-duzenlemesi.md): a trace's wedge plane and the planes at its ends, a run's
//! end planes. A triangle that many of them touch is first split into convex regions by planes through the eye, and
//! each region is cut by those that touch it (T1.23). The points of every inner edge of the triangulation and of every
//! split line are then inserted into the piece edges on it, so that its two sides have the same points again. Every cell is convex and visibility is constant on it (the boundary
//! of the visible part lies on F's edges, the frustum and the traces, and a trace that meets a triangle cuts it).
//! Labels: a cell beside a trace is hidden on the trace's hidden side and visible on the other; a cell beside
//! a silhouette edge of F takes the label of the edge's run; labels pass between cells across every edge that is not
//! a trace, within F and into the cells of a neighbouring candidate facet of the same object across their shared
//! (non-silhouette) boundary edge (T4.2c2); a component without a label, or with conflicting ones, is decided by a
//! witness ray (a K26 walk from the eye through the cell: its first surface crossing).
//! Visible cells merge into rings whose corners carry mesh-independent keys.

use std::collections::BTreeMap;

use super::camera::{Camera, CameraView, Eye, FloodStats, FrontEdges, Frustum, SilhouetteJob};
use super::cone::Cones;
use super::cover::{CoverJob, CoverScratch, Sorted};
use super::through::{FacetId, SectorCandidate, SectorFlood, SectorFloodStats, SectorMesh};
use super::wedge::{Beyond, Label, SectionIndex, SectorWedge, Wedge, WedgeFlood};
use super::{Blocker, ViewPart, Visibility, tell};
use crate::error::MeshError;
use crate::grid::{Point, S};
use crate::mesh::{Mesh, VertexId, VertexKind};
use crate::predicates::deep::{Dir, Pos, plane_det};
use crate::sectors::Ledger;
use crate::walk::{Endpoint, WalkEvent, Walker};

/// A plane through the eye, named independently of the mesh: the plane through an original edge (its object and the
/// welded vertex indices of its ends, ascending) or a frustum side. `Other` names a plane of this mesh only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaneKey {
    Edge { object: u32, ends: [u32; 2] },
    Frustum(u8),
    Other(u64),
}

/// A corner of a visible ring: a vertex of the object (its object and welded vertex index) or the meeting of two
/// planes through the eye with the facet's plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CornerKey {
    Vertex { object: u32, index: u32 },
    Planes([PlaneKey; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub key: CornerKey,
    /// Grid coordinates as f64, for display (K12).
    pub position: [f64; 3],
}

/// The visible part of one facet: rings in the facet's orientation, each starting at its least corner key, sorted by
/// that key, and its owners with the side each is seen from (K26; docs/mimari/kesin-temas.md "8.").
#[derive(Clone, Debug, PartialEq)]
pub struct VisiblePart {
    pub facet: u32,
    pub rings: Vec<Vec<Corner>>,
    /// Each owner (objects ascending) and whether it is seen from inside: the eye lies strictly on its inner side of
    /// the facet's plane (`owner_sides`).
    pub owners: Vec<(u32, bool)>,
}

impl VisiblePart {
    /// The owner whose face is seen and its side (`seen_owner`).
    pub fn seen(&self) -> (u32, bool) {
        seen_owner(&self.owners)
    }
}

/// Each owner of a facet (objects ascending) and whether an eye at e sees it from inside: e lies strictly on the
/// owner's inner side of the plane. Facing each other, A and B see a shared facet from opposite sides.
pub fn owner_sides(mesh: &Mesh, facet: u32, e: Pos) -> Vec<(u32, bool)> {
    let f = &mesh.facets[facet as usize];
    f.owners.iter().map(|&(o, _)| (o, f.side_of(o, e) == Some(-1))).collect()
}

/// The owner whose face an eye sees on a facet (docs/mimari/kesin-temas.md "8."): the first one seen from inside, else
/// the first owner. Seen from inside A, a facet A and B share is A's inner face (B's outer one).
pub fn seen_owner(sides: &[(u32, bool)]) -> (u32, bool) {
    sides.iter().copied().find(|x| x.1).unwrap_or(sides[0])
}

/// Where a cell's label came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Trace,
    Silhouette,
    Witness,
    /// No witness ray could be built; the cell is taken as hidden.
    Unresolved,
}

/// A cell of a facet's arrangement: a convex cone of directions from the eye, inside iff sign(q . d) = s for every
/// plane (q, s).
#[derive(Clone, Debug)]
pub struct Cell {
    pub facet: u32,
    pub planes: Vec<(Dir, i32)>,
    pub visible: bool,
    pub source: Source,
    /// Grid coordinates of its corners on the facet's plane as f64, in order, for display (K12).
    pub corners: Vec<[f64; 3]>,
    /// Unit directions of its corners (f64), for choosing a witness direction.
    rays: Vec<[f64; 3]>,
}

/// A trace on a candidate facet, for display: the facet and the two ends of the trace's angular interval on its plane
/// (grid coordinates as f64, K12).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceSegment {
    pub facet: u32,
    pub ends: [[f64; 3]; 2],
}

/// Sizes of a camera view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewStats {
    pub flood: FloodStats,
    pub wedges: u32,
    /// Traces on candidate facets.
    pub traces: u32,
    pub cells: u32,
    /// Candidate facets with a visible part.
    pub visible_facets: u32,
    /// Joined edge pairs across shared boundary edges of facets.
    pub links: u32,
    /// Components of cells that share one label.
    pub components: u32,
    /// Witness rays walked.
    pub witnesses: u32,
    /// Components whose labels disagreed (then a witness decided).
    pub conflicts: u32,
    pub unresolved: u32,
    /// The wedges' sizes summed (`WedgeStats`): beams moved, those of them past their silhouette, beams pruned,
    /// labelled intervals, candidate triangles examined for sections and sections kept.
    pub beams: u64,
    pub beyond: u64,
    pub pruned: u64,
    pub pieces: u64,
    pub examined: u64,
    pub sections: u64,
    /// Wedges none of whose runs is visible (their silhouette is hidden), and the beams they moved.
    pub blind_wedges: u32,
    pub blind_beams: u64,
}

/// The phases of a view in order (`PartView::view_until`): the frustum flood; the wedges' candidate sections alone;
/// the wedges; the candidate facets' arrangements; the joins across facets; the labels with their witness rays; the
/// rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ViewPhase {
    Flood,
    Sections,
    Wedges,
    Arrangements,
    Links,
    Labels,
    Rings,
}

impl ViewPhase {
    pub const ALL: [ViewPhase; 7] = [Self::Flood, Self::Sections, Self::Wedges, Self::Arrangements, Self::Links, Self::Labels, Self::Rings];

    pub fn name(self) -> &'static str {
        ["flood", "sections", "wedges", "arrangements", "links", "labels", "rings"][self as usize]
    }
}

/// A point of a facet's plane: a vertex, or the meeting of the planes q1 and q2 through the eye, in direction
/// s (q1 x q2).
#[derive(Clone, Debug)]
enum Pt {
    Vertex(VertexId),
    Cross(Dir, Dir, i32),
}

/// A line of a facet's arrangement: a plane through the eye.
#[derive(Clone, Debug)]
struct Line {
    q: Dir,
    key: PlaneKey,
}

/// A trace on a facet: the wedge plane n between the planes `from` and `to`, hidden on side `hidden` of n.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Trace {
    facet: u32,
    n: Dir,
    key: PlaneKey,
    from: Dir,
    to: Dir,
    hidden: i32,
}

/// A run of a silhouette edge, for the label of its front facet: the wedge plane, the planes at its ends, visibility.
#[derive(Clone, Debug)]
struct EdgeRun {
    front: u32,
    n: Dir,
    from: Dir,
    to: Dir,
    visible: bool,
}

/// The greatest common divisor of two magnitudes (binary).
fn gcd(mut a: u128, mut b: u128) -> u128 {
    if a == 0 || b == 0 {
        return a | b;
    }
    let shift = (a | b).trailing_zeros();
    a >>= a.trailing_zeros();
    loop {
        b >>= b.trailing_zeros();
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        b -= a;
        if b == 0 {
            return a << shift;
        }
    }
}

/// A plane through the eye by its normal up to a factor (T1.25b; docs/mimari/gorus-evreleri.md "6.1"): the normal
/// divided by the gcd of its components, its first nonzero one positive. Two planes through the eye are one iff their
/// keys are equal. None for a wide or zero normal.
fn plane_key(q: &Dir) -> Option<[i128; 3]> {
    let v = q.grid()?;
    let g = gcd(gcd(v[0].unsigned_abs(), v[1].unsigned_abs()), v[2].unsigned_abs());
    if g == 0 {
        return None;
    }
    let k = v.map(|x| x / g as i128);
    Some(if k.iter().find(|&&x| x != 0).is_some_and(|&x| x < 0) { k.map(|x| -x) } else { k })
}

/// The lines of an arrangement grouped by plane (`plane_key`): each line's group, the lines of each group ascending,
/// and the group of each key. A plane through the eye holds an edge of a line (two points of the facet's plane, which
/// misses the eye) iff it is the line's plane: the lines and the traces and runs that hold a line's edges are those of
/// its group.
struct Groups {
    of: Vec<usize>,
    members: Vec<Vec<usize>>,
    ids: BTreeMap<[i128; 3], usize>,
}

impl Groups {
    /// The lines grouped by plane; None if a line's normal is wide (an eye below the grid), where the lines are scanned.
    fn of_lines(lines: &[Line]) -> Option<Groups> {
        let mut g = Groups { of: Vec::with_capacity(lines.len()), members: Vec::new(), ids: BTreeMap::new() };
        for (l, line) in lines.iter().enumerate() {
            let k = plane_key(&line.q)?;
            let id = *g.ids.entry(k).or_insert_with(|| {
                g.members.push(Vec::new());
                g.members.len() - 1
            });
            g.members[id].push(l);
            g.of.push(id);
        }
        Some(g)
    }

    /// The indices of the planes `planes` in each group, ascending; None if a plane's normal is wide. A plane of no
    /// line's group holds no line's edge.
    fn sort<'p>(&self, planes: impl Iterator<Item = &'p Dir>) -> Option<Vec<Vec<usize>>> {
        let mut by = vec![Vec::new(); self.members.len()];
        for (x, q) in planes.enumerate() {
            if let Some(&id) = self.ids.get(&plane_key(q)?) {
                by[id].push(x);
            }
        }
        Some(by)
    }
}

/// The traces and runs a facet is cut by from which its lines are grouped by plane (`Groups`; T1.25b): a count, not a
/// time (K4); either way the same lines are found.
const GROUPED: usize = 16;

/// Traces gathered in order without repeats (an edge that is a silhouette from both of its facets gives its traces
/// twice; T1.25b): a repeat is looked for among the traces of the same home, facet, key and hidden side alone.
#[derive(Default)]
struct Gathered(BTreeMap<(u32, u32, PlaneKey, i32), Vec<usize>>);

impl Gathered {
    /// Appends a trace to `traces` (those of `home`) unless it is there already.
    fn push(&mut self, traces: &mut Vec<Trace>, home: u32, trace: Trace) {
        let same = self.0.entry((home, trace.facet, trace.key, trace.hidden)).or_default();
        if !same.iter().any(|&i| traces[i] == trace) {
            same.push(traces.len());
            traces.push(trace);
        }
    }
}

/// What a unit of a view may lend to the free threads of the round it runs in (T1.25e; docs/mimari/gorus-evreleri.md
/// "6.4"): `unit(i)` for every i in 0..n, in any order and on any thread, returning when every one is done. A large
/// facet's arrangement lends the parts of its work that only read it; the view is the same whoever does them.
pub trait Lend: Sync {
    fn lend(&self, n: usize, unit: &(dyn Fn(usize) + Sync));
}

/// No lending: every unit on the calling thread, in order.
pub struct Alone;

impl Lend for Alone {
    fn lend(&self, n: usize, unit: &(dyn Fn(usize) + Sync)) {
        (0..n).for_each(unit);
    }
}

/// `f(i)` for every i in 0..n, lent in chunks of `chunk`; the results in order.
fn lent_map<T: Send>(lend: &dyn Lend, n: usize, chunk: usize, f: &(dyn Fn(usize) -> T + Sync)) -> Vec<T> {
    let chunks = n.div_ceil(chunk);
    let slots: Vec<std::sync::Mutex<Vec<T>>> = (0..chunks).map(|_| std::sync::Mutex::new(Vec::new())).collect();
    lend.lend(chunks, &|c| {
        let done: Vec<T> = (c * chunk..((c + 1) * chunk).min(n)).map(f).collect();
        *slots[c].lock().unwrap_or_else(|e| e.into_inner()) = done;
    });
    slots.into_iter().flat_map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner())).collect()
}

/// The groups of a region's touch test, the pieces of a facet's sources and cells, and the points of its positions
/// from which their work is lent (`Lend`; T1.25e), and the chunks it is lent in: counts, not times (K4).
const LENT_GROUPS: usize = 64;
const LENT_PIECES: usize = 256;
const LENT_POINTS: usize = 1024;

/// The key bit of the split lines (`Arrangement::split_line`): no other line's index reaches it.
const SPLIT_KEY: u64 = 1 << 63;

/// The most traces and runs a region of a triangle is cut by before it is split in two, and the deepest a triangle is
/// split (T1.23): a trace's lines then cross only the regions it touches.
const LEAF_GROUPS: usize = 8;
const SPLIT_DEPTH: u32 = 24;

/// A convex polygon of the arrangement: its corners (point ids), the line of the edge from each corner and the sign of
/// the inside on it.
#[derive(Clone, Debug, Default)]
struct Piece {
    v: Vec<usize>,
    l: Vec<usize>,
    s: Vec<i32>,
}

impl Piece {
    fn push(&mut self, v: usize, l: usize, s: i32) {
        self.v.push(v);
        self.l.push(l);
        self.s.push(s);
    }
}

/// What a line does to a piece (`Arrangement::split`).
enum Split {
    /// The piece lies on one side of the line, its corners on the line included: 1 the positive side, -1 the negative.
    Whole(Piece, i32),
    /// Its parts on the positive and the negative side, each if it has three corners.
    Parts(Option<Piece>, Option<Piece>),
}

/// The arrangement of one facet.
struct Arrangement<'a> {
    mesh: &'a Mesh,
    e: Pos<'a>,
    /// The global id of each local object id (None: the identity, a single world).
    ids: Option<&'a [u32]>,
    facet: u32,
    /// The facet's outward normal and the side of its plane the eye's directions must reach: sign(offset - n . e).
    normal: Dir,
    ahead: i32,
    pts: Vec<Pt>,
    lines: Vec<Line>,
    edge_lines: BTreeMap<(VertexId, VertexId), usize>,
    grid: BTreeMap<VertexId, usize>,
    crossings: BTreeMap<(usize, usize), usize>,
    /// The points registered on each line, in their order along it (`crossing`); of points at one place the first
    /// registered comes first.
    on_line: Vec<Vec<usize>>,
    /// Each point's side of the line a triangle's pieces are being cut by, with the round it was found in
    /// (`cut_by`): a point several pieces share is asked once (T1.4b).
    memo: Vec<(u32, i8)>,
    round: u32,
    /// Per line: whether it is a split line, a plane through the eye that only divides a crowded triangle into regions
    /// (`split_for`); and the number of split lines. A split line is no boundary of what is seen and names nothing.
    split: Vec<bool>,
    splits: usize,
}

impl<'a> Arrangement<'a> {
    /// The global id of a local object id.
    fn global(&self, o: u32) -> u32 {
        self.ids.map_or(o, |ids| ids[o as usize])
    }

    fn side(&self, p: usize, q: &Dir) -> i32 {
        self.side_of(&self.pts[p], q)
    }

    /// A new line; without a mesh-independent key it is named by its index among the lines that are not split lines.
    fn line(&mut self, q: Dir, key: Option<PlaneKey>) -> usize {
        let key = key.unwrap_or(PlaneKey::Other((self.lines.len() - self.splits) as u64));
        self.lines.push(Line { q, key });
        self.on_line.push(Vec::new());
        self.split.push(false);
        self.lines.len() - 1
    }

    /// A new split line (`split_for`): its key is never a name (`rings`).
    fn split_line(&mut self, q: Dir) -> usize {
        self.lines.push(Line { q, key: PlaneKey::Other(SPLIT_KEY | self.splits as u64) });
        self.on_line.push(Vec::new());
        self.split.push(true);
        self.splits += 1;
        self.lines.len() - 1
    }

    /// A split line for a convex region of a triangle (T1.23): the plane through the eye and the line of the facet's
    /// plane across the middle of the region's longest extent along an axis, through two grid points near that line.
    /// Where the line lies on the facet does not matter for what is seen; it is an exact plane. None if the region is
    /// too small to split.
    fn split_for(&mut self, region: &Piece) -> Option<usize> {
        let corners: Vec<[f64; 3]> = region.v.iter().map(|&p| self.position(p)).collect();
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for c in &corners {
            for k in 0..3 {
                lo[k] = lo[k].min(c[k]);
                hi[k] = hi[k].max(c[k]);
            }
        }
        let k = (0..3).max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b]))).unwrap();
        let extent = hi[k] - lo[k];
        if extent < 64.0 {
            return None;
        }
        let n = self.mesh.facets[self.facet as usize].normal.map(|x| x as f64);
        let nn = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
        // w: the axis k projected into the facet's plane; d: the direction in the plane along which x_k stays.
        let w = [0, 1, 2].map(|i| if i == k { 1.0 } else { 0.0 } - n[k] * n[i] / nn);
        if w[k] < 1e-6 {
            return None;
        }
        let axis = [0, 1, 2].map(|i| if i == k { 1.0 } else { 0.0 });
        let d = [n[1] * axis[2] - n[2] * axis[1], n[2] * axis[0] - n[0] * axis[2], n[0] * axis[1] - n[1] * axis[0]];
        let dn = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let m = corners.len() as f64;
        let centre = [0, 1, 2].map(|i| corners.iter().map(|c| c[i]).sum::<f64>() / m);
        let t = ((lo[k] + hi[k]) / 2.0 - centre[k]) / w[k];
        let a = [0, 1, 2].map(|i| centre[i] + t * w[i]);
        let b = [0, 1, 2].map(|i| a[i] + extent * d[i] / dn);
        let (pa, pb): (Point, Point) = (a.map(|x| x.round() as i64), b.map(|x| x.round() as i64));
        let q = Dir::between(self.e, &pa).cross(&Dir::between(self.e, &pb));
        if q.is_zero() {
            return None;
        }
        Some(self.split_line(q))
    }

    /// A convex region cut by split line j: its parts on the two sides, as `split`. Its corners on the line are
    /// registered on it (they are not crossings with it), so that every point of a piece edge on a split line is
    /// (`conform_splits`).
    fn cut_split(&mut self, region: Piece, j: usize) -> Split {
        let q = self.lines[j].q.clone();
        let signs: Vec<i32> = region.v.iter().map(|&p| self.side(p, &q)).collect();
        let n = region.v.len();
        for i in (0..n).filter(|&i| signs[i] == 0) {
            for m in [region.l[i], region.l[(i + n - 1) % n]] {
                let qm = self.lines[m].q.clone();
                let d = plane_det(&qm, &self.normal, &q);
                if d != 0 {
                    let at = self.first_at(j, &qm, d);
                    self.register(j, region.v[i], &qm, at);
                    break;
                }
            }
        }
        self.split(region, &signs, j)
    }

    /// Does a convex region reach the trace or run whose wedge plane is `plane` and whose end lines are `from` and
    /// `to`, with the inner sides `inner` (`Arrangement::inner`)? The test of a triangle (T1.5b) on its corners.
    fn touches(&self, region: &Piece, plane: &Dir, from: &Dir, to: &Dir, inner: (i32, i32)) -> bool {
        let sides = |q: &Dir| -> Vec<i32> { region.v.iter().map(|&p| self.side(p, q)).collect() };
        let reach = |x: Vec<i32>, inner: i32| {
            if inner != 0 { x.iter().any(|&s| s == 0 || s == inner) } else { !(x.iter().all(|&s| s > 0) || x.iter().all(|&s| s < 0)) }
        };
        let n = sides(plane);
        !(n.iter().all(|&s| s > 0) || n.iter().all(|&s| s < 0)) && reach(sides(from), inner.0) && reach(sides(to), inner.1)
    }

    fn grid(&mut self, v: VertexId) -> usize {
        if let Some(&p) = self.grid.get(&v) {
            return p;
        }
        self.pts.push(Pt::Vertex(v));
        self.grid.insert(v, self.pts.len() - 1);
        self.pts.len() - 1
    }

    /// The point where lines i and j meet (they cross inside an edge), the same id for the same point: the first
    /// registered on line i there, else the first on line j there, else a new one; it is registered on both lines.
    ///
    /// A line keeps its points in their order along it, in the direction n x q (n the facet's normal, q the line's
    /// plane). Along it a point's side of another plane m through the eye grows: it is -d before the line's crossing
    /// with m and d after it, d = plane_det(m, n, q). So the crossing is found by bisection (T1.4c).
    fn crossing(&mut self, i: usize, j: usize) -> usize {
        let key = (i.min(j), i.max(j));
        if let Some(&p) = self.crossings.get(&key) {
            return p;
        }
        let (qi, qj) = (self.lines[i].q.clone(), self.lines[j].q.clone());
        // Along line j the side of qi grows the other way: plane_det(qi, n, qj) = -d.
        let d = plane_det(&qj, &self.normal, &qi);
        debug_assert!(d != 0, "two lines crossing inside an edge are not parallel");
        let (at_i, at_j) = (self.first_at(i, &qj, d), self.first_at(j, &qi, -d));
        let on = |arr: &Self, l: usize, at: usize, m: &Dir| arr.on_line[l].get(at).copied().filter(|&p| arr.side(p, m) == 0);
        let p = match on(self, i, at_i, &qj).or_else(|| on(self, j, at_j, &qi)) {
            Some(p) => p,
            None => {
                let s = plane_det(&self.normal, &qi, &qj) * self.ahead;
                debug_assert!(s != 0, "two lines crossing inside an edge meet ahead of the eye");
                self.pts.push(Pt::Cross(qi.clone(), qj.clone(), s));
                self.pts.len() - 1
            }
        };
        self.register(i, p, &qj, at_i);
        self.register(j, p, &qi, at_j);
        self.crossings.insert(key, p);
        p
    }

    /// The first index of line l's points at its crossing with plane m or after it, d the sign the side of m grows
    /// with along l (`crossing`).
    fn first_at(&self, l: usize, m: &Dir, d: i32) -> usize {
        self.on_line[l].partition_point(|&x| self.side(x, m) * d < 0)
    }

    /// Registers point p on line l at its crossing with plane m, after the points already there, unless it is one of
    /// them; `at` is the first index there (`first_at`).
    fn register(&mut self, l: usize, p: usize, m: &Dir, mut at: usize) {
        while let Some(&x) = self.on_line[l].get(at) {
            if x == p {
                return;
            }
            if self.side(x, m) != 0 {
                break;
            }
            at += 1;
        }
        self.on_line[l].insert(at, p);
    }

    /// The point where the planes a and b meet the facet's plane (not registered on any line).
    fn meeting(&self, a: &Dir, b: &Dir) -> Pt {
        Pt::Cross(a.clone(), b.clone(), plane_det(&self.normal, a, b) * self.ahead)
    }

    fn side_of(&self, p: &Pt, q: &Dir) -> i32 {
        side_of(self.mesh, self.e, p, q)
    }

    /// The triangle (a, b, c) of the facet as a piece.
    fn triangle(&mut self, t: [VertexId; 3], key_of: &dyn Fn(VertexId, VertexId) -> Option<PlaneKey>) -> Piece {
        let mut piece = Piece::default();
        for k in 0..3 {
            let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let pair = (a.min(b), a.max(b));
            let l = match self.edge_lines.get(&pair) {
                Some(&l) => l,
                None => {
                    let q = Dir::between(self.e, self.mesh.pos(pair.0)).cross(&Dir::between(self.e, self.mesh.pos(pair.1)));
                    let l = self.line(q, key_of(pair.0, pair.1));
                    self.edge_lines.insert(pair, l);
                    l
                }
            };
            let p = self.grid(a);
            let pc = self.grid(c);
            let s = self.side(pc, &self.lines[l].q.clone());
            debug_assert!(s != 0);
            piece.push(p, l, s);
        }
        piece
    }

    /// The pieces of a triangle cut by line j, in their order: each piece's part on the positive side of j, then its
    /// part on the negative side unless the line is a frustum side (`frustum`), whose outside is dropped. A point's side
    /// of j is found once for all the pieces (T1.4b).
    fn cut_by(&mut self, current: Vec<Piece>, j: usize, frustum: bool) -> Vec<Piece> {
        let q = self.lines[j].q.clone();
        self.round += 1;
        // The pieces' corners are points made before this round; points it makes are not asked.
        self.memo.resize(self.pts.len(), (0, 0));
        let mut next = Vec::with_capacity(current.len() + 1);
        let mut signs = Vec::new();
        for piece in current {
            signs.clear();
            for &p in &piece.v {
                let (round, side) = self.memo[p];
                signs.push(if round == self.round {
                    side as i32
                } else {
                    let side = self.side(p, &q);
                    self.memo[p] = (self.round, side as i8);
                    side
                });
            }
            match self.split(piece, &signs, j) {
                Split::Whole(piece, side) => {
                    if side > 0 || !frustum {
                        next.push(piece);
                    }
                }
                Split::Parts(plus, minus) => {
                    next.extend(plus);
                    if !frustum {
                        next.extend(minus);
                    }
                }
            }
        }
        next
    }

    /// A piece cut by line j, given its corners' sides of j: whole if its corners are on one side of j or on it, else
    /// its parts on the two sides.
    fn split(&mut self, piece: Piece, signs: &[i32], j: usize) -> Split {
        if signs.iter().all(|&x| x >= 0) {
            return Split::Whole(piece, 1);
        }
        if signs.iter().all(|&x| x <= 0) {
            return Split::Whole(piece, -1);
        }
        let n = piece.v.len();
        let mut parts = [Piece::default(), Piece::default()];
        for i in 0..n {
            let k = (i + 1) % n;
            let (p, l, s) = (piece.v[i], piece.l[i], piece.s[i]);
            for (out, sign) in parts.iter_mut().zip([1, -1]) {
                let (c, d) = (signs[i] * sign, signs[k] * sign);
                if c > 0 {
                    out.push(p, l, s);
                    if d < 0 {
                        let x = self.crossing(l, j);
                        out.push(x, j, sign);
                    }
                } else if c == 0 {
                    if d >= 0 {
                        out.push(p, l, s);
                    } else {
                        out.push(p, j, sign);
                    }
                } else if d > 0 {
                    let x = self.crossing(l, j);
                    out.push(x, l, s);
                }
            }
        }
        let [plus, minus] = parts;
        Split::Parts((plus.v.len() >= 3).then_some(plus), (minus.v.len() >= 3).then_some(minus))
    }

    /// The f64 grid position of a point.
    fn position(&self, p: usize) -> [f64; 3] {
        self.point_position(&self.pts[p])
    }

    /// The f64 grid position of a point given by value.
    fn point_position(&self, p: &Pt) -> [f64; 3] {
        match p {
            Pt::Vertex(v) => self.mesh.pos(*v).to_f64(),
            Pt::Cross(a, b, s) => {
                let (af, bf, ef) = (a.to_f64(), b.to_f64(), self.e.to_f64());
                let d = [af[1] * bf[2] - af[2] * bf[1], af[2] * bf[0] - af[0] * bf[2], af[0] * bf[1] - af[1] * bf[0]].map(|x| x * *s as f64);
                let f = &self.mesh.facets[self.facet as usize];
                let nf = f.normal.map(|x| x as f64);
                let c = f.offset as f64 - (0..3).map(|k| nf[k] * ef[k]).sum::<f64>();
                let t = c / (nf[0] * d[0] + nf[1] * d[1] + nf[2] * d[2]);
                [0, 1, 2].map(|k| ef[k] + t * d[k])
            }
        }
    }

    /// The unit direction from the eye to a position.
    fn ray(&self, x: &[f64; 3]) -> [f64; 3] {
        let ef = self.e.to_f64();
        let d = [0, 1, 2].map(|k| x[k] - ef[k]);
        let m = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        d.map(|c| c / m)
    }

    /// Is the point between the planes `from` and `to` along a wedge plane (ends included), given their inner sides
    /// along it (`inner`)?
    fn within_sides(&self, p: usize, from: &Dir, to: &Dir, (sb, sa): (i32, i32)) -> bool {
        let (x, y) = (self.side(p, from), self.side(p, to));
        (x == 0 || x == sb) && (y == 0 || y == sa)
    }

    /// The inner sides of the planes `from` and `to` along the wedge plane n: the side of `from` that n's meeting with
    /// `to` lies on, and the side of `to` that n's meeting with `from` lies on.
    fn inner(&self, n: &Dir, from: &Dir, to: &Dir) -> (i32, i32) {
        let (a, b) = (self.meeting(n, from), self.meeting(n, to));
        (self.side_of(&b, from), self.side_of(&a, to))
    }
}

/// The sides of plane q that the three corners of a triangle lie on, each found once: `memo` holds a side per corner
/// and plane (2 until it is found), the corner's at `corner * stride + at`; `towards` the directions to the corners.
fn corner_sides(memo: &mut [i8], stride: usize, at: usize, corner: [usize; 3], q: &Dir, towards: &[Dir]) -> [i8; 3] {
    corner.map(|v| {
        let x = &mut memo[v * stride + at];
        if *x == 2 {
            *x = q.dot_sign(&towards[v]) as i8;
        }
        *x
    })
}

/// Does a triangle reach the closed side `inner` of a plane, given its corners' sides (T1.5b)? A plane with no inner
/// side (0: the trace is a point) is reached by a triangle not strictly on one side of it.
fn reaches(sides: [i8; 3], inner: i32) -> bool {
    if inner != 0 { sides.iter().any(|&x| x == 0 || x as i32 == inner) } else { !strictly_beside(sides) }
}

/// Are a triangle's corners strictly on one side of a plane?
fn strictly_beside(sides: [i8; 3]) -> bool {
    sides.iter().all(|&x| x > 0) || sides.iter().all(|&x| x < 0)
}

/// Inserts into every piece edge on an inner edge of the facet's triangulation the points of that edge's line that lie
/// between its ends (T1.5c; docs/mimari/gorus-duzenlemesi.md "4."). An inner edge's two triangles are cut by different
/// lines; afterwards its two sides have the same points and every piece edge on it has its twin. An inserted corner
/// carries its edge's line and inside sign. `inner` are the inner edges (ends ascending, as `edge_lines` names them).
fn conform(arr: &Arrangement, pieces: &mut [Piece], inner: impl Iterator<Item = (VertexId, VertexId)>) {
    // Each inner edge line with points: its end a, its points from a to b. A crossing lies strictly inside one edge,
    // so a point's rank along its line (from 1) is kept by the point.
    let mut order: BTreeMap<usize, (VertexId, Vec<usize>)> = BTreeMap::new();
    let mut rank: Vec<u32> = Vec::new();
    for ab in inner {
        let l = arr.edge_lines[&ab];
        let mut points = arr.on_line[l].clone();
        if points.is_empty() {
            continue;
        }
        if points.len() >= 2 && along(arr.mesh, arr.e, ab, &arr.pts[points[0]], &arr.pts[points[1]]) == Some(std::cmp::Ordering::Greater) {
            points.reverse();
        }
        rank.resize(arr.pts.len(), 0);
        for (k, &p) in points.iter().enumerate() {
            rank[p] = k as u32 + 1;
        }
        order.insert(l, (ab.0, points));
    }
    if order.is_empty() {
        return;
    }
    for piece in pieces.iter_mut().filter(|p| p.l.iter().any(|l| order.contains_key(l))) {
        let n = piece.v.len();
        let mut out = Piece::default();
        for i in 0..n {
            let (p, l, s) = (piece.v[i], piece.l[i], piece.s[i]);
            out.push(p, l, s);
            let Some((a, points)) = order.get(&l) else { continue };
            // The ends of the edge are its line's points or the inner edge's ends: a before them all, b after.
            let at = |x: usize| match arr.pts[x] {
                Pt::Vertex(v) if v == *a => 0,
                Pt::Vertex(_) => points.len() + 1,
                Pt::Cross(..) => rank[x] as usize,
            };
            let (from, to) = (at(p), at(piece.v[(i + 1) % n]));
            if from < to {
                points[from..to - 1].iter().for_each(|&x| out.push(x, l, s));
            } else if to < from {
                points[to..from - 1].iter().rev().for_each(|&x| out.push(x, l, s));
            }
        }
        *piece = out;
    }
}

/// Inserts into every piece edge on a split line the points of the line between its ends (T1.23), as `conform` does on
/// an inner edge: the regions on the two sides of a split line are cut by different lines. Every point of a piece edge
/// on a split line is registered on it (`Arrangement::cut_split`, `crossing`).
fn conform_splits(arr: &Arrangement, pieces: &mut [Piece]) {
    if arr.splits == 0 {
        return;
    }
    let mut rank: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for l in (0..arr.lines.len()).filter(|&l| arr.split[l]) {
        for (k, &p) in arr.on_line[l].iter().enumerate() {
            rank.insert((l, p), k);
        }
    }
    for piece in pieces.iter_mut().filter(|p| p.l.iter().any(|&l| arr.split[l])) {
        let n = piece.v.len();
        let mut out = Piece::default();
        for i in 0..n {
            let (p, l, s) = (piece.v[i], piece.l[i], piece.s[i]);
            out.push(p, l, s);
            if !arr.split[l] {
                continue;
            }
            let at = |x: usize| *rank.get(&(l, x)).expect("a point of a piece edge on a split line is registered on it");
            let (from, to) = (at(p), at(piece.v[(i + 1) % n]));
            let points = &arr.on_line[l];
            if from + 1 < to {
                points[from + 1..to].iter().for_each(|&x| out.push(x, l, s));
            } else if to + 1 < from {
                points[to + 1..from].iter().rev().for_each(|&x| out.push(x, l, s));
            }
        }
        *piece = out;
    }
}

/// The side of plane q (through the eye e) that point p lies on.
fn side_of(mesh: &Mesh, e: Pos, p: &Pt, q: &Dir) -> i32 {
    match p {
        Pt::Vertex(v) => q.dot_sign(&Dir::between(e, mesh.pos(*v))),
        Pt::Cross(a, b, s) => s * plane_det(q, a, b),
    }
}

/// The order of two points of the subsegment (a, b) seen from the eye, along a -> b; None if one of them is a vertex
/// other than a and b (not expected). A point strictly inside is where the subsegment's line meets a plane q
/// through the eye that misses a; the plane separates a from b, so a point's side of q says on which side it lies.
fn along(mesh: &Mesh, e: Pos, (a, b): (VertexId, VertexId), x: &Pt, y: &Pt) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering::{Greater, Less};
    let rank = |p: &Pt| match *p {
        Pt::Vertex(v) if v == a => Some(Some(0)),
        Pt::Vertex(v) if v == b => Some(Some(2)),
        Pt::Vertex(_) => None,
        Pt::Cross(..) => Some(None),
    };
    match (rank(x)?, rank(y)?) {
        (Some(i), Some(j)) => Some(i.cmp(&j)),
        (Some(i), None) => Some(if i == 0 { Less } else { Greater }),
        (None, Some(j)) => Some(if j == 0 { Greater } else { Less }),
        (None, None) => {
            let Pt::Cross(q1, q2, _) = y else { unreachable!() };
            let q = if side_of(mesh, e, &Pt::Vertex(a), q1) != 0 { q1 } else { q2 };
            let (sb, sx) = (side_of(mesh, e, &Pt::Vertex(b), q), side_of(mesh, e, x, q));
            Some(if sx == 0 { std::cmp::Ordering::Equal } else if sx == sb { Greater } else { Less })
        }
    }
}

/// The object and welded vertex index of an input vertex (a vertex several objects share is named by the object that
/// placed it).
fn welded(mesh: &Mesh, v: VertexId) -> Option<(u32, u32)> {
    let r = &mesh.vertices[v as usize];
    (!r.is_cube_corner() && r.kind() == VertexKind::Input as i32).then(|| (r.source() as u32, r.source_index() as u32))
}

/// The key of the plane through the eye and the original edge with ends a and b: named by its ends when both are input
/// vertices of one object, else by `other`.
pub(super) fn edge_key(mesh: &Mesh, a: VertexId, b: VertexId, other: u64) -> PlaneKey {
    match (welded(mesh, a), welded(mesh, b)) {
        (Some((o, x)), Some((p, y))) if o == p => PlaneKey::Edge { object: o, ends: [x.min(y), x.max(y)] },
        _ => PlaneKey::Other(other),
    }
}

/// A key with its object named by its global id (`ids`: the global id of each local object id; None, the identity).
pub(super) fn global_key(key: PlaneKey, ids: Option<&[u32]>) -> PlaneKey {
    match (key, ids) {
        (PlaneKey::Edge { object, ends }, Some(ids)) => PlaneKey::Edge { object: ids[object as usize], ends },
        (key, _) => key,
    }
}

/// Union-find over the pieces of a view.
fn find_root(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

fn union(parent: &mut [usize], x: usize, y: usize) {
    let (a, b) = (find_root(parent, x), find_root(parent, y));
    parent[a] = b;
}

/// A candidate facet after cutting (docs/mimari/gorunen-yuzeyler.md "5. Parçanın görünen kısmı"): its arrangement,
/// convex pieces, the labels its traces and silhouette runs give, the trace walls, the directed piece edges and the
/// lines of its boundary subsegments.
struct FacetCells<'a> {
    arr: Arrangement<'a>,
    /// The region it is seen through (`CameraView::region`).
    region: u32,
    pieces: Vec<Piece>,
    /// Per piece: a visible source, a hidden source, and the kind of source.
    label: Vec<(bool, bool, Source)>,
    walls: Vec<Vec<bool>>,
    /// Directed piece edges (from point, to point) with (piece, edge index), sorted by their ends (`twin`).
    edges: Vec<((usize, usize), (usize, usize))>,
    /// Boundary subsegment -> its line.
    boundary: BTreeMap<(VertexId, VertexId), usize>,
    /// The lines before it are the frustum's and the cut lines; the edges of the triangles' lines come after.
    edge_lines_from: usize,
    /// Its lines grouped by plane (None: few traces and runs, or an eye below the grid: the lines are scanned).
    groups: Option<Groups>,
    /// Number of its first piece in the view.
    base: usize,
}

impl FacetCells<'_> {
    /// The piece edge from point p to point q: (piece, edge index).
    fn edge(&self, p: usize, q: usize) -> Option<(usize, usize)> {
        self.edges.binary_search_by_key(&(p, q), |e| e.0).ok().map(|i| self.edges[i].1)
    }

    /// The piece edges on line l of the boundary subsegment (a, b) that are not trace walls: (piece, start, end) with
    /// start before end along a -> b. None if two points cannot be ordered.
    fn spans(&self, l: usize, ab: (VertexId, VertexId)) -> Option<Vec<(usize, Pt, Pt)>> {
        let mut out = Vec::new();
        for (k, piece) in self.pieces.iter().enumerate() {
            let n = piece.v.len();
            for i in (0..n).filter(|&i| piece.l[i] == l && !self.walls[k][i]) {
                let (x, y) = (self.arr.pts[piece.v[i]].clone(), self.arr.pts[piece.v[(i + 1) % n]].clone());
                match along(self.arr.mesh, self.arr.e, ab, &x, &y)? {
                    std::cmp::Ordering::Less => out.push((k, x, y)),
                    std::cmp::Ordering::Greater => out.push((k, y, x)),
                    std::cmp::Ordering::Equal => {}
                }
            }
        }
        Some(out)
    }
}

/// Where a view is taken from, for the arrangements (T1.6b3): the eye's position, the frustum, and the global id of each
/// local object id of the mesh (None in a single world, where it is the identity; docs/mimari/sahne-hucreleri.md
/// "6.3"), by which keys name objects.
#[derive(Clone, Copy)]
struct Viewer<'a> {
    e: Pos<'a>,
    frustum: &'a Frustum,
    ids: Option<&'a [u32]>,
    /// Whether crowded triangles are split into regions (T1.23; `PartView::set_splits`).
    split: bool,
}

/// Cuts candidate facet f into convex pieces and gives their sources and walls; None if no piece lies in the frustum.
fn cut<'a>(mesh: &'a Mesh, viewer: &Viewer<'a>, f: u32, region: u32, traces: &[Trace], runs: &[EdgeRun], lend: &dyn Lend) -> Option<FacetCells<'a>> {
    let e = viewer.e;
    let record = &mesh.facets[f as usize];
    let ahead = -record.side(e);
    let mut arr = Arrangement {
        mesh,
        e,
        ids: viewer.ids,
        facet: f,
        normal: Dir::Grid(record.normal),
        ahead,
        pts: Vec::new(),
        lines: Vec::new(),
        edge_lines: BTreeMap::new(),
        grid: BTreeMap::new(),
        crossings: BTreeMap::new(),
        on_line: Vec::new(),
        memo: Vec::new(),
        round: 0,
        split: Vec::new(),
        splits: 0,
    };
    // The original edges of the facet's boundary and their ends: subsegments grouped by original segment.
    let mut boundary: BTreeMap<(VertexId, VertexId), u64> = BTreeMap::new();
    let mut uses: BTreeMap<(VertexId, VertexId), u32> = BTreeMap::new();
    for t in &record.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *uses.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let mut chains: BTreeMap<u64, BTreeMap<VertexId, u32>> = BTreeMap::new();
    for (&pair, _) in uses.iter().filter(|(_, n)| **n == 1) {
        if let Some(g) = mesh.segments.get(&pair) {
            boundary.insert(pair, g.root());
            let chain = chains.entry(g.root()).or_default();
            *chain.entry(pair.0).or_default() += 1;
            *chain.entry(pair.1).or_default() += 1;
        }
    }
    let root_key: BTreeMap<u64, PlaneKey> = chains
        .iter()
        .map(|(&root, chain)| {
            let ends: Vec<VertexId> = chain.iter().filter(|(_, n)| **n == 1).map(|(&v, _)| v).collect();
            let key = if ends.len() == 2 { edge_key(mesh, ends[0], ends[1], root) } else { PlaneKey::Other(root) };
            (root, global_key(key, viewer.ids))
        })
        .collect();
    let key_of = |a: VertexId, b: VertexId| boundary.get(&(a, b)).map(|root| root_key[root]);

    let frustum: Vec<usize> = (0..4).map(|i| arr.line(Dir::Grid(viewer.frustum.normals()[i]), Some(PlaneKey::Frustum(i as u8)))).collect();
    let mut cuts = Vec::new();
    for t in traces {
        cuts.push(arr.line(t.n.clone(), Some(t.key)));
        cuts.push(arr.line(t.from.clone(), None));
        cuts.push(arr.line(t.to.clone(), None));
    }
    for r in runs {
        cuts.push(arr.line(r.from.clone(), None));
        cuts.push(arr.line(r.to.clone(), None));
    }
    let edge_lines_from = arr.lines.len();
    // A trace's three lines cut only the triangles it touches (T1.5b; docs/mimari/gorus-duzenlemesi.md "2."): a triangle
    // strictly on one side of its wedge plane, or strictly outside one of its ends, has no point of it. A run's two
    // lines alike, with the run's wedge plane. The frustum cuts every triangle. A cut line with the three corners of a
    // triangle on one side of it (or on it) leaves every piece of the triangle whole: the side is linear on the facet's
    // plane and the pieces lie in the triangle. The corners' sides are found once per corner and plane, the corners
    // numbered here in the order they come (T1.4b).
    let ends: Vec<(i32, i32)> = traces.iter().map(|t| arr.inner(&t.n, &t.from, &t.to)).chain(runs.iter().map(|r| arr.inner(&r.n, &r.from, &r.to))).collect();
    let (mut local, mut order): (BTreeMap<VertexId, usize>, Vec<VertexId>) = (BTreeMap::new(), Vec::new());
    let corners: Vec<[usize; 3]> = record
        .triangles
        .iter()
        .map(|t| {
            t.map(|v| {
                *local.entry(v).or_insert_with(|| {
                    order.push(v);
                    order.len() - 1
                })
            })
        })
        .collect();
    let towards: Vec<Dir> = if cuts.is_empty() { Vec::new() } else { order.iter().map(|&v| Dir::between(e, mesh.pos(v))).collect() };
    let (stride, traced) = (cuts.len(), 3 * traces.len());
    let mut sides = vec![2i8; towards.len() * stride];
    let mut run_sides = vec![2i8; towards.len() * runs.len()];
    let mut pieces: Vec<Piece> = Vec::new();
    // The cuts of group g (a trace's wedge plane and ends, or a run's ends): its first cut and the cut of its `from`
    // (its `to` is the next); and its wedge plane.
    let group = |g: usize| match g.checked_sub(traces.len()) {
        None => (3 * g, 3 * g + 1),
        Some(r) => (traced + 2 * r, traced + 2 * r),
    };
    let plane_of = |g: usize| match g.checked_sub(traces.len()) {
        None => &traces[g].n,
        Some(r) => &runs[r].n,
    };
    for (t, &corner) in record.triangles.iter().zip(&corners) {
        tell(ViewPart::Frustum);
        let mut current = vec![arr.triangle(*t, &key_of)];
        for &j in &frustum {
            current = arr.cut_by(current, j, true);
        }
        if current.is_empty() {
            continue;
        }
        // The groups that touch the triangle: each trace's in turn, then each run's.
        tell(ViewPart::Touch);
        let mut touched = Vec::new();
        for (g, &(from_in, to_in)) in ends.iter().enumerate() {
            let (first, from) = group(g);
            let plane = match g.checked_sub(traces.len()) {
                None => corner_sides(&mut sides, stride, first, corner, &arr.lines[cuts[first]].q, &towards),
                Some(r) => corner_sides(&mut run_sides, runs.len(), r, corner, &runs[r].n, &towards),
            };
            let reached = |sides: &mut [i8], c: usize, inner: i32| reaches(corner_sides(sides, stride, c, corner, &arr.lines[cuts[c]].q, &towards), inner);
            if !strictly_beside(plane) && reached(&mut sides, from, from_in) && reached(&mut sides, from + 1, to_in) {
                touched.push(g);
            }
        }
        // A triangle that many traces touch is split into regions first, each cut by the groups that touch it (T1.23):
        // a trace's lines no longer cross the whole triangle. The regions are convex; every piece edge on a split line
        // gets its twin from `conform_splits`.
        let mut regions = vec![(current, touched, 0)];
        while let Some((mut current, touched, depth)) = regions.pop() {
            let crowded = viewer.split && touched.len() > LEAF_GROUPS && depth < SPLIT_DEPTH;
            if crowded {
                tell(ViewPart::Regions);
            }
            if crowded && let Some(j) = arr.split_for(&current[0]) {
                let region = current.pop().expect("a region is one piece");
                match arr.cut_split(region, j) {
                    Split::Parts(Some(plus), Some(minus)) => {
                        for part in [minus, plus] {
                            let touches = |g: usize| {
                                let (_, from) = group(g);
                                arr.touches(&part, plane_of(g), &arr.lines[cuts[from]].q, &arr.lines[cuts[from + 1]].q, ends[g])
                            };
                            // Many groups' tests are lent (T1.25e): each only reads the arrangement.
                            let groups: Vec<usize> = if touched.len() >= LENT_GROUPS {
                                let keep = lent_map(lend, touched.len(), LENT_GROUPS / 2, &|x| touches(touched[x]));
                                touched.iter().zip(keep).filter(|x| x.1).map(|x| *x.0).collect()
                            } else {
                                touched.iter().copied().filter(|&g| touches(g)).collect()
                            };
                            regions.push((vec![part], groups, depth + 1));
                        }
                        continue;
                    }
                    Split::Whole(region, _) | Split::Parts(Some(region), None) | Split::Parts(None, Some(region)) => current.push(region),
                    Split::Parts(None, None) => continue,
                }
            }
            // Each touching group's lines in turn (a trace's wedge plane, then its ends; a run's ends).
            tell(ViewPart::Cut);
            for &g in &touched {
                let (first, from) = group(g);
                for (c, &j) in cuts.iter().enumerate().take(from + 2).skip(first) {
                    if current.is_empty() {
                        break;
                    }
                    let side = corner_sides(&mut sides, stride, c, corner, &arr.lines[j].q, &towards);
                    if side.iter().all(|&x| x >= 0) || side.iter().all(|&x| x <= 0) {
                        continue;
                    }
                    current = arr.cut_by(current, j, false);
                }
            }
            pieces.extend(current);
        }
    }
    if pieces.is_empty() {
        return None;
    }
    tell(ViewPart::Conform);
    conform(&arr, &mut pieces, uses.iter().filter(|(_, n)| **n == 2).map(|(&ab, _)| ab));
    conform_splits(&arr, &mut pieces);

    // Sources: the sides of traces and the runs of silhouette edges; trace edges are walls. The traces and runs whose
    // plane holds a line are found once, with the ends of the first piece edge on it: a plane through the eye that
    // holds two points of a line holds all of it (T1.4d). They are tried in their order.
    tell(ViewPart::Sources);
    let mut label: Vec<(bool, bool, Source)> = vec![(false, false, Source::Unresolved); pieces.len()];
    let mut walls: Vec<Vec<bool>> = pieces.iter().map(|p| vec![false; p.v.len()]).collect();
    let mut holding: Vec<Option<(Vec<usize>, Vec<usize>)>> = vec![None; arr.lines.len()];
    // The traces and runs of each plane group: those that hold a line's edges are its group's (T1.25b). A facet cut by
    // few of them scans its lines, as cheap as grouping them; the two ways find the same.
    let groups = if traces.len() + runs.len() >= GROUPED { Groups::of_lines(&arr.lines) } else { None };
    let by_group = groups.as_ref().and_then(|g| Some((g.sort(traces.iter().map(|t| &t.n))?, g.sort(runs.iter().map(|r| &r.n))?)));
    for piece in &pieces {
        let n = piece.v.len();
        for i in 0..n {
            let (p, q) = (piece.v[i], piece.v[(i + 1) % n]);
            holding[piece.l[i]].get_or_insert_with(|| {
                if let (Some(g), Some((t, r))) = (&groups, &by_group) {
                    let id = g.of[piece.l[i]];
                    return (t[id].clone(), r[id].clone());
                }
                let holds = |m: &Dir| arr.side(p, m) == 0 && arr.side(q, m) == 0;
                ((0..traces.len()).filter(|&x| holds(&traces[x].n)).collect(), (0..runs.len()).filter(|&x| holds(&runs[x].n)).collect())
            });
        }
    }
    // A piece's sources and walls, from its edges alone; many pieces' are lent (T1.25e).
    let source = |k: usize| {
        let piece = &pieces[k];
        let n = piece.v.len();
        let mut label = (false, false, Source::Unresolved);
        let mut walls = vec![false; n];
        for (i, wall) in walls.iter_mut().enumerate() {
            let (p, q) = (piece.v[i], piece.v[(i + 1) % n]);
            let (on_traces, on_runs) = holding[piece.l[i]].as_ref().expect("every line of a piece edge is held");
            // The inner sides of a trace's and a run's ends were found once (`ends`; T1.25d).
            for (t, inner) in on_traces.iter().map(|&x| (&traces[x], ends[x])) {
                if arr.within_sides(p, &t.from, &t.to, inner) && arr.within_sides(q, &t.from, &t.to, inner) {
                    let inside = piece.v.iter().map(|&x| arr.side(x, &t.n)).find(|&s| s != 0).unwrap();
                    if inside == t.hidden {
                        label.1 = true;
                    } else {
                        label.0 = true;
                    }
                    label.2 = Source::Trace;
                    *wall = true;
                }
            }
            for (r, inner) in on_runs.iter().map(|&x| (&runs[x], ends[traces.len() + x])) {
                if arr.within_sides(p, &r.from, &r.to, inner) && arr.within_sides(q, &r.from, &r.to, inner) {
                    if r.visible {
                        label.0 = true;
                    } else {
                        label.1 = true;
                    }
                    if label.2 != Source::Trace {
                        label.2 = Source::Silhouette;
                    }
                }
            }
        }
        (label, walls)
    };
    let sourced: Vec<((bool, bool, Source), Vec<bool>)> =
        if pieces.len() >= LENT_PIECES { lent_map(lend, pieces.len(), LENT_PIECES / 4, &source) } else { (0..pieces.len()).map(source).collect() };
    for (k, (l, w)) in sourced.into_iter().enumerate() {
        label[k] = l;
        walls[k] = w;
    }
    tell(ViewPart::Cells);
    // The directed piece edges by their ends, as a map from them would hold them: of a repeat the last piece edge
    // (T1.25d: a sorted array instead of a map).
    let mut edges: Vec<((usize, usize), (usize, usize))> = pieces
        .iter()
        .enumerate()
        .flat_map(|(k, piece)| {
            let n = piece.v.len();
            (0..n).map(move |i| ((piece.v[i], piece.v[(i + 1) % n]), (k, i)))
        })
        .collect();
    edges.sort_unstable();
    edges.dedup_by(|next, kept| {
        let same = next.0 == kept.0;
        if same {
            *kept = *next;
        }
        same
    });
    let boundary = boundary.keys().map(|pair| (*pair, arr.edge_lines[pair])).collect();
    Some(FacetCells { arr, region, pieces, label, walls, edges, boundary, edge_lines_from, base: 0, groups })
}

/// Joins the pieces of two candidate facets across a shared boundary subsegment where one is the other's other wing
/// for a common owner (docs/mimari/kesin-temas.md "8.") and both are seen through the same region, where their edges
/// overlap with positive length and neither edge is a trace wall (docs/mimari/gorunen-yuzeyler.md "5. Parçanın görünen
/// kısmı", K25, K26). One region gives the owner one seen side, so the edge is not a silhouette for it; no other
/// surface lies between them on the eye's side, since its two sides would be two regions. Their pieces lie on the two
/// sides of the edge's line. Returns the number of joined edge pairs.
fn link(mesh: &Mesh, built: &[FacetCells], parent: &mut [usize]) -> u32 {
    let index: BTreeMap<u32, usize> = built.iter().enumerate().map(|(i, c)| (c.arr.facet, i)).collect();
    let joined: Vec<Vec<(usize, usize)>> = (0..built.len()).map(|i| links_of(mesh, built, &index, i)).collect();
    join_links(joined, parent)
}

/// Joins the pieces of the pairs of every facet, facet by facet in their order (`links_of`): the number of pairs.
fn join_links(joined: Vec<Vec<(usize, usize)>>, parent: &mut [usize]) -> u32 {
    let mut links = 0;
    for (x, y) in joined.into_iter().flatten() {
        union(parent, x, y);
        links += 1;
    }
    links
}

/// The pairs of pieces (by their numbers in the view) that `link` joins across the shared boundary subsegments of
/// built facet i with the facets after it, in the order it joins them (T1.25f: a unit of work per facet).
fn links_of(mesh: &Mesh, built: &[FacetCells], index: &BTreeMap<u32, usize>, i: usize) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let mut others: Vec<u32> = Vec::new();
    {
        let c = &built[i];
        let f = c.arr.facet;
        tell(ViewPart::Link { facet: f });
        for (&ab, &l) in &c.boundary {
            let s = &mesh.segments[&ab];
            others.clear();
            // An open owner's two sides are one region: its wings join only if the eye sees both from one side (the
            // edge is no silhouette for it; docs/mimari/acik-yuzeyler.md "3.").
            let one_side = |x: u32, g: u32| {
                !mesh.open_objects.contains(&x) || mesh.facets[f as usize].side_of(x, c.arr.e) == mesh.facets[g as usize].side_of(x, c.arr.e)
            };
            others.extend(mesh.facets[f as usize].owners.iter().filter_map(|&(x, _)| s.other_wing(&mesh.facets, x, f).filter(|&g| one_side(x, g))));
            others.sort_unstable();
            others.dedup();
            for &g in others.iter().filter(|&&g| g > f) {
                let Some(d) = index.get(&g).map(|&j| &built[j]) else { continue };
                let Some(&m) = d.boundary.get(&ab).filter(|_| d.region == c.region) else { continue };
                let (Some(xs), Some(ys)) = (c.spans(l, ab), d.spans(m, ab)) else { continue };
                let before = |x: &Pt, y: &Pt| along(mesh, c.arr.e, ab, x, y) == Some(std::cmp::Ordering::Less);
                for (k, x0, x1) in &xs {
                    for (k2, y0, y1) in &ys {
                        if before(x0, y1) && before(y0, x1) {
                            pairs.push((c.base + k, d.base + k2));
                        }
                    }
                }
            }
        }
    }
    pairs
}

/// The joins of a view across facets (T1.25f; docs/mimari/gorus-evreleri.md "6.5"): one unit per built facet, the
/// pairs of pieces it joins with the facets after it. A unit only reads the arrangements and the mesh, and its result is
/// a value; the view joins the pairs in the order of the facets.
pub struct LinkJob<'a> {
    mesh: &'a Mesh,
    built: &'a [FacetCells<'a>],
    index: BTreeMap<u32, usize>,
}

impl LinkJob<'_> {
    /// The number of units: the built facets.
    pub fn len(&self) -> usize {
        self.built.len()
    }

    pub fn is_empty(&self) -> bool {
        self.built.is_empty()
    }

    /// The boundary subsegments of facet i: a hint of its cost, for a caller that does the largest first.
    pub fn weight(&self, i: usize) -> usize {
        self.built[i].boundary.len()
    }

    /// The pairs of pieces facet i joins, in order.
    pub fn link(&self, i: usize) -> Vec<(usize, usize)> {
        links_of(self.mesh, self.built, &self.index, i)
    }

    /// Every facet's pairs in order on the calling thread.
    pub fn link_all(&self) -> Vec<Vec<(usize, usize)>> {
        (0..self.len()).map(|i| self.link(i)).collect()
    }
}

/// The visible rings of a facet: the edges of visible pieces without a visible twin, linked end to start; collinear
/// corners dropped. None if no piece is visible.
fn rings(c: &FacetCells, visible: &[bool]) -> Option<VisiblePart> {
    let (arr, mesh) = (&c.arr, c.arr.mesh);
    // The edges without a visible twin, (from, to, line) in the order the pieces give them; then grouped by their start,
    // each start's edges a stack in that order (T1.25f: a sorted array instead of a map of stacks).
    let mut out: Vec<(usize, usize, usize)> = Vec::new();
    for (_, piece) in c.pieces.iter().enumerate().filter(|(k, _)| visible[*k]) {
        let n = piece.v.len();
        for i in 0..n {
            let (p, q) = (piece.v[i], piece.v[(i + 1) % n]);
            let twin = c.edge(q, p).is_some_and(|(k2, _)| visible[k2]);
            if !twin {
                out.push((p, q, piece.l[i]));
            }
        }
    }
    if out.is_empty() {
        return None;
    }
    out.sort_by_key(|e| e.0);
    // The starts ascending, each with the range of its edges and its stack's top.
    let mut starts: Vec<(usize, usize, usize)> = Vec::new();
    for (x, e) in out.iter().enumerate() {
        match starts.last_mut() {
            Some(last) if last.0 == e.0 => last.2 = x + 1,
            _ => starts.push((e.0, x, x + 1)),
        }
    }
    let slot = |p: usize, starts: &[(usize, usize, usize)]| starts.binary_search_by_key(&p, |s| s.0).ok();
    // An edge's name depends on its line alone: the lines that hold an edge are those of its line's plane (T1.25f).
    let mut names: Vec<Option<(PlaneKey, usize)>> = vec![None; arr.lines.len()];
    let mut rings = Vec::new();
    // A start is the least point with an edge left; the points before the last start have none left (T1.25b).
    let mut from = 0;
    while let Some(first) = (from..starts.len()).find(|&x| starts[x].2 > starts[x].1) {
        from = first;
        let start = starts[first].0;
        let mut ring: Vec<(usize, usize)> = Vec::new(); // (point, line of the edge leaving it)
        let mut at = start;
        while let Some(x) = slot(at, &starts).filter(|&x| starts[x].2 > starts[x].1) {
            starts[x].2 -= 1;
            let (_, to, l) = out[starts[x].2];
            ring.push((at, l));
            at = to;
            if at == start {
                break;
            }
        }
        let n = ring.len();
        // An edge lies on every line through both of its ends; it is named by the least mesh-independent key among
        // them, so that a plane coinciding with an inner edge of the facet's triangulation (whose line has no such key)
        // names it whatever the triangulation (docs/mimari/gorunen-yuzeyler.md "5."). Without one it is named by its
        // line: a triangle's edge by the edge's line, any other by the first cut line in its plane, whichever lines cut
        // the triangle it lies in (T1.5b; docs/mimari/gorus-duzenlemesi.md "6.").
        // Each edge's name and the line that gives it: the first line with that name holding the edge, not a split line.
        let keys: Vec<(PlaneKey, usize)> = (0..n)
            .map(|i| {
                let (p, l) = ring[i];
                let q = ring[(i + 1) % n].0;
                *names[l].get_or_insert_with(|| {
                    // The lines that hold the edge, ascending: those of its line's plane group (T1.25b), or found by a
                    // scan where the lines are not grouped.
                    let group: Option<&[usize]> = c.groups.as_ref().map(|g| &g.members[g.of[l]][..]);
                    let holds = |m: usize| !arr.split[m] && (group.is_some() || arr.side(p, &arr.lines[m].q) == 0 && arr.side(q, &arr.lines[m].q) == 0);
                    let every: Vec<usize>;
                    let lines: &[usize] = match group {
                        Some(g) => g,
                        None => {
                            every = (0..arr.lines.len()).collect();
                            &every
                        }
                    };
                    let named = lines.iter().copied().filter(|&m| !matches!(arr.lines[m].key, PlaneKey::Other(_)) && holds(m)).min_by_key(|&m| (arr.lines[m].key, m));
                    let line = named.unwrap_or_else(|| {
                        // A split line names nothing: an edge on it lies on a cut line or a triangle's edge (T1.23).
                        let cut = l < c.edge_lines_from || arr.split[l];
                        let first_of = |below: bool| lines.iter().copied().find(|&m| (m < c.edge_lines_from) == below && holds(m));
                        let first = if cut { first_of(true) } else { None };
                        let first = first.or_else(|| arr.split[l].then(|| first_of(false)).flatten());
                        first.unwrap_or(l)
                    });
                    (arr.lines[line].key, line)
                })
            })
            .collect();
        let mut corners = Vec::new();
        for i in 0..n {
            let (p, l_out) = ring[i];
            let (prev, _) = ring[(i + n - 1) % n];
            let ((key_in, line_in), (key_out, line_out)) = (keys[(i + n - 1) % n], keys[i]);
            if key_in == key_out || arr.side(prev, &arr.lines[l_out].q) == 0 {
                continue;
            }
            let key = match arr.pts[p] {
                Pt::Vertex(v) if let Some((object, index)) = welded(mesh, v) => CornerKey::Vertex { object: arr.global(object), index },
                _ => CornerKey::Planes([key_in.min(key_out), key_in.max(key_out)]),
            };
            // A meeting of lines is placed by the two lines that name its edges, not by the two that met there first: the
            // place is then the same whatever order the lines cut in (T1.23).
            let position = match arr.pts[p] {
                Pt::Vertex(_) => arr.position(p),
                Pt::Cross(..) => arr.point_position(&arr.meeting(&arr.lines[line_in].q, &arr.lines[line_out].q)),
            };
            corners.push(Corner { key, position });
        }
        if corners.len() >= 3 {
            let first = (0..corners.len()).min_by_key(|&i| corners[i].key).unwrap();
            corners.rotate_left(first);
            rings.push(corners);
        }
    }
    rings.sort_by_key(|r| r[0].key);
    let mut owners = owner_sides(mesh, arr.facet, arr.e);
    if arr.ids.is_some() {
        owners.iter_mut().for_each(|x| x.0 = arr.global(x.0));
        owners.sort_unstable();
    }
    (!rings.is_empty()).then_some(VisiblePart { facet: arr.facet, rings, owners })
}

/// The wedges of a view (T1.1a; docs/mimari/paralellik.md P1): one per silhouette of its flood. A wedge only reads
/// the mesh and the flood, and its result is a value (`Wedge`), so a caller may trace them on threads of its own, each
/// with its own workspace, in any order; the view takes them back in the order of the silhouettes
/// (`PartView::view_with`). The core starts no thread.
pub struct WedgeJob<'a> {
    mesh: &'a Mesh,
    camera: &'a Camera,
    flood: &'a CameraView,
    /// The candidates' triangles in a box tree, built once for the view (T1.10b); None for the path without it.
    index: Option<&'a SectionIndex>,
    /// The view is cut after the wedges' candidate sections (`ViewPhase::Sections`).
    setup_only: bool,
}

impl WedgeJob<'_> {
    /// The number of wedges: the silhouettes of the flood.
    pub fn len(&self) -> usize {
        self.flood.silhouettes().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The wedge of silhouette i, traced in a workspace of the calling thread.
    pub fn trace(&self, workspace: &mut WedgeFlood, i: usize) -> Result<Wedge, MeshError> {
        tell(ViewPart::Wedge);
        workspace.wedge(self.mesh, self.camera, self.flood, &self.flood.silhouettes()[i], self.index, self.setup_only)
    }

    /// Every wedge in order on the calling thread; the first error ends it.
    pub fn trace_all(&self, workspace: &mut WedgeFlood) -> Result<Vec<Wedge>, MeshError> {
        (0..self.len()).map(|i| self.trace(workspace, i)).collect()
    }
}

/// The arrangements of a view (T1.1c): one per candidate facet of its flood, cut by the traces on it and the runs of
/// its silhouette edges. An arrangement only reads the mesh, the flood and the wedges' traces and runs, and its result
/// is a value (`Arranged`), so a caller may cut them on threads of its own in any order; the view takes them back in
/// the order of the candidates.
pub struct ArrangementJob<'a> {
    mesh: &'a Mesh,
    camera: &'a Camera,
    flood: &'a CameraView,
    /// The traces by facet and the runs by front, sorted.
    traces: &'a [Trace],
    runs: &'a [EdgeRun],
    split: bool,
}

/// The arrangement of one candidate facet (`ArrangementJob::cut`): its pieces with their cells and trace segments, the
/// joins of its pieces across edges that are not traces, and the number of traces on it. Nothing if no piece lies in
/// the frustum.
pub struct Arranged<'a> {
    traces: u32,
    cut: Option<Cut<'a>>,
}

struct Cut<'a> {
    cells: FacetCells<'a>,
    shown: Vec<Cell>,
    segments: Vec<TraceSegment>,
    /// Pairs of its pieces joined, in the order the single thread view joins them.
    joins: Vec<(usize, usize)>,
}

/// The items of a slice sorted by facet that belong to facet f.
fn of<T>(items: &[T], f: u32, key: impl Fn(&T) -> u32) -> &[T] {
    let lo = items.partition_point(|x| key(x) < f);
    let hi = items.partition_point(|x| key(x) <= f);
    &items[lo..hi]
}

impl<'a> ArrangementJob<'a> {
    /// The number of arrangements: the candidates of the flood.
    pub fn len(&self) -> usize {
        self.flood.candidates().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The lines that cut candidate i besides its edges and the frustum: three per trace, two per run (a hint of its
    /// cost, for a caller that cuts the largest first).
    pub fn weight(&self, i: usize) -> usize {
        let f = self.flood.candidates()[i];
        3 * of(self.traces, f, |t| t.facet).len() + 2 * of(self.runs, f, |r| r.front).len()
    }

    /// The arrangement of candidate i (docs/mimari/gorunen-yuzeyler.md "5. Parçanın görünen kısmı").
    pub fn cut(&self, i: usize) -> Arranged<'a> {
        self.cut_lent(i, &Alone)
    }

    /// `cut`, a large facet lending the parts of its work that only read it (`Lend`; T1.25e): the same arrangement.
    pub fn cut_lent(&self, i: usize, lend: &dyn Lend) -> Arranged<'a> {
        let (mesh, f) = (self.mesh, self.flood.candidates()[i]);
        let traces = of(self.traces, f, |t| t.facet);
        let runs = of(self.runs, f, |r| r.front);
        let region = self.flood.region(f).expect("a candidate has a region");
        let viewer = Viewer { e: self.flood.eye().pos(mesh), frustum: &self.camera.frustum, ids: None, split: self.split };
        arrange(mesh, &viewer, f, region, traces, runs, lend)
    }
}

/// The arrangement of candidate facet f seen through `region`, cut by its traces and the runs of its silhouette edges
/// (`ArrangementJob::cut`), with the joins of its pieces across its edges that are not trace walls.
fn arrange<'a>(mesh: &'a Mesh, viewer: &Viewer<'a>, f: u32, region: u32, traces: &[Trace], runs: &[EdgeRun], lend: &dyn Lend) -> Arranged<'a> {
    let triangles = mesh.facets[f as usize].triangles.len() as u32;
    tell(ViewPart::Arrangement { facet: f, triangles, groups: (traces.len() + runs.len()) as u32 });
    tell(ViewPart::Setup);
    let Some(c) = cut(mesh, viewer, f, region, traces, runs, lend) else {
        tell(ViewPart::Arranged { pieces: 0, points: 0, lines: 0, splits: 0 });
        return Arranged { traces: traces.len() as u32, cut: None };
    };
    // The joins in the order of the edges; many edges' are lent (T1.25e).
    let join = |e: usize| {
        let ((p, q), (k, i)) = c.edges[e];
        c.edge(q, p).filter(|&(k2, i2)| !c.walls[k][i] && !c.walls[k2][i2]).map(|(k2, _)| (k, k2))
    };
    let joins: Vec<(usize, usize)> = if c.edges.len() >= LENT_POINTS {
        lent_map(lend, c.edges.len(), LENT_POINTS / 4, &join).into_iter().flatten().collect()
    } else {
        (0..c.edges.len()).filter_map(join).collect()
    };
    // A point's position and direction are found once, whichever pieces it is a corner of (T1.25d); many points' are
    // lent (T1.25e).
    let mut at: Vec<Option<([f64; 3], [f64; 3])>> = if c.arr.pts.len() >= LENT_POINTS {
        lent_map(lend, c.arr.pts.len(), LENT_POINTS / 4, &|x| {
            let position = c.arr.position(x);
            Some((position, c.arr.ray(&position)))
        })
    } else {
        vec![None; c.arr.pts.len()]
    };
    let shown = c
        .pieces
        .iter()
        .map(|piece| {
            // A line once: the edges of a piece on one line follow each other (T1.5c).
            let mut lines: Vec<(usize, i32)> = piece.l.iter().copied().zip(piece.s.iter().copied()).collect();
            lines.dedup_by_key(|x| x.0);
            if lines.len() > 1 && lines[0].0 == lines[lines.len() - 1].0 {
                lines.pop();
            }
            let planes = lines.into_iter().map(|(l, s)| (c.arr.lines[l].q.clone(), s)).collect();
            let (corners, rays) = piece
                .v
                .iter()
                .map(|&x| {
                    *at[x].get_or_insert_with(|| {
                        let position = c.arr.position(x);
                        (position, c.arr.ray(&position))
                    })
                })
                .unzip();
            Cell { facet: f, planes, visible: false, source: Source::Unresolved, corners, rays }
        })
        .collect();
    let segments = traces
        .iter()
        .map(|t| TraceSegment { facet: f, ends: [&t.from, &t.to].map(|m| c.arr.point_position(&c.arr.meeting(&t.n, m))) })
        .collect();
    let (pieces, points, lines, splits) = (c.pieces.len(), c.arr.pts.len(), c.arr.lines.len(), c.arr.splits);
    tell(ViewPart::Arranged { pieces: pieces as u32, points: points as u32, lines: lines as u32, splits: splits as u32 });
    Arranged { traces: traces.len() as u32, cut: Some(Cut { cells: c, shown, segments, joins }) }
}

/// What a caller does for a view (`PartView::view_with`): it sorts the candidates by the cover, traces the wedges and
/// cuts the arrangements, each unit on any of its threads, and gives the results back in order. The core starts no
/// thread (T1.1, T1.11b).
pub trait ViewWork {
    /// The cover's verdict on every candidate in their order (`CoverJob`); `own` is the flood's own scratch, for the
    /// calling thread. By default all on the calling thread.
    fn covers(&mut self, job: &CoverJob, own: &mut CoverScratch) -> Vec<Sorted> {
        job.sort_all(own)
    }

    /// The wedge of every silhouette in their order, with the error of the first that fails in that order; `own` is
    /// the view's own workspace, for the calling thread.
    fn wedges(&mut self, job: &WedgeJob, own: &mut WedgeFlood) -> Result<Vec<Wedge>, MeshError>;

    /// The arrangement of every candidate in their order.
    fn arrangements<'a>(&mut self, job: &ArrangementJob<'a>) -> Vec<Arranged<'a>>;

    /// The rings of every arranged facet in their order (`RingJob`; T1.25d). By default all on the calling thread.
    fn rings(&mut self, job: &RingJob) -> Vec<Option<VisiblePart>> {
        job.ring_all()
    }

    /// The joins of every built facet in their order (`LinkJob`; T1.25f). By default all on the calling thread.
    fn links(&mut self, job: &LinkJob) -> Vec<Vec<(usize, usize)>> {
        job.link_all()
    }

    /// The silhouette edges of every front of the flood in their order (`SilhouetteJob`; T1.25f). By default all on the
    /// calling thread.
    fn silhouettes(&mut self, job: &SilhouetteJob) -> Vec<FrontEdges> {
        job.front_all()
    }
}

/// The rings of a view (T1.25d; docs/mimari/gorus-evreleri.md "6.3"): one per arranged facet, from its pieces and their
/// visibility. A facet's rings only read its arrangement and the labels, and their result is a value, so a caller may
/// find them on threads of its own in any order; the view takes them back in the order of the facets.
pub struct RingJob<'a> {
    built: &'a [FacetCells<'a>],
    /// Whether each cell of the view is visible, facet by facet.
    visible: &'a [bool],
}

impl RingJob<'_> {
    /// The number of units: the arranged facets.
    pub fn len(&self) -> usize {
        self.built.len()
    }

    pub fn is_empty(&self) -> bool {
        self.built.is_empty()
    }

    /// The pieces of facet i: a hint of its cost, for a caller that does the largest first.
    pub fn weight(&self, i: usize) -> usize {
        self.built[i].pieces.len()
    }

    /// The visible part of facet i; None if no piece of it is visible.
    pub fn ring(&self, i: usize) -> Option<VisiblePart> {
        let c = &self.built[i];
        tell(ViewPart::Ring { facet: c.arr.facet });
        rings(c, &self.visible[c.base..c.base + c.pieces.len()])
    }

    /// Every facet's in order on the calling thread.
    pub fn ring_all(&self) -> Vec<Option<VisiblePart>> {
        (0..self.len()).map(|i| self.ring(i)).collect()
    }
}

/// The work of a view on the calling thread alone, in order.
pub struct OneThread;

impl ViewWork for OneThread {
    fn wedges(&mut self, job: &WedgeJob, own: &mut WedgeFlood) -> Result<Vec<Wedge>, MeshError> {
        job.trace_all(own)
    }

    fn arrangements<'a>(&mut self, job: &ArrangementJob<'a>) -> Vec<Arranged<'a>> {
        (0..job.len()).map(|i| job.cut(i)).collect()
    }
}

/// Reusable workspace of a camera view: the flood, the wedges, the sight walker for witness rays, and the results.
pub struct PartView {
    camera: CameraView,
    wedge: WedgeFlood,
    index: SectionIndex,
    indexed: bool,
    split: bool,
    sight: Visibility,
    traces: Vec<Trace>,
    runs: Vec<EdgeRun>,
    cells: Vec<Cell>,
    parts: Vec<VisiblePart>,
    trace_segments: Vec<TraceSegment>,
}

impl PartView {
    pub fn new(seed: u64) -> Self {
        Self {
            camera: CameraView::new(seed),
            wedge: WedgeFlood::new(seed),
            index: SectionIndex::default(),
            indexed: true,
            split: true,
            sight: Visibility::new(seed),
            traces: Vec::new(),
            runs: Vec::new(),
            cells: Vec::new(),
            parts: Vec::new(),
            trace_segments: Vec::new(),
        }
    }

    /// What the floods of the views carry from now on (`CameraView::set_cones`): cones of a representation
    /// (`Cones::DEFAULT` in every view), or None for the frustum flood (a measurement and oracle path; T1.9).
    pub fn set_cones(&mut self, cones: Option<Cones>) {
        self.camera.set_cones(cones);
    }

    /// Whether the floods of the views sort their candidates by the cover (`CameraView::set_cover`; on in every view,
    /// T1.11b; off, the flood of T1.9, a measurement and oracle path).
    pub fn set_cover(&mut self, on: bool) {
        self.camera.set_cover(on);
    }

    /// Whether the wedges find their candidate sections through the view's index from now on (T1.10b; on in every
    /// view; off, every wedge looks at every candidate triangle: a measurement and oracle path). The view is the same.
    pub fn set_index(&mut self, on: bool) {
        self.indexed = on;
    }

    /// Whether the arrangements split a triangle that many traces touch into regions from now on (T1.23; on in every
    /// view; off, every touching trace cuts the whole triangle: the oracle path). The visible parts are the same; the
    /// cells are not.
    pub fn set_splits(&mut self, on: bool) {
        self.split = on;
    }

    /// The flood of the last view (candidates, silhouettes, eye side set).
    pub fn flood(&self) -> &CameraView {
        &self.camera
    }

    /// The cells of the last view, facet by facet.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// The visible parts of the last view, by facet.
    pub fn parts(&self) -> &[VisiblePart] {
        &self.parts
    }

    /// The traces of the last view on candidate facets with a piece in the frustum, facet by facet.
    pub fn traces(&self) -> &[TraceSegment] {
        &self.trace_segments
    }

    /// The visible parts of the facets a camera sees (docs/mimari/gorunen-yuzeyler.md "5. Parçanın görünen kısmı"):
    /// the frustum flood, the wedge of every silhouette, every candidate facet's arrangement, the components of cells
    /// joined within facets and across shared non-silhouette edges, their labels (a witness ray only for a component
    /// without a source or with conflicting ones), and the rings. Errors are the flood's, the wedges' and the witness
    /// walks'.
    pub fn view(&mut self, mesh: &Mesh, camera: &Camera) -> Result<ViewStats, MeshError> {
        self.view_until(mesh, camera, ViewPhase::Rings)
    }

    /// The view up to a phase and with it, for a caller that times the phases by the differences (the core reads no
    /// clock; docs/mimari/gorus-hizi.md). Short of the last phase the view holds no parts, and `Sections` runs the
    /// wedges' setups alone (no runs, no traces). The wedges are traced in order with the view's own workspace.
    pub fn view_until(&mut self, mesh: &Mesh, camera: &Camera, last: ViewPhase) -> Result<ViewStats, MeshError> {
        self.view_with(mesh, camera, last, &mut OneThread)
    }

    /// The view with its independent units done by the caller (T1.1; docs/mimari/paralellik.md P1): the flood; the
    /// wedges of its silhouettes (`ViewWork::wedges`, given the job and the view's own workspace), taken back in the
    /// order of the silhouettes; the arrangements of the candidates (`ViewWork::arrangements`), taken back in the order
    /// of the candidates; then the joins across facets, the labels and the rings. A caller with threads spreads the
    /// jobs over them (`WedgeJob`, `ArrangementJob`); `view_until` does them on the calling thread (`OneThread`).
    /// Either way the view is the same: every unit is a value, and the traces, runs, cells and joins are gathered in the
    /// order of the single thread view. The work is taken as a trait object, so that the view is compiled once whoever
    /// calls it.
    pub fn view_with(
        &mut self,
        mesh: &Mesh,
        camera: &Camera,
        last: ViewPhase,
        work: &mut dyn ViewWork,
    ) -> Result<ViewStats, MeshError> {
        let view = self.view_parts(mesh, camera, last, work);
        tell(ViewPart::Done);
        view
    }

    /// `view_with` but for the probe's last part.
    fn view_parts(&mut self, mesh: &Mesh, camera: &Camera, last: ViewPhase, work: &mut dyn ViewWork) -> Result<ViewStats, MeshError> {
        let flood = self.camera.flood_with(mesh, camera, work)?;
        let mut stats = ViewStats { flood, ..ViewStats::default() };
        self.traces.clear();
        self.runs.clear();
        self.cells.clear();
        self.parts.clear();
        self.trace_segments.clear();
        if last == ViewPhase::Flood {
            return Ok(stats);
        }
        // The candidates' triangles in a box tree, once for every wedge (T1.10b; docs/mimari/kesit-dizini.md "3.").
        tell(ViewPart::Index);
        if self.indexed {
            self.index.build(mesh, self.camera.candidates().iter().copied());
        }
        let index = self.indexed.then_some(&self.index);
        let job = WedgeJob { mesh, camera, flood: &self.camera, index, setup_only: last == ViewPhase::Sections };
        tell(ViewPart::Wedges);
        let traced = work.wedges(&job, &mut self.wedge)?;
        tell(ViewPart::Traces);
        let mut gathered = Gathered::default();
        assert_eq!(traced.len(), job.len(), "a wedge for every silhouette");
        for (sil, wedge) in self.camera.silhouettes().iter().zip(&traced) {
            let s = &wedge.stats;
            stats.wedges += 1;
            stats.beams += s.beams as u64;
            stats.beyond += s.beyond as u64;
            stats.pruned += s.pruned as u64;
            stats.pieces += s.pieces as u64;
            stats.examined += s.examined as u64;
            stats.sections += s.sections as u64;
            if !wedge.runs.iter().any(|r| r.label != Label::Hidden) {
                stats.blind_wedges += 1;
                stats.blind_beams += s.beams as u64;
            }
            let (n, hidden) = (&wedge.normal, wedge.hidden);
            let key = edge_key(mesh, sil.ends[0], sil.ends[1], sil.segment);
            let region = self.camera.region(sil.front).expect("the front of a silhouette is a candidate");
            for r in &wedge.runs {
                // The front's cells beside s are seen by the rays just on its side of the wedge plane; if those reach
                // s from another region they see s's other facet there, not the front (K26), and if they were cut
                // before s, nothing (docs/mimari/kesin-temas.md "8.").
                let visible = r.label != Label::Hidden && r.front == Some(region);
                self.runs.push(EdgeRun { front: sil.front, n: n.clone(), from: r.from.m.clone(), to: r.to.m.clone(), visible });
                let on: &[u32] = match &r.label {
                    Label::Visible(Beyond::Facet(g)) => std::slice::from_ref(g),
                    _ => &[],
                };
                for &g in on {
                    let trace = Trace { facet: g, n: n.clone(), key, from: r.from.m.clone(), to: r.to.m.clone(), hidden };
                    if hidden != 0 {
                        gathered.push(&mut self.traces, 0, trace);
                    }
                }
            }
        }
        if last <= ViewPhase::Wedges {
            return Ok(stats);
        }
        self.traces.sort_by_key(|t| t.facet);
        self.runs.sort_by_key(|r| r.front);

        // Pieces of every candidate facet, joined within the facet across every edge that is not a trace.
        let job = ArrangementJob { mesh, camera, flood: &self.camera, traces: &self.traces, runs: &self.runs, split: self.split };
        tell(ViewPart::Arrangements);
        let arranged = work.arrangements(&job);
        tell(ViewPart::Gather);
        assert_eq!(arranged.len(), job.len(), "an arrangement for every candidate");
        let mut built: Vec<FacetCells> = Vec::new();
        let mut parent: Vec<usize> = Vec::new();
        for a in arranged {
            stats.traces += a.traces;
            let Some(Cut { mut cells, shown, segments, joins }) = a.cut else { continue };
            cells.base = parent.len();
            parent.extend(cells.base..cells.base + cells.pieces.len());
            for (k, k2) in joins {
                union(&mut parent, cells.base + k, cells.base + k2);
            }
            self.cells.extend(shown);
            self.trace_segments.extend(segments);
            built.push(cells);
        }
        if last == ViewPhase::Arrangements {
            return Ok(stats);
        }
        let job = LinkJob { mesh, built: &built, index: built.iter().enumerate().map(|(i, c)| (c.arr.facet, i)).collect() };
        let joined = work.links(&job);
        assert_eq!(joined.len(), job.len(), "the joins of every built facet");
        stats.links = join_links(joined, &mut parent);
        if last == ViewPhase::Links {
            return Ok(stats);
        }

        // Labels by component.
        tell(ViewPart::Labels);
        let label: Vec<(bool, bool, Source)> = built.iter().flat_map(|c| c.label.iter().copied()).collect();
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for k in 0..parent.len() {
            groups.entry(find_root(&mut parent, k)).or_default().push(k);
        }
        stats.components = groups.len() as u32;
        for members in groups.values() {
            let vis = members.iter().any(|&k| label[k].0);
            let hid = members.iter().any(|&k| label[k].1);
            let first = || members.iter().map(|&k| label[k].2).find(|s| *s != Source::Unresolved).unwrap();
            let decided = match (vis, hid) {
                (true, false) => Some((true, first())),
                (false, true) => Some((false, first())),
                (true, true) => {
                    stats.conflicts += 1;
                    None
                }
                (false, false) => None,
            };
            let decided = match decided {
                Some(d) => d,
                None => {
                    // The witness: the pieces by decreasing size until one gives an answer.
                    tell(ViewPart::Witnesses);
                    let mut order = members.clone();
                    order.sort_by(|&a, &b| area(&self.cells[b].rays).total_cmp(&area(&self.cells[a].rays)));
                    let mut answer = None;
                    for &k in order.iter().take(4) {
                        stats.witnesses += 1;
                        let cell = &self.cells[k];
                        if let Some(v) = witness(&mut self.sight, mesh, *self.camera.eye(), cell.facet, &cell.planes, &cell.rays)? {
                            answer = Some(v);
                            break;
                        }
                    }
                    tell(ViewPart::Labels);
                    match answer {
                        Some(v) => (v, Source::Witness),
                        None => {
                            stats.unresolved += 1;
                            (false, Source::Unresolved)
                        }
                    }
                }
            };
            for &k in members {
                self.cells[k].visible = decided.0;
                self.cells[k].source = decided.1;
            }
        }

        if last == ViewPhase::Labels {
            return Ok(stats);
        }
        let visible: Vec<bool> = self.cells.iter().map(|x| x.visible).collect();
        let job = RingJob { built: &built, visible: &visible };
        let found = work.rings(&job);
        assert_eq!(found.len(), job.len(), "the rings of every arranged facet");
        self.parts.extend(found.into_iter().flatten());
        self.parts.sort_by_key(|p| p.facet);
        stats.cells = self.cells.len() as u32;
        stats.visible_facets = self.parts.len() as u32;
        Ok(stats)
    }

    /// The witness verdict for cell k of the last view (for tests): Some(visible) or None if no witness ray could be
    /// built.
    pub fn witness(&mut self, mesh: &Mesh, k: usize) -> Result<Option<bool>, MeshError> {
        let Self { sight, cells, camera, .. } = self;
        let cell = &cells[k];
        witness(sight, mesh, *camera.eye(), cell.facet, &cell.planes, &cell.rays)
    }
}

/// The angular size of a cell from the unit directions of its corners (a planar estimate).
fn area(rays: &[[f64; 3]]) -> f64 {
    let mut a = 0.0;
    for i in 1..rays.len().saturating_sub(1) {
        let u = [0, 1, 2].map(|k| rays[i][k] - rays[0][k]);
        let v = [0, 1, 2].map(|k| rays[i + 1][k] - rays[0][k]);
        let c = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        a += (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    }
    a
}

/// A witness ray for a cell (docs/mimari/gorunen-yuzeyler.md "5. Parçanın görünen kısmı"): an integer direction d
/// from the eye e, walked to the farthest grid point b = e + λd of the cube, which must lie beyond the facet's plane
/// and whose direction from the eye must lie strictly inside the cell (checked exactly). A deep eye has no grid
/// point at e + λd: b is laid off from the grid point at the eye's cell and the direction b - e is the one checked.
/// The cell is visible iff the walk's first surface crossing (K26) is at a face of the facet. None if no such
/// direction is found or the cut is at an edge or a vertex. The walk starts at the eye as the flood took it: a vertex
/// or a free eye's grid point (docs/mimari/gezer-kamera.md "2.").
fn witness(sight: &mut Visibility, mesh: &Mesh, eye: Eye, f: u32, planes: &[(Dir, i32)], rays: &[[f64; 3]]) -> Result<Option<bool>, MeshError> {
    let at = eye.pos(mesh);
    let e = at.near();
    let mut c = [0.0f64; 3];
    for r in rays {
        (0..3).for_each(|k| c[k] += r[k]);
    }
    let m = c.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    if m.is_nan() || m <= 0.0 {
        return Ok(None);
    }
    let record = &mesh.facets[f as usize];
    let ahead = -record.side(at);
    for bits in [24, 32, 39] {
        let scale = (1i64 << bits) as f64 / m;
        let d = c.map(|x| (x * scale).round() as i64);
        let lambda = (0..3)
            .filter(|&k| d[k] != 0)
            .map(|k| if d[k] > 0 { (S - e[k]) / d[k] } else { e[k] / -d[k] })
            .min()
            .unwrap_or(0);
        if lambda < 1 {
            continue;
        }
        let b = [0, 1, 2].map(|k| e[k] + lambda * d[k]);
        let towards = Dir::between(at, &b);
        if !planes.iter().all(|(q, s)| q.dot_sign(&towards) == *s) {
            continue;
        }
        // Beyond the facet's plane: b strictly on the side of it that the eye's directions reach.
        if ahead == 0 || record.side(&b) != ahead {
            continue;
        }
        match sight.sight(mesh, eye, Endpoint::Point(b))?.blocker {
            Some(Blocker::Surface { at: WalkEvent::Face { mark, along: false, .. }, .. }) => return Ok(Some(mark == f as i32)),
            _ => continue,
        }
    }
    Ok(None)
}

/// A visible part through the membranes (T1.6b3; docs/mimari/sahne-hucreleri.md "6.7"): as `VisiblePart`, its facet by
/// id with its home and its record in the home's mesh, its owners and corner keys by global ids.
#[derive(Clone, Debug, PartialEq)]
pub struct SectorPart {
    pub id: FacetId,
    pub home: u32,
    pub facet: u32,
    pub rings: Vec<Vec<Corner>>,
    pub owners: Vec<(u32, bool)>,
}

/// Sizes of a view through the membranes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectorViewStats {
    pub flood: SectorFloodStats,
    pub wedges: u32,
    /// The wedges' beams moved, the ghosts among them, and their handovers (`SectorWedgeStats`).
    pub beams: u64,
    pub ghosts: u64,
    pub handed: u64,
    pub traces: u32,
    pub cells: u32,
    pub visible_facets: u32,
    pub links: u32,
    pub components: u32,
    /// Components whose labels disagree; witness rays walked through the cells ("6.6") for these and the components
    /// without a label; components no witness ray could decide (taken as hidden).
    pub conflicts: u32,
    pub witnesses: u32,
    pub unresolved: u32,
}

/// The wedges of a view through the membranes: one per silhouette of its flood, each a value (`SectorFlood::wedge`).
pub struct SectorWedgeJob<'a> {
    cells: &'a [SectorMesh<'a>],
    flood: &'a SectorFlood,
    /// The candidates' triangles by home, built once for the view (T1.10b); None for the path without it.
    index: Option<&'a [SectionIndex]>,
}

impl SectorWedgeJob<'_> {
    /// The number of wedges: the silhouettes of the flood.
    pub fn len(&self) -> usize {
        self.flood.silhouettes().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The wedge of silhouette i, traced in a workspace of the calling thread.
    pub fn trace(&self, workspace: &mut WedgeFlood, i: usize) -> Result<SectorWedge, MeshError> {
        self.flood.wedge_with(self.cells, self.index, i, workspace)
    }

    /// Every wedge in order on the calling thread; the first error ends it.
    pub fn trace_all(&self, workspace: &mut WedgeFlood) -> Result<Vec<SectorWedge>, MeshError> {
        (0..self.len()).map(|i| self.trace(workspace, i)).collect()
    }
}

/// The arrangements of a view through the membranes (docs/mimari/sahne-hucreleri.md "6.7"): one per candidate, in the
/// mesh of its component's home, cut by the traces on it and the runs of its silhouette edges; each a value.
pub struct SectorArrangementJob<'a> {
    cells: &'a [SectorMesh<'a>],
    eye: &'a Point,
    frustum: &'a Frustum,
    candidates: &'a [SectorCandidate],
    /// Per home, its traces by facet and its runs by front, sorted.
    traces: &'a [Vec<Trace>],
    runs: &'a [Vec<EdgeRun>],
    split: bool,
}

impl<'a> SectorArrangementJob<'a> {
    /// The number of arrangements: the candidates of the flood.
    pub fn len(&self) -> usize {
        self.candidates.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The lines that cut candidate i besides its edges and the frustum (`ArrangementJob::weight`).
    pub fn weight(&self, i: usize) -> usize {
        let c = &self.candidates[i];
        let h = c.home as usize;
        3 * of(&self.traces[h], c.facet, |t| t.facet).len() + 2 * of(&self.runs[h], c.facet, |r| r.front).len()
    }

    /// The arrangement of candidate i in its home's mesh, its keys by global ids.
    pub fn cut(&self, i: usize) -> Arranged<'a> {
        let c = &self.candidates[i];
        let (h, f) = (c.home as usize, c.facet);
        let cell = &self.cells[h];
        let viewer = Viewer { e: Pos::Grid(self.eye), frustum: self.frustum, ids: Some(cell.ids), split: self.split };
        arrange(cell.mesh, &viewer, f, c.region, of(&self.traces[h], f, |t| t.facet), of(&self.runs[h], f, |r| r.front), &Alone)
    }
}

/// What a caller does for a view through the membranes (`SectorView::view_with`; docs/mimari/sahne-hucreleri.md
/// "6.8"): it traces the wedges and cuts the arrangements, each unit on any of its threads, and gives the results back
/// in order. The core starts no thread.
pub trait SectorWork {
    /// The cover's verdict on every candidate in their order (`CoverJob`, its candidates from the cells' meshes; T1.11c);
    /// `own` is the flood's own scratch, for the calling thread. By default all on the calling thread.
    fn covers(&mut self, job: &CoverJob, own: &mut CoverScratch) -> Vec<Sorted> {
        job.sort_all(own)
    }

    /// The wedge of every silhouette in their order, with the error of the first that fails in that order; `own` is
    /// the view's own workspace, for the calling thread.
    fn wedges(&mut self, job: &SectorWedgeJob, own: &mut WedgeFlood) -> Result<Vec<SectorWedge>, MeshError>;

    /// The arrangement of every candidate in their order.
    fn arrangements<'a>(&mut self, job: &SectorArrangementJob<'a>) -> Vec<Arranged<'a>>;
}

impl SectorWork for OneThread {
    fn wedges(&mut self, job: &SectorWedgeJob, own: &mut WedgeFlood) -> Result<Vec<SectorWedge>, MeshError> {
        job.trace_all(own)
    }

    fn arrangements<'a>(&mut self, job: &SectorArrangementJob<'a>) -> Vec<Arranged<'a>> {
        (0..job.len()).map(|i| job.cut(i)).collect()
    }
}

/// Reusable workspace of a view through the membranes (T1.6b3; docs/mimari/sahne-hucreleri.md "6."): the flood, the
/// wedges' workspace, the walker of the witness rays, the traces and runs by home, and the results: the cells with the
/// home of each, the trace segments with theirs, the visible parts.
pub struct SectorView {
    flood: SectorFlood,
    wedge: WedgeFlood,
    index: Vec<SectionIndex>,
    indexed: bool,
    split: bool,
    walker: Walker,
    traces: Vec<Vec<Trace>>,
    runs: Vec<Vec<EdgeRun>>,
    cells: Vec<Cell>,
    homes: Vec<u32>,
    segments: Vec<(u32, TraceSegment)>,
    parts: Vec<SectorPart>,
}

impl SectorView {
    pub fn new(seed: u64) -> Self {
        Self {
            flood: SectorFlood::new(seed),
            wedge: WedgeFlood::new(seed),
            index: Vec::new(),
            indexed: true,
            split: true,
            walker: Walker::new(seed),
            traces: Vec::new(),
            runs: Vec::new(),
            cells: Vec::new(),
            homes: Vec::new(),
            segments: Vec::new(),
            parts: Vec::new(),
        }
    }

    /// What the cells' floods carry from now on (`SectorFlood::set_cones`).
    pub fn set_cones(&mut self, cones: Option<Cones>) {
        self.flood.set_cones(cones);
    }

    /// Whether the gates hand their cones over from now on (`SectorFlood::set_hand_over`).
    pub fn set_hand_over(&mut self, hand_over: bool) {
        self.flood.set_hand_over(hand_over);
    }

    /// Whether the joined candidates are sorted by the cover from now on (`SectorFlood::set_cover`; T1.11c).
    pub fn set_cover(&mut self, on: bool) {
        self.flood.set_cover(on);
    }

    /// Whether the wedges find their candidate sections through the view's index by home from now on (T1.10b; as
    /// `PartView::set_index`).
    pub fn set_index(&mut self, on: bool) {
        self.indexed = on;
    }

    /// Whether the arrangements split crowded triangles into regions from now on (T1.23; as `PartView::set_splits`).
    pub fn set_splits(&mut self, on: bool) {
        self.split = on;
    }

    /// The flood of the last view.
    pub fn flood(&self) -> &SectorFlood {
        &self.flood
    }

    /// The cells of the last view, home by home and facet by facet; a cell's facet is a record of its home's mesh.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// The home of each cell of the last view, in the order of `cells`: the cell of the split whose mesh holds the
    /// cell's facet.
    pub fn homes(&self) -> &[u32] {
        &self.homes
    }

    /// The trace segments of the last view, for display, each with its home: a segment's facet is a record of its
    /// home's mesh.
    pub fn traces(&self) -> &[(u32, TraceSegment)] {
        &self.segments
    }

    /// The visible parts of the last view, by facet id.
    pub fn parts(&self) -> &[SectorPart] {
        &self.parts
    }

    /// `view_with` on the calling thread.
    pub fn view(&mut self, ledger: &Ledger, cells: &[SectorMesh], eye: &Point, frustum: &Frustum) -> Result<SectorViewStats, MeshError> {
        self.view_with(ledger, cells, eye, frustum, &mut OneThread)
    }

    /// The visible parts of a split scene from the grid point `eye` (docs/mimari/sahne-hucreleri.md "6."): the flood
    /// through the membranes (`SectorFlood::flood`); the wedge of each of its silhouettes (`SectorWork::wedges`); their
    /// traces and runs, each on its facet in the mesh of the facet's home ("6.7"); the arrangement of each candidate in
    /// its home (`SectorWork::arrangements`); the joins across facets within each home (a link is between two wings of
    /// one owner: one component, one home); the labels by component; the rings, with facets by id and owners and keys
    /// by global ids. A component without a label or with conflicting ones is decided by a witness ray through the
    /// cells ("6.6"; `SectorFlood::first_cut`), as in a single mesh (`PartView::view_with`). Every unit is a value and
    /// the results are gathered in the order of the silhouettes, the candidates and the homes, so the view does not
    /// depend on the threads. Errors are the flood's, the wedges' and the witness walks'.
    pub fn view_with(&mut self, ledger: &Ledger, cells: &[SectorMesh], eye: &Point, frustum: &Frustum, work: &mut dyn SectorWork) -> Result<SectorViewStats, MeshError> {
        let Self { flood, wedge, index, indexed, split, walker, traces, runs, cells: shown, homes, segments, parts } = self;
        shown.clear();
        homes.clear();
        segments.clear();
        parts.clear();
        let mut stats = SectorViewStats { flood: flood.flood_with(ledger, cells, eye, frustum, work)?, ..SectorViewStats::default() };
        let n = cells.len();
        traces.resize_with(n, Vec::new);
        traces.iter_mut().for_each(Vec::clear);
        runs.resize_with(n, Vec::new);
        runs.iter_mut().for_each(Vec::clear);
        let flood = &*flood;
        // The candidates' triangles in a box tree per home, once for every wedge (T1.10b; kesit-dizini.md "3.").
        if *indexed {
            index.resize_with(n, SectionIndex::default);
            for (h, x) in index.iter_mut().enumerate() {
                x.build(cells[h].mesh, flood.candidates().iter().filter(|c| c.home as usize == h).map(|c| c.facet));
            }
        }
        let job = SectorWedgeJob { cells, flood, index: indexed.then_some(&index[..n]) };
        let wedges = work.wedges(&job, wedge)?;
        assert_eq!(wedges.len(), job.len(), "a wedge for every silhouette");

        // The traces and runs, each on its facet in the facet's home; a trace on a facet that is no candidate cuts no
        // arrangement.
        let candidates = flood.candidates();
        let find = |id: FacetId| candidates.binary_search_by_key(&id, |c| c.id).ok().map(|i| &candidates[i]);
        let mut gathered = Gathered::default();
        for (s, w) in flood.silhouettes().iter().zip(&wedges) {
            stats.wedges += 1;
            stats.beams += w.stats.beams as u64;
            stats.ghosts += w.stats.ghosts as u64;
            stats.handed += w.stats.handed as u64;
            let front = find(s.front).expect("the front of a silhouette is a candidate");
            for r in &w.runs {
                // As `PartView::view_with`: the front's cells beside s are seen by the rays on its side of the plane.
                let visible = r.label != Label::Hidden && r.front == Some(front.region);
                runs[s.home as usize].push(EdgeRun { front: s.silhouette.front, n: w.normal.clone(), from: r.from.m.clone(), to: r.to.m.clone(), visible });
                if let Label::Visible(Beyond::Facet(g)) = r.label
                    && let Some(c) = find(g)
                {
                    let trace = Trace { facet: c.facet, n: w.normal.clone(), key: s.key, from: r.from.m.clone(), to: r.to.m.clone(), hidden: w.hidden };
                    if w.hidden != 0 {
                        gathered.push(&mut traces[c.home as usize], c.home, trace);
                    }
                }
            }
        }
        traces.iter_mut().for_each(|t| t.sort_by_key(|t| t.facet));
        runs.iter_mut().for_each(|r| r.sort_by_key(|r| r.front));

        // The pieces home by home, joined within their facets and across facets in their home.
        let job = SectorArrangementJob { cells, eye, frustum, candidates, traces, runs, split: *split };
        let arranged = work.arrangements(&job);
        assert_eq!(arranged.len(), job.len(), "an arrangement for every candidate");
        let mut by_home: Vec<Vec<(usize, Arranged)>> = (0..n).map(|_| Vec::new()).collect();
        for (i, a) in arranged.into_iter().enumerate() {
            by_home[candidates[i].home as usize].push((i, a));
        }
        let (mut built, mut which, mut parent): (Vec<FacetCells>, Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new(), Vec::new());
        // The candidate of each piece.
        let mut of_piece: Vec<usize> = Vec::new();
        for (h, list) in by_home.into_iter().enumerate() {
            let from = built.len();
            for (i, a) in list {
                stats.traces += a.traces;
                let Some(Cut { cells: mut c, shown: pieces, segments: on, joins }) = a.cut else { continue };
                c.base = parent.len();
                parent.extend(c.base..c.base + c.pieces.len());
                for (k, k2) in joins {
                    union(&mut parent, c.base + k, c.base + k2);
                }
                homes.extend(std::iter::repeat_n(h as u32, pieces.len()));
                shown.extend(pieces);
                segments.extend(on.into_iter().map(|t| (h as u32, t)));
                of_piece.extend(std::iter::repeat_n(i, c.pieces.len()));
                built.push(c);
                which.push(i);
            }
            stats.links += link(cells[h].mesh, &built[from..], &mut parent);
        }

        // Labels by component; a witness ray through the cells for one without a label or with conflicting ones.
        let label: Vec<(bool, bool, Source)> = built.iter().flat_map(|c| c.label.iter().copied()).collect();
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for k in 0..parent.len() {
            groups.entry(find_root(&mut parent, k)).or_default().push(k);
        }
        stats.components = groups.len() as u32;
        for members in groups.values() {
            let vis = members.iter().any(|&k| label[k].0);
            let hid = members.iter().any(|&k| label[k].1);
            let first = || members.iter().map(|&k| label[k].2).find(|s| *s != Source::Unresolved).unwrap();
            let decided = match (vis, hid) {
                (true, false) => Some((true, first())),
                (false, true) => Some((false, first())),
                (true, true) => {
                    stats.conflicts += 1;
                    None
                }
                (false, false) => None,
            };
            let decided = match decided {
                Some(d) => d,
                None => {
                    // The witness: the pieces by decreasing size until one gives an answer.
                    let mut order = members.clone();
                    order.sort_by(|&a, &b| area(&shown[b].rays).total_cmp(&area(&shown[a].rays)));
                    let mut answer = None;
                    for &k in order.iter().take(4) {
                        stats.witnesses += 1;
                        let cell = &shown[k];
                        if let Some(v) = sector_witness(flood, cells, &candidates[of_piece[k]], &cell.planes, &cell.rays, walker)? {
                            answer = Some(v);
                            break;
                        }
                    }
                    match answer {
                        Some(v) => (v, Source::Witness),
                        None => {
                            stats.unresolved += 1;
                            (false, Source::Unresolved)
                        }
                    }
                }
            };
            for &k in members {
                shown[k].visible = decided.0;
                shown[k].source = decided.1;
            }
        }

        // The rings, by facet id.
        for (c, &i) in built.iter().zip(&which) {
            let visible: Vec<bool> = shown[c.base..c.base + c.pieces.len()].iter().map(|x| x.visible).collect();
            if let Some(part) = rings(c, &visible) {
                let x = &candidates[i];
                parts.push(SectorPart { id: x.id, home: x.home, facet: x.facet, rings: part.rings, owners: part.owners });
            }
        }
        parts.sort_by_key(|p| p.id);
        stats.cells = shown.len() as u32;
        stats.visible_facets = parts.len() as u32;
        Ok(stats)
    }
}

/// A witness ray through the cells for a cell of candidate `c` (docs/mimari/sahne-hucreleri.md "6.6"): as `witness` in
/// a single mesh, the direction d from the eye through the cell's corner rays, to the farthest grid point b of the cube,
/// beyond the facet's plane and strictly inside the cell; the cell is visible iff the first surface crossing on the
/// segment through the cells (`SectorFlood::first_cut`) is at a face of the facet, by facet id. None if no such
/// direction is found or the cut is at an edge or a vertex.
fn sector_witness(flood: &SectorFlood, cells: &[SectorMesh], c: &SectorCandidate, planes: &[(Dir, i32)], rays: &[[f64; 3]], walker: &mut Walker) -> Result<Option<bool>, MeshError> {
    let e = *flood.eye();
    let at = Pos::Grid(&e);
    let mut sum = [0.0f64; 3];
    for r in rays {
        (0..3).for_each(|k| sum[k] += r[k]);
    }
    let m = sum.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    if m.is_nan() || m <= 0.0 {
        return Ok(None);
    }
    let record = &cells[c.home as usize].mesh.facets[c.facet as usize];
    let ahead = -record.side(at);
    for bits in [24, 32, 39] {
        let scale = (1i64 << bits) as f64 / m;
        let d = sum.map(|x| (x * scale).round() as i64);
        let lambda = (0..3)
            .filter(|&k| d[k] != 0)
            .map(|k| if d[k] > 0 { (S - e[k]) / d[k] } else { e[k] / -d[k] })
            .min()
            .unwrap_or(0);
        if lambda < 1 {
            continue;
        }
        let b = [0, 1, 2].map(|k| e[k] + lambda * d[k]);
        let towards = Dir::between(at, &b);
        if !planes.iter().all(|(q, s)| q.dot_sign(&towards) == *s) {
            continue;
        }
        if ahead == 0 || record.side(&b) != ahead {
            continue;
        }
        match flood.first_cut(cells, d, lambda, walker)? {
            Some((cell, WalkEvent::Face { mark, along: false, .. })) => {
                return Ok(Some(u32::try_from(mark).is_ok_and(|f| flood.facet_ids(cell)[f as usize] == c.id)));
            }
            _ => continue,
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plane_key_is_the_plane_whatever_the_normal_s_length_and_sign() {
        // T1.25b: two planes through the eye are one iff their keys are equal.
        let key = |v: [i128; 3]| plane_key(&Dir::Grid(v));
        assert_eq!(key([6, -4, 10]), Some([3, -2, 5]));
        assert_eq!(key([-3, 2, -5]), Some([3, -2, 5]));
        assert_eq!(key([0, -7, 14]), Some([0, 1, -2]));
        assert_eq!(key([0, 0, -9]), Some([0, 0, 1]));
        assert_ne!(key([3, -2, 5]), key([3, -2, 6]));
        assert_eq!(key([0, 0, 0]), None);
        let big = (1i128 << 82) - 1;
        assert_eq!(key([3 * big, 5 * big, -7 * big]), Some([3, 5, -7]));
        assert_eq!(gcd(12, 18), 6);
        assert_eq!(gcd(0, 18), 18);
        assert_eq!(gcd(1 << 80, 3 << 70), 1 << 70);
    }
}
