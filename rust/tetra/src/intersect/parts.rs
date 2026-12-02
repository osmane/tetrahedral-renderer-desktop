//! The arrangement by sharing components (T6.3c, K48; docs/mimari/olcek.md "5."). Two objects are neighbours when
//! their boxes are at most `COMPONENT_GAP` apart on every axis; a sharing component is a connected set of neighbours.
//! Each component is intersected alone, with its own path and grid (`intersect` on the scene of its objects), and the
//! arrangement of the scene is the union of the components' with the point ids of the whole scene (the points sorted
//! by their kinds, as `intersect` numbers them).
//!
//! Rounding moves a point at most 2^(k-1) <= 2^7 on an axis (to the nearest multiple of 2^k), so an object's
//! representation lies within its box grown by 2^7: the representations of two components are apart, no point of one
//! falls on a vertex of the other, and the audit of a component needs no other.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::patch::{Patch, Patched};
use super::store::{self, Index, Op};
use super::{Aabb, Arrangement, BoxIndex, Curve, GRIDS, IntersectionPoint, PointKind, Representation, SharedEdge, SharedFacet, intersect_kept, object_boxes};
use crate::error::MeshError;
use crate::grid::Point;
use crate::surface::{AsSurface, Surface};

/// Objects whose boxes are at most this far apart on every axis are neighbours: twice the largest rounding, 2^7.
pub const COMPONENT_GAP: i64 = 1 << GRIDS[0];

/// The box grown by d on every side.
pub fn grown(b: &Aabb, d: i64) -> Aabb {
    Aabb { lo: b.lo.map(|x| x - d), hi: b.hi.map(|x| x + d) }
}

/// The sharing components that hold the objects `seeds`, from their boxes in `boxes`: each ascending, the components
/// ascending by their first object. `present(o)` tells whether o is in the scene (an object with a box but out of the
/// mesh is not). Costs a query of the index per object of the components.
pub fn components(boxes: &BoxIndex, seeds: impl IntoIterator<Item = u32>, present: &dyn Fn(u32) -> bool) -> Vec<Vec<u32>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut found = Vec::new();
    for s in seeds {
        if !present(s) || !seen.insert(s) {
            continue;
        }
        let mut component = vec![s];
        let mut i = 0;
        while i < component.len() {
            let o = component[i];
            i += 1;
            let b = boxes.get(o).expect("an object in the scene has a box");
            found.clear();
            boxes.query(&grown(b, COMPONENT_GAP), &mut found);
            component.extend(found.iter().copied().filter(|&x| present(x) && seen.insert(x)));
        }
        component.sort_unstable();
        out.push(component);
    }
    out.sort_unstable();
    out
}

/// The arrangement of one component (its objects ascending, each with a surface): the scene of their surfaces
/// intersected alone and its object ids mapped back to the scene's; an increasing map keeps every order the
/// arrangement has. The representations are in the order of `objects`, the point ids the component's own. A lone object
/// is its own representation on the first grid. Errors are `intersect`'s, with the objects named by their scene ids.
pub fn intersect_component<S: AsSurface>(surfaces: &[&S], objects: &[u32]) -> Result<Arrangement, MeshError> {
    intersect_component_of(&|o| surfaces[o as usize].surface(), &|o| surfaces[o as usize].keep(), objects).map(|(arrangement, _)| arrangement)
}

/// `intersect_component` with the surface of each object asked for, and the surface its representation keeps if
/// nothing cuts it (`AsSurface::keep`): only the component's objects are read. With the arrangement, whether the
/// component took the path with contacts.
pub(super) fn intersect_component_of<'a>(
    surface_of: &dyn Fn(u32) -> &'a Surface,
    keep: &dyn Fn(u32) -> Arc<Surface>,
    objects: &[u32],
) -> Result<(Arrangement, bool), MeshError> {
    if let [o] = objects {
        return Ok((alone(keep(*o)), false));
    }
    let local: Vec<&Surface> = objects.iter().map(|&o| surface_of(o)).collect();
    let (mut arrangement, contact) =
        intersect_kept(&local, &object_boxes(&local), &|k| keep(objects[k])).map_err(|e| MeshError::new(e.rule, rename_objects(&e.message, objects)))?;
    name_objects(&mut arrangement, objects);
    Ok((arrangement, contact))
}

/// Gives the objects of an arrangement of the scene `objects` (ascending) their ids in it: in the kinds of the points,
/// the curves, the owners of the shared facets and the wings of the shared edges.
pub(super) fn name_objects(arrangement: &mut Arrangement, objects: &[u32]) {
    let id = |o: u32| objects[o as usize];
    for p in &mut arrangement.points {
        p.kind = renamed(&p.kind, objects);
    }
    for c in &mut arrangement.curves {
        c.objects = c.objects.map(id);
    }
    for f in &mut arrangement.shared_facets {
        f.owners.iter_mut().for_each(|x| x.0 = id(x.0));
    }
    for e in &mut arrangement.shared_edges {
        e.wings.iter_mut().for_each(|x| x.0 = id(x.0));
    }
}

/// What `intersect` gives an object that no curve and no contact meet: its surface, its triangles uncut.
fn alone(s: Arc<Surface>) -> Arrangement {
    let rep = Representation { point_of: vec![u32::MAX; s.vertices.len()], from: (0..s.triangles.len() as u32).collect(), cut: Vec::new(), surface: s };
    Arrangement { k: GRIDS[0], points: Vec::new(), curves: Vec::new(), representations: vec![rep], shared_facets: Vec::new(), shared_edges: Vec::new() }
}

/// A point's kind with its objects mapped by `ids`.
fn renamed(kind: &PointKind, ids: &[u32]) -> PointKind {
    let id = |o: u32| ids[o as usize];
    match *kind {
        PointKind::Vertex { object, vertex } => PointKind::Vertex { object: id(object), vertex },
        PointKind::EdgeTriangle { edge_object, edge, tri_object, triangle } => {
            PointKind::EdgeTriangle { edge_object: id(edge_object), edge, tri_object: id(tri_object), triangle }
        }
        PointKind::EdgeEdge { edges } => PointKind::EdgeEdge { edges: edges.map(|(o, e)| (id(o), e)) },
        PointKind::Triple { triangles } => PointKind::Triple { triangles: triangles.map(|(o, t)| (id(o), t)) },
    }
}

/// A message of the intersections with its objects ("object 3", "objects [0, 1]") named by `ids`.
pub fn rename_objects(message: &str, ids: &[u32]) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(at) = rest.find("object") {
        let (head, tail) = rest.split_at(at + "object".len());
        out.push_str(head);
        rest = tail;
        // "object N" or "objects [N, M]".
        let list = if let Some(t) = rest.strip_prefix("s [") {
            out.push_str("s [");
            rest = t;
            true
        } else if let Some(t) = rest.strip_prefix(' ') {
            out.push(' ');
            rest = t;
            false
        } else {
            continue;
        };
        loop {
            let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits == 0 {
                break;
            }
            let n: usize = rest[..digits].parse().expect("digits");
            match ids.get(n) {
                Some(o) => out.push_str(&o.to_string()),
                None => out.push_str(&rest[..digits]),
            }
            rest = &rest[digits..];
            match rest.strip_prefix(", ") {
                Some(t) if list => {
                    out.push_str(", ");
                    rest = t;
                }
                _ => break,
            }
        }
    }
    out.push_str(rest);
    out
}

/// The arrangement of a scene of n objects from its components' (`intersect_component`, in any order): the points of
/// all sorted by their kinds and numbered so, the curves by their objects, the shared facets by their owners and the
/// shared edges by their points, each component's own order kept; the grid is the finest of the components' (the
/// first grid without one). An object in no component has an empty representation.
pub fn join_components(n: usize, parts: Vec<(Vec<u32>, Arrangement)>) -> Arrangement {
    let k = parts.iter().map(|(_, a)| a.k).min().unwrap_or(GRIDS[0]);
    // The scene id of each point of each part.
    let mut order: Vec<(PointKind, usize, u32)> = Vec::new();
    for (i, (_, a)) in parts.iter().enumerate() {
        order.extend(a.points.iter().enumerate().map(|(p, x)| (x.kind, i, p as u32)));
    }
    order.sort_unstable();
    let mut ids: Vec<Vec<u32>> = parts.iter().map(|(_, a)| vec![0; a.points.len()]).collect();
    for (g, &(_, i, p)) in order.iter().enumerate() {
        ids[i][p as usize] = g as u32;
    }
    let mut points = vec![None; order.len()];
    let mut curves = Vec::new();
    let mut shared_facets = Vec::new();
    let mut shared_edges = Vec::new();
    let mut representations: Vec<Representation> = (0..n).map(|_| empty_representation()).collect();
    for (i, (objects, a)) in parts.into_iter().enumerate() {
        let id = |p: u32| ids[i][p as usize];
        for (p, x) in a.points.into_iter().enumerate() {
            points[ids[i][p] as usize] = Some(x);
        }
        curves.extend(a.curves.into_iter().map(|mut c| {
            c.points.iter_mut().for_each(|p| *p = id(*p));
            c
        }));
        shared_facets.extend(a.shared_facets.into_iter().map(|mut f| {
            f.triangles.iter_mut().flatten().for_each(|p| *p = id(*p));
            f
        }));
        shared_edges.extend(a.shared_edges.into_iter().map(|mut e| {
            e.points = e.points.map(id);
            e
        }));
        for (&o, mut rep) in objects.iter().zip(a.representations) {
            rep.point_of.iter_mut().filter(|p| **p != u32::MAX).for_each(|p| *p = id(*p));
            representations[o as usize] = rep;
        }
    }
    curves.sort_by_key(|c| c.objects);
    shared_facets.sort_by(|a, b| a.owners.cmp(&b.owners));
    shared_edges.sort_by_key(|e| e.points);
    let points = points.into_iter().map(|p| p.expect("every point has an id")).collect();
    Arrangement { k, points, curves, representations, shared_facets, shared_edges }
}

/// The representation of an object out of the scene: what `intersect` gives an empty surface.
pub(super) fn empty_representation() -> Representation {
    Representation { surface: Arc::new(Surface::empty()), point_of: Vec::new(), from: Vec::new(), cut: Vec::new() }
}

/// The arrangement of a scene by its sharing components (K48) with the components: each component intersected alone
/// and the results joined (`components`, `intersect_component`, `join_components`); the oracle of what the world keeps
/// (T6.3c2). `boxes` holds the box of every non-empty surface. Errors are those of the first component that fails.
pub fn arrange<S: AsSurface>(surfaces: &[&S], boxes: &BoxIndex) -> Result<(Arrangement, Components), MeshError> {
    let present = |o: u32| surfaces.get(o as usize).is_some_and(|s| !s.surface().triangles.is_empty());
    let mut parts = Vec::new();
    for c in components(boxes, 0..surfaces.len() as u32, &present) {
        let (a, contact) = intersect_component_of(&|o| surfaces[o as usize].surface(), &|o| surfaces[o as usize].keep(), &c)?;
        parts.push((c, a, contact));
    }
    let components = Components::of(surfaces.len(), &parts);
    Ok((join_components(surfaces.len(), parts.into_iter().map(|(c, a, _)| (c, a)).collect()), components))
}

/// The arrangement of a scene by its sharing components (`arrange`).
pub fn intersect_parts_with<S: AsSurface>(surfaces: &[&S], boxes: &BoxIndex) -> Result<Arrangement, MeshError> {
    arrange(surfaces, boxes).map(|(a, _)| a)
}

/// `intersect_parts_with` with the boxes indexed here.
pub fn intersect_parts<S: AsSurface>(surfaces: &[&S]) -> Result<Arrangement, MeshError> {
    intersect_parts_with(surfaces, &object_boxes(surfaces))
}

// ---------------------------------------------------------------------------------------------------------------
// Persistent components (T6.3c2, T6.3d1, T6.5b).

const NONE: u32 = u32::MAX;

/// Object pairs, found by either object (T6.5b, docs/mimari/parca-guncelleme.md "6.5"): a change writes only the pairs
/// of the objects it computes again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pairs {
    /// (a, b) and (b, a) for every pair.
    both: BTreeSet<(u32, u32)>,
}

impl Pairs {
    fn of(list: impl IntoIterator<Item = [u32; 2]>) -> Self {
        let mut pairs = Self::default();
        list.into_iter().for_each(|p| {
            pairs.insert(p);
        });
        pairs
    }

    /// The number of pairs.
    pub fn len(&self) -> usize {
        self.both.len() / 2
    }

    pub fn is_empty(&self) -> bool {
        self.both.is_empty()
    }

    /// The pairs, each ascending, in ascending order.
    pub fn iter(&self) -> impl Iterator<Item = [u32; 2]> + '_ {
        self.both.iter().filter(|(a, b)| a < b).map(|&(a, b)| [a, b])
    }

    /// The objects paired with o, ascending. Costs them.
    pub fn with(&self, o: u32) -> impl Iterator<Item = u32> + '_ {
        self.both.range((o, 0)..=(o, u32::MAX)).map(|&(_, b)| b)
    }

    pub fn contains(&self, [a, b]: [u32; 2]) -> bool {
        self.both.contains(&(a, b))
    }

    /// True if the pair was not there.
    pub(super) fn insert(&mut self, [a, b]: [u32; 2]) -> bool {
        self.both.insert((b, a));
        self.both.insert((a, b))
    }

    /// True if the pair was there.
    pub(super) fn remove(&mut self, [a, b]: [u32; 2]) -> bool {
        self.both.remove(&(b, a));
        self.both.remove(&(a, b))
    }
}

/// The contacts of a component by pair, found by either object (`Pairs` with the largest element each pair shares).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touching {
    both: BTreeMap<(u32, u32), Element>,
}

impl Touching {
    fn of(list: impl IntoIterator<Item = Contact>) -> Self {
        let mut touching = Self::default();
        list.into_iter().for_each(|c| {
            touching.insert(c);
        });
        touching
    }

    pub fn len(&self) -> usize {
        self.both.len() / 2
    }

    pub fn is_empty(&self) -> bool {
        self.both.is_empty()
    }

    /// The contacts by pair, ascending.
    pub fn iter(&self) -> impl Iterator<Item = Contact> + '_ {
        self.both.iter().filter(|((a, b), _)| a < b).map(|(&(a, b), &element)| Contact { objects: [a, b], element })
    }

    /// The objects in contact with o, ascending. Costs them.
    pub fn with(&self, o: u32) -> impl Iterator<Item = u32> + '_ {
        self.both.range((o, 0)..=(o, u32::MAX)).map(|(&(_, b), _)| b)
    }

    /// The element the pair shared before, if it was in contact.
    pub(super) fn insert(&mut self, c: Contact) -> Option<Element> {
        let [a, b] = c.objects;
        self.both.insert((b, a), c.element);
        self.both.insert((a, b), c.element)
    }

    pub(super) fn remove(&mut self, [a, b]: [u32; 2]) -> Option<Element> {
        self.both.remove(&(b, a));
        self.both.remove(&(a, b))
    }
}

/// A sharing component of an arrangement: its objects ascending, its grid and path, how many things of it the
/// arrangement's lists hold (points, curves, shared facets and edges) and the pairs of its objects that share
/// something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub objects: Vec<u32>,
    pub k: u32,
    /// Whether it took the path with contacts (docs/mimari/kesin-temas.md "4."): a part of it is intersected again on
    /// the same path (T6.5b).
    pub contact: bool,
    /// The number of its points, curves, shared facets and shared edges in the arrangement's lists.
    pub held: usize,
    /// The object pairs that share a curve, a shared facet or edge, or a point (`shared_pairs`).
    pub shares: Pairs,
    /// The object pairs with an intersection curve.
    pub crossing: Pairs,
    /// The contacts of its objects (`contacts_of`).
    pub contacts: Touching,
}

impl Part {
    pub(super) fn of(objects: Vec<u32>, a: &Arrangement, contact: bool) -> Self {
        let held = a.points.len() + a.curves.len() + a.shared_facets.len() + a.shared_edges.len();
        let (shares, contacts) = if held > 0 { (shared_pairs(&objects, a), contacts_of(a, &objects)) } else { (Vec::new(), Vec::new()) };
        Self { objects, k: a.k, contact, held, shares: Pairs::of(shares), crossing: Pairs::of(a.curves.iter().map(|c| c.objects)), contacts: Touching::of(contacts) }
    }

    /// Whether the arrangement's lists hold anything of it.
    pub fn has_elements(&self) -> bool {
        self.held > 0
    }
}

/// The objects that hold each point of an arrangement (`objects` are those of its representations, in their order):
/// those whose representations have the point as a vertex, an own vertex at its place among them.
fn holders(a: &Arrangement, objects: &[u32]) -> Vec<Vec<u32>> {
    let at: BTreeMap<Point, u32> = a.points.iter().enumerate().map(|(k, p)| (p.position, k as u32)).collect();
    let mut holders: Vec<Vec<u32>> = vec![Vec::new(); a.points.len()];
    for (&o, rep) in objects.iter().zip(&a.representations) {
        for (k, &p) in rep.point_of.iter().enumerate() {
            let point = if p == NONE { at.get(&rep.surface.vertices[k]).copied() } else { Some(p) };
            if let Some(p) = point {
                holders[p as usize].push(o);
            }
        }
    }
    holders
}

/// The object pairs that share something (docs/mimari/yerel-guncelleme.md "2."): each curve's pair, the objects of
/// each shared facet and shared edge, and the objects that hold one point (`held`: the holders of each point);
/// ascending.
pub(super) fn sharing_pairs<'a>(
    curves: impl Iterator<Item = &'a Curve>,
    facets: impl Iterator<Item = &'a SharedFacet>,
    edges: impl Iterator<Item = &'a SharedEdge>,
    held: impl Iterator<Item = &'a [u32]>,
) -> Vec<[u32; 2]> {
    let mut groups: Vec<Vec<u32>> = curves.map(|c| c.objects.to_vec()).collect();
    groups.extend(facets.map(|f| f.owners.iter().map(|&(o, _, _)| o).collect()));
    groups.extend(edges.map(|e| e.wings.iter().map(|&(o, _)| o).collect()));
    groups.extend(held.filter(|h| h.len() > 1).map(|h| h.to_vec()));
    let mut pairs = Vec::new();
    for mut g in groups {
        g.sort_unstable();
        g.dedup();
        for (i, &x) in g.iter().enumerate() {
            pairs.extend(g[i + 1..].iter().map(|&y| [x, y]));
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
    pairs
}

/// The object pairs of a component that share something, from the component's arrangement (`intersect_component`:
/// representations in the order of `objects`), ascending.
pub(super) fn shared_pairs(objects: &[u32], a: &Arrangement) -> Vec<[u32; 2]> {
    let held = if a.points.is_empty() { Vec::new() } else { holders(a, objects) };
    sharing_pairs(a.curves.iter(), a.shared_facets.iter(), a.shared_edges.iter(), held.iter().map(|h| &h[..]))
}

/// The sharing components of an arrangement by their first objects, and the component of each object of the scene
/// (none for an object out of it: removed or out of the mesh). A change touches only the components it dissolves, adds
/// and patches (`Components::change`, `Change::apply`). A world that keeps the ids of its points holds the keys of its
/// arrangement here (`store::Index`); they are no part of what two sets of components are compared by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Components {
    pub(super) parts: BTreeMap<u32, Part>,
    pub(super) part_of: Vec<u32>,
    /// The number of components on each grid of `GRIDS`.
    grids: [u32; GRIDS.len()],
    /// The components with elements.
    pub(super) with_elements: BTreeSet<u32>,
    pub(super) keys: Keys,
}

/// The keys of an arrangement with kept ids (None while its ids are the scene's numbering); equal to any other.
#[derive(Clone, Debug, Default)]
pub(super) struct Keys(pub(super) Option<Box<Index>>);

impl PartialEq for Keys {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Keys {}

fn grid_index(k: u32) -> usize {
    GRIDS.iter().position(|&g| g == k).expect("a grid of GRIDS")
}

impl Components {
    /// The components of a scene of n objects from the components' arrangements and paths.
    fn of(n: usize, parts: &[(Vec<u32>, Arrangement, bool)]) -> Self {
        let mut components = Self { part_of: vec![NONE; n], ..Self::default() };
        for (objects, a, contact) in parts {
            components.insert(Part::of(objects.clone(), a, *contact));
        }
        components
    }

    /// The number of components.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The components ascending by their first objects.
    pub fn parts(&self) -> impl Iterator<Item = &Part> {
        self.parts.values()
    }

    /// The component of object o.
    pub fn part(&self, o: u32) -> Option<&Part> {
        self.parts.get(self.part_of.get(o as usize)?)
    }

    /// The contacts of the arrangement by pair (`contacts_of` of each component with elements). Costs the components
    /// with elements and their contacts.
    pub fn contacts(&self) -> Vec<Contact> {
        let mut out: Vec<Contact> = self.with_elements.iter().flat_map(|k| self.parts[k].contacts.iter()).collect();
        out.sort_unstable();
        out
    }

    /// The finest grid of the components (the first grid without one): the arrangement's k.
    pub fn k(&self) -> u32 {
        GRIDS.iter().zip(&self.grids).filter(|(_, n)| **n > 0).map(|(&k, _)| k).min().unwrap_or(GRIDS[0])
    }

    /// The number of points of `arrangement`, the arrangement of these components: its slots that are not free.
    pub fn points(&self, arrangement: &Arrangement) -> usize {
        arrangement.points.len() - self.keys.0.as_ref().map_or(0, |x| x.free.len())
    }

    /// The point at a grid position, in an arrangement with kept ids (None in one without: a world asks only after a
    /// local change).
    pub fn point_at(&self, p: &Point) -> Option<u32> {
        debug_assert!(self.keys.0.is_some(), "the arrangement keeps its ids");
        self.keys.0.as_ref()?.at.get(p).copied()
    }

    /// The places in `Arrangement::shared_facets` of the shared facets object o owns, in an arrangement with kept ids.
    /// Costs them.
    pub fn facets_of(&self, o: u32) -> impl Iterator<Item = u32> + '_ {
        debug_assert!(self.keys.0.is_some(), "the arrangement keeps its ids");
        self.keys.0.iter().flat_map(move |x| x.facets.range((o, 0)..=(o, u32::MAX)).map(|&(_, at)| at))
    }

    pub(super) fn insert(&mut self, part: Part) {
        let key = part.objects[0];
        for &o in &part.objects {
            if self.part_of.len() <= o as usize {
                self.part_of.resize(o as usize + 1, NONE);
            }
            self.part_of[o as usize] = key;
        }
        self.grids[grid_index(part.k)] += 1;
        if part.has_elements() {
            self.with_elements.insert(key);
        }
        self.parts.insert(key, part);
    }

    pub(super) fn remove(&mut self, key: u32) -> Part {
        let part = self.parts.remove(&key).expect("a component");
        for &o in &part.objects {
            self.part_of[o as usize] = NONE;
        }
        self.grids[grid_index(part.k)] -= 1;
        self.with_elements.remove(&key);
        part
    }

    /// The change of the arrangement of these components (`arrangement`) after the objects `changed` changed: the
    /// scene has n objects, the surface of each is `surface_of`'s now (an empty one for an object out of the scene)
    /// and `boxes` holds the box of every non-empty one.
    ///
    /// With `kept` the ids of the arrangement's points are kept (a world in the local mode; T6.5b), and where it can
    /// be, the component of the changed objects is patched: only they, the objects they share something with and the
    /// objects near these are intersected again (`patch`; `kept` gives the box a changed object had before, if it was
    /// in the scene). Otherwise, and where a patch cannot be verified, the components that held the changed objects
    /// and those that hold them now, with every component these reach, are dissolved and the new ones intersected
    /// whole (`intersect_component`). Only the surfaces of the objects intersected are asked for. Errors are those of
    /// the first new component that fails.
    pub fn change<'a>(
        &self,
        arrangement: &Arrangement,
        n: usize,
        surface_of: &dyn Fn(u32) -> &'a Arc<Surface>,
        boxes: &BoxIndex,
        changed: &[u32],
        kept: Option<&dyn Fn(u32) -> Option<Aabb>>,
    ) -> Result<Change, MeshError> {
        let whole = |c: Vec<u32>| -> Result<(Part, Arrangement), MeshError> {
            let (a, contact) = intersect_component_of(&|o| surface_of(o), &|o| Arc::clone(surface_of(o)), &c)?;
            Ok((Part::of(c, &a, contact), a))
        };
        if let Some(old_box) = kept
            && let Some((patch, dissolved, alone)) = self.patch(arrangement, n, surface_of, boxes, changed, old_box)
        {
            let added = alone.into_iter().map(whole).collect::<Result<_, _>>()?;
            return Ok(Change { n, kept: true, dissolved, added, patch: Some(patch) });
        }
        let present = |o: u32| (o as usize) < n && !surface_of(o).triangles.is_empty();
        let mut seeds: BTreeSet<u32> = changed.iter().copied().collect();
        for &c in changed {
            if let Some(p) = self.part(c) {
                seeds.extend(p.objects.iter().copied());
            }
        }
        let new = components(boxes, seeds.iter().copied(), &present);
        let key = |o: u32| self.part_of.get(o as usize).copied().filter(|&k| k != NONE);
        let dissolved: BTreeSet<u32> = seeds.iter().chain(new.iter().flatten()).filter_map(|&o| key(o)).collect();
        let added = new.into_iter().map(whole).collect::<Result<_, _>>()?;
        Ok(Change { n, kept: kept.is_some(), dissolved: dissolved.into_iter().collect(), added, patch: None })
    }
}

/// What a change of some objects does to an arrangement (`Components::change`): the components it dissolves (by their
/// first objects), the new ones with their arrangements (`intersect_component`) and the component it patches.
#[derive(Clone, Debug)]
pub struct Change {
    pub(super) n: usize,
    /// The ids of the arrangement's points are kept.
    pub(super) kept: bool,
    pub(super) dissolved: Vec<u32>,
    pub(super) added: Vec<(Part, Arrangement)>,
    pub(super) patch: Option<Patch>,
}

/// A change applied (`Change::apply`).
#[derive(Clone, Debug)]
pub struct Applied {
    /// What puts the arrangement and its components back.
    pub undo: Undo,
    /// The objects whose representations' surfaces changed, ascending (a renamed one keeps its surface).
    pub changed: Vec<u32>,
    /// The object pairs that shared something before the change or share something after it, among the pairs with an
    /// object written; ascending.
    pub shares: Vec<[u32; 2]>,
    /// The objects whose representations and elements the change wrote (`written`) and the objects whose records it
    /// may touch (`touched`: the written ones and those near them, now or before the change, which may hold a point
    /// with them or name them in a placement's record; or all the objects of the components written whole);
    /// ascending.
    pub written: Vec<u32>,
    pub touched: Vec<u32>,
    /// Whether a component was patched: only a part of it intersected again (`Components::change` with kept ids).
    pub patched: bool,
}

/// The lowest object a point's kind names: the one whose component holds it.
fn first_object(kind: &PointKind) -> u32 {
    match *kind {
        PointKind::Vertex { object, .. } => object,
        PointKind::EdgeTriangle { edge_object, tri_object, .. } => edge_object.min(tri_object),
        PointKind::EdgeEdge { edges } => edges[0].0,
        PointKind::Triple { triangles } => triangles[0].0,
    }
}

impl Change {
    /// Applies the change in place to `arrangement`, the arrangement of `components`; both become those after the
    /// change. The representations of the dissolved components' objects become the new components' (empty for an
    /// object in none).
    ///
    /// Where the ids are kept (`Components::change` with `kept`), only what the change computed is written
    /// (`apply_kept`): a point keeps its id while its kind stays. Otherwise the ids are the scene's numbering: when a
    /// dissolved or a new component has elements, the points of the kept components and the new ones are merged again
    /// by their kinds and numbered so, and the kept elements and the representations with points renamed (as
    /// `join_components` gives them); this costs the arrangement's elements and is the rebuild's way.
    pub fn apply(self, arrangement: &mut Arrangement, components: &mut Components) -> Applied {
        if self.kept {
            return self.apply_kept(arrangement, components);
        }
        let Change { n, dissolved, added, .. } = self;
        let mut undo = Undo::before(arrangement, components);
        // An arrangement that kept its ids goes back to the scene's numbering as a whole.
        if let Some(keys) = components.keys.0.take() {
            let canonical = arrangement.canonical();
            undo.whole = Some(Box::new((std::mem::replace(arrangement, canonical), keys)));
        }
        if arrangement.representations.len() < n {
            arrangement.representations.resize_with(n, empty_representation);
        }
        if components.part_of.len() < n {
            components.part_of.resize(n, NONE);
        }
        let elements = dissolved.iter().any(|k| components.with_elements.contains(k)) || added.iter().any(|(p, _)| p.has_elements());
        let mut gone: BTreeSet<u32> = BTreeSet::new();
        let mut shares: BTreeSet<[u32; 2]> = BTreeSet::new();
        for &key in &dissolved {
            let part = components.remove(key);
            gone.extend(part.objects.iter().copied());
            shares.extend(part.shares.iter());
            undo.removed.push(part);
        }
        let (parts, mut arrangements): (Vec<Part>, Vec<Arrangement>) = added.into_iter().unzip();
        let mut changed = BTreeSet::new();
        let mut touched: BTreeSet<u32> = gone.clone();
        if elements {
            let objects: Vec<&[u32]> = parts.iter().map(|p| &p.objects[..]).collect();
            let (lists, renamed) = rejoin(arrangement, components, &gone, &objects, &mut arrangements);
            undo.lists = Some(lists);
            for (o, _) in &renamed {
                touched.extend(components.part(*o).expect("a renamed object is in a component").objects.iter().copied());
            }
            undo.renamed = renamed;
        }
        let mut written: BTreeSet<u32> = BTreeSet::new();
        for (part, a) in parts.iter().zip(arrangements) {
            shares.extend(part.shares.iter());
            for (&o, rep) in part.objects.iter().zip(a.representations) {
                written.insert(o);
                let old = std::mem::replace(&mut arrangement.representations[o as usize], rep);
                if old.surface != arrangement.representations[o as usize].surface {
                    changed.insert(o);
                }
                undo.reps.push((o, old));
            }
        }
        for &o in gone.difference(&written) {
            let old = std::mem::replace(&mut arrangement.representations[o as usize], empty_representation());
            if old.surface != arrangement.representations[o as usize].surface {
                changed.insert(o);
            }
            undo.reps.push((o, old));
        }
        for part in parts {
            undo.inserted.push(part.objects[0]);
            components.insert(part);
        }
        arrangement.k = components.k();
        written.extend(&gone);
        touched.extend(&written);
        Applied {
            undo,
            changed: changed.into_iter().collect(),
            shares: shares.into_iter().collect(),
            written: written.into_iter().collect(),
            touched: touched.into_iter().collect(),
            patched: false,
        }
    }
}

/// What `Change::apply` took out of an arrangement and its components.
#[derive(Clone, Debug, Default)]
pub struct Undo {
    pub(super) reps_len: usize,
    pub(super) part_of_len: usize,
    pub(super) k: u32,
    /// The representations written over, in the order they were written.
    pub(super) reps: Vec<(u32, Representation)>,
    /// The point ids of the kept representations before they were renamed.
    renamed: Vec<(u32, Vec<u32>)>,
    lists: Option<Lists>,
    /// The arrangement with its kept ids and its keys, before it went back to the scene's numbering.
    whole: Option<Box<(Arrangement, Box<Index>)>>,
    pub(super) removed: Vec<Part>,
    pub(super) inserted: Vec<u32>,
    /// The writes of a change that keeps the ids (`store::Op`), and what it did to the component it patched.
    pub(super) log: Vec<Op>,
    pub(super) patched: Option<Patched>,
}

/// The lists of an arrangement: points, curves, shared facets and shared edges.
type Lists = (Vec<IntersectionPoint>, Vec<Curve>, Vec<SharedFacet>, Vec<SharedEdge>);

impl Undo {
    /// The way back of a change that has written nothing yet.
    pub(super) fn before(arrangement: &Arrangement, components: &Components) -> Self {
        Self { reps_len: arrangement.representations.len(), part_of_len: components.part_of.len(), k: arrangement.k, ..Self::default() }
    }

    /// The grid of the arrangement before the change.
    pub fn k(&self) -> u32 {
        self.k
    }

    /// Puts the arrangement and its components back as they were before the change. Costs what the change wrote.
    pub fn revert(self, arrangement: &mut Arrangement, components: &mut Components) {
        for key in self.inserted {
            components.remove(key);
        }
        if let Some(patched) = self.patched {
            patched.revert(components);
        }
        for part in self.removed {
            components.insert(part);
        }
        components.part_of.truncate(self.part_of_len);
        if let Some(whole) = self.whole {
            let (old, keys) = *whole;
            (*arrangement, components.keys.0) = (old, Some(keys));
            return;
        }
        for (o, rep) in self.reps.into_iter().rev() {
            arrangement.representations[o as usize] = rep;
        }
        for (o, point_of) in self.renamed {
            arrangement.representations[o as usize].point_of = point_of;
        }
        if let Some((points, curves, facets, edges)) = self.lists {
            (arrangement.points, arrangement.curves, arrangement.shared_facets, arrangement.shared_edges) = (points, curves, facets, edges);
        }
        if !self.log.is_empty() {
            let keys = components.keys.0.as_mut().expect("a change that keeps the ids leaves the keys");
            store::revert(arrangement, keys, self.log);
        }
        arrangement.representations.truncate(self.reps_len);
        arrangement.k = self.k;
    }
}

/// The lists of an arrangement merged again after a change: the points of the kept components (those whose first
/// object is not `gone`) and of the new ones (`objects`, `added`: their arrangements) merged by their kinds, the kept
/// elements and the representations of the kept components with elements renamed, the new ones' elements and
/// representations given the scene's ids. Returns the lists before and the old point ids of each renamed
/// representation.
fn rejoin(arrangement: &mut Arrangement, kept: &Components, gone: &BTreeSet<u32>, objects: &[&[u32]], added: &mut [Arrangement]) -> (Lists, Vec<(u32, Vec<u32>)>) {
    let old = std::mem::take(&mut arrangement.points);
    let mut fresh: Vec<(PointKind, usize, u32)> = Vec::new();
    for (i, a) in added.iter().enumerate() {
        fresh.extend(a.points.iter().enumerate().map(|(p, x)| (x.kind, i, p as u32)));
    }
    fresh.sort_unstable();
    let mut map_old = vec![NONE; old.len()];
    let mut map_new: Vec<Vec<u32>> = added.iter().map(|a| vec![NONE; a.points.len()]).collect();
    let mut points = Vec::with_capacity(old.len() + fresh.len());
    let mut kept_points = old.iter().enumerate().filter(|(_, p)| !gone.contains(&first_object(&p.kind))).peekable();
    let mut fresh_points = fresh.iter().peekable();
    loop {
        let take_kept = match (kept_points.peek(), fresh_points.peek()) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some((_, k)), Some((f, _, _))) => k.kind < *f,
        };
        let id = points.len() as u32;
        if take_kept {
            let (p, x) = kept_points.next().expect("peeked");
            map_old[p] = id;
            points.push(x.clone());
        } else {
            let &(_, i, p) = fresh_points.next().expect("peeked");
            map_new[i][p as usize] = id;
            points.push(added[i].points[p as usize].clone());
        }
    }
    arrangement.points = points;
    let old_id = |p: u32| map_old[p as usize];
    let kept_object = |o: u32| !gone.contains(&o);
    let (old_curves, old_facets, old_edges) =
        (std::mem::take(&mut arrangement.curves), std::mem::take(&mut arrangement.shared_facets), std::mem::take(&mut arrangement.shared_edges));
    let mut curves: Vec<Curve> = old_curves.iter().filter(|c| kept_object(c.objects[0])).cloned().collect();
    curves.iter_mut().for_each(|c| c.points.iter_mut().for_each(|p| *p = old_id(*p)));
    let mut facets: Vec<SharedFacet> = old_facets.iter().filter(|f| kept_object(f.owners[0].0)).cloned().collect();
    facets.iter_mut().for_each(|f| f.triangles.iter_mut().flatten().for_each(|p| *p = old_id(*p)));
    let mut edges: Vec<SharedEdge> = old_edges.iter().filter(|e| kept_object(e.wings[0].0)).cloned().collect();
    edges.iter_mut().for_each(|e| e.points = e.points.map(old_id));
    let mut renamed = Vec::new();
    for key in &kept.with_elements {
        for &o in &kept.parts[key].objects {
            let rep = &mut arrangement.representations[o as usize];
            if rep.point_of.iter().any(|&p| p != NONE && old_id(p) != p) {
                let before = rep.point_of.clone();
                rep.point_of.iter_mut().filter(|p| **p != NONE).for_each(|p| *p = old_id(*p));
                renamed.push((o, before));
            }
        }
    }
    for (i, a) in added.iter_mut().enumerate() {
        let id = |p: u32| map_new[i][p as usize];
        curves.extend(std::mem::take(&mut a.curves).into_iter().map(|mut c| {
            c.points.iter_mut().for_each(|p| *p = id(*p));
            c
        }));
        facets.extend(std::mem::take(&mut a.shared_facets).into_iter().map(|mut f| {
            f.triangles.iter_mut().flatten().for_each(|p| *p = id(*p));
            f
        }));
        edges.extend(std::mem::take(&mut a.shared_edges).into_iter().map(|mut e| {
            e.points = e.points.map(id);
            e
        }));
        for rep in &mut a.representations {
            rep.point_of.iter_mut().filter(|p| **p != NONE).for_each(|p| *p = id(*p));
        }
        debug_assert_eq!(objects[i].len(), a.representations.len());
    }
    curves.sort_by_key(|c| c.objects);
    facets.sort_by(|a, b| a.owners.cmp(&b.owners));
    edges.sort_by_key(|e| e.points);
    (arrangement.curves, arrangement.shared_facets, arrangement.shared_edges) = (curves, facets, edges);
    ((old, old_curves, old_facets, old_edges), renamed)
}

// ---------------------------------------------------------------------------------------------------------------
// Contacts (docs/mimari/kesin-temas.md "7.").

/// The largest element two objects in exact contact share (docs/mimari/kesin-temas.md "7. Temaslar").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Element {
    Vertex,
    Edge,
    Face,
}

impl Element {
    pub fn name(self) -> &'static str {
        match self {
            Element::Vertex => "vertex",
            Element::Edge => "edge",
            Element::Face => "face",
        }
    }
}

/// Two objects in exact contact, ascending, and the largest element they share.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Contact {
    pub objects: [u32; 2],
    pub element: Element,
}

/// The contacts by pair (docs/mimari/kesin-temas.md "7. Temaslar"): each pair whose surfaces meet other than crossing,
/// with the largest element they share. A shared facet both own is a face; a shared edge both hold that is no piece of
/// their curves is an edge; a point both hold (`points`: each point's kind and holders) that a vertex or two edges
/// name (not a crossing point) is a vertex.
pub(super) fn contacts_among<'a>(
    curves: impl Iterator<Item = &'a Curve>,
    facets: impl Iterator<Item = &'a SharedFacet>,
    edges: impl Iterator<Item = &'a SharedEdge>,
    points: impl Iterator<Item = (PointKind, &'a [u32])>,
) -> Vec<Contact> {
    let mut largest: BTreeMap<[u32; 2], Element> = BTreeMap::new();
    let mut add = |objects: &[u32], element: Element| {
        for (i, &a) in objects.iter().enumerate() {
            for &b in &objects[i + 1..] {
                let e = largest.entry([a.min(b), a.max(b)]).or_insert(element);
                *e = (*e).max(element);
            }
        }
    };
    for facet in facets {
        add(&facet.owners.iter().map(|&(o, _, _)| o).collect::<Vec<_>>(), Element::Face);
    }
    let mut curve_pieces: BTreeSet<([u32; 2], [u32; 2])> = BTreeSet::new();
    for c in curves {
        let n = c.points.len();
        let pieces = if c.closed { n } else { n.saturating_sub(1) };
        for k in 0..pieces {
            let (p, q) = (c.points[k], c.points[(k + 1) % n]);
            curve_pieces.insert((c.objects, [p.min(q), p.max(q)]));
        }
    }
    for edge in edges {
        let mut holders: Vec<u32> = edge.wings.iter().map(|&(o, _)| o).collect();
        holders.dedup();
        for (i, &a) in holders.iter().enumerate() {
            for &b in &holders[i + 1..] {
                if !curve_pieces.contains(&([a, b], edge.points)) {
                    add(&[a, b], Element::Edge);
                }
            }
        }
    }
    for (kind, holders) in points {
        if matches!(kind, PointKind::Vertex { .. } | PointKind::EdgeEdge { .. }) {
            add(holders, Element::Vertex);
        }
    }
    largest.into_iter().map(|(objects, element)| Contact { objects, element }).collect()
}

/// The contacts of an arrangement by pair (`contacts_among` of its shared elements). `objects` are the objects of the
/// representations in their order (the scene's ids for a scene's arrangement, a component's objects for its own).
pub fn contacts_of(arrangement: &Arrangement, objects: &[u32]) -> Vec<Contact> {
    let held = if arrangement.points.is_empty() { Vec::new() } else { holders(arrangement, objects) };
    contacts_among(
        arrangement.curves.iter(),
        arrangement.shared_facets.iter(),
        arrangement.shared_edges.iter(),
        arrangement.points.iter().zip(&held).map(|(p, h)| (p.kind, &h[..])),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_name_the_scene_ids() {
        let ids = [4, 9, 12];
        assert_eq!(rename_objects("triangle 3 of object 1 and vertex 0 of object 2", &ids), "triangle 3 of object 9 and vertex 0 of object 12");
        assert_eq!(rename_objects("objects [0, 2]: the point", &ids), "objects [4, 12]: the point");
        assert_eq!(rename_objects("object 0: the representation", &ids), "object 4: the representation");
        assert_eq!(rename_objects("no objects here, object x", &ids), "no objects here, object x");
    }

    #[test]
    fn neighbours_are_within_the_gap() {
        let mut boxes = BoxIndex::new();
        let at = |x: i64| Aabb { lo: [x, 0, 0], hi: [x + 100, 100, 100] };
        // 0 and 1 are COMPONENT_GAP apart, 2 one more; 3 overlaps 2.
        boxes.set(0, at(0));
        boxes.set(1, at(100 + COMPONENT_GAP));
        boxes.set(2, at(200 + 2 * COMPONENT_GAP + 1));
        boxes.set(3, at(250 + 2 * COMPONENT_GAP));
        let all = |_: u32| true;
        assert_eq!(components(&boxes, 0..4, &all), vec![vec![0, 1], vec![2, 3]]);
        assert_eq!(components(&boxes, [3], &all), vec![vec![2, 3]]);
        // An object out of the scene neither joins nor links.
        let without_1 = |o: u32| o != 1;
        assert_eq!(components(&boxes, 0..4, &without_1), vec![vec![0], vec![2, 3]]);
    }

    #[test]
    fn pairs_are_found_by_either_object() {
        let mut pairs = Pairs::of([[0, 3], [1, 3], [0, 1]]);
        assert_eq!((pairs.len(), pairs.iter().collect::<Vec<_>>()), (3, vec![[0, 1], [0, 3], [1, 3]]));
        assert_eq!(pairs.with(3).collect::<Vec<_>>(), [0, 1]);
        assert!(pairs.remove([3, 0]) && !pairs.remove([0, 3]) && !pairs.contains([0, 3]) && pairs.contains([3, 1]));
        assert!(pairs.insert([2, 3]) && !pairs.insert([3, 2]));
        assert_eq!(pairs.with(3).collect::<Vec<_>>(), [1, 2]);
        let mut touching = Touching::of([Contact { objects: [0, 1], element: Element::Edge }]);
        assert_eq!(touching.insert(Contact { objects: [0, 1], element: Element::Face }), Some(Element::Edge));
        assert_eq!((touching.len(), touching.with(1).collect::<Vec<_>>()), (1, vec![0]));
        assert_eq!((touching.remove([1, 0]), touching.is_empty()), (Some(Element::Face), true));
    }
}
