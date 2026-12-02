//! Intersections of object surfaces (T5.2a, T5.10a): the exact arrangement of their intersection curves and contacts and
//! each object's representation. docs/mimari/ic-ice-gecme.md "3. Kesin kesişim düzenlemesi", "4. Temsil", "5. Denetim
//! ve inceltme", docs/mimari/kesin-temas.md "4. Kesişim katmanı", "5. Temsil"; K7, K16, K28, K33.
//!
//! The layer sits above `surface` and below `recover`; it does not know the mesh (docs/mimari/katmanlar.md). Its input
//! is the prepared surfaces of the objects at their poses; its output is a pure function of them. A scene takes one of
//! two paths:
//!
//! The object pairs whose bounding boxes meet are read from a box index of the objects (`boxes`, T6.3b): the world
//! keeps one across its changes (`intersect_with`), `intersect` builds it.
//!
//! 1. Without contacts (`curves`, `split`): triangle pairs of different objects whose boxes meet (a box tree per
//!    object, `bvh`) are classified exactly (`pair`): disjoint or crossing transversally. The ends of the crossings are
//!    the curve points "edge x triangle"; triple points are where three objects meet. Points are ordered on edges and
//!    along segments with the implicit predicates; the curves are closed polygons. Every intersection point is rounded
//!    to the nearest multiple of 2^k; each cut triangle is split along its curve pieces into sub-polygons, which are
//!    triangulated on the rounded points: the bent triangles. Uncut triangles stay in their facets; K8 joins the
//!    coplanar ones.
//! 2. With an exact contact (a zero sign that is no transversal crossing, or two points at one place): the edge-surface
//!    incidence (`touch`), the contact arrangement whose points merge where names coincide (`graph`), its clusters of
//!    overlapping coplanar facets with their planar graphs (`cluster`), the triangulation of each cluster on the rounded
//!    points (`tile`) and the representations built from them (`contact`): a shared triangle is one triangle of all its
//!    owners.
//!
//! Audit, on both paths: distinct vertices keep distinct points; the triangles of each cut triangle or cluster are
//! positive and do not overlap in its projection and face its way; every pair of representation triangles of which one
//! is bent meets only at shared corners and edges (a shared triangle counts once). If the audit fails, k = 8 is refined
//! to 4 and then 0; at k = 0 the step is refused (`kesisim-yuvarlama`).

mod boxes;
mod bvh;
mod cluster;
mod contact;
mod curves;
mod drawn;
mod envelope;
mod gap;
mod graph;
mod pair;
mod parts;
mod patch;
mod shell_parts;
mod solid;
mod split;
mod store;
mod tile;
mod touch;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub use boxes::BoxIndex;
pub use bvh::{Aabb, Bvh};
pub use cluster::{Cluster, Node, PslgEdge};
pub use drawn::{Drawn, DrawnTriangle, Ratio, check_drawn, drawn};
pub use envelope::{Envelope, EnvelopeCounts, EnvelopePhase, enveloped, enveloped_by_cells, enveloped_by_cells_until, enveloped_until, within};
pub use gap::{Gapped, crosses, gapped, meets};
pub use graph::{Chain, ContactGraph};
pub use pair::{meet_properly, segment_meets_triangle};
pub use parts::{
    Applied, COMPONENT_GAP, Change, Components, Contact, Element, Pairs, Part, Touching, Undo, arrange, components, contacts_of, grown, intersect_component, intersect_parts,
    intersect_parts_with, join_components,
};
pub use shell_parts::{ShellParts, shell_parts};
pub use solid::{inside_closed, outside_solid};
pub use tile::Tiling;
pub use touch::{EdgeKey, EdgeOnSurface};

use crate::error::MeshError;
use crate::grid::Point;
use crate::predicates::{I256, Lpi, Plane, PlaneFrame, Tpi, triangle_normal};
use crate::surface::{AsSurface, Surface, assemble};
use split::{Cut, Vtx};

/// A triangle of an object: (object, triangle of its surface).
pub type TriKey = (u32, u32);

/// The intersection grids tried in order: 2^8, then 2^4, then 2^0 (docs/mimari/ic-ice-gecme.md "5. İnceltme").
pub const GRIDS: [u32; 3] = [8, 4, 0];

/// What an intersection point is (docs/mimari/ic-ice-gecme.md "3.", docs/mimari/kesin-temas.md "4."): its identity
/// across the objects. A contact point (T5.10) is a vertex or a meeting of two edges; the order of the variants keeps
/// the ids of the crossing points of scenes without contacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PointKind {
    /// A vertex of an object where another object's surface meets it. Coincident vertices of several objects are one
    /// point, named by the lowest (object, vertex).
    Vertex { object: u32, vertex: u32 },
    /// The edge (surface vertices ascending) of one object pierces the open inside of a triangle of another (LPI).
    EdgeTriangle { edge_object: u32, edge: [u32; 2], tri_object: u32, triangle: u32 },
    /// Open edges of two objects (the lower object first) meet at one point (an LPI of the first edge's line).
    EdgeEdge { edges: [EdgeKey; 2] },
    /// Triangles of three objects meet at a point inside all three (TPI); ascending by object.
    Triple { triangles: [TriKey; 3] },
}

impl PointKind {
    /// The objects that name the point, ascending. A contact point may lie on the surfaces of more objects.
    pub fn objects(&self) -> Vec<u32> {
        match *self {
            Self::Vertex { object, .. } => vec![object],
            Self::EdgeTriangle { edge_object, tri_object, .. } => vec![edge_object.min(tri_object), edge_object.max(tri_object)],
            Self::EdgeEdge { edges } => vec![edges[0].0, edges[1].0],
            Self::Triple { triangles } => triangles.iter().map(|t| t.0).collect(),
        }
    }
}

/// Where each edge of an object meets the surface of another object (T5.10a1, docs/mimari/kesin-temas.md "4."): the
/// pieces of the edge on that surface and the isolated points, named by what meets there, ascending by edge and object.
/// Errors: `kesisim-tutarsiz` if two triangles of one object name one point differently (never expected).
pub fn incidence(surfaces: &[&Surface]) -> Result<Vec<EdgeOnSurface>, MeshError> {
    touch::incidence(&Scene::new(surfaces))
}

/// The points of a scene's arrangement with contacts (T5.10a2a, docs/mimari/kesin-temas.md "4."): the names of one
/// point merged, the points on each edge and in each triangle, and the segments of the properly crossing triangle
/// pairs with their points in order; and the clusters of overlapping coplanar facets with their planar graphs
/// (T5.10a2b). Errors: `kesisim-tutarsiz` if the names of one point disagree (never expected).
pub fn contact_graph(surfaces: &[&Surface]) -> Result<ContactGraph, MeshError> {
    graph::build(&Scene::new(surfaces))
}

/// The triangulations of a contact graph's clusters on the grid 2^k (T5.10a3a, docs/mimari/kesin-temas.md "4."), in the
/// order of `ContactGraph::clusters`: the constrained Delaunay triangulation of each planar graph on the rounded points
/// and the members covering each triangle. Fails, naming the cluster, where the rounded graph does not triangulate (a
/// failure of the audit on this grid).
pub fn contact_tilings(surfaces: &[&Surface], graph: &ContactGraph, k: u32) -> Result<Vec<Tiling>, String> {
    let scene = Scene::new(surfaces);
    let points: Vec<Point> = graph.points.iter().map(|kind| scene.position(kind, k)).collect();
    contact::tilings(&scene, graph, &points)
}

/// An intersection point and where it is rounded to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntersectionPoint {
    pub kind: PointKind,
    pub position: Point,
}

impl IntersectionPoint {
    /// What a free slot of a world's point list holds (T6.5b, `Arrangement::points`): no point, at no place of the
    /// grid.
    pub const FREE: Self = Self { kind: PointKind::Vertex { object: u32::MAX, vertex: u32::MAX }, position: [i64::MIN; 3] };

    /// Whether this is a free slot.
    pub fn is_free(&self) -> bool {
        *self == Self::FREE
    }
}

/// An intersection curve of two objects: its points (ids into `points`) in order, closed or, where it meets a contact
/// of the two (T5.10), open between two of its points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Curve {
    pub objects: [u32; 2],
    pub points: Vec<u32>,
    /// The last point links back to the first. Always so without contacts.
    pub closed: bool,
}

/// An object's representation (docs/mimari/ic-ice-gecme.md "4."): a prepared surface whose vertices are the object's
/// vertices, then its intersection points; its facets are those of K8 on its triangles, never across a curve piece.
/// The representation of an object nothing cuts is the object's surface itself: the one given, if it is counted
/// (`AsSurface`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Representation {
    pub surface: Arc<Surface>,
    /// The intersection point of each vertex (`u32::MAX` for the object's own vertices).
    pub point_of: Vec<u32>,
    /// The object's triangle each representation triangle comes from.
    pub from: Vec<u32>,
    /// The object's cut triangles, ascending.
    pub cut: Vec<u32>,
}

/// A facet several objects share (docs/mimari/kesin-temas.md "5."): the same triangles in each owner's representation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedFacet {
    /// Each owner (objects ascending): the object, its facet in the object's representation and whether that facet
    /// faces the first owner's way.
    pub owners: Vec<(u32, u32, bool)>,
    /// The triangles by their points (ids into `points`), counterclockwise seen from outside the first owner.
    pub triangles: Vec<[u32; 3]>,
}

/// An edge of the representations of several objects that is a constraint of at least one (docs/mimari/kesin-temas.md
/// "5.", "6."): a piece of an intersection curve or of a contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedEdge {
    /// Its points, ascending.
    pub points: [u32; 2],
    /// Its wings: for each object that holds it, the facets of its two sides (object, facet), ascending; a facet on
    /// both sides (a slit) is there twice.
    pub wings: Vec<(u32, u32)>,
}

/// The intersections of a scene's objects.
///
/// What `intersect` and the oracle (`arrange`) give is in the scene's order: the points sorted by their kinds (a
/// point's id is its place), the curves by their objects, the shared facets by their owners, the shared edges by their
/// points. A world in the local mode keeps the ids of its points across its changes instead (T6.5b, K52,
/// docs/mimari/parca-guncelleme.md "6.4"): its point list has free slots (`IntersectionPoint::FREE`) and its other
/// lists are in no order; `canonical` gives the scene's order again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrangement {
    /// The exponent of the intersection grid the representations use.
    pub k: u32,
    pub points: Vec<IntersectionPoint>,
    pub curves: Vec<Curve>,
    pub representations: Vec<Representation>,
    /// The shared facets, ascending by their owners (empty without contacts).
    pub shared_facets: Vec<SharedFacet>,
    /// The shared edges, ascending by their points.
    pub shared_edges: Vec<SharedEdge>,
}

impl Arrangement {
    /// The arrangement in the scene's order, free of the ids a world keeps: the points sorted by their kinds and
    /// numbered so (free slots dropped), the curves by their objects and then their points, the shared facets by their
    /// owners, the shared edges by their points. Two arrangements are the same but for their ids iff their canonical
    /// forms are equal. Costs the whole arrangement: the tests' comparison, and the rebuild of a world that kept ids.
    pub fn canonical(&self) -> Arrangement {
        let mut order: Vec<u32> = (0..self.points.len() as u32).filter(|&p| !self.points[p as usize].is_free()).collect();
        order.sort_by_key(|&p| self.points[p as usize].kind);
        let mut ids = vec![u32::MAX; self.points.len()];
        for (g, &p) in order.iter().enumerate() {
            ids[p as usize] = g as u32;
        }
        let id = |p: u32| ids[p as usize];
        let mut curves = self.curves.clone();
        curves.iter_mut().for_each(|c| c.points.iter_mut().for_each(|p| *p = id(*p)));
        curves.sort_by(|a, b| (a.objects, &a.points, a.closed).cmp(&(b.objects, &b.points, b.closed)));
        let mut shared_facets = self.shared_facets.clone();
        shared_facets.iter_mut().for_each(|f| f.triangles.iter_mut().flatten().for_each(|p| *p = id(*p)));
        shared_facets.sort_by(|a, b| a.owners.cmp(&b.owners));
        let mut shared_edges = self.shared_edges.clone();
        for e in &mut shared_edges {
            let [p, q] = e.points.map(id);
            e.points = [p.min(q), p.max(q)];
        }
        shared_edges.sort_by_key(|e| e.points);
        let mut representations = self.representations.clone();
        representations.iter_mut().for_each(|r| r.point_of.iter_mut().filter(|p| **p != u32::MAX).for_each(|p| *p = id(*p)));
        let points = order.iter().map(|&p| self.points[p as usize].clone()).collect();
        Arrangement { k: self.k, points, curves, representations, shared_facets, shared_edges }
    }
}

/// The objects' intersection curves, contacts and representations, with the coarsest grid that passes the audit.
/// Errors: `kesisim-yuvarlama` (no grid passes, docs/mimari/ic-ice-gecme.md "5."), `kesisim-tutarsiz` (never
/// expected). The messages name objects by their index and vertices and triangles by their input numbers.
pub fn intersect<S: AsSurface>(surfaces: &[&S]) -> Result<Arrangement, MeshError> {
    intersect_with(surfaces, &object_boxes(surfaces))
}

/// `intersect` with the objects' boxes given (T6.3b): `boxes` holds the box of every non-empty surface
/// (`object_box`, by its index in `surfaces`); the boxes of the others are not read.
pub fn intersect_with<S: AsSurface>(surfaces: &[&S], boxes: &BoxIndex) -> Result<Arrangement, MeshError> {
    intersect_kept(&plain(surfaces), boxes, &|o| surfaces[o].keep()).map(|(arrangement, _)| arrangement)
}

/// The surfaces as the arrangement reads them.
fn plain<'a, S: AsSurface>(surfaces: &[&'a S]) -> Vec<&'a Surface> {
    surfaces.iter().map(|s| s.surface()).collect()
}

/// `intersect_with` on plain surfaces; `keep` gives the surface the representation of an uncut object keeps
/// (`AsSurface::keep`), by the object's index. With the arrangement, whether the scene took the path with contacts.
fn intersect_kept(surfaces: &[&Surface], boxes: &BoxIndex, keep: &dyn Fn(usize) -> Arc<Surface>) -> Result<(Arrangement, bool), MeshError> {
    let prepared = Prepared::with(surfaces, boxes)?;
    let mut last = String::new();
    for k in GRIDS {
        match prepared.draft(k) {
            Ok(draft) => match draft.improper_pairs(false).first() {
                None => return draft.assemble(surfaces, keep).map(|arrangement| (arrangement, prepared.has_contact())),
                Some(&(a, b)) => last = format!("k = {k}: {} and {} meet", draft.name(a), draft.name(b)),
            },
            Err(why) => last = format!("k = {k}: {why}"),
        }
    }
    Err(MeshError::new("kesisim-yuvarlama", format!("no intersection grid keeps the representation valid; {last}")))
}

/// The box of a surface's vertices; None for an empty surface (an object out of the mesh).
pub fn object_box(s: &Surface) -> Option<Aabb> {
    (!s.triangles.is_empty()).then(|| Aabb::of(&s.vertices))
}

/// The box index of the non-empty surfaces, by their index.
pub fn object_boxes<S: AsSurface>(surfaces: &[&S]) -> BoxIndex {
    let mut index = BoxIndex::new();
    for (o, s) in surfaces.iter().enumerate() {
        if let Some(b) = object_box(s.surface()) {
            index.set(o as u32, b);
        }
    }
    index
}

/// The arrangement of a scene, before any rounding: what every grid shares.
pub struct Prepared<'a> {
    scene: Scene<'a>,
    path: Path,
}

/// The two paths of a scene (the module's 1. and 2.).
enum Path {
    Crossing { comb: curves::Combinatorics, cuts: Vec<Cut> },
    Contact(ContactGraph),
}

impl<'a> Prepared<'a> {
    /// The exact arrangement, with contacts where objects touch.
    pub fn new(surfaces: &'a [&'a Surface]) -> Result<Self, MeshError> {
        Self::with(surfaces, &object_boxes(surfaces))
    }

    /// `new` with the objects' boxes given (`intersect_with`).
    pub fn with(surfaces: &'a [&'a Surface], boxes: &BoxIndex) -> Result<Self, MeshError> {
        let scene = Scene::with(surfaces, boxes);
        let path = match curves::arrange(&scene)? {
            Some(comb) => {
                let cuts = comb.by_triangle.keys().map(|&t| Cut::new(&scene, &comb, t)).collect();
                Path::Crossing { comb, cuts }
            }
            None => Path::Contact(graph::build(&scene)?),
        };
        Ok(Self { scene, path })
    }

    /// The exact arrangement of a part of a sharing component, on the component's path (T6.5b,
    /// docs/mimari/parca-guncelleme.md "6.2", "6.3", "10.2"): with `contact` the path with contacts, also when these
    /// objects do not touch by themselves (the second value tells whether they do; a patch takes the result only if
    /// they do); without it the path of crossings, and None if two of the objects touch (the component's path
    /// changes).
    pub(crate) fn forced(surfaces: &'a [&'a Surface], boxes: &BoxIndex, contact: bool) -> Result<Option<(Self, bool)>, MeshError> {
        let scene = Scene::with(surfaces, boxes);
        let (path, touching) = match (curves::arrange(&scene)?, contact) {
            (Some(comb), false) => {
                let cuts = comb.by_triangle.keys().map(|&t| Cut::new(&scene, &comb, t)).collect();
                (Path::Crossing { comb, cuts }, false)
            }
            (None, false) => return Ok(None),
            (comb, true) => (Path::Contact(graph::build(&scene)?), comb.is_none()),
        };
        Ok(Some((Self { scene, path }, touching)))
    }

    /// The scene has an exact contact (the module's 2.).
    pub fn has_contact(&self) -> bool {
        matches!(self.path, Path::Contact(_))
    }

    /// The representations on the grid 2^k, checked except for the pairs of triangles (`Draft::improper_pairs`).
    pub fn draft(&self, k: u32) -> Result<Draft, String> {
        let (comb, cuts) = match &self.path {
            Path::Crossing { comb, cuts } => (comb, cuts),
            Path::Contact(graph) => return contact::draft(&self.scene, graph, k),
        };
        let scene = &self.scene;
        let points: Vec<IntersectionPoint> = comb.points.iter().map(|kind| IntersectionPoint { kind: *kind, position: scene.position(kind, k) }).collect();
        // Distinct vertices keep distinct points.
        let mut at: BTreeMap<Point, String> = BTreeMap::new();
        for (o, s) in scene.surfaces.iter().enumerate() {
            for (v, p) in s.vertices.iter().enumerate() {
                if let Some(other) = at.insert(*p, format!("vertex {} of object {o}", s.source[v])) {
                    return Err(format!("{other} and vertex {} of object {o} are at one point", s.source[v]));
                }
            }
        }
        for p in &points {
            if let Some(other) = at.insert(p.position, scene.name_point(&p.kind)) {
                return Err(format!("{} rounds onto {other}", scene.name_point(&p.kind)));
            }
        }
        // Each object's vertices: its own, then its points ascending.
        let n = scene.surfaces.len();
        let mut used: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); n];
        for cut in cuts {
            used[cut.tri.0 as usize].extend(cut.verts.iter().filter_map(|v| if let Vtx::Point(p) = v { Some(*p) } else { None }));
        }
        let mut objects: Vec<DraftObject> = scene
            .surfaces
            .iter()
            .zip(&used)
            .map(|(s, pts)| {
                let mut positions = s.vertices.clone();
                let mut point_of = vec![u32::MAX; s.vertices.len()];
                positions.extend(pts.iter().map(|&p| points[p as usize].position));
                point_of.extend(pts.iter().copied());
                DraftObject { positions, point_of, triangles: Vec::new(), from: Vec::new(), bent: Vec::new(), cut: Vec::new(), tile_of: Vec::new() }
            })
            .collect();
        let vertex_of_point: Vec<BTreeMap<u32, u32>> = objects
            .iter()
            .map(|obj| obj.point_of.iter().enumerate().filter(|(_, p)| **p != u32::MAX).map(|(v, &p)| (p, v as u32)).collect())
            .collect();
        let mut bent_of: BTreeMap<TriKey, Vec<[u32; 3]>> = BTreeMap::new();
        for cut in cuts {
            let obj = &objects[cut.tri.0 as usize];
            let index = |v: &Vtx| match *v {
                Vtx::Own(v) => v,
                Vtx::Point(p) => vertex_of_point[cut.tri.0 as usize][&p],
            };
            let local: Vec<u32> = cut.verts.iter().map(index).collect();
            let positions: Vec<Point> = local.iter().map(|&v| obj.positions[v as usize]).collect();
            let normal = scene.plane(cut.tri).normal;
            let frame = PlaneFrame::from_normal(normal).expect("non-degenerate triangle");
            let tris = cut.triangulate(&frame, &positions, &normal).ok_or_else(|| format!("the sub-polygons of {} do not triangulate", scene.name_tri(cut.tri)))?;
            check_bent(&frame, &normal, &positions, &tris).map_err(|why| format!("{}: {why}", scene.name_tri(cut.tri)))?;
            bent_of.insert(cut.tri, tris.iter().map(|t| t.map(|v| local[v as usize])).collect());
        }
        for (o, (s, obj)) in scene.surfaces.iter().zip(&mut objects).enumerate() {
            for (t, tri) in s.triangles.iter().enumerate() {
                match bent_of.get(&(o as u32, t as u32)) {
                    None => {
                        obj.triangles.push(*tri);
                        obj.from.push(t as u32);
                        obj.bent.push(false);
                    }
                    Some(list) => {
                        obj.cut.push(t as u32);
                        for b in list {
                            obj.triangles.push(*b);
                            obj.from.push(t as u32);
                            obj.bent.push(true);
                        }
                    }
                }
            }
        }
        let curves = comb.curves.clone();
        let names = scene.surfaces.iter().map(|s| s.input_triangle.clone()).collect();
        Ok(Draft { k, points, curves, objects, names, tiled: None })
    }
}

/// The bent triangles of one cut triangle: positive and pairwise apart in its projection (item 1 of the audit), not
/// degenerate and facing the cut triangle's way (item 2).
fn check_bent(frame: &PlaneFrame, normal: &[i128; 3], positions: &[Point], tris: &[[u32; 3]]) -> Result<(), String> {
    let p2: Vec<[i64; 2]> = positions.iter().map(|p| frame.project(p)).collect();
    let cross = |o: [i64; 2], a: [i64; 2], b: [i64; 2]| (a[0] - o[0]) as i128 * (b[1] - o[1]) as i128 - (a[1] - o[1]) as i128 * (b[0] - o[0]) as i128;
    for t in tris {
        let [a, b, c] = t.map(|v| positions[v as usize]);
        let n = triangle_normal(&a, &b, &c);
        let dot = (0..3).fold(I256::ZERO, |acc, i| acc + I256::mul_i128(n[i], normal[i]));
        if n == [0; 3] || dot.signum() <= 0 {
            return Err("a bent triangle is degenerate or turned".into());
        }
        if cross(p2[t[0] as usize], p2[t[1] as usize], p2[t[2] as usize]) <= 0 {
            return Err("a bent triangle is not positive in projection".into());
        }
    }
    // Two positive triangles have disjoint insides iff an edge line of one has the other on its outer closed side.
    let apart = |s: &[u32; 3], t: &[u32; 3]| {
        (0..3).any(|k| t.iter().all(|&v| cross(p2[s[k] as usize], p2[s[(k + 1) % 3] as usize], p2[v as usize]) <= 0))
    };
    for (i, s) in tris.iter().enumerate() {
        for t in &tris[i + 1..] {
            if !apart(s, t) && !apart(t, s) {
                return Err("two bent triangles overlap in projection".into());
            }
        }
    }
    Ok(())
}

/// The representations on one grid before the last item of the audit and their assembly.
#[derive(Clone, Debug)]
pub struct Draft {
    pub k: u32,
    pub points: Vec<IntersectionPoint>,
    pub curves: Vec<Curve>,
    pub objects: Vec<DraftObject>,
    names: Vec<Vec<u32>>,
    /// The clusters and their tilings of a scene with contacts.
    tiled: Option<contact::Tiled>,
}

/// One object's representation in a draft.
#[derive(Clone, Debug)]
pub struct DraftObject {
    /// The object's vertices, then its intersection points.
    pub positions: Vec<Point>,
    /// The intersection point of each vertex (`u32::MAX` for the object's own vertices).
    pub point_of: Vec<u32>,
    /// The representation's triangles, the object's triangle each comes from and whether it is bent.
    pub triangles: Vec<[u32; 3]>,
    pub from: Vec<u32>,
    pub bent: Vec<bool>,
    /// The cut triangles, ascending.
    pub cut: Vec<u32>,
    /// With contacts: the cluster, the triangle of its tiling and the covering member of each triangle that comes
    /// from a tiling (`None` for the object's own triangles); empty without contacts.
    pub tile_of: Vec<Option<[u32; 3]>>,
}

impl Draft {
    fn tri(&self, (o, t): TriKey) -> [Point; 3] {
        let obj = &self.objects[o as usize];
        obj.triangles[t as usize].map(|v| obj.positions[v as usize])
    }

    /// The clusters of a scene with contacts (none without).
    pub(crate) fn clusters(&self) -> &[Cluster] {
        self.tiled.as_ref().map_or(&[], |tiled| tiled.clusters())
    }

    fn name(&self, (o, t): TriKey) -> String {
        let obj = &self.objects[o as usize];
        let what = if obj.bent[t as usize] { "a bent triangle of" } else { "" };
        format!("{what} triangle {} of object {o}", self.names[o as usize][obj.from[t as usize] as usize]).trim().to_string()
    }

    /// Item 3 of the audit: the pairs of representation triangles (of all objects, one of them bent) that meet
    /// elsewhere than at shared corners and edges, ascending. With `brute` every such pair is checked; otherwise only
    /// the pairs whose boxes meet, found with a box tree.
    pub fn improper_pairs(&self, brute: bool) -> Vec<(TriKey, TriKey)> {
        let keys: Vec<TriKey> = self.objects.iter().enumerate().flat_map(|(o, obj)| (0..obj.triangles.len() as u32).map(move |t| (o as u32, t))).collect();
        let bent = |k: TriKey| self.objects[k.0 as usize].bent[k.1 as usize];
        let mut out = Vec::new();
        if brute {
            for (i, &a) in keys.iter().enumerate() {
                for &b in &keys[i + 1..] {
                    if (bent(a) || bent(b)) && !same_triangle(&self.tri(a), &self.tri(b)) && !meet_properly(&self.tri(a), &self.tri(b)) {
                        out.push((a, b));
                    }
                }
            }
            return out;
        }
        let tree = Bvh::new(keys.iter().map(|&k| Aabb::of(&self.tri(k))).collect());
        let mut found = Vec::new();
        for (i, &a) in keys.iter().enumerate() {
            if !bent(a) {
                continue;
            }
            found.clear();
            tree.query(tree.item_box(i as u32), &mut found);
            for &j in &found {
                let b = keys[j as usize];
                // Each pair once: from its first bent triangle.
                if (j as usize) == i || (bent(b) && (j as usize) < i) {
                    continue;
                }
                if !same_triangle(&self.tri(a), &self.tri(b)) && !meet_properly(&self.tri(a), &self.tri(b)) {
                    out.push(if a < b { (a, b) } else { (b, a) });
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// The representations as prepared surfaces, with the shared facets and edges; `keep` gives the surface an uncut
    /// object's representation keeps. Fails with `kesisim-yuvarlama` if one is not a valid surface.
    pub(crate) fn assemble(self, surfaces: &[&Surface], keep: &dyn Fn(usize) -> Arc<Surface>) -> Result<Arrangement, MeshError> {
        let mut representations = Vec::with_capacity(self.objects.len());
        for (o, (obj, s)) in self.objects.iter().zip(surfaces).enumerate() {
            if obj.cut.is_empty() {
                // An object no curve cuts and no contact tiles is represented by its surface itself (its facets and
                // their order kept).
                representations.push(Representation { surface: keep(o), point_of: obj.point_of.clone(), from: obj.from.clone(), cut: Vec::new() });
                continue;
            }
            let (groups, slits) = match &self.tiled {
                Some(tiled) => tiled.groups(obj, s),
                None => (crossing_groups(obj, s, &self.curves), BTreeSet::new()),
            };
            let mut source = s.source.clone();
            source.resize(obj.positions.len(), u32::MAX);
            let input_triangle = obj.from.iter().map(|&t| s.input_triangle[t as usize]).collect();
            let surface = assemble(obj.positions.clone(), source, s.vertex_of.clone(), obj.triangles.clone(), input_triangle, &groups, &slits)
                .map_err(|e| MeshError::new("kesisim-yuvarlama", format!("object {o}: the representation is not a valid surface: {e}")))?;
            representations.push(Representation { surface: Arc::new(surface), point_of: obj.point_of.clone(), from: obj.from.clone(), cut: obj.cut.clone() });
        }
        let shared_facets = match &self.tiled {
            Some(tiled) => tiled.shared_facets(&self.objects, &representations),
            None => Vec::new(),
        };
        let own_point = |o: usize, v: u32| self.tiled.as_ref().and_then(|tiled| tiled.vertex_point.get(&(o as u32, v)).copied());
        let shared_edges = shared_edges(&representations, &own_point);
        Ok(Arrangement { k: self.k, points: self.points, curves: self.curves, representations, shared_facets, shared_edges })
    }
}

/// The facet groups of a representation without contacts: uncut triangles of one facet joined across their shared
/// edges, each bent one a group; then K8 joins the coplanar ones (T5.9).
fn crossing_groups(obj: &DraftObject, s: &Surface, curves: &[Curve]) -> Vec<u32> {
    let mut rep_of = vec![u32::MAX; s.triangles.len()];
    for (r, (&f, &b)) in obj.from.iter().zip(&obj.bent).enumerate() {
        if !b {
            rep_of[f as usize] = r as u32;
        }
    }
    let mut group: Vec<u32> = (0..obj.triangles.len() as u32).collect();
    for t in 0..s.triangles.len() {
        if rep_of[t] == u32::MAX {
            continue;
        }
        for &u in &s.neighbors[t] {
            if rep_of[u as usize] != u32::MAX && s.facet_of[u as usize] == s.facet_of[t] {
                let (a, b) = (root(&mut group, rep_of[t]), root(&mut group, rep_of[u as usize]));
                if a != b {
                    group[a.max(b) as usize] = a.min(b);
                }
            }
        }
    }
    let groups: Vec<u32> = (0..group.len() as u32).map(|r| root(&mut group, r)).collect();
    join_coplanar(obj, curves, &groups)
}

/// The root of x in a union-find whose roots are their least members.
fn root(g: &mut [u32], mut x: u32) -> u32 {
    while g[x as usize] != x {
        g[x as usize] = g[g[x as usize] as usize];
        x = g[x as usize];
    }
    x
}

/// Two triangles on the same three points: one triangle of two representations (a shared one).
fn same_triangle(a: &[Point; 3], b: &[Point; 3]) -> bool {
    let (mut x, mut y) = (*a, *b);
    x.sort_unstable();
    y.sort_unstable();
    x == y
}

/// The edges of several representations that are a constraint of one, by their points (`point_of`, and `own_point` for
/// an object's vertex that is a point), with their wings.
fn shared_edges(reps: &[Representation], own_point: &dyn Fn(usize, u32) -> Option<u32>) -> Vec<SharedEdge> {
    shared_edges_among(reps.iter().enumerate().map(|(o, r)| (o as u32, r)), &|o, _, v| own_point(o as usize, v))
}

/// `shared_edges` among the representations given with their objects (ascending): `own_point` gives the point at a
/// vertex of an object's own. The edges ascending by their points.
pub(crate) fn shared_edges_among<'r>(
    reps: impl Iterator<Item = (u32, &'r Representation)>,
    own_point: &dyn Fn(u32, &Representation, u32) -> Option<u32>,
) -> Vec<SharedEdge> {
    // An object holding an edge: the object, the facets of the two sides and whether the edge is its constraint.
    type Holder = (u32, [u32; 2], bool);
    let mut found: BTreeMap<[u32; 2], Vec<Holder>> = BTreeMap::new();
    for (o, r) in reps {
        let s = &r.surface;
        let point = |v: u32| match r.point_of[v as usize] {
            u32::MAX => own_point(o, r, v),
            p => Some(p),
        };
        let segment: BTreeSet<[u32; 2]> = s.segments.iter().map(|g| g.vertices).collect();
        for (t, tri) in s.triangles.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
                if a > b {
                    continue;
                }
                let (Some(p), Some(q)) = (point(a), point(b)) else { continue };
                let (f, g) = (s.facet_of[t], s.facet_of[s.neighbors[t][k] as usize]);
                found.entry([p.min(q), p.max(q)]).or_default().push((o, [f.min(g), f.max(g)], segment.contains(&[a, b])));
            }
        }
    }
    found
        .into_iter()
        .filter(|(_, list)| list.len() >= 2 && list.iter().any(|x| x.2))
        .map(|(points, list)| {
            let mut wings: Vec<(u32, u32)> = list.iter().flat_map(|&(o, [f, g], _)| [(o, f), (o, g)]).collect();
            wings.sort_unstable();
            SharedEdge { points, wings }
        })
        .collect()
}

/// K8 on the whole representation (T5.9): the groups of exactly coplanar, same-facing triangles that share an edge
/// that is not a curve piece are joined (a curve piece stays a segment of both objects). A joined group that would hold
/// both sides of a curve piece (the curve crosses a facet with a hole, whose two sides meet around it) keeps the
/// groups it was joined from. Returns the group of each triangle.
fn join_coplanar(obj: &DraftObject, curves: &[Curve], groups: &[u32]) -> Vec<u32> {
    let vertex: BTreeMap<u32, u32> = obj.point_of.iter().enumerate().filter(|(_, p)| **p != u32::MAX).map(|(v, &p)| (p, v as u32)).collect();
    let mut curve: BTreeSet<(u32, u32)> = BTreeSet::new();
    for c in curves {
        let n = c.points.len();
        for i in 0..n - !c.closed as usize {
            if let (Some(&u), Some(&w)) = (vertex.get(&c.points[i]), vertex.get(&c.points[(i + 1) % n])) {
                curve.insert((u.min(w), u.max(w)));
            }
        }
    }
    let mut by_edge: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for (t, tri) in obj.triangles.iter().enumerate() {
        for k in 0..3 {
            by_edge.insert((tri[k], tri[(k + 1) % 3]), t as u32);
        }
    }
    // A union-find over the given groups (labels are triangle ids).
    let mut parent: Vec<u32> = (0..groups.len() as u32).collect();
    let pos = |v: u32| &obj.positions[v as usize];
    let normal = |t: u32| {
        let [p, q, r] = obj.triangles[t as usize].map(pos);
        triangle_normal(p, q, r)
    };
    for (&(a, b), &t) in &by_edge {
        let Some(&u) = by_edge.get(&(b, a)) else { continue };
        if a > b || curve.contains(&(a, b)) || groups[t as usize] == groups[u as usize] {
            continue;
        }
        let [p, q, r] = obj.triangles[t as usize].map(pos);
        let w = obj.triangles[u as usize].into_iter().find(|&v| v != a && v != b).unwrap();
        let (n, m) = (normal(t), normal(u));
        let facing = (0..3).fold(I256::ZERO, |acc, i| acc + I256::mul_i128(n[i], m[i])).signum() > 0;
        if crate::predicates::orient3d(p, q, r, pos(w)) == 0 && facing {
            let (x, y) = (root(&mut parent, groups[t as usize]), root(&mut parent, groups[u as usize]));
            if x != y {
                parent[x.max(y) as usize] = x.min(y);
            }
        }
    }
    let joined: Vec<u32> = groups.iter().map(|&g| root(&mut parent, g)).collect();
    // The joined groups that hold both sides of a curve piece keep their parts.
    let split: BTreeSet<u32> = curve
        .iter()
        .filter_map(|&(a, b)| Some((*by_edge.get(&(a, b))?, *by_edge.get(&(b, a))?)))
        .filter(|&(t, u)| joined[t as usize] == joined[u as usize])
        .map(|(t, _)| joined[t as usize])
        .collect();
    (0..groups.len()).map(|t| if split.contains(&joined[t]) { groups[t] } else { joined[t] }).collect()
}

/// The surfaces with the planes of their triangles, a box tree per object, the objects' boxes and the objects whose
/// boxes meet each one's.
pub(crate) struct Scene<'a> {
    surfaces: &'a [&'a Surface],
    planes: Vec<Vec<Plane>>,
    trees: Vec<Bvh>,
    /// The box of each object (an empty box, meeting none, for an empty surface).
    boxes: Vec<Aabb>,
    /// The other objects with a surface whose boxes meet each object's box, ascending; none for an empty surface.
    neighbours: Vec<Vec<u32>>,
}

impl<'a> Scene<'a> {
    fn new(surfaces: &'a [&'a Surface]) -> Self {
        Self::with(surfaces, &object_boxes(surfaces))
    }

    /// The scene with the objects' boxes read from `index` (`intersect_with`).
    fn with(surfaces: &'a [&'a Surface], index: &BoxIndex) -> Self {
        let n = surfaces.len();
        let none = Aabb::of(&[]);
        let boxes: Vec<Aabb> = (0..n)
            .map(|o| {
                let own = object_box(surfaces[o]);
                if own.is_none() {
                    return none;
                }
                let b = index.get(o as u32).copied();
                debug_assert_eq!(b, own, "the box index holds the box of object {o}");
                b.expect("the box index holds every non-empty surface")
            })
            .collect();
        let mut found = Vec::new();
        let neighbours = (0..n)
            .map(|o| {
                if surfaces[o].triangles.is_empty() {
                    return Vec::new();
                }
                found.clear();
                index.query(&boxes[o], &mut found);
                found.iter().copied().filter(|&b| b as usize != o && (b as usize) < n && !surfaces[b as usize].triangles.is_empty()).collect()
            })
            .collect();
        let planes = surfaces
            .iter()
            .map(|s| {
                s.triangles
                    .iter()
                    .map(|t| {
                        let [a, b, c] = t.map(|v| s.vertices[v as usize]);
                        Plane::of(&a, &b, &c).expect("prepared triangles are not degenerate")
                    })
                    .collect()
            })
            .collect();
        let trees = surfaces
            .iter()
            .map(|s| Bvh::new(s.triangles.iter().map(|t| Aabb::of(&t.map(|v| s.vertices[v as usize]))).collect()))
            .collect();
        Self { surfaces, planes, trees, boxes, neighbours }
    }

    /// The object pairs (a, b), a < b, whose boxes meet, ascending.
    fn object_pairs(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.neighbours.iter().enumerate().flat_map(|(a, list)| list.iter().filter(move |&&b| b as usize > a).map(move |&b| (a as u32, b)))
    }

    fn tri(&self, (o, t): TriKey) -> [Point; 3] {
        let s = self.surfaces[o as usize];
        s.triangles[t as usize].map(|v| s.vertices[v as usize])
    }

    fn plane(&self, (o, t): TriKey) -> &Plane {
        &self.planes[o as usize][t as usize]
    }

    /// The LPI of an "edge x triangle" point, its line from the edge's lower vertex to the higher.
    fn lpi(&self, kind: &PointKind) -> Lpi {
        let PointKind::EdgeTriangle { edge_object, edge, tri_object, triangle } = *kind else { unreachable!("an edge point") };
        let s = self.surfaces[edge_object as usize];
        let (p, q) = (s.vertices[edge[0] as usize], s.vertices[edge[1] as usize]);
        Lpi::new(&p, &q, self.plane((tri_object, triangle))).expect("the edge crosses the plane")
    }

    fn tpi(&self, triangles: &[TriKey; 3]) -> Tpi {
        Tpi::new(triangles.map(|t| *self.plane(t))).expect("the three planes meet at one point")
    }

    /// The two triangles of an edge, ascending.
    fn edge_triangles(&self, (o, e): EdgeKey) -> [u32; 2] {
        let s = self.surfaces[o as usize];
        let v = e[0] as usize;
        let around = &s.umbrellas[s.umbrella_start[v] as usize..s.umbrella_start[v + 1] as usize];
        let mut tris = around.iter().copied().filter(|&t| s.triangles[t as usize].contains(&e[1]));
        let (a, b) = (tris.next().expect("an edge has two triangles"), tris.next().expect("an edge has two triangles"));
        [a.min(b), a.max(b)]
    }

    /// The meeting point of two edges as an LPI of the first edge's line (lower vertex to higher) with the plane of the
    /// lower triangle of the second edge that the line crosses (one of them does: the edges are not collinear).
    fn edge_edge(&self, edges: &[EdgeKey; 2]) -> Lpi {
        let [(a, ea), b] = *edges;
        let s = self.surfaces[a as usize];
        let (p, q) = (s.vertices[ea[0] as usize], s.vertices[ea[1] as usize]);
        self.edge_triangles(b)
            .iter()
            .find_map(|&t| Lpi::new(&p, &q, self.plane((b.0, t))))
            .expect("an edge crosses a plane through the other edge")
    }

    /// The position of an intersection point on the grid 2^k: a vertex where it is, the others rounded.
    fn position(&self, kind: &PointKind, k: u32) -> Point {
        match kind {
            PointKind::Vertex { object, vertex } => self.surfaces[*object as usize].vertices[*vertex as usize],
            PointKind::EdgeTriangle { .. } => self.lpi(kind).round(k),
            PointKind::EdgeEdge { edges } => self.edge_edge(edges).round(k),
            PointKind::Triple { triangles } => self.tpi(triangles).round(k),
        }
    }

    /// The side of an intersection point with respect to a plane.
    fn side(&self, kind: &PointKind, plane: &Plane) -> i32 {
        match kind {
            PointKind::Vertex { object, vertex } => plane.side(&self.surfaces[*object as usize].vertices[*vertex as usize]),
            PointKind::EdgeTriangle { .. } => self.lpi(kind).side(plane),
            PointKind::EdgeEdge { edges } => self.edge_edge(edges).side(plane),
            PointKind::Triple { triangles } => self.tpi(triangles).side(plane),
        }
    }

    fn name_tri(&self, (o, t): TriKey) -> String {
        format!("triangle {} of object {o}", self.surfaces[o as usize].input_triangle[t as usize])
    }

    fn name_edge(&self, (o, e): EdgeKey) -> String {
        let s = self.surfaces[o as usize];
        format!("the edge ({}, {}) of object {o}", s.source[e[0] as usize], s.source[e[1] as usize])
    }

    fn name_triple(&self, t: &[TriKey; 3]) -> String {
        format!("{}, {} and {}", self.name_tri(t[0]), self.name_tri(t[1]), self.name_tri(t[2]))
    }

    fn name_point(&self, kind: &PointKind) -> String {
        match *kind {
            PointKind::EdgeTriangle { edge_object, edge, tri_object, triangle } => {
                let s = self.surfaces[edge_object as usize];
                format!(
                    "the point where the edge ({}, {}) of object {edge_object} pierces {}",
                    s.source[edge[0] as usize],
                    s.source[edge[1] as usize],
                    self.name_tri((tri_object, triangle))
                )
            }
            PointKind::Vertex { object, vertex } => format!("vertex {} of object {object}", self.surfaces[object as usize].source[vertex as usize]),
            PointKind::EdgeEdge { edges } => format!("the point where {} meets {}", self.name_edge(edges[0]), self.name_edge(edges[1])),
            PointKind::Triple { triangles } => format!("the triple point of {}", self.name_triple(&triangles)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square ring in z = 0 (outer corners 0-3, inner 4-7) of 8 triangles facing +z, each its own group.
    fn ring(point_of: Vec<u32>) -> DraftObject {
        let positions = vec![[0, 0, 0], [30, 0, 0], [30, 30, 0], [0, 30, 0], [10, 10, 0], [20, 10, 0], [20, 20, 0], [10, 20, 0]];
        let mut triangles = Vec::new();
        for i in 0..4u32 {
            let (o, p, a, b) = (i, (i + 1) % 4, 4 + i, 4 + (i + 1) % 4);
            triangles.push([o, p, b]);
            triangles.push([o, b, a]);
        }
        let n = triangles.len();
        DraftObject { positions, point_of, triangles, from: (0..n as u32).collect(), bent: vec![true; n], cut: (0..n as u32).collect(), tile_of: Vec::new() }
    }

    #[test]
    fn k8_joins_coplanar_triangles_but_not_around_a_curve_piece() {
        let groups: Vec<u32> = (0..8).collect();
        // No curve: the whole ring is one facet.
        let free = ring(vec![u32::MAX; 8]);
        assert!(join_coplanar(&free, &[], &groups).iter().all(|&g| g == 0));
        // A curve piece across the ring (outer corner 0 to inner corner 4, points 0 and 1): its two sides would meet
        // around the ring, so the ring keeps its groups.
        let mut point_of = vec![u32::MAX; 8];
        (point_of[0], point_of[4]) = (0, 1);
        let cut = ring(point_of);
        let curve = Curve { objects: [0, 1], points: vec![0, 1], closed: true };
        assert_eq!(join_coplanar(&cut, std::slice::from_ref(&curve), &groups), groups);
    }
}
