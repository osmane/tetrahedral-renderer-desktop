//! Visible surfaces from a camera, first stage (T4.2a): the tet mesh camera, its frustum and the frustum flood with
//! its candidate facets and silhouette edges. docs/mimari/gorunen-yuzeyler.md "1. Kamera", "3. Frustumlu taşkın";
//! K22, K23, K24.
//!
//! The eye is a vertex of the mesh (K23) and the frustum four integer corner directions; every decision after the
//! rounding of the corners is exact (K7). The flood reads the mesh and keeps nothing (K21). Sizes: corner components
//! are at most 2^20 and side plane normals below 2^42 in magnitude; a direction from the eye to a grid point is at most
//! 2^40 per component, so every dot and cross product of grid directions fits i128. The eye and the vertices may lie
//! below the grid: a direction with a deep end is wide (`predicates::deep::Dir`) and its products are integers of any
//! size.

use std::f64::consts::PI;

use super::cone::{Cone, ConeStats, ConeWork, Cones};
use super::cover::{CoverItem, CoverJob, CoverScratch, CoverSetup, CoverSource, CoverStats, Verdict, Witness};
use super::parts::{OneThread, ViewWork};
use super::through::any_tet;
use super::{ViewPart, opaque, open_wall, owners, tell};
use crate::error::MeshError;
use crate::grid::{Point, cis, in_cube};
use crate::mesh::{Marks, Mesh, Neighbor, TetId, VertexId};
use crate::predicates::deep::{Dir, Pos, orient3d};
use crate::rng::Rng;
use crate::walk::{Endpoint, LocKind, Location, Walker, edge_ring_into, locate};

/// Largest magnitude of a corner direction's component (docs/mimari/gorunen-yuzeyler.md "1. Kamera").
pub const CORNER_MAX: i64 = 1 << 20;

type V3 = [i128; 3];

fn cross(a: &V3, b: &V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: &V3, b: &V3) -> i128 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn invalid(message: String) -> MeshError {
    MeshError::new("kamera-gecersiz", message)
}

/// The frustum of a tet mesh camera: four corner directions from the eye, in the order bottom-left, top-left,
/// top-right, bottom-right of the view (clockwise seen from behind the eye). Side plane i passes through the eye with
/// the normal n_i = c_i x c_(i+1) (indices mod 4); the inside is n_i . (p - e) > 0 for every i. There is no near plane;
/// the cube is the far bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frustum {
    corners: [[i64; 3]; 4],
    normals: [V3; 4],
}

impl Frustum {
    /// A frustum from integer corner directions. `kamera-gecersiz` unless every component is at most 2^20 in magnitude
    /// and the frustum is convex and narrower than 180°: every corner off side plane i lies strictly inside it
    /// (n_i . c_(i+2) > 0 and n_i . c_(i+3) > 0). Then the corners span space and the frustum has a pointed apex.
    pub fn new(corners: [[i64; 3]; 4]) -> Result<Self, MeshError> {
        if let Some(c) = corners.iter().find(|c| c.iter().any(|x| x.unsigned_abs() > CORNER_MAX as u64)) {
            return Err(invalid(format!("corner {c:?} has a component beyond 2^20")));
        }
        let c = corners.map(|c| c.map(|x| x as i128));
        let normals = [0, 1, 2, 3].map(|i| cross(&c[i], &c[(i + 1) % 4]));
        for i in 0..4 {
            if [2, 3].iter().any(|k| dot(&normals[i], &c[(i + k) % 4]) <= 0) {
                return Err(invalid(format!("corners {corners:?} do not bound a convex frustum narrower than 180°")));
            }
        }
        Ok(Self { corners, normals })
    }

    /// A frustum from the viewer's f64 parameters (docs/mimari/gorunen-yuzeyler.md "1. Kamera"): the look and up
    /// directions, the vertical angle in radians (between 0 and π) and the width to height ratio. With right =
    /// look x up and up' = right x look (unit vectors), h = tan(angle / 2) and w = h · aspect, the corner directions
    /// are look ± w · right ± h · up', scaled so that their largest component is 2^20 and rounded. Only basic IEEE
    /// operations, the square root and `cis` are used, so native and Wasm builds give the same corners.
    /// `kamera-gecersiz` for parameters out of range, a zero look, an up parallel to look, or rounded corners that do
    /// not make a frustum.
    pub fn from_view(look: [f64; 3], up: [f64; 3], vertical_angle: f64, aspect: f64) -> Result<Self, MeshError> {
        let params = || format!("look {look:?}, up {up:?}, vertical angle {vertical_angle}, aspect {aspect}");
        let finite = look.iter().chain(&up).all(|x| x.is_finite()) && aspect.is_finite();
        if !(finite && vertical_angle > 0.0 && vertical_angle < PI && aspect > 0.0) {
            return Err(invalid(format!("{}: out of range", params())));
        }
        let unusable = || invalid(format!("{}: no view frame", params()));
        let f = unit(look).ok_or_else(unusable)?;
        let r = unit(cross_f64(&f, &up)).ok_or_else(unusable)?;
        let u = cross_f64(&r, &f);
        let [cos, sin] = cis(vertical_angle / 2.0);
        let h = sin / cos;
        let w = h * aspect;
        let mut corners = [[0i64; 3]; 4];
        for (k, (x, y)) in [(-w, -h), (-w, h), (w, h), (w, -h)].into_iter().enumerate() {
            let d = [0, 1, 2].map(|i| f[i] + x * r[i] + y * u[i]);
            let m = d.iter().fold(0.0f64, |m, c| m.max(c.abs()));
            if !(m.is_finite() && m > 0.0) {
                return Err(invalid(format!("{}: corner {k} is not finite", params())));
            }
            let scale = CORNER_MAX as f64 / m;
            corners[k] = d.map(|c| (c * scale).round() as i64);
        }
        Self::new(corners).map_err(|e| invalid(format!("{}: {}", params(), e.message)))
    }

    pub fn corners(&self) -> &[[i64; 3]; 4] {
        &self.corners
    }

    /// The side plane normals n_i = c_i x c_(i+1) (components below 2^42).
    pub fn normals(&self) -> &[[i128; 3]; 4] {
        &self.normals
    }

    /// True if direction d (each component at most 2^40 in magnitude) points strictly inside the frustum.
    pub fn contains(&self, d: &[i64; 3]) -> bool {
        self.code(&Dir::Grid(d.map(|x| x as i128))) == 0
    }

    /// Outcode of a direction: bit i if it lies strictly outside side plane i, bit 4 + i if it lies in it. 0 means
    /// strictly inside.
    fn code(&self, d: &Dir) -> u8 {
        let mut code = 0;
        for (i, n) in self.normals.iter().enumerate() {
            match d.dot_sign_grid(n) {
                -1 => code |= 1 << i,
                0 => code |= 1 << (4 + i),
                _ => {}
            }
        }
        code
    }

    /// True if the open frustum with apex e meets the closed convex hull of `points`: a segment or a triangle, each
    /// point within 2^40 of e per component. Exact. The two are disjoint iff a plane through e has every corner on its
    /// closed inner side and every point on its closed outer side. Such normals w (w . c_j ≥ 0, w . (p_k - e) ≤ 0)
    /// form a cone with no line in it, because the corners span space; it is not {0} iff it has an extreme ray, and an
    /// extreme ray is the cross product of two of the constraint vectors. The diagonal pairs of corners never qualify
    /// (they leave corners on both sides) and the side pairs give the side normals.
    pub fn meets(&self, e: &Point, points: &[Point]) -> bool {
        debug_assert!((1..=3).contains(&points.len()));
        let mut t = [Dir::Grid([0; 3]), Dir::Grid([0; 3]), Dir::Grid([0; 3])];
        for (k, p) in points.iter().enumerate() {
            t[k] = Dir::between(e, p);
        }
        self.meets_directions(&t[..points.len()])
    }

    /// `meets` for positions: the eye and the points may lie below the grid.
    pub fn meets_positions(&self, e: Pos, points: &[Pos]) -> bool {
        debug_assert!((1..=3).contains(&points.len()));
        let mut t = [Dir::Grid([0; 3]), Dir::Grid([0; 3]), Dir::Grid([0; 3])];
        for (k, p) in points.iter().enumerate() {
            t[k] = Dir::between(e, *p);
        }
        self.meets_directions(&t[..points.len()])
    }

    /// `meets` for the directions from the eye to the points.
    fn meets_directions(&self, t: &[Dir]) -> bool {
        let c = self.corners.map(|c| Dir::Grid(c.map(|x| x as i128)));
        // Whether the plane through the eye with normal w, taken with `sign`, separates: every corner on its closed
        // inner side and every point on its closed outer side.
        let separates = |w: &Dir, sign: i32| !w.is_zero() && c.iter().all(|c| w.dot_sign(c) * sign >= 0) && t.iter().all(|t| w.dot_sign(t) * sign <= 0);
        let either = |w: Dir| separates(&w, 1) || separates(&w, -1);
        if self.normals.iter().any(|n| separates(&Dir::Grid(*n), 1)) {
            return false;
        }
        for (k, a) in t.iter().enumerate() {
            if c.iter().any(|ci| either(ci.cross(a))) || t[k + 1..].iter().any(|b| either(a.cross(b))) {
                return false;
            }
        }
        true
    }
}

/// The unit vector along v (scaled by its largest component first, so tiny and huge vectors work); None for zero.
fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let m = v.iter().fold(0.0f64, |m, c| m.max(c.abs()));
    if !(m > 0.0 && m.is_finite()) {
        return None;
    }
    let s = v.map(|c| c / m);
    let norm = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
    Some(s.map(|c| c / norm))
}

fn cross_f64(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The eye of a tet mesh camera (docs/mimari/gezer-kamera.md "2."; K57): a vertex of the mesh (K23), or a grid point of
/// the closed cube that the flood finds in the mesh, a free eye. A free eye is not added to the mesh: the view only
/// reads it, and starts from the closed tets that hold the point. A free eye on a vertex is that vertex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Eye {
    Vertex(VertexId),
    Point(Point),
}

impl Eye {
    /// The eye's position: its vertex's in `mesh`, or its grid point.
    pub fn pos<'a>(&'a self, mesh: &'a Mesh) -> Pos<'a> {
        match self {
            Eye::Vertex(v) => mesh.pos(*v),
            Eye::Point(p) => Pos::Grid(p),
        }
    }

    /// The vertex of a vertex eye.
    pub fn vertex(&self) -> Option<VertexId> {
        match *self {
            Eye::Vertex(v) => Some(v),
            Eye::Point(_) => None,
        }
    }
}

impl From<VertexId> for Eye {
    fn from(v: VertexId) -> Self {
        Eye::Vertex(v)
    }
}

impl From<Eye> for Endpoint {
    fn from(eye: Eye) -> Self {
        match eye {
            Eye::Vertex(v) => Endpoint::Vertex(v),
            Eye::Point(p) => Endpoint::Point(p),
        }
    }
}

/// A tet mesh camera: an eye and a frustum (docs/mimari/gorunen-yuzeyler.md "1. Kamera"). Any vertex of the mesh and
/// any grid point of the closed cube can be the eye; none is refused (K23, K57).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Camera {
    pub eye: Eye,
    pub frustum: Frustum,
}

/// The closed tets of `mesh` that hold a located point (docs/mimari/gezer-kamera.md "2."): the star of the vertex it is
/// at, the tet it lies strictly inside, the two tets beside the face or the ring of the edge it lies on (one tet of a
/// face on the cube's boundary, an open chain about a boundary edge). The flood and the wedges of a free eye start
/// there, in a single mesh and in every cell of a view through the membranes.
pub(crate) fn holding_into(mesh: &Mesh, at: Location, stars: &mut Walker, out: &mut Vec<TetId>) {
    out.clear();
    let r = mesh.tet(at.tet);
    match at.kind {
        LocKind::Vertex(i) => out.extend_from_slice(stars.vertex_star(mesh, r.vertex(i))),
        LocKind::Inside => out.push(at.tet),
        LocKind::Face(i) => {
            out.push(at.tet);
            if let Neighbor::Tet(u) = r.neighbor(i) {
                out.push(u);
            }
        }
        LocKind::Edge(a, b) => edge_ring_into(mesh, at.tet, r.vertex(a), r.vertex(b), out),
    }
}

/// The seed of the walk that locates a free eye, beside the view's own.
const EYE_WALK: u64 = 0xe7e0_0000_0000;

/// A silhouette edge (docs/mimari/gorunen-yuzeyler.md "3. Frustumlu taşkın"): an original constraint edge of a
/// candidate facet whose other facet is not seen from the same side for some owner of the facet (K26: the eye's side of
/// the plane of that owner's other wing, for that owner, differs from the facet's or is zero; docs/mimari/kesin-temas.md
/// "8."), whose line misses the eye and which meets the open frustum. An edge of a concave object can be a silhouette
/// from both of its facets (a surface eye sees one from inside, the other from outside).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Silhouette {
    /// Id of the original segment (`Segment::root`).
    pub segment: u64,
    /// Its end vertices, ascending.
    pub ends: [VertexId; 2],
    /// The candidate facet.
    pub front: u32,
    /// The other wing of the front's first owner for which the edge is a silhouette: not seen from the front's side.
    /// None at an open boundary edge, which is a silhouette from every eye (open walls; docs/mimari/acik-yuzeyler.md
    /// "3.").
    pub back: Option<u32>,
}

/// Sizes of a flood.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FloodStats {
    /// Tets the flood reached, the start set included.
    pub reached: u32,
    /// Marked faces the flood stopped at.
    pub walls: u32,
    pub candidates: u32,
    pub silhouettes: u32,
}

/// Is `facet` seen from an eye at e by a ray that reaches it through a region with owner set `region`
/// (docs/mimari/gorunen-yuzeyler.md "2. Görünen kısım kuralı", K26)? From the inside of the facet's object (the object
/// is in the set) iff e lies strictly on the inner side of its plane, from elsewhere iff strictly on the outer side.
/// For a tet beside the facet this is: e lies strictly on the tet's side of the facet's plane.
pub fn faces_eye<'a>(mesh: &Mesh, facet: u32, e: impl Into<Pos<'a>>, region: &[u32]) -> bool {
    let f = &mesh.facets[facet as usize];
    let side = f.side(e);
    if region.binary_search(&f.object()).is_ok() { side < 0 } else { side > 0 }
}

/// Outcodes of vertices for one frustum, computed once per vertex and query.
#[derive(Default)]
struct Codes {
    known: Marks,
    codes: Vec<u8>,
}

impl Codes {
    fn begin(&mut self, n: usize) {
        self.known.begin(n);
        if self.codes.len() < n {
            self.codes.resize(n, 0);
        }
    }

    fn get(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, v: VertexId) -> u8 {
        if !self.known.get(v) {
            self.known.set(v);
            self.codes[v as usize] = frustum.code(&Dir::between(e, mesh.pos(v)));
        }
        self.codes[v as usize]
    }

    /// The side planes that every vertex lies strictly outside of (outcode bits 0..4); nonzero means outside.
    fn outside(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, vertices: &[VertexId]) -> u8 {
        vertices.iter().fold(0xF, |acc, &v| acc & self.get(mesh, frustum, e, v)) & 0xF
    }
}

/// The eye's side of each facet's plane (`Facet::side`), once per facet and query.
#[derive(Default)]
struct Facing {
    known: Marks,
    sides: Vec<i8>,
}

impl Facing {
    fn begin(&mut self, n: usize) {
        self.known.begin(n);
        if self.sides.len() < n {
            self.sides.resize(n, 0);
        }
    }

    fn side(&mut self, mesh: &Mesh, facet: u32, e: Pos) -> i32 {
        if !self.known.get(facet) {
            self.known.set(facet);
            self.sides[facet as usize] = mesh.facets[facet as usize].side(e) as i8;
        }
        self.sides[facet as usize] as i32
    }

    /// `faces_eye` with the cached side.
    fn faces(&mut self, mesh: &Mesh, facet: u32, e: Pos, region: &[u32]) -> bool {
        let side = self.side(mesh, facet, e);
        if region.binary_search(&mesh.facets[facet as usize].object()).is_ok() { side < 0 } else { side > 0 }
    }

    /// The eye's side of the facet's plane for `object`, one of its owners (`Facet::side_of`): +1 on the object's outer
    /// side. It keeps nothing (T1.25f): the cached side if there is one, else the same side found now.
    fn side_for(&self, mesh: &Mesh, facet: u32, e: Pos, object: u32) -> Option<i32> {
        let same = mesh.facets[facet as usize].owners.iter().find(|&&(o, _)| o == object)?.1;
        let side = if self.known.get(facet) { self.sides[facet as usize] as i32 } else { mesh.facets[facet as usize].side(e) };
        Some(if same { side } else { -side })
    }
}

/// A boundary subsegment of a front that is a silhouette: its original segment, the front, the facet across it (none
/// for an open edge), and its ends.
type FrontEdge = (u64, u32, Option<u32>, VertexId, VertexId);

/// The silhouette edges of one front (`SilhouetteJob::front`), or the error of a broken mesh.
pub struct FrontEdges(Result<Vec<FrontEdge>, MeshError>);

/// The fronts' silhouette edges of a flood (T1.25f; docs/mimari/gorus-evreleri.md "6.5"): a unit per front. A unit only
/// reads the mesh and the flood's eye sides, and its result is a value, so a caller may find them on threads of its
/// own in any order; the flood takes them back in the order of the fronts and joins the subsegments into silhouettes.
pub struct SilhouetteJob<'a> {
    mesh: &'a Mesh,
    e: Pos<'a>,
    facing: &'a Facing,
    fronts: &'a [u32],
}

impl SilhouetteJob<'_> {
    /// The number of units: the fronts.
    pub fn len(&self) -> usize {
        self.fronts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fronts.is_empty()
    }

    /// The triangles of front i: a hint of its cost, for a caller that does the largest first.
    pub fn weight(&self, i: usize) -> usize {
        self.mesh.facets[self.fronts[i] as usize].triangles.len()
    }

    /// The silhouette edges of front i.
    pub fn front(&self, i: usize) -> FrontEdges {
        FrontEdges(front_edges(self.mesh, self.e, self.facing, self.fronts[i]))
    }

    /// Every front's in order on the calling thread.
    pub fn front_all(&self) -> Vec<FrontEdges> {
        (0..self.len()).map(|i| self.front(i)).collect()
    }
}

/// The boundary subsegments of `front` that are silhouettes (`CameraView::find_silhouettes`): the boundary edges of its
/// in-plane triangulation are those in one triangle only.
fn front_edges(mesh: &Mesh, e: Pos, facing: &Facing, front: u32) -> Result<Vec<FrontEdge>, MeshError> {
    let open = !mesh.open_objects.is_empty();
    let mut edges: Vec<(VertexId, VertexId)> = Vec::new();
    let mut out = Vec::new();
    for tri in &mesh.facets[front as usize].triangles {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            edges.push((a.min(b), a.max(b)));
        }
    }
    edges.sort_unstable();
    for run in edges.chunk_by(|x, y| x == y) {
        let &[(a, b)] = run else { continue };
        let segment = mesh.segments.get(&(a, b)).ok_or_else(|| MeshError::new("kisit-kenar", format!("boundary edge ({a}, {b}) of facet {front} is not a segment")))?;
        // Per owner (docs/mimari/kesin-temas.md "8."): for owner X the other facet is X's other wing and the sides are
        // X's. The edge is a silhouette of this front if it is one for some owner.
        let mut back = None;
        for &(x, _) in &mesh.facets[front as usize].owners {
            // An open boundary edge has one wing: nothing lies across it, it is a silhouette.
            if open && mesh.open_objects.contains(&x) && segment.wings_of(&mesh.facets, x).len() == 1 {
                back = Some(None);
                break;
            }
            let other = segment
                .other_wing(&mesh.facets, x, front)
                .ok_or_else(|| MeshError::new("kisit-kenar", format!("facet {front} is not a wing of object {x} at segment ({a}, {b})")))?;
            if facing.side_for(mesh, other, e, x) != facing.side_for(mesh, front, e, x) {
                back = Some(Some(other));
                break;
            }
        }
        if let Some(back) = back {
            out.push((segment.root(), front, back, a, b));
        }
    }
    Ok(out)
}

/// What bounds a flood besides the frustum: nothing in a single mesh (`Whole`), a cell's sub-box in a cell's mesh
/// (docs/mimari/sahne-hucreleri.md "6.4").
pub(crate) trait Bound {
    /// True if the flood does not take tet t, whichever face it comes through.
    fn excludes(&mut self, mesh: &Mesh, t: TetId) -> bool;
}

/// No bound: the flood of a single mesh may take any tet of the cube.
pub(crate) struct Whole;

impl Bound for Whole {
    #[inline]
    fn excludes(&mut self, _: &Mesh, _: TetId) -> bool {
        false
    }
}

/// Reusable workspace of the flood (docs/mimari/gorunen-yuzeyler.md "3. Frustumlu taşkın", docs/mimari/konili-taskin.md):
/// the eye's star, the stamped reached tets, vertex outcodes, the eye's sides of facet planes, the candidates and their
/// regions, the queue of the frustum flood, the cones, and the results of the last flood.
pub struct CameraView {
    stars: Walker,
    reached: Marks,
    queue: Vec<TetId>,
    codes: Codes,
    facing: Facing,
    candidate: Marks,
    regions: Vec<u32>,
    candidates: Vec<u32>,
    pieces: Vec<(u64, u32, Option<u32>, VertexId, VertexId)>,
    ends: Vec<VertexId>,
    silhouettes: Vec<Silhouette>,
    /// The representation the floods carry (`set_cones`), and whether the flood under way carries cones.
    kind: Option<Cones>,
    coned: bool,
    cones: ConeWork,
    /// Whether the floods sort their candidates by the cover and keep those not hidden (`set_cover`; T1.11), the cover's
    /// setup and the scratch of the calling thread, the candidates before it with their verdicts, the witnesses of the
    /// thin ones and the sizes.
    covered: bool,
    cover: CoverSetup,
    scratch: CoverScratch,
    items: Vec<CoverItem>,
    flooded: Vec<u32>,
    verdicts: Vec<Verdict>,
    witnesses: Vec<(u32, Witness)>,
    cover_stats: CoverStats,
    /// The eye of the last flood as it was taken (a free eye on a vertex is that vertex), the closed tets that hold a
    /// free eye elsewhere, and the seed of the walk that locates it.
    eye: Eye,
    eye_tets: Vec<TetId>,
    seed: u64,
}

impl CameraView {
    /// A workspace whose floods carry `Cones::DEFAULT` and sort their candidates by the cover.
    pub fn new(seed: u64) -> Self {
        Self {
            stars: Walker::new(seed),
            reached: Marks::default(),
            queue: Vec::new(),
            codes: Codes::default(),
            facing: Facing::default(),
            candidate: Marks::default(),
            regions: Vec::new(),
            candidates: Vec::new(),
            pieces: Vec::new(),
            ends: Vec::new(),
            silhouettes: Vec::new(),
            kind: Some(Cones::DEFAULT),
            coned: false,
            cones: ConeWork::default(),
            covered: true,
            cover: CoverSetup::default(),
            scratch: CoverScratch::new(),
            items: Vec::new(),
            flooded: Vec::new(),
            verdicts: Vec::new(),
            witnesses: Vec::new(),
            cover_stats: CoverStats::default(),
            eye: Eye::Vertex(0),
            eye_tets: Vec::new(),
            seed,
        }
    }

    /// What the floods carry from now on: cones of a representation (`Cones::DEFAULT` in every view), or None for the
    /// frustum flood, which carries no direction (a measurement and oracle path; T1.9).
    pub fn set_cones(&mut self, cones: Option<Cones>) {
        self.kind = cones;
    }

    /// What the floods carry (`set_cones`).
    pub fn cones(&self) -> Option<Cones> {
        self.kind
    }

    /// Whether the floods of a single mesh sort their candidates by the cover from now on (docs/mimari/ortme.md "3.";
    /// T1.11b; on in every view): a candidate the nearer candidates hide is dropped, and the silhouettes are those of the
    /// rest. Off, the flood is that of T1.9 (a measurement and oracle path).
    pub fn set_cover(&mut self, on: bool) {
        self.covered = on;
    }

    /// Whether the floods sort their candidates by the cover (`set_cover`).
    pub fn cover(&self) -> bool {
        self.covered
    }

    /// The candidates of the last flood before the cover and the cover's verdict on each, in their order; empty if the
    /// flood was not covered.
    pub fn cover_verdicts(&self) -> (&[u32], &[Verdict]) {
        if self.covered { (&self.flooded, &self.verdicts) } else { (&[], &[]) }
    }

    /// For each thin facet of the last cover, what is left of it: directions along which it is seen under the closed
    /// rule (`Witness::holds`).
    pub fn cover_witnesses(&self) -> &[(u32, Witness)] {
        if self.covered { &self.witnesses } else { &[] }
    }

    /// The sizes of the cover of the last flood (zero if it was not covered).
    pub fn cover_stats(&self) -> CoverStats {
        if self.covered { self.cover_stats } else { CoverStats::default() }
    }

    /// The candidate facets of the last flood, in the order it met them.
    pub fn candidates(&self) -> &[u32] {
        &self.candidates
    }

    /// The region a candidate facet of the last flood is seen through: the owner set index of the tets on its seen
    /// side (K26). None if the facet is not a candidate.
    pub fn region(&self, facet: u32) -> Option<u32> {
        ((facet as usize) < self.regions.len() && self.candidate.get(facet)).then(|| self.regions[facet as usize])
    }

    /// The silhouette edges of the last flood, by segment id and front facet.
    pub fn silhouettes(&self) -> &[Silhouette] {
        &self.silhouettes
    }

    /// The flood from the camera's eye (docs/mimari/gorunen-yuzeyler.md "1. Kamera", "3. Frustumlu taşkın";
    /// docs/mimari/konili-taskin.md). The start set is the eye's whole star (K26: a surface eye's star lies in two
    /// regions), less the tets outside the frustum (their other three vertices strictly outside one side plane). A free
    /// eye on a vertex is that vertex; elsewhere the start set is the closed tets that hold it, each taken whole (it
    /// holds the eye: no side plane leaves it outside), in two regions on a marked face (docs/mimari/gezer-kamera.md
    /// "2."; K57). A tet
    /// is left through a face that is unmarked, does not have the eye strictly on the far side, and is not outside the
    /// frustum (its three vertices strictly outside one side plane); an unmarked face keeps the owner set, so every tet
    /// reached is in the region of its start tet. The flood stops at marked faces; the facet of such a face is a
    /// candidate if it is seen from the tet the flood reached it from (`faces_eye`: the eye strictly on that tet's
    /// side) and the face meets the open frustum (exact).
    ///
    /// With the cover (`set_cover`, on unless set otherwise) the candidates are then sorted by what the nearer ones leave
    /// of them (docs/mimari/ortme.md "3."): the hidden ones are dropped, every facet with a visible point stays.
    ///
    /// With cones (`set_cones`; `Cones::DEFAULT` unless set otherwise) every tet taken carries a cone of directions
    /// (docs/mimari/konili-taskin.md "2."–"4."): a tet of the star starts with the frustum's cone clipped by its face
    /// opposite the eye; a face is crossed with the tet's cone clipped by the directions to the face, and not if nothing
    /// is left; a marked face gives a candidate only if the tet's cone meets the directions to it. The cones are the
    /// least that these rules hold, carried in two sweeps ("7.", `spread`). The candidates are a subset of the frustum
    /// flood's and hold every facet with a visible point, seen through the same region ("5."). An eye below the grid
    /// has no pencils: its flood carries no cone.
    ///
    /// Then every boundary subsegment of a candidate facet whose other facet is not seen from the same side, for some
    /// owner of the facet, gives its original segment as a silhouette of that front, unless the segment's line passes
    /// through the eye or the segment misses the open frustum. An open object's marks are walls too (K65;
    /// docs/mimari/acik-yuzeyler.md "3."): such a facet is seen from the side the eye is on, and an edge of its open
    /// boundary (one wing) is a silhouette. `kose-yok` for an unknown eye vertex; `kamera-gecersiz` for a free eye
    /// outside the cube; `kisit-kenar` if a facet's boundary edge is not a segment or not two wings of each of its
    /// closed owners (a broken mesh).
    pub fn flood(&mut self, mesh: &Mesh, camera: &Camera) -> Result<FloodStats, MeshError> {
        self.flood_with(mesh, camera, &mut OneThread)
    }

    /// `flood` with the cover's units of work done by the caller (`ViewWork::covers`; T1.11b): on any of its threads,
    /// the verdicts given back in the order of the candidates. The flood is the same whoever does them.
    pub fn flood_with(&mut self, mesh: &Mesh, camera: &Camera, work: &mut dyn ViewWork) -> Result<FloodStats, MeshError> {
        let eye = match self.settle(mesh, &camera.eye) {
            Ok(eye) => eye,
            Err(e) => {
                self.candidates.clear();
                self.silhouettes.clear();
                self.queue.clear();
                self.coned = false;
                return Err(e);
            }
        };
        let frustum = &camera.frustum;
        let e = eye.pos(mesh);
        tell(ViewPart::Spread);
        self.begin(mesh, frustum, e);
        match eye {
            Eye::Vertex(v) => self.start_at_vertex(mesh, frustum, e, v, &mut Whole),
            Eye::Point(_) => {
                let tets = std::mem::take(&mut self.eye_tets);
                for &t in &tets {
                    self.start_at(mesh, frustum, e, t, &mut Whole);
                }
                self.eye_tets = tets;
            }
        }
        let walls = self.spread(mesh, frustum, e, &mut Whole);
        let mut fronts = std::mem::take(&mut self.candidates);
        if self.covered {
            self.sort_by_cover(mesh, frustum, e, &mut fronts, work);
        }
        tell(ViewPart::Silhouettes);
        let found = self.find_silhouettes_with(mesh, frustum, e, &fronts, work);
        self.candidates = fronts;
        found?;
        Ok(FloodStats {
            reached: self.taken().len() as u32,
            walls,
            candidates: self.candidates.len() as u32,
            silhouettes: self.silhouettes.len() as u32,
        })
    }

    /// The eye a flood takes (docs/mimari/gezer-kamera.md "2."; K57), kept as the last flood's: a vertex eye as it is
    /// (`kose-yok` past the mesh's vertices); a free eye located in the mesh by a walk from a fixed tet with the view's
    /// seed (`kamera-gecersiz` outside the closed cube), the vertex it lies on if it lies on one, else its grid point,
    /// with the closed tets that hold it. Which tet the walk ends in does not change them.
    fn settle(&mut self, mesh: &Mesh, eye: &Eye) -> Result<Eye, MeshError> {
        self.eye_tets.clear();
        let settled = match *eye {
            Eye::Vertex(v) if v as usize >= mesh.vertices.len() => return Err(MeshError::new("kose-yok", format!("vertex {v} is not in the mesh"))),
            Eye::Vertex(v) => Eye::Vertex(v),
            Eye::Point(p) if !in_cube(&p) => return Err(MeshError::new("kamera-gecersiz", format!("the eye {p:?} is outside the cube"))),
            Eye::Point(p) => {
                let at = locate(mesh, Pos::Grid(&p), any_tet(mesh), &mut Rng::new(self.seed ^ EYE_WALK))?;
                match at.kind {
                    LocKind::Vertex(i) => Eye::Vertex(mesh.tet(at.tet).vertex(i)),
                    _ => {
                        holding_into(mesh, at, &mut self.stars, &mut self.eye_tets);
                        Eye::Point(p)
                    }
                }
            }
        };
        self.eye = settled;
        Ok(settled)
    }

    /// The eye of the last flood as it was taken: a free eye on a vertex is that vertex (`Eye::Vertex`).
    pub fn eye(&self) -> &Eye {
        &self.eye
    }

    /// The closed tets that hold the free eye of the last flood (none for a vertex eye), where its wedges start.
    pub(crate) fn eye_tets(&self) -> &[TetId] {
        &self.eye_tets
    }

    /// The cover of the candidates `fronts` (docs/mimari/ortme.md "3."): the setup on this thread, the units of work by
    /// the caller; the hidden ones are dropped from `fronts` and from the candidates.
    fn sort_by_cover(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, fronts: &mut Vec<u32>, work: &mut dyn ViewWork) {
        self.flooded.clear();
        self.flooded.extend_from_slice(fronts);
        self.verdicts.clear();
        self.witnesses.clear();
        self.cover_stats = CoverStats::default();
        self.items.clear();
        self.items.extend(fronts.iter().map(|&f| CoverItem { source: 0, facet: f, region: self.regions[f as usize] }));
        let sources = [CoverSource { mesh, regions: None }];
        tell(ViewPart::CoverSetup);
        if self.cover.begin(&sources, frustum, e, &self.items) {
            let job = CoverJob { sources: &sources, setup: &self.cover, items: &self.items };
            tell(ViewPart::CoverUnits);
            let sorted = work.covers(&job, &mut self.scratch);
            assert_eq!(sorted.len(), fronts.len(), "a verdict for every candidate");
            for (s, &f) in sorted.iter().zip(fronts.iter()) {
                s.count(&mut self.cover_stats);
                self.verdicts.push(s.verdict);
                if let Some(w) = s.witness {
                    self.witnesses.push((f, w));
                }
            }
            (self.cover_stats.units, self.cover_stats.triangles) = self.cover.sizes();
        } else {
            self.verdicts.resize(fronts.len(), Verdict::Unknown);
            self.cover_stats.unknown = fronts.len() as u32;
        }
        let mut kept = 0;
        for k in 0..fronts.len() {
            let f = fronts[k];
            if self.verdicts[k] == Verdict::Hidden {
                self.candidate.clear(f);
            } else {
                fronts[kept] = f;
                kept += 1;
            }
        }
        fronts.truncate(kept);
    }

    /// The sizes of the cones of the last flood beside its `FloodStats`; `ConeStats::plain` if it carried none.
    pub fn cone_stats(&self) -> ConeStats {
        if self.coned { self.cones.stats() } else { ConeStats { plain: true, ..ConeStats::default() } }
    }

    /// Starts a flood in `mesh` from e: no tet reached or taken, no candidate, no silhouette; it carries cones if the
    /// workspace does (`set_cones`) and e lies on the grid.
    pub(crate) fn begin(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos) {
        self.candidates.clear();
        self.silhouettes.clear();
        self.queue.clear();
        self.reached.begin(mesh.tets.len());
        self.codes.begin(mesh.vertices.len());
        self.facing.begin(mesh.facets.len());
        self.candidate.begin(mesh.facets.len());
        if self.regions.len() < mesh.facets.len() {
            self.regions.resize(mesh.facets.len(), 0);
        }
        self.coned = self.kind.is_some_and(|cones| self.cones.begin(mesh, frustum, e, cones));
    }

    /// The start at a vertex at the eye: every tet of its star is reached, and taken unless its face opposite the eye
    /// lies outside the frustum (its three vertices strictly outside one side plane) or the bound excludes it. With
    /// cones it is taken with the frustum's cone clipped by that face, and not if that is empty.
    pub(crate) fn start_at_vertex<B: Bound>(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, eye: VertexId, bound: &mut B) {
        let Self { stars, reached, queue, codes, coned, cones, .. } = self;
        for &t in stars.vertex_star(mesh, eye) {
            reached.set(t);
            let r = mesh.tet(t);
            let i = r.index_of(eye).expect("a star tet holds its vertex");
            let opposite = r.face(i);
            if codes.outside(mesh, frustum, e, &opposite) != 0 || bound.excludes(mesh, t) {
                continue;
            }
            if !*coned || cones.start(mesh, t, i) {
                queue.push(t);
            }
        }
    }

    /// The start at an eye located in the mesh (docs/mimari/gezer-kamera.md "2."): the start at the vertex it is at,
    /// else at every closed tet that holds it (`start_at`).
    pub(crate) fn start_at_location<B: Bound>(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, at: Location, bound: &mut B) {
        if let LocKind::Vertex(i) = at.kind {
            self.start_at_vertex(mesh, frustum, e, mesh.tet(at.tet).vertex(i), bound);
            return;
        }
        let mut tets = std::mem::take(&mut self.eye_tets);
        holding_into(mesh, at, &mut self.stars, &mut tets);
        for &t in &tets {
            self.start_at(mesh, frustum, e, t, bound);
        }
        self.eye_tets = tets;
    }

    /// A tet at the start that the eye is not a vertex of: reached, and taken unless it was reached before, its four
    /// vertices lie outside the frustum or the bound excludes it. True if taken. With cones it is taken with the
    /// frustum's cone whole: it holds the eye, or it is at a gate of a cell that is given no cone
    /// (docs/mimari/sahne-hucreleri.md "6.4").
    pub(crate) fn start_at<B: Bound>(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, t: TetId, bound: &mut B) -> bool {
        self.start_with(mesh, frustum, e, t, None, bound)
    }

    /// Whether `start_at` would take tet t: it was not reached, its four vertices do not lie outside the frustum and the
    /// bound does not exclude it. Nothing is marked: a tet that may not start is one the flood would not take either.
    pub(crate) fn may_start<B: Bound>(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, t: TetId, bound: &mut B) -> bool {
        !self.reached.get(t) && self.codes.outside(mesh, frustum, e, &mesh.tet(t).vertices()) == 0 && !bound.excludes(mesh, t)
    }

    /// `start_at` with a cone handed over to the tet (T1.9c): a tet at a gate of a cell, given the hull of the cones of
    /// the tets it meets in the cells before it; the frustum's cone whole with none.
    pub(crate) fn start_with<B: Bound>(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, t: TetId, cone: Option<Cone>, bound: &mut B) -> bool {
        if self.reached.get(t) {
            return false;
        }
        self.reached.set(t);
        if self.codes.outside(mesh, frustum, e, &mesh.tet(t).vertices()) != 0 || bound.excludes(mesh, t) {
            return false;
        }
        if self.coned {
            match cone {
                Some(cone) => self.cones.start_with(mesh, t, cone),
                None => self.cones.start_whole(mesh, t),
            }
        }
        self.queue.push(t);
        true
    }

    /// The hull of the cones tet t holds after the last flood: the directions that reach it; None without cones or if
    /// the flood did not take it with one.
    pub(crate) fn cone_of(&self, t: TetId) -> Option<Cone> {
        if self.coned { self.cones.hull_of(t) } else { None }
    }

    /// The hull of two cones of this view (`cone_of`).
    pub(crate) fn join_cones(&self, a: &mut Cone, b: &Cone) {
        self.cones.join(a, b);
    }

    /// A cone of this view clipped by the directions to a convex quadrilateral of grid points (`ConeWork::clip_to_quad`).
    pub(crate) fn clip_to_quad(&mut self, cone: &Cone, quad: [[i64; 3]; 4]) -> Option<Cone> {
        self.cones.clip_to_quad(cone, quad)
    }

    /// The tets the flood took, in the order it first took them.
    pub(crate) fn taken(&self) -> &[TetId] {
        if self.coned { &self.cones.order } else { &self.queue }
    }

    /// Spreads the flood from the tets taken so far, by the rules of `flood`, over the tets the bound does not exclude;
    /// the candidates are found at the marked faces it meets. Returns the marked faces met.
    pub(crate) fn spread<B: Bound>(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, bound: &mut B) -> u32 {
        if self.coned { self.spread_cones(mesh, frustum, e, bound) } else { self.spread_frustum(mesh, frustum, e, bound) }
    }

    /// `spread` with cones (docs/mimari/konili-taskin.md "7."), in two sweeps. The first is the frustum flood from the
    /// tets taken so far, over the tets the bound does not exclude; it finds the eye's side of every unmarked face
    /// between two of its tets once (`ConeWork::face`). The second carries the cones over the tets of the first in
    /// their topological order (`ConeWork::next`): a tet with a cone meets its marked faces (a candidate if its cone
    /// meets the face) and passes its cone on through the faces it may leave by. A tet reached but not taken (a tet of
    /// the start that was not taken, a tet the bound excludes) stays out. Returns the marked faces of the tets with a
    /// cone.
    fn spread_cones<B: Bound>(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, bound: &mut B) -> u32 {
        let open = !mesh.open_objects.is_empty();
        let Self { reached, queue, codes, facing, candidate, regions, candidates, cones: work, .. } = self;
        // The first sweep takes each tet into a slot as it takes it into the queue: a tet's slot is its place there.
        let mut a = 0;
        while a < queue.len() {
            let t = queue[a];
            debug_assert_eq!(work.swept_slot(t), Some(a));
            let r = mesh.tet(t);
            for i in 0..4 {
                if opaque(r.mark(i)).is_some() {
                    continue;
                }
                let Neighbor::Tet(u) = r.neighbor(i) else { continue };
                // Found from the other side, when this tet was swept already.
                if work.side(a, i).is_some() {
                    continue;
                }
                let j = r.nface(i);
                let f = r.face(i);
                let mut b = work.swept_slot(u);
                let side = match b.and_then(|b| work.side(b, j)) {
                    Some(s) => -s,
                    None => {
                        let p = f.map(|v| mesh.pos(v));
                        orient3d(p[0], p[1], p[2], e)
                    }
                };
                let mut open = None;
                if side <= 0 && !reached.get(u) {
                    let inside = codes.outside(mesh, frustum, e, &f) == 0;
                    open = Some(inside);
                    if inside {
                        reached.set(u);
                        // The bound depends on the tet alone: an excluded tet stays reached.
                        if !bound.excludes(mesh, u) {
                            b = Some(work.sweep(mesh, u));
                            queue.push(u);
                        }
                    }
                }
                work.face(a, i, b, j, side, || open.unwrap_or_else(|| codes.outside(mesh, frustum, e, &f) == 0));
            }
            a += 1;
        }

        work.ready_up();
        while let Some(a) = work.next() {
            if work.first_time(a) {
                work.release(a);
            }
            if !work.coned(a) {
                continue;
            }
            let walls = work.walls(a);
            if walls != 0 {
                let t = work.tet(a);
                let r = mesh.tet(t);
                for i in 0..4 {
                    if walls >> i & 1 == 0 {
                        continue;
                    }
                    let facet = opaque(r.mark(i)).expect("a marked face");
                    if candidate.get(facet) {
                        continue;
                    }
                    let f = r.face(i);
                    // An open shell is a wall too; its facet is seen from the side the eye is on (K65;
                    // docs/mimari/acik-yuzeyler.md "3.").
                    let seen = if open && open_wall(mesh, r.mark(i)).is_some() {
                        let p = f.map(|v| mesh.pos(v));
                        orient3d(p[0], p[1], p[2], e) < 0
                    } else {
                        facing.faces(mesh, facet, e, owners(mesh, t))
                    };
                    if !seen || codes.outside(mesh, frustum, e, &f) != 0 || !work.meets(a, i) {
                        continue;
                    }
                    let inside = f.iter().any(|&v| codes.get(mesh, frustum, e, v) == 0);
                    if inside || frustum.meets_positions(e, &f.map(|v| mesh.pos(v))) {
                        candidate.set(facet);
                        regions[facet as usize] = r.owner();
                        candidates.push(facet);
                    }
                }
            }
            let exits = work.exits(a);
            for i in 0..4 {
                if exits >> i & 1 == 1 {
                    work.pass(a, i);
                }
            }
        }
        work.coned_walls()
    }

    /// `spread` without cones: the frustum flood.
    fn spread_frustum<B: Bound>(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, bound: &mut B) -> u32 {
        let open = !mesh.open_objects.is_empty();
        let Self { reached, queue, codes, facing, candidate, regions, candidates, .. } = self;
        let mut walls = 0;
        let mut next = 0;
        while next < queue.len() {
            let t = queue[next];
            next += 1;
            let r = mesh.tet(t);
            for i in 0..4 {
                let f = r.face(i);
                // An open shell is a wall too; its facet is seen from the side the eye is on (K65;
                // docs/mimari/acik-yuzeyler.md "3.").
                if let Some(facet) = opaque(r.mark(i)) {
                    walls += 1;
                    let seen = |facing: &mut Facing| {
                        if open && open_wall(mesh, r.mark(i)).is_some() {
                            let p = f.map(|v| mesh.pos(v));
                            orient3d(p[0], p[1], p[2], e) < 0
                        } else {
                            facing.faces(mesh, facet, e, owners(mesh, t))
                        }
                    };
                    if candidate.get(facet) || !seen(facing) || codes.outside(mesh, frustum, e, &f) != 0 {
                        continue;
                    }
                    let inside = f.iter().any(|&v| codes.get(mesh, frustum, e, v) == 0);
                    if inside || frustum.meets_positions(e, &f.map(|v| mesh.pos(v))) {
                        candidate.set(facet);
                        regions[facet as usize] = r.owner();
                        candidates.push(facet);
                    }
                    continue;
                }
                let Neighbor::Tet(u) = r.neighbor(i) else { continue };
                if reached.get(u) {
                    continue;
                }
                let p = f.map(|v| mesh.pos(v));
                if orient3d(p[0], p[1], p[2], e) > 0 || codes.outside(mesh, frustum, e, &f) != 0 {
                    continue;
                }
                reached.set(u);
                // The bound depends on the tet alone: an excluded tet stays reached.
                if bound.excludes(mesh, u) {
                    continue;
                }
                queue.push(u);
            }
        }
        walls
    }

    /// Adds the silhouettes of the candidate facets `fronts` (docs/mimari/gorunen-yuzeyler.md "3. Frustumlu taşkın"),
    /// ordered by segment and front, to those found since the flood began. The eye's sides of the facet planes are those
    /// of this flood's eye e.
    pub(crate) fn find_silhouettes(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, fronts: &[u32]) -> Result<(), MeshError> {
        self.find_silhouettes_with(mesh, frustum, e, fronts, &mut OneThread)
    }

    /// `find_silhouettes` with the fronts' units done by the caller (`ViewWork::silhouettes`; T1.25f): the same
    /// silhouettes, and the error of the first front in their order that has one.
    pub(crate) fn find_silhouettes_with(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, fronts: &[u32], work: &mut dyn ViewWork) -> Result<(), MeshError> {
        // The eye's sides of the fronts, found by the flood, are kept; the units only read them.
        for &front in fronts {
            self.facing.side(mesh, front, e);
        }
        let job = SilhouetteJob { mesh, e, facing: &self.facing, fronts };
        let found = work.silhouettes(&job);
        assert_eq!(found.len(), job.len(), "the silhouette edges of every front");
        let Self { pieces, ends, silhouettes, .. } = self;
        pieces.clear();
        for f in found {
            pieces.extend(f.0?);
        }
        pieces.sort_unstable();
        for run in pieces.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
            // The ends of an original segment appear once among its subsegments, the split points twice.
            ends.clear();
            ends.extend(run.iter().flat_map(|p| [p.3, p.4]));
            ends.sort_unstable();
            let mut once = ends.chunk_by(|x, y| x == y).filter(|r| r.len() == 1).map(|r| r[0]);
            let (Some(a), Some(b), None) = (once.next(), once.next(), once.next()) else {
                return Err(MeshError::new("kisit-kenar", format!("the subsegments of segment {} do not form a chain", run[0].0)));
            };
            let (pa, pb) = (mesh.pos(a), mesh.pos(b));
            if Dir::between(e, pa).cross(&Dir::between(e, pb)).is_zero() || !frustum.meets_positions(e, &[pa, pb]) {
                continue;
            }
            let (_, front, back, _, _) = run[0];
            silhouettes.push(Silhouette { segment: run[0].0, ends: [a, b], front, back });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    const LOOK: [f64; 3] = [0.0, 0.0, -1.0];
    const UP: [f64; 3] = [0.0, 1.0, 0.0];

    #[test]
    fn view_parameters_make_a_clockwise_frustum_around_the_look_direction() {
        let f = Frustum::from_view(LOOK, UP, PI / 2.0, 2.0).unwrap();
        // tan(45°) = 1: the corners are (∓2, ∓1, -1) scaled to 2^20.
        let m = CORNER_MAX;
        assert_eq!(f.corners(), &[[-m, -m / 2, -m / 2], [-m, m / 2, -m / 2], [m, m / 2, -m / 2], [m, -m / 2, -m / 2]]);
        assert!(f.contains(&[0, 0, -1]) && f.contains(&[1, 0, -1]) && !f.contains(&[0, 0, 1]));
        assert!(!f.contains(&[2, 0, -1]), "on the right side plane");
        assert!(!f.contains(&[0, 1, -1]), "on the top side plane");
        assert!(f.contains(&[0, 99, -100]) && !f.contains(&[0, 101, -100]));
        let tilted = Frustum::from_view([1.0, 2.0, 3.0], [0.3, -1.0, 0.2], 1.0, 16.0 / 9.0).unwrap();
        assert!(tilted.contains(&[1000, 2000, 3000]) && !tilted.contains(&[-1000, -2000, -3000]));
        assert_eq!(tilted, Frustum::from_view([2.0, 4.0, 6.0], [0.3, -1.0, 0.2], 1.0, 16.0 / 9.0).unwrap(), "only the direction counts");
    }

    #[test]
    fn invalid_frustums_are_refused() {
        let bad = |r: Result<Frustum, MeshError>| assert_eq!(r.unwrap_err().rule, "kamera-gecersiz");
        bad(Frustum::from_view([0.0; 3], UP, 1.0, 1.0));
        bad(Frustum::from_view(LOOK, [0.0, 0.0, 2.0], 1.0, 1.0));
        bad(Frustum::from_view(LOOK, UP, 0.0, 1.0));
        bad(Frustum::from_view(LOOK, UP, PI, 1.0));
        bad(Frustum::from_view(LOOK, UP, -1.0, 1.0));
        bad(Frustum::from_view(LOOK, UP, 1.0, 0.0));
        bad(Frustum::from_view(LOOK, UP, 1.0, f64::INFINITY));
        bad(Frustum::from_view([f64::NAN, 0.0, 1.0], UP, 1.0, 1.0));
        bad(Frustum::from_view(LOOK, UP, 1.0, 1e300));
        bad(Frustum::from_view(LOOK, UP, 1e-9, 1.0));
        bad(Frustum::from_view(LOOK, UP, PI - 1e-9, 1.0));
        let ok = [[-1, -1, -1], [-1, 1, -1], [1, 1, -1], [1, -1, -1]];
        Frustum::new(ok).unwrap();
        bad(Frustum::new([ok[0], ok[3], ok[2], ok[1]]));
        bad(Frustum::new([ok[0], ok[2], ok[1], ok[3]]));
        bad(Frustum::new([ok[0], ok[1], ok[2], [0, 0, 0]]));
        bad(Frustum::new([ok[0], ok[1], ok[2], [0, 0, -1]]));
        bad(Frustum::new([[-1, -1, 0], [-1, 1, 0], [1, 1, 0], [1, -1, 0]]));
        bad(Frustum::new([[-1, -1, 1], [-1, 1, 1], [1, 1, 1], [1, -1, 1]]));
        bad(Frustum::new([[0, 0, -(1 << 21)], ok[1], ok[2], ok[3]]));
        Frustum::new([[-CORNER_MAX, -CORNER_MAX, -1], [-CORNER_MAX, CORNER_MAX, -1], [CORNER_MAX, CORNER_MAX, -1], [CORNER_MAX, -CORNER_MAX, -1]]).unwrap();
    }

    /// Points of the triangle (or segment) sampled on a barycentric lattice of size n, as integer multiples of n: some
    /// sample strictly inside proves a meeting.
    fn sampled_meeting(f: &Frustum, e: &Point, p: &[Point], n: i128) -> bool {
        let wide = |q: &Point| q.map(|x| x as i128);
        let (ew, pw): (V3, Vec<V3>) = (wide(e), p.iter().map(wide).collect());
        let mut found = false;
        let mut visit = |w: &[i128]| {
            let q = [0, 1, 2].map(|k| w.iter().zip(&pw).map(|(w, p)| w * p[k]).sum::<i128>() - n * ew[k]);
            found |= f.normals.iter().all(|nrm| dot(nrm, &q) > 0);
        };
        for i in 0..=n {
            if p.len() == 2 {
                visit(&[i, n - i]);
            } else {
                for j in 0..=n - i {
                    visit(&[i, j, n - i - j]);
                }
            }
        }
        found
    }

    #[test]
    fn meeting_the_open_frustum_agrees_with_samples() {
        let mut rng = Rng::new(9);
        let (mut met, mut missed, mut inconclusive) = (0, 0, 0);
        for k in 0..6000 {
            let frustum = loop {
                let corners = [0; 4].map(|_| [0; 3].map(|_| rng.range(-6, 6)));
                if let Ok(f) = Frustum::new(corners) {
                    break f;
                }
            };
            let e = [0; 3].map(|_| rng.range(20, 30));
            let count = if k % 3 == 0 { 2 } else { 3 };
            let p: Vec<Point> = (0..count).map(|_| [0; 3].map(|_| rng.range(0, 50))).collect();
            let meets = frustum.meets(&e, &p);
            // A coarse lattice first, a fine one for thin meetings.
            let sampled = sampled_meeting(&frustum, &e, &p, 24) || meets && sampled_meeting(&frustum, &e, &p, 600);
            assert!(meets || !sampled, "{frustum:?} from {e:?} misses {p:?}, but a sample is inside");
            match (meets, sampled) {
                (true, true) => met += 1,
                (true, false) => inconclusive += 1,
                _ => missed += 1,
            }
        }
        assert!(met > 1000 && missed > 1000, "{met} met, {missed} missed");
        println!("meets: {met} met with a sample inside, {missed} missed, {inconclusive} met without a sample");
        assert!(inconclusive * 500 < met, "{inconclusive} meetings without a sample");
    }

    #[test]
    fn meeting_at_the_boundary_needs_the_open_inside() {
        // The frustum looks along +z with the side planes x = ±z and y = ±z.
        let f = Frustum::new([[-1, -1, 1], [1, -1, 1], [1, 1, 1], [-1, 1, 1]]).unwrap();
        let e = [100, 100, 100];
        let at = |x: i64, y: i64, z: i64| [100 + x, 100 + y, 100 + z];
        assert!(!f.meets(&e, &[at(10, -10, 10), at(10, 10, 10), at(20, 0, 10)]), "touches the side plane x = z along an edge");
        assert!(!f.meets(&e, &[at(10, 10, 10), at(20, 20, 10), at(10, 20, 10)]), "touches the corner ray at a vertex");
        assert!(f.meets(&e, &[at(9, -10, 10), at(10, 10, 10), at(20, 0, 10)]), "crosses the side plane");
        assert!(!f.meets(&e, &[at(-5, -5, -10), at(5, -5, -10), at(0, 5, -10)]), "behind the eye");
        assert!(f.meets(&e, &[at(0, 0, 0), at(1, 0, 10), at(0, 1, 10)]), "a vertex at the eye, the rest inside");
        assert!(!f.meets(&e, &[at(0, 0, 0), at(20, 0, 10), at(20, 1, 10)]), "a vertex at the eye, the rest outside");
        assert!(f.meets(&e, &[at(-50, 0, 10), at(50, 0, 10)]), "a segment across the inside");
        assert!(!f.meets(&e, &[at(-50, 10, 10), at(50, 10, 10)]), "a segment in the top plane y = z");
        assert!(f.meets(&e, &[at(-50, -50, 10), at(50, 50, 10), at(50, -50, 10)]), "a large triangle over half the cross-section");
        assert!(f.meets(&e, &[at(-50, -5, 10), at(50, -5, 10), at(0, 0, -20)]), "a triangle reaching behind the eye");
        assert!(!f.meets(&e, &[at(-50, -50, 10), at(50, -50, 10), at(0, 0, -20)]), "below the frustum and behind the eye");
    }
}
