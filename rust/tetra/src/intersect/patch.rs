//! The arrangement of a sharing component changed in place (T6.5b; docs/mimari/parca-guncelleme.md "6.2"-"6.6", K51,
//! K52). After some objects changed, only a part of their component is intersected again:
//!
//! - *Written.* The changed objects, the objects that shared something with them before or share something now, and
//!   the objects whose facets a changed cluster tiles anew: their representations and everything they hold (points,
//!   curves, shared facets and edges) are computed again.
//! - *Ring.* The objects whose boxes are within `COMPONENT_GAP` of a written one, and those a cluster of a written
//!   object needs: they are in the sub-scene so that the written ones find all they share, and they keep what the
//!   arrangement holds of them.
//!
//! The sub-scene is intersected by `intersect`'s own stages on the component's path and grid. A representation
//! depends only on what its object shares (docs/mimari/olcek.md "5." "Kapanış"), and a cluster of coplanar facets
//! is tiled as a whole (its tiling settles ties by the order of its nodes): so a written object's representation is
//! the component's as long as each of its clusters has in the sub-scene every member and everything that lies on a
//! member. This is checked with the boxes of the members' facets, and the sub-scene grows until it holds. What a
//! patch cannot verify is left to the component's whole computation (`Components::change`): a component off the first
//! grid, a sub-scene that does not take the component's path by itself (a first contact, or a part without a contact
//! of a component with contacts), a component whose objects other than the changed ones come apart or meet another
//! one.
//!
//! The audit is local too. Rounding moves a point by at most 2^7 on an axis, so whatever a written representation
//! could meet is within the gap of its object: the points and vertices that could fall on one place and the triangles
//! that could meet improperly are in the sub-scene; the latter are checked on the representations as the arrangement
//! holds them (`improper`), since the ring's are not whole in the sub-scene.
//!
//! The oracle stays the component intersected alone (`arrange`, K48): the patched arrangement is the oracle's but for
//! the ids of its points (`Arrangement::canonical`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::parts::{Applied, COMPONENT_GAP, Change, Components, Contact, Element, Undo, contacts_among, empty_representation, grown, name_objects, shared_pairs, sharing_pairs};
use super::store::{Index, Store};
use super::{
    Aabb, Arrangement, BoxIndex, Bvh, Curve, GRIDS, IntersectionPoint, PointKind, Prepared, Representation, SharedEdge, SharedFacet, meet_properly, object_boxes,
    same_triangle, shared_edges_among,
};
use crate::grid::Point;
use crate::surface::Surface;

const NONE: u32 = u32::MAX;

/// The sub-scene of a patch is computed again at most this often (each time its written objects or its ring grew)
/// before the component is left to its whole computation.
const ROUNDS: usize = 6;

/// A component patched: the objects that leave and join it, and the part of it intersected again.
#[derive(Clone, Debug)]
pub(super) struct Patch {
    /// The component's first object (it stays the first).
    key: u32,
    /// The changed objects that are in it no more, and those that are in it now; ascending.
    leave: Vec<u32>,
    join: Vec<u32>,
    /// The objects of it whose representations and elements are written, ascending.
    written: Vec<u32>,
    /// The unchanged objects that were within the gap of a changed one before the change, ascending: a record of
    /// theirs may name it though they share nothing with it (one holds the other inside).
    near: Vec<u32>,
    /// The sub-scene's objects (the written ones and the ring), ascending, and its arrangement (`intersect_component`:
    /// the representations in this order, the point ids its own).
    objects: Vec<u32>,
    sub: Arrangement,
}

/// What a patch did to its component's record, for the way back.
#[derive(Clone, Debug)]
pub(super) struct Patched {
    key: u32,
    leave: Vec<u32>,
    join: Vec<u32>,
    held: usize,
    /// The pairs written, in order, each with whether it was there before.
    shares: Vec<([u32; 2], bool)>,
    crossing: Vec<([u32; 2], bool)>,
    /// The pairs whose contact was written, in order, each with the element it shared before.
    contacts: Vec<([u32; 2], Option<Element>)>,
}

impl Patched {
    pub(super) fn revert(self, components: &mut Components) {
        let Components { parts, part_of, with_elements, .. } = components;
        let part = parts.get_mut(&self.key).expect("the patched component");
        for (pair, was) in self.shares.into_iter().rev() {
            if was { part.shares.insert(pair) } else { part.shares.remove(pair) };
        }
        for (pair, was) in self.crossing.into_iter().rev() {
            if was { part.crossing.insert(pair) } else { part.crossing.remove(pair) };
        }
        for (objects, was) in self.contacts.into_iter().rev() {
            match was {
                Some(element) => part.contacts.insert(Contact { objects, element }),
                None => part.contacts.remove(objects),
            };
        }
        for &o in &self.join {
            if let Ok(at) = part.objects.binary_search(&o) {
                part.objects.remove(at);
            }
            part_of[o as usize] = NONE;
        }
        for &o in &self.leave {
            if let Err(at) = part.objects.binary_search(&o) {
                part.objects.insert(at, o);
            }
            part_of[o as usize] = self.key;
        }
        part.held = self.held;
        if part.held > 0 { with_elements.insert(self.key) } else { with_elements.remove(&self.key) };
    }
}

/// Whether the objects `set` are linked among themselves: each reached from the first through objects of the set
/// whose boxes are within the gap. Costs a query of the index per object of the set.
fn linked(boxes: &BoxIndex, set: &BTreeSet<u32>) -> bool {
    let Some(&first) = set.first() else { return false };
    let mut seen = BTreeSet::from([first]);
    let (mut queue, mut found) = (vec![first], Vec::new());
    while let Some(o) = queue.pop() {
        let Some(b) = boxes.get(o) else { return false };
        found.clear();
        boxes.query(&grown(b, COMPONENT_GAP), &mut found);
        for &x in &found {
            if set.contains(&x) && seen.insert(x) {
                queue.push(x);
            }
        }
    }
    seen.len() == set.len()
}

/// Whether facet f of an object's surface is tiled in `new` as it is in `old`, two representations of the object: the
/// tiling's triangles by their corners' positions, in order. A facet that `old` holds untiled is not.
fn same_tiling(s: &Surface, f: u32, new: &Representation, old: &Representation) -> bool {
    let first = s.facets[f as usize].triangles[0];
    let tiles = |r: &Representation| -> Vec<[Point; 3]> {
        let from = r.from.iter().enumerate().filter(|(_, x)| **x == first);
        from.map(|(t, _)| r.surface.triangles[t].map(|v| r.surface.vertices[v as usize])).collect()
    };
    old.cut.binary_search(&first).is_ok() && tiles(new) == tiles(old)
}

/// Item 3 of the audit (docs/mimari/ic-ice-gecme.md "5.") for the written representations among those of a sub-scene:
/// whether a triangle of a written one meets another triangle, one of the two bent, elsewhere than at shared corners
/// and edges (a shared triangle counts once).
fn improper(reps: &[&Representation], written: &[bool]) -> bool {
    let keys: Vec<(usize, usize)> = reps.iter().enumerate().flat_map(|(i, r)| (0..r.surface.triangles.len()).map(move |t| (i, t))).collect();
    let tri = |(i, t): (usize, usize)| reps[i].surface.triangles[t].map(|v| reps[i].surface.vertices[v as usize]);
    let bent = |(i, t): (usize, usize)| reps[i].cut.binary_search(&reps[i].from[t]).is_ok();
    let tree = Bvh::new(keys.iter().map(|&k| Aabb::of(&tri(k))).collect());
    let mut found = Vec::new();
    for (i, &a) in keys.iter().enumerate() {
        if !written[a.0] {
            continue;
        }
        found.clear();
        tree.query(tree.item_box(i as u32), &mut found);
        for &j in &found {
            let b = keys[j as usize];
            if j as usize != i && (bent(a) || bent(b)) && !same_triangle(&tri(a), &tri(b)) && !meet_properly(&tri(a), &tri(b)) {
                return true;
            }
        }
    }
    false
}

/// The facet of each triangle of a representation by its corners' positions (sorted).
fn facets_by_corners(rep: &Representation) -> BTreeMap<[Point; 3], u32> {
    let s = &rep.surface;
    let corners = |t: &[u32; 3]| {
        let mut c = t.map(|v| s.vertices[v as usize]);
        c.sort_unstable();
        c
    };
    s.triangles.iter().zip(&s.facet_of).map(|(t, &f)| (corners(t), f)).collect()
}

impl Components {
    /// The patch of the component that the objects `changed` are in or come to (`Components::change` with kept ids),
    /// with the single-object components of changed objects that it dissolves and the components of changed objects
    /// that are apart from every other object now (to be intersected whole). None where a patch does not apply or
    /// cannot be verified (the module's head). Costs the sub-scene: the written objects and their ring.
    #[allow(clippy::type_complexity)]
    pub(super) fn patch<'a>(
        &self,
        arrangement: &Arrangement,
        n: usize,
        surface_of: &dyn Fn(u32) -> &'a Arc<Surface>,
        boxes: &BoxIndex,
        changed: &[u32],
        old_box: &dyn Fn(u32) -> Option<Aabb>,
    ) -> Option<(Patch, Vec<u32>, Vec<Vec<u32>>)> {
        let present = |o: u32| (o as usize) < n && !surface_of(o).triangles.is_empty();
        let key_of = |o: u32| self.part_of.get(o as usize).copied().filter(|&k| k != NONE);
        let changed: BTreeSet<u32> = changed.iter().copied().collect();
        // The objects near each changed object now, the unchanged and the changed ones; the one component they and
        // the changed objects' own components make.
        let mut near: BTreeMap<u32, [Vec<u32>; 2]> = BTreeMap::new();
        let (mut keys, mut dissolved, mut found) = (BTreeSet::new(), Vec::new(), Vec::new());
        for &d in &changed {
            match key_of(d) {
                Some(k) if self.parts[&k].objects.len() > 1 => {
                    keys.insert(k);
                }
                Some(k) => dissolved.push(k),
                None => {}
            }
            if !present(d) {
                continue;
            }
            found.clear();
            boxes.query(&grown(boxes.get(d)?, COMPONENT_GAP), &mut found);
            let mut lists = [Vec::new(), Vec::new()];
            for &x in found.iter().filter(|&&x| x != d && present(x)) {
                if changed.contains(&x) {
                    lists[1].push(x);
                } else {
                    keys.insert(key_of(x)?);
                    lists[0].push(x);
                }
            }
            near.insert(d, lists);
        }
        let mut keys = keys.into_iter();
        let (Some(key), None) = (keys.next(), keys.next()) else { return None };
        let part = &self.parts[&key];
        if part.k != GRIDS[0] {
            return None;
        }
        let in_old = |o: u32| key_of(o) == Some(key);
        // The changed objects that an unchanged one holds in the component, directly or through changed ones.
        let mut attached: BTreeSet<u32> = near.iter().filter(|(_, lists)| !lists[0].is_empty()).map(|(&d, _)| d).collect();
        let mut queue: Vec<u32> = attached.iter().copied().collect();
        while let Some(d) = queue.pop() {
            for &x in &near[&d][1] {
                if attached.insert(x) {
                    queue.push(x);
                }
            }
        }
        // The others in the scene are components of their own.
        let (mut alone, mut seen): (Vec<Vec<u32>>, BTreeSet<u32>) = (Vec::new(), BTreeSet::new());
        for &d in near.keys() {
            if attached.contains(&d) || !seen.insert(d) {
                continue;
            }
            let (mut c, mut i) = (vec![d], 0);
            while i < c.len() {
                for &x in &near[&c[i]][1] {
                    if seen.insert(x) {
                        c.push(x);
                    }
                }
                i += 1;
            }
            c.sort_unstable();
            alone.push(c);
        }
        alone.sort_unstable();
        let leave: Vec<u32> = changed.iter().copied().filter(|&d| in_old(d) && !attached.contains(&d)).collect();
        let join: Vec<u32> = attached.iter().copied().filter(|&d| !in_old(d)).collect();
        if leave.contains(&key) || join.iter().any(|&j| j < key) {
            return None;
        }
        // The unchanged objects stay one component: the changed ones that were in it are grouped by what was within
        // the gap before, and the unchanged objects around each group are linked among themselves.
        let was: Vec<u32> = changed.iter().copied().filter(|&d| in_old(d)).collect();
        let before: Vec<Aabb> = was.iter().map(|&d| old_box(d)).collect::<Option<_>>()?;
        let mut index = BoxIndex::new();
        before.iter().enumerate().for_each(|(i, b)| index.set(i as u32, *b));
        let mut group: Vec<u32> = (0..was.len() as u32).collect();
        for (i, b) in before.iter().enumerate() {
            found.clear();
            index.query(&grown(b, COMPONENT_GAP), &mut found);
            for &j in &found {
                let (x, y) = (super::root(&mut group, i as u32), super::root(&mut group, j));
                group[x.max(y) as usize] = x.min(y);
            }
        }
        let mut around: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for (i, b) in before.iter().enumerate() {
            found.clear();
            boxes.query(&grown(b, COMPONENT_GAP), &mut found);
            around.entry(super::root(&mut group, i as u32)).or_default().extend(found.iter().copied().filter(|&x| !changed.contains(&x) && in_old(x)));
        }
        if around.values().any(|set| !linked(boxes, set)) {
            return None;
        }
        let near: Vec<u32> = around.values().flatten().copied().collect::<BTreeSet<u32>>().into_iter().collect();
        // The written objects: the changed ones and those that shared something with them.
        let in_new = |o: u32| if in_old(o) { leave.binary_search(&o).is_err() } else { join.binary_search(&o).is_ok() };
        let mut written: BTreeSet<u32> = was.iter().flat_map(|&d| part.shares.with(d)).chain(attached.iter().copied()).filter(|&o| in_new(o)).collect();
        let mut extra: BTreeSet<u32> = BTreeSet::new();
        for _ in 0..ROUNDS {
            if written.is_empty() {
                let sub = Arrangement { k: part.k, points: Vec::new(), curves: Vec::new(), representations: Vec::new(), shared_facets: Vec::new(), shared_edges: Vec::new() };
                return Some((Patch { key, leave, join, written: Vec::new(), near, objects: Vec::new(), sub }, dissolved, alone));
            }
            let mut scene: BTreeSet<u32> = written.union(&extra).copied().collect();
            for &r in &written {
                found.clear();
                boxes.query(&grown(boxes.get(r)?, COMPONENT_GAP), &mut found);
                scene.extend(found.iter().copied().filter(|&x| present(x)));
            }
            if scene.iter().any(|&x| !in_new(x)) {
                return None;
            }
            let objects: Vec<u32> = scene.into_iter().collect();
            let local: Vec<&Surface> = objects.iter().map(|&o| &**surface_of(o)).collect();
            // On the component's path: without a contact on the path of crossings (a contact would be new), and on the
            // path with contacts whether these objects touch or not; a round whose objects do not touch only finds
            // more objects, its result is not taken (below).
            let (prepared, touching) = Prepared::forced(&local, &object_boxes(&local), part.contact).ok()??;
            let draft = prepared.draft(part.k).ok()?;
            // Every cluster of a written object is whole here: what meets the box of a member's facet is in the scene.
            let is_written = |local: u32| written.contains(&objects[local as usize]);
            let closed: Vec<(u32, u32)> = draft.clusters().iter().filter(|c| c.members.iter().any(|m| is_written(m.0))).flat_map(|c| c.members.iter().copied()).collect();
            let before = extra.len();
            for &(o, f) in &closed {
                let s = local[o as usize];
                let mut b = Aabb::of(&[]);
                for &t in &s.facets[f as usize].triangles {
                    s.triangles[t as usize].iter().for_each(|&v| b.add(&s.vertices[v as usize]));
                }
                found.clear();
                boxes.query(&b, &mut found);
                extra.extend(found.iter().copied().filter(|&x| present(x) && objects.binary_search(&x).is_err()));
            }
            if extra.len() > before {
                continue;
            }
            let mut sub = draft.assemble(&local, &|k| Arc::clone(surface_of(objects[k]))).ok()?;
            name_objects(&mut sub, &objects);
            // The objects that share something with a changed one now, and those of the ring whose facet a cluster of
            // a written object tiles otherwise than the arrangement holds it, are written too.
            let before = written.len();
            for [a, b] in shared_pairs(&objects, &sub) {
                if changed.contains(&a) || changed.contains(&b) {
                    written.extend([a, b]);
                }
            }
            for &(o, f) in &closed {
                let id = objects[o as usize];
                if !written.contains(&id) && !same_tiling(local[o as usize], f, &sub.representations[o as usize], &arrangement.representations[id as usize]) {
                    written.insert(id);
                }
            }
            if written.len() > before {
                continue;
            }
            // The sub-scene takes the component's path by itself: with a contact of its own on the path with contacts,
            // so that the component stays on it whatever the rest holds.
            if part.contact != touching {
                return None;
            }
            let is_written: Vec<bool> = objects.iter().map(|o| written.contains(o)).collect();
            let reps: Vec<&Representation> = (0..objects.len()).map(|i| if is_written[i] { &sub.representations[i] } else { &arrangement.representations[objects[i] as usize] }).collect();
            if improper(&reps, &is_written) {
                return None;
            }
            // A shared facet names its owners' facets: those of a ring object are the ones the arrangement holds.
            let mut facets: BTreeMap<u32, BTreeMap<[Point; 3], u32>> = BTreeMap::new();
            let Arrangement { points, shared_facets, .. } = &mut sub;
            for f in shared_facets.iter_mut().filter(|f| f.owners.iter().any(|x| written.contains(&x.0))) {
                let mut corners = f.triangles[0].map(|p| points[p as usize].position);
                corners.sort_unstable();
                for owner in f.owners.iter_mut().filter(|x| !written.contains(&x.0)) {
                    let by_corners = facets.entry(owner.0).or_insert_with(|| facets_by_corners(&arrangement.representations[owner.0 as usize]));
                    owner.1 = *by_corners.get(&corners)?;
                }
            }
            return Some((Patch { key, leave, join, written: written.into_iter().collect(), near, objects, sub }, dissolved, alone));
        }
        None
    }
}

/// Writes a representation over an object's, noting the old one and whether the surface changed.
fn write(a: &mut Arrangement, undo: &mut Undo, changed: &mut BTreeSet<u32>, o: u32, rep: Representation) {
    let old = std::mem::replace(&mut a.representations[o as usize], rep);
    if old.surface != a.representations[o as usize].surface {
        changed.insert(o);
    }
    undo.reps.push((o, old));
}

/// The points of a list given new ids.
fn renamed(mut list: Vec<u32>, id: &dyn Fn(u32) -> u32) -> Vec<u32> {
    list.iter_mut().filter(|p| **p != NONE).for_each(|p| *p = id(*p));
    list
}

impl Change {
    /// `apply` where the ids are kept (T6.5b, docs/mimari/parca-guncelleme.md "6.4"): the points, curves, shared
    /// facets and edges of the objects written go out of the lists and those computed come in; a point whose kind
    /// stays keeps its id, a new one takes a free slot (in the order of the kinds, so that a scene loaded at once is
    /// numbered as the scene's order numbers it). The patched component's record is written pair by pair. Costs what
    /// the change computed.
    pub(super) fn apply_kept(self, arrangement: &mut Arrangement, components: &mut Components) -> Applied {
        let Change { n, dissolved, added, patch, .. } = self;
        let mut undo = Undo::before(arrangement, components);
        if arrangement.representations.len() < n {
            arrangement.representations.resize_with(n, empty_representation);
        }
        if components.part_of.len() < n {
            components.part_of.resize(n, NONE);
        }
        let mut keys = components.keys.0.take().unwrap_or_else(|| Box::new(Index::of(arrangement)));
        let mut log = Vec::new();
        let mut store = Store { a: arrangement, x: &mut keys, log: &mut log };
        // What goes: everything the objects of the dissolved components hold, and in the patched component everything
        // the written objects and those that left hold.
        let mut shares: BTreeSet<[u32; 2]> = BTreeSet::new();
        let mut out: BTreeSet<u32> = BTreeSet::new();
        for &key in &dissolved {
            let part = components.remove(key);
            out.extend(part.objects.iter().copied());
            shares.extend(part.shares.iter());
            undo.removed.push(part);
        }
        let own: BTreeSet<u32> = patch.iter().flat_map(|p| p.written.iter().chain(&p.leave).copied()).collect();
        let (mut old_points, mut own_points) = (BTreeSet::new(), BTreeSet::new());
        out.iter().for_each(|&o| store.held_points(o, &mut old_points));
        own.iter().for_each(|&o| store.held_points(o, &mut own_points));
        store.take_held(&out);
        let taken = store.take_held(&own);
        // The points to hold now, by kind: those the written objects of the patch hold (source 0) and those of the new
        // components (source i + 1).
        let mut wanted: Vec<(PointKind, usize, u32)> = Vec::new();
        if let Some(p) = &patch {
            let at: BTreeMap<Point, u32> = p.sub.points.iter().enumerate().map(|(id, x)| (x.position, id as u32)).collect();
            let mut held: BTreeSet<u32> = BTreeSet::new();
            for (rep, _) in p.sub.representations.iter().zip(&p.objects).filter(|(_, o)| p.written.binary_search(o).is_ok()) {
                held.extend(rep.point_of.iter().enumerate().filter_map(|(v, &x)| if x == NONE { at.get(&rep.surface.vertices[v]).copied() } else { Some(x) }));
            }
            wanted.extend(held.into_iter().map(|id| (p.sub.points[id as usize].kind, 0, id)));
        }
        for (i, (_, a)) in added.iter().enumerate() {
            wanted.extend(a.points.iter().enumerate().map(|(id, x)| (x.kind, i + 1, id as u32)));
        }
        wanted.sort_unstable();
        let position = |source: usize, id: u32| match source {
            0 => patch.as_ref().expect("a point of the patch").sub.points[id as usize].position,
            i => added[i - 1].1.points[id as usize].position,
        };
        // A point whose kind stays keeps its slot; the others the objects held are freed, then the new ones take slots.
        let mut ids: Vec<BTreeMap<u32, u32>> = vec![BTreeMap::new(); added.len() + 1];
        let mut kept: BTreeSet<u32> = BTreeSet::new();
        for &(kind, source, id) in &wanted {
            if let Some(&slot) = store.x.by_kind.get(&kind) {
                ids[source].insert(id, slot);
                kept.insert(slot);
            }
        }
        let dead: Vec<u32> = old_points.union(&own_points).copied().filter(|slot| !kept.contains(slot)).collect();
        // No object of the ring holds a point that goes: what a written object held and holds no more, it held with
        // objects that are written too.
        debug_assert!(
            patch.iter().flat_map(|p| p.objects.iter().filter(|o| !own.contains(o))).all(|&o| {
                let rep = &store.a.representations[o as usize];
                (0..rep.point_of.len()).filter_map(|v| store.x.point(rep, v)).all(|slot| dead.binary_search(&slot).is_err())
            }),
            "an object that keeps its representation holds a point that is freed"
        );
        for &slot in &dead {
            store.free(slot);
        }
        for &(kind, source, id) in &wanted {
            let slot = match ids[source].get(&id) {
                Some(&slot) => slot,
                None => {
                    let slot = store.slot();
                    ids[source].insert(id, slot);
                    slot
                }
            };
            store.set_point(slot, IntersectionPoint { kind, position: position(source, id) });
        }
        let now: BTreeSet<u32> = ids[0].values().copied().collect();
        let (mut changed, mut written): (BTreeSet<u32>, BTreeSet<u32>) = (BTreeSet::new(), BTreeSet::new());
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        // The patch: the written representations, and the curves and shared facets with a written object.
        let mut patched = None;
        if let Some(Patch { key, leave, join, written: core, near, objects, sub }) = patch {
            let id = |p: u32| ids[0][&p];
            let is_core = |o: u32| core.binary_search(&o).is_ok();
            touched.extend(&objects);
            touched.extend(&near);
            for (rep, &o) in sub.representations.into_iter().zip(&objects).filter(|(_, o)| is_core(**o)) {
                let rep = Representation { point_of: renamed(rep.point_of, &id), ..rep };
                write(store.a, &mut undo, &mut changed, o, rep);
                written.insert(o);
            }
            let curves: Vec<Curve> = sub.curves.into_iter().filter(|c| c.objects.iter().any(|&o| is_core(o))).map(|c| Curve { points: renamed(c.points, &id), ..c }).collect();
            let mut facets: Vec<SharedFacet> = sub.shared_facets.into_iter().filter(|f| f.owners.iter().any(|x| is_core(x.0))).collect();
            facets.iter_mut().for_each(|f| f.triangles.iter_mut().flatten().for_each(|p| *p = id(*p)));
            // The shared edges and the holders of the points are read from the representations as they are now: the
            // written ones, and the ring's as the arrangement holds them.
            let mut held: BTreeMap<u32, Vec<u32>> = now.iter().map(|&slot| (slot, Vec::new())).collect();
            for &o in &objects {
                let rep = &store.a.representations[o as usize];
                for slot in (0..rep.point_of.len()).filter_map(|v| store.x.point(rep, v)) {
                    if let Some(holders) = held.get_mut(&slot) {
                        holders.push(o);
                    }
                }
            }
            let reps = objects.iter().map(|&o| (o, &store.a.representations[o as usize]));
            let edges: Vec<SharedEdge> =
                shared_edges_among(reps, &|_, rep, v| store.x.at.get(&rep.surface.vertices[v as usize]).copied()).into_iter().filter(|e| e.wings.iter().any(|w| is_core(w.0))).collect();
            // The component's record: the pairs of the objects written go and those computed come.
            let with_core = |pair: &[u32; 2]| is_core(pair[0]) || is_core(pair[1]);
            let pairs: Vec<[u32; 2]> = sharing_pairs(curves.iter(), facets.iter(), edges.iter(), held.values().map(|h| &h[..])).into_iter().filter(with_core).collect();
            let kinds = held.iter().map(|(&slot, h)| (store.a.points[slot as usize].kind, &h[..]));
            let contacts: Vec<Contact> = contacts_among(curves.iter(), facets.iter(), edges.iter(), kinds).into_iter().filter(|c| with_core(&c.objects)).collect();
            let crossing: BTreeSet<[u32; 2]> = curves.iter().map(|c| c.objects).collect();
            let Components { parts, part_of, with_elements, .. } = &mut *components;
            let part = parts.get_mut(&key).expect("the patched component");
            let mut record = Patched { key, leave, join, held: part.held, shares: Vec::new(), crossing: Vec::new(), contacts: Vec::new() };
            for &o in &own {
                for x in part.shares.with(o).collect::<Vec<_>>() {
                    let pair = [o.min(x), o.max(x)];
                    part.shares.remove(pair);
                    record.shares.push((pair, true));
                    shares.insert(pair);
                }
                for x in part.crossing.with(o).collect::<Vec<_>>() {
                    part.crossing.remove([o, x]);
                    record.crossing.push(([o.min(x), o.max(x)], true));
                }
                for x in part.contacts.with(o).collect::<Vec<_>>() {
                    let was = part.contacts.remove([o, x]);
                    record.contacts.push(([o.min(x), o.max(x)], was));
                }
            }
            for pair in pairs {
                record.shares.push((pair, !part.shares.insert(pair)));
                shares.insert(pair);
            }
            for pair in crossing {
                record.crossing.push((pair, !part.crossing.insert(pair)));
            }
            for c in contacts {
                record.contacts.push((c.objects, part.contacts.insert(c)));
            }
            part.held = part.held + curves.len() + facets.len() + edges.len() + now.difference(&own_points).count() - taken - own_points.difference(&now).count();
            if part.held > 0 { with_elements.insert(key) } else { with_elements.remove(&key) };
            for &o in &record.leave {
                if let Ok(at) = part.objects.binary_search(&o) {
                    part.objects.remove(at);
                }
                part_of[o as usize] = NONE;
            }
            for &o in &record.join {
                if let Err(at) = part.objects.binary_search(&o) {
                    part.objects.insert(at, o);
                }
                part_of[o as usize] = key;
            }
            curves.into_iter().for_each(|c| store.put_curve(c));
            facets.into_iter().for_each(|f| store.put_facet(f));
            edges.into_iter().for_each(|e| store.put_edge(e));
            patched = Some(record);
        }
        // The new components: everything of them.
        let mut parts = Vec::with_capacity(added.len());
        for (i, (part, a)) in added.into_iter().enumerate() {
            let id = |p: u32| ids[i + 1][&p];
            shares.extend(part.shares.iter());
            for (rep, &o) in a.representations.into_iter().zip(&part.objects) {
                let rep = Representation { point_of: renamed(rep.point_of, &id), ..rep };
                write(store.a, &mut undo, &mut changed, o, rep);
                written.insert(o);
            }
            for c in a.curves {
                store.put_curve(Curve { points: renamed(c.points, &id), ..c });
            }
            for mut f in a.shared_facets {
                f.triangles.iter_mut().flatten().for_each(|p| *p = id(*p));
                store.put_facet(f);
            }
            for e in a.shared_edges {
                let [p, q] = e.points.map(id);
                store.put_edge(SharedEdge { points: [p.min(q), p.max(q)], ..e });
            }
            parts.push(part);
        }
        // An object that is in no component now holds nothing.
        for &o in out.union(&own).filter(|o| !written.contains(o)).collect::<Vec<_>>() {
            write(store.a, &mut undo, &mut changed, o, empty_representation());
            written.insert(o);
        }
        for part in parts {
            undo.inserted.push(part.objects[0]);
            components.insert(part);
        }
        arrangement.k = components.k();
        components.keys.0 = Some(keys);
        let was_patched = patched.is_some();
        (undo.log, undo.patched) = (log, patched);
        touched.extend(&written);
        Applied {
            undo,
            changed: changed.into_iter().collect(),
            shares: shares.into_iter().collect(),
            written: written.into_iter().collect(),
            touched: touched.into_iter().collect(),
            patched: was_patched,
        }
    }
}
