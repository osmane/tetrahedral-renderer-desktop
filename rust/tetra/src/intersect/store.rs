//! The keys of a world's arrangement (T6.5b; docs/mimari/parca-guncelleme.md "6.4", "6.5"; K49, K52). A world in the
//! local mode keeps the ids of its intersection points across its changes: the point list has slots and a free list,
//! and a point that a change does not touch keeps its id, so the mesh records that name it stay as they are. The
//! curves, shared facets and shared edges are found by their objects. A change writes through `Store`, which notes
//! every write; `revert` takes the writes back in reverse. Every operation costs what it writes (and the logarithm of
//! the lists): nothing here walks the scene but `Index::of`, which a world pays once when it starts to keep ids.

use std::collections::{BTreeMap, BTreeSet};

use super::{Arrangement, Curve, IntersectionPoint, PointKind, Representation, SharedEdge, SharedFacet};
use crate::grid::Point;

const NONE: u32 = u32::MAX;

/// Where the things of an arrangement with kept ids are.
#[derive(Clone, Debug, Default)]
pub(super) struct Index {
    /// The point of each kind and the point at each place.
    pub by_kind: BTreeMap<PointKind, u32>,
    pub at: BTreeMap<Point, u32>,
    /// The free slots of the point list; the last one is taken first.
    pub free: Vec<u32>,
    /// (object, place in its list) for every object of each curve, shared facet and shared edge.
    pub curves: BTreeSet<(u32, u32)>,
    pub facets: BTreeSet<(u32, u32)>,
    pub edges: BTreeSet<(u32, u32)>,
}

/// The objects of a curve, of a shared facet and of a shared edge: ascending, each once.
pub(super) fn curve_objects(c: &Curve) -> Vec<u32> {
    c.objects.to_vec()
}

pub(super) fn facet_objects(f: &SharedFacet) -> Vec<u32> {
    let mut objects: Vec<u32> = f.owners.iter().map(|&(o, _, _)| o).collect();
    objects.dedup();
    objects
}

pub(super) fn edge_objects(e: &SharedEdge) -> Vec<u32> {
    let mut objects: Vec<u32> = e.wings.iter().map(|&(o, _)| o).collect();
    objects.dedup();
    objects
}

impl Index {
    /// The keys of a whole arrangement. Costs the arrangement.
    pub fn of(a: &Arrangement) -> Self {
        let mut index = Self::default();
        for (id, p) in a.points.iter().enumerate() {
            if p.is_free() {
                index.free.push(id as u32);
            } else {
                index.by_kind.insert(p.kind, id as u32);
                index.at.insert(p.position, id as u32);
            }
        }
        let keys = |list: Vec<Vec<u32>>| list.into_iter().enumerate().flat_map(|(at, objects)| objects.into_iter().map(move |o| (o, at as u32))).collect();
        index.curves = keys(a.curves.iter().map(curve_objects).collect());
        index.facets = keys(a.shared_facets.iter().map(facet_objects).collect());
        index.edges = keys(a.shared_edges.iter().map(edge_objects).collect());
        index
    }

    /// The point at vertex v of a representation: the intersection point it is, or the point at an own vertex.
    pub fn point(&self, rep: &Representation, v: usize) -> Option<u32> {
        match rep.point_of[v] {
            NONE => self.at.get(&rep.surface.vertices[v]).copied(),
            p => Some(p),
        }
    }

    /// The places in a list of the things that one of `objects` holds, descending: taking them in this order moves
    /// none of the others.
    pub fn held(keys: &BTreeSet<(u32, u32)>, objects: &BTreeSet<u32>) -> Vec<u32> {
        let mut places: Vec<u32> = objects.iter().flat_map(|&o| keys.range((o, 0)..=(o, NONE)).map(|&(_, at)| at)).collect();
        places.sort_unstable_by(|a, b| b.cmp(a));
        places.dedup();
        places
    }
}

/// A write of a change, as `revert` takes it back.
#[derive(Clone, Debug)]
pub(super) enum Op {
    /// A slot of the point list held this point before (the list ended before the slot if None).
    Point(u32, Option<IntersectionPoint>),
    /// `by_kind` and `at` held this id, or nothing, under the key.
    Kind(PointKind, Option<u32>),
    At(Point, Option<u32>),
    /// A slot went to the free list; a slot was taken from it.
    Freed,
    Taken(u32),
    PutCurve,
    PutFacet,
    PutEdge,
    /// A thing was taken from this place of its list (the last one of the list went there).
    TookCurve(u32, Curve),
    TookFacet(u32, SharedFacet),
    TookEdge(u32, SharedEdge),
}

fn put<T>(list: &mut Vec<T>, keys: &mut BTreeSet<(u32, u32)>, objects: &dyn Fn(&T) -> Vec<u32>, x: T) {
    let at = list.len() as u32;
    keys.extend(objects(&x).into_iter().map(|o| (o, at)));
    list.push(x);
}

fn unput<T>(list: &mut Vec<T>, keys: &mut BTreeSet<(u32, u32)>, objects: &dyn Fn(&T) -> Vec<u32>) {
    let x = list.pop().expect("a thing put");
    let at = list.len() as u32;
    for o in objects(&x) {
        keys.remove(&(o, at));
    }
}

fn take<T>(list: &mut Vec<T>, keys: &mut BTreeSet<(u32, u32)>, objects: &dyn Fn(&T) -> Vec<u32>, at: u32) -> T {
    let last = list.len() as u32 - 1;
    for o in objects(&list[at as usize]) {
        keys.remove(&(o, at));
    }
    if at != last {
        for o in objects(&list[last as usize]) {
            keys.remove(&(o, last));
            keys.insert((o, at));
        }
    }
    list.swap_remove(at as usize)
}

fn untake<T>(list: &mut Vec<T>, keys: &mut BTreeSet<(u32, u32)>, objects: &dyn Fn(&T) -> Vec<u32>, at: u32, x: T) {
    let last = list.len() as u32;
    if at != last {
        // The thing that went to the place goes back to the end.
        let moved = std::mem::replace(&mut list[at as usize], x);
        for o in objects(&moved) {
            keys.remove(&(o, at));
            keys.insert((o, last));
        }
        keys.extend(objects(&list[at as usize]).into_iter().map(|o| (o, at)));
        list.push(moved);
    } else {
        keys.extend(objects(&x).into_iter().map(|o| (o, at)));
        list.push(x);
    }
}

fn set<K: Ord>(map: &mut BTreeMap<K, u32>, key: K, id: Option<u32>) -> Option<u32> {
    match id {
        Some(id) => map.insert(key, id),
        None => map.remove(&key),
    }
}

/// An arrangement with kept ids, its keys and the note of a change's writes.
pub(super) struct Store<'a> {
    pub a: &'a mut Arrangement,
    pub x: &'a mut Index,
    pub log: &'a mut Vec<Op>,
}

impl Store<'_> {
    /// A slot for a new point: the last one freed, or a new one at the end of the list.
    pub fn slot(&mut self) -> u32 {
        match self.x.free.pop() {
            Some(id) => {
                self.log.push(Op::Taken(id));
                id
            }
            None => {
                let id = self.a.points.len() as u32;
                self.a.points.push(IntersectionPoint::FREE);
                self.log.push(Op::Point(id, None));
                id
            }
        }
    }

    /// Writes a point to its slot (a free slot's content frees the slot's keys).
    pub fn set_point(&mut self, id: u32, point: IntersectionPoint) {
        let old = self.a.points[id as usize].clone();
        if old == point {
            return;
        }
        if !old.is_free() {
            // A key that another point took in the meantime is that point's.
            if self.x.by_kind.get(&old.kind) == Some(&id) {
                self.x.by_kind.remove(&old.kind);
                self.log.push(Op::Kind(old.kind, Some(id)));
            }
            if self.x.at.get(&old.position) == Some(&id) {
                self.x.at.remove(&old.position);
                self.log.push(Op::At(old.position, Some(id)));
            }
        }
        if !point.is_free() {
            let was = self.x.by_kind.insert(point.kind, id);
            self.log.push(Op::Kind(point.kind, was));
            let was = self.x.at.insert(point.position, id);
            self.log.push(Op::At(point.position, was));
        }
        self.a.points[id as usize] = point;
        self.log.push(Op::Point(id, Some(old)));
    }

    /// Frees the slot of a point that nothing holds any more.
    pub fn free(&mut self, id: u32) {
        self.set_point(id, IntersectionPoint::FREE);
        self.x.free.push(id);
        self.log.push(Op::Freed);
    }

    pub fn put_curve(&mut self, c: Curve) {
        put(&mut self.a.curves, &mut self.x.curves, &curve_objects, c);
        self.log.push(Op::PutCurve);
    }

    pub fn put_facet(&mut self, f: SharedFacet) {
        put(&mut self.a.shared_facets, &mut self.x.facets, &facet_objects, f);
        self.log.push(Op::PutFacet);
    }

    pub fn put_edge(&mut self, e: SharedEdge) {
        put(&mut self.a.shared_edges, &mut self.x.edges, &edge_objects, e);
        self.log.push(Op::PutEdge);
    }

    /// Takes the curves, shared facets and shared edges that one of `objects` holds out of the lists. Returns how
    /// many went. Costs them.
    pub fn take_held(&mut self, objects: &BTreeSet<u32>) -> usize {
        let (curves, facets, edges) = (Index::held(&self.x.curves, objects), Index::held(&self.x.facets, objects), Index::held(&self.x.edges, objects));
        for &at in &curves {
            let c = take(&mut self.a.curves, &mut self.x.curves, &curve_objects, at);
            self.log.push(Op::TookCurve(at, c));
        }
        for &at in &facets {
            let f = take(&mut self.a.shared_facets, &mut self.x.facets, &facet_objects, at);
            self.log.push(Op::TookFacet(at, f));
        }
        for &at in &edges {
            let e = take(&mut self.a.shared_edges, &mut self.x.edges, &edge_objects, at);
            self.log.push(Op::TookEdge(at, e));
        }
        curves.len() + facets.len() + edges.len()
    }

    /// Adds the points that the representation of object o holds to `points`.
    pub fn held_points(&self, o: u32, points: &mut BTreeSet<u32>) {
        let rep = &self.a.representations[o as usize];
        points.extend((0..rep.point_of.len()).filter_map(|v| self.x.point(rep, v)));
    }
}

/// Takes the writes of a change back, the last one first.
pub(super) fn revert(a: &mut Arrangement, x: &mut Index, log: Vec<Op>) {
    for op in log.into_iter().rev() {
        match op {
            Op::Point(id, Some(old)) => a.points[id as usize] = old,
            Op::Point(_, None) => {
                a.points.pop();
            }
            Op::Kind(kind, was) => {
                set(&mut x.by_kind, kind, was);
            }
            Op::At(place, was) => {
                set(&mut x.at, place, was);
            }
            Op::Freed => {
                x.free.pop();
            }
            Op::Taken(id) => x.free.push(id),
            Op::PutCurve => unput(&mut a.curves, &mut x.curves, &curve_objects),
            Op::PutFacet => unput(&mut a.shared_facets, &mut x.facets, &facet_objects),
            Op::PutEdge => unput(&mut a.shared_edges, &mut x.edges, &edge_objects),
            Op::TookCurve(at, c) => untake(&mut a.curves, &mut x.curves, &curve_objects, at, c),
            Op::TookFacet(at, f) => untake(&mut a.shared_facets, &mut x.facets, &facet_objects, at, f),
            Op::TookEdge(at, e) => untake(&mut a.shared_edges, &mut x.edges, &edge_objects, at, e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intersect::GRIDS;

    fn curve(a: u32, b: u32, p: u32) -> Curve {
        Curve { objects: [a, b], points: vec![p, p + 1], closed: true }
    }

    fn point(object: u32, x: i64) -> IntersectionPoint {
        IntersectionPoint { kind: PointKind::Vertex { object, vertex: 0 }, position: [x, 0, 0] }
    }

    /// The keys are those of the arrangement as it is.
    fn check(a: &Arrangement, x: &Index) {
        let fresh = Index::of(a);
        assert_eq!((&x.by_kind, &x.at, &x.curves, &x.facets, &x.edges), (&fresh.by_kind, &fresh.at, &fresh.curves, &fresh.facets, &fresh.edges));
        let mut free = x.free.clone();
        free.sort_unstable();
        assert_eq!(free, fresh.free);
    }

    #[test]
    fn writes_keep_the_keys_and_are_taken_back_in_reverse() {
        let mut a = Arrangement { k: GRIDS[0], points: Vec::new(), curves: Vec::new(), representations: Vec::new(), shared_facets: Vec::new(), shared_edges: Vec::new() };
        let mut x = Index::default();
        let mut log = Vec::new();
        let mut store = Store { a: &mut a, x: &mut x, log: &mut log };
        for o in 0..4 {
            let id = store.slot();
            store.set_point(id, point(o, o as i64));
        }
        for (i, j) in [(0, 1), (1, 2), (0, 3), (2, 3)] {
            store.put_curve(curve(i, j, 0));
        }
        store.put_edge(SharedEdge { points: [0, 1], wings: vec![(1, 0), (1, 2), (3, 0), (3, 0)] });
        check(&a, &x);
        let before = (a.clone(), x.free.clone());
        let mut log = Vec::new();
        let mut store = Store { a: &mut a, x: &mut x, log: &mut log };
        // Object 1 leaves: its two curves and the edge go; a point is freed and its slot taken again.
        assert_eq!(store.take_held(&BTreeSet::from([1])), 3);
        store.free(2);
        store.free(0);
        let id = store.slot();
        assert_eq!(id, 0, "the slot freed last is taken first");
        // Another point takes the place of point 3, which then moves away: the place stays the new point's.
        store.set_point(id, point(7, 3));
        store.set_point(3, point(3, 9));
        store.put_curve(curve(0, 7, 0));
        check(&a, &x);
        assert_eq!((a.curves.len(), a.shared_edges.len(), x.free.as_slice(), x.at[&[3, 0, 0]]), (3, 0, &[2][..], 0));
        assert!(a.points[2].is_free() && a.canonical().points.len() == 3);
        revert(&mut a, &mut x, log);
        check(&a, &x);
        assert!(a == before.0 && x.free == before.1);
    }
}
