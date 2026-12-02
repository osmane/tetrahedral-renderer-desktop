//! The local update of a step or an object change (T5.3b, T6.2d, T6.4; docs/mimari/yerel-guncelleme.md "2."-"7.",
//! docs/mimari/olcek.md "6."). With the undo journal on, the objects the change affects leave the mesh and their new
//! representations are placed again, sharing component by sharing component (K48), each under its own mark of the
//! journal: a failure takes back that component's writes only. A component goes down the rungs until it is placed:
//!
//! 1. *Local.* Its affected objects are placed in id order among what the mesh holds. If that fails and shells of the
//!    gap mode are partly in the mesh near it (T1.26b of this repository; `Input::parted`), their facets that stayed
//!    leave too and the rung is tried once more: the change that places shells whole has them out of the mesh here.
//! 2. *Extended.* The objects around them leave too (the sub-scene: the objects of the component whose boxes are
//!    within the components' gap of an affected one; K53), the free vertices of the region (scene points, residuals)
//!    are taken out of the way, and every object of the sub-scene is placed in id order among the rest of the
//!    component, which stays: the rebuild of the region.
//! 3. *Deep* (T6.16c, K56; `World::set_deep_rung` takes it away). A placement of the sub-scene that can go no
//!    further within the grid's depth goes on from where it stands with the depth unbounded: its splits go below
//!    the grid where the grid has no midpoint, up to `DEEP_STEINER` points (`Inserter::escalate`). The rung is no
//!    placement of its own: the objects placed before stay, and the ones after are placed within the grid's depth
//!    with the same way out. It costs the splits below the grid.
//! 4. *Out of the mesh.* The object the failure names stays out for this change (or, for an addition, refuses it); the
//!    component is intersected without it and tried again from the first rung. No accepted result (K55): every step
//!    that comes down here is a finding.
//!
//! Every component at the last rung becomes one object smaller, so the change ends ("9. Tam adım", Teorem Ω). The
//! mesh is never rebuilt from the cube here. The work is proportional to the affected objects and, from the second
//! rung on, to the objects around them: no rung costs the component (B-12).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use crate::error::MeshError;
use crate::grid::{Point, S};
use crate::intersect::{Aabb, Applied, Arrangement, BoxIndex, COMPONENT_GAP, Components, Undo, grown, object_box};
use crate::mesh::{Marks, Mesh, Neighbor, TetId, VertexId, VertexKind, reason};
use crate::ops::{Inserter, Remover};
use crate::recover::{Lifter, Placement, PlacementStats, Refusal, Shared, Stall, place_local};
use crate::rng::Rng;
use crate::surface::{ObjectInput, Prepared, Surface};
use crate::unplace::{Unplaced, unplace};
use crate::walk::locate;

use super::{ComponentReport, LocalRefusal, LocalReport, RESIDUAL_RETRY, Rung, Unmeshed, affected, changed_out, meshed_surface, named_in, object_error, own_records, rearrange};

/// B_BÖLGE: the second rung clears the free vertices of the box of the sub-scene's representations grown on every side
/// by its longest side over this (docs/mimari/yerel-guncelleme.md "9. Bütçeler").
pub const REGION_MARGIN: i64 = 4;

/// B_DERİN: the Steiner points the placement of one object may insert once it goes below the grid (the deep rung, in
/// a local change and in a rebuild; docs/mimari/yerel-guncelleme.md "9. Bütçeler"). A guard, not a depth: midpoint
/// recovery is not proven to end at any depth.
pub const DEEP_STEINER: u32 = 4096;

/// A test's forced failure of the next step or object change (`World::starve_next_step`, `fail_next_step`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Forced {
    /// A zero Steiner budget for the placements of the first rung and of the second one (in the rebuild mode: of the
    /// rebuild).
    pub starve: [bool; 2],
    /// Only the component that holds this object is starved.
    pub only: Option<u32>,
    /// The object whose placement fails once it is made, at the first rung and at the second.
    pub fail: Option<(u32, [bool; 2])>,
    /// Every failed placement is kept with a copy of the mesh it left (`World::diagnose_next_step`).
    pub diagnose: bool,
}

/// How a local change picks the absent scene points it tries again (T6.8a).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AbsentRetry {
    /// Those the change may have freed, asked of the index (`Local::freed_points`).
    #[default]
    Freed,
    /// Every one: the scan that the index replaces, kept as its oracle.
    Every,
}

/// The box that meets every box: a query for all the ids of an index.
const EVERYWHERE: Aabb = Aabb { lo: [i64::MIN; 3], hi: [i64::MAX; 3] };

/// What the world gives a local change: the objects and their prepared surfaces (those of the change in place), the
/// boxes of these, the placements, residuals and objects out of the mesh before it, the scene point of a vertex, the
/// scene points processed that have no vertex, the name of the change for the errors ("step 5") and whether a failure
/// refuses the change (an addition) instead of leaving its object out.
pub(super) struct Input<'a> {
    pub seed: u64,
    pub objects: &'a [ObjectInput],
    pub prepared: &'a [Prepared],
    pub boxes: &'a BoxIndex,
    pub old: &'a [Placement],
    pub residuals: &'a VecDeque<VertexId>,
    pub unmeshed: &'a [Unmeshed],
    pub scene_of: &'a dyn Fn(VertexId) -> Option<u32>,
    /// The scene points processed that have no vertex, indexed by their positions (the ids are scene indices), and
    /// the scene: the change tries again only those that it may have freed (`Local::freed_points`; T6.8a).
    pub absent: &'a BoxIndex,
    pub scene: &'a [Point],
    /// The boxes the moved objects had before the change, by object (their boxes in `boxes` are the new ones).
    pub before: &'a [(u32, Aabb)],
    /// Where the change before this one removed residuals: an absent point there is tried now, as it always was.
    pub freed: &'a [Point],
    pub retry: AbsentRetry,
    /// Whether a component has the deep rung before an object is left out.
    pub deep: bool,
    /// The open objects whose shells are partly in the mesh (T1.26b of this repository; docs/mimari/yerinde-tasima.md
    /// "3.7"), ascending; `old` holds what of each is in it. Near a component that fails the first rung they leave.
    pub parted: &'a [u32],
    pub when: &'a str,
    pub refuse: bool,
    pub forced: Forced,
}

/// What a local change made: the placements it changed (the affected objects' new ones, and those of the others whose
/// records named them), what becomes of the world's residual list (the entries tried from its front, and those that go
/// to its end: the tried ones still in the mesh and the new ones), the scene points whose vertex changed (each with its
/// new vertex or none), where it removed residuals,
/// the objects placed again or left out (ascending), the objects out of the mesh after it, the object sets it tried
/// and the reports.
pub(super) struct Done {
    pub placements: BTreeMap<u32, Placement>,
    pub residuals: (usize, Vec<VertexId>),
    pub scene: Vec<(u32, Option<VertexId>)>,
    pub freed: Vec<Point>,
    pub affected: Vec<u32>,
    pub out: Vec<Unmeshed>,
    pub attempts: u32,
    pub report: LocalReport,
    pub components: Vec<ComponentReport>,
    /// The changes of the arrangement that patched a component (`intersect::Applied::patched`).
    pub patches: u64,
    /// The failed placements, in order, when the change was asked to keep them (`Forced::diagnose`).
    pub refusals: Vec<LocalRefusal>,
    /// The shells partly in the mesh that left it whole (`Input::parted`), in the order they left.
    pub parted_out: Vec<u32>,
}

/// Why a local change stops.
enum Stop {
    /// The placement of an object failed: the component goes down a rung.
    Object(u32, MeshError),
    /// The change fails as a whole: the object it is about, if any (a refusing change), and the error.
    Whole(Option<usize>, MeshError),
}

impl From<MeshError> for Stop {
    /// An error no object answers for (a walk's, a broken mesh's): never expected.
    fn from(e: MeshError) -> Self {
        Self::Whole(None, e)
    }
}

/// A local change of the mesh, the arrangement and its components after the objects `moved` (ascending) changed their
/// prepared surfaces (posed again, new, removed) and `out` are out of the mesh from the start (ascending). On an error
/// (a refusing change's, or one never expected) the mesh, the arrangement and the components are as before, and the
/// error comes with the object it is about. Costs the affected objects and, where a component goes down the rungs, the
/// objects around them and the free vertices of their region.
pub(super) fn change(
    mesh: &mut Mesh,
    arrangement: &mut Arrangement,
    components: &mut Components,
    input: &Input,
    moved: &[u32],
    out: Vec<Unmeshed>,
) -> Result<Done, (Option<usize>, MeshError)> {
    mesh.journal_begin();
    let live = live(mesh);
    let mut local = Local {
        mesh,
        arrangement,
        components,
        input,
        out,
        undos: Vec::new(),
        attempts: 1,
        patches: 0,
        written: BTreeSet::new(),
        touched: BTreeSet::new(),
        affected: BTreeSet::new(),
        gone: BTreeSet::new(),
        new: BTreeMap::new(),
        ins: Inserter::new(input.seed),
        remover: Remover::new(input.seed),
        lifter: Lifter::new(input.seed),
        shared: None,
        kept: Vec::new(),
        residuals: Vec::new(),
        report: LocalReport::default(),
        reports: Vec::new(),
        refusals: Vec::new(),
        parted_out: Vec::new(),
        live,
    };
    match local.run(moved) {
        Ok(done) => {
            local.mesh.journal_end();
            Ok(done)
        }
        Err(stop) => {
            let Local { mesh, arrangement, components, undos, .. } = local;
            mesh.journal_undo();
            for undo in undos.into_iter().rev() {
                undo.revert(arrangement, components);
            }
            Err(match stop {
                Stop::Object(o, e) => (Some(o as usize), e),
                Stop::Whole(k, e) => (k, e),
            })
        }
    }
}

/// The vertices in the mesh.
fn live(mesh: &Mesh) -> i64 {
    (mesh.vertices.len() - mesh.free_vertices.len()) as i64
}

/// The state of a local change.
struct Local<'a, 'b> {
    mesh: &'a mut Mesh,
    arrangement: &'a mut Arrangement,
    components: &'a mut Components,
    input: &'a Input<'b>,
    /// The objects out of the mesh, ascending.
    out: Vec<Unmeshed>,
    /// The changes of the arrangement applied so far, in order.
    undos: Vec<Undo>,
    /// The object sets tried: one, and one more for each object taken out.
    attempts: u32,
    /// The changes of the arrangement that patched a component.
    patches: u64,
    /// The objects whose representations the changes of the arrangement wrote, and those whose records the change
    /// may touch: the written ones and the objects near them (`intersect::Applied`); with the written ones, every
    /// object of a sub-scene placed at the second rung, and with the touched ones, the objects around these.
    written: BTreeSet<u32>,
    touched: BTreeSet<u32>,
    /// The objects placed again or left out.
    affected: BTreeSet<u32>,
    /// The affected objects that are not in the mesh now: taken out and not placed yet, new, or out for good.
    gone: BTreeSet<u32>,
    /// The placements written so far.
    new: BTreeMap<u32, Placement>,
    ins: Inserter,
    remover: Remover,
    lifter: Lifter,
    /// What the objects in the mesh hold; None when the arrangement or the mesh changed under it.
    shared: Option<Shared>,
    /// The vertices the objects taken out left to the objects that stay, and the new residuals.
    kept: Vec<VertexId>,
    residuals: Vec<VertexId>,
    report: LocalReport,
    reports: Vec<ComponentReport>,
    /// The failed placements kept for a test (`Forced::diagnose`).
    refusals: Vec<LocalRefusal>,
    /// The shells partly in the mesh that left it whole in this change (`Input::parted`).
    parted_out: Vec<u32>,
    /// The vertices in the mesh before the change.
    live: i64,
}

impl Local<'_, '_> {
    fn run(&mut self, moved: &[u32]) -> Result<Done, Stop> {
        // The arrangement of the change. An object the intersections fail at goes out and the rest is intersected again.
        let mut changed = changed_out(self.input.unmeshed, &self.out);
        changed.extend(moved);
        let applied = loop {
            match self.rearrange(&changed, true) {
                Ok(applied) => break applied,
                Err(e) => {
                    let k = self.leaving(named_in(&e), &changed, e)?;
                    changed.push(k);
                }
            }
        };
        // Everything the change affects leaves the mesh before anything is placed: a new representation may lie where
        // an old one of another component was.
        let ids = self.applied(applied, moved);
        self.take_out(&ids)?;
        for group in affected_groups(self.components, self.arrangement, &ids) {
            self.settle(group)?;
        }
        self.finish()
    }

    /// The placement object o has now: the one written in this change, or the one it had.
    fn current(&self, o: u32) -> Option<&Placement> {
        self.new.get(&o).or_else(|| self.input.old.get(o as usize))
    }

    /// A tet near object o for the first walk of its placement (`near_tet`), from the objects in the mesh now.
    fn near(&self, o: u32) -> Option<TetId> {
        let vertex_of = |x: u32| if self.in_mesh(x) { self.current(x)?.vertices.first().copied() } else { None };
        near_tet(self.mesh, self.input.boxes, o, &vertex_of)
    }

    /// The absent scene points the change may have freed (T6.8a), ascending by scene index. What holds a point out of
    /// the mesh is a vertex or a constraint of an object, or a free vertex at its position; it goes only when that
    /// object leaves or is placed again, or that vertex is taken out. So the points asked for are those in the boxes
    /// of the objects taken out or placed (now, and before the change for the moved ones), at the positions of the
    /// free vertices lifted, and where the change before removed residuals. A box is asked grown by half the
    /// components' gap: a representation lies within that of its object's box, since rounding moves a point by at
    /// most as much on an axis (docs/mimari/olcek.md "5."). The index is asked, the set is not scanned: the work does
    /// not grow with the absent points elsewhere.
    fn freed_points(&self) -> Vec<(u32, Point)> {
        let (input, mut ids) = (self.input, Vec::new());
        if input.retry == AbsentRetry::Every {
            input.absent.query(&EVERYWHERE, &mut ids);
        }
        let before = input.before.iter();
        for b in self.gone.iter().chain(&self.affected).filter_map(|&o| input.boxes.get(o)).chain(before.map(|(_, b)| b)) {
            input.absent.query(&grown(b, COMPONENT_GAP / 2), &mut ids);
        }
        for p in input.freed.iter().chain(self.lifter.lifted.iter().map(|(_, p)| p)) {
            input.absent.query(&Aabb { lo: *p, hi: *p }, &mut ids);
        }
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter().map(|i| (i, input.scene[i as usize])).collect()
    }

    /// Debug builds only: no absent scene point that the change left untried could go in now. It is the scan that the
    /// index replaces, and costs every absent point. `tried` are the scene points tried, ascending. A probe that
    /// fails writes nothing, and it has its own workspace: the change's random stream is as in a release build.
    #[cfg(debug_assertions)]
    fn untried_stay_out(&mut self, tried: &[(u32, Option<VertexId>)]) {
        let (input, mut all) = (self.input, Vec::new());
        input.absent.query(&EVERYWHERE, &mut all);
        let mut probe = Inserter::new(input.seed);
        for i in all.into_iter().filter(|&i| tried.binary_search_by_key(&i, |&(k, _)| k).is_err()) {
            let went_in = match probe.insert_point(self.mesh, input.scene[i as usize], None, VertexKind::Input.flags(), -1, -1) {
                Ok(_) => true,
                Err(e) => e.rule != "ayni-konum" && e.rule != "kisit-ustu",
            };
            assert!(!went_in, "{}: absent scene point {i} is held by nothing and was not tried again", input.when);
        }
    }

    /// Whether object o is in the mesh now.
    fn in_mesh(&self, o: u32) -> bool {
        !self.gone.contains(&o) && self.current(o).is_some_and(|p| !p.facets.is_empty())
    }

    /// Changes the arrangement and its components after the objects `changed` changed (`world::rearrange`, the ids
    /// kept), with the objects out of the mesh as they are now. `first`: the arrangement is the one before the change,
    /// and a moved object was where it stood then; later the arrangement has the moved objects where they are.
    fn rearrange(&mut self, changed: &[u32], first: bool) -> Result<Applied, MeshError> {
        let empty = Arc::new(Surface::empty());
        let (prepared, out, boxes) = (self.input.prepared, &self.out, self.input.boxes);
        let surface_of = |o: u32| meshed_surface(prepared, out, &empty, o);
        let before = if first { self.input.before } else { &[] };
        let old_box = |o: u32| before.iter().find(|(x, _)| *x == o).map(|(_, b)| *b).or_else(|| boxes.get(o).copied());
        rearrange(self.arrangement, self.components, boxes, prepared.len(), &surface_of, changed, Some(&old_box))
    }

    /// Takes a change of the arrangement in: the objects it affects (`world::affected`, `moved` ascending) are
    /// returned, the objects it wrote and those near them are touched.
    fn applied(&mut self, applied: Applied, moved: &[u32]) -> Vec<u32> {
        let ids = affected(moved, &applied);
        self.patches += applied.patched as u64;
        self.written.extend(&applied.written);
        self.touched.extend(&applied.touched);
        self.touched.extend(&ids);
        self.affected.extend(&ids);
        self.undos.push(applied.undo);
        self.shared = None;
        ids
    }

    /// An object leaves the mesh for this change after a failure: the one the error names if it is among the objects
    /// the mesh could hold (it has a surface and is not out), otherwise the largest of `among` that is. A refusing
    /// change fails instead, and so does one with no object left to take out (never expected). Returns the object.
    fn leaving(&mut self, named: Option<usize>, among: &[u32], e: MeshError) -> Result<u32, Stop> {
        if self.input.refuse {
            return Err(Stop::Whole(named, e));
        }
        let prepared = self.input.prepared;
        let held = |k: u32| prepared.get(k as usize).is_some_and(|p| p.surface.is_some()) && self.out.binary_search_by_key(&k, |u| u.object).is_err();
        let named = named.map(|k| k as u32).filter(|&k| held(k));
        let Some(k) = named.or_else(|| among.iter().copied().filter(|&k| held(k)).max()) else {
            return Err(Stop::Whole(None, e));
        };
        let at = self.out.partition_point(|u| u.object < k);
        self.out.insert(at, Unmeshed { object: k, error: object_error(self.input.objects, k as usize, self.input.when, &e) });
        self.attempts += 1;
        Ok(k)
    }

    /// Takes the objects among `objects` that are in the mesh out of it (`unplace`; the scene points stay); all of
    /// them are gone then.
    fn take_out(&mut self, objects: &[u32]) -> Result<(), MeshError> {
        let out = self.unplace(objects)?;
        self.count(out);
        Ok(())
    }

    fn unplace(&mut self, objects: &[u32]) -> Result<Unplaced, MeshError> {
        let (new, old, gone) = (&self.new, self.input.old, &self.gone);
        let current = |o: u32| new.get(&o).or_else(|| old.get(o as usize)).filter(|p| !p.facets.is_empty());
        let list: Vec<(u32, &[u32], &[VertexId])> = objects.iter().filter(|o| !gone.contains(o)).filter_map(|&o| current(o).map(|p| (o, &p.facets[..], &p.vertices[..]))).collect();
        let scene_of = self.input.scene_of;
        let out = unplace(self.mesh, &mut self.remover, &list, &|v| scene_of(v).is_some())?;
        self.gone.extend(objects);
        self.shared = None;
        Ok(out)
    }

    /// Counts what taking objects out did.
    fn count(&mut self, out: Unplaced) {
        for (sum, n) in self.report.removed.iter_mut().zip([out.by_fill, out.by_flips, out.by_cone]) {
            *sum += n;
        }
        self.report.kept += out.kept.len() as u32;
        self.report.residuals += out.residuals.len() as u32;
        self.kept.extend(out.kept);
        self.residuals.extend(out.residuals);
    }

    /// What the touched objects in the mesh hold now (docs/mimari/yerel-guncelleme.md "6. Ağda kalanlar"): the points
    /// and shared facets of the written objects with the mesh vertices and facets of the touched objects that are in
    /// the mesh (`Shared::of`, `Shared::keep`). Costs the written objects' points and facets and the touched objects'
    /// representation vertices.
    fn share(&mut self) {
        let touched: Vec<u32> = self.touched.iter().copied().collect();
        let written: Vec<u32> = self.written.iter().copied().collect();
        let mut shared = Shared::of(self.arrangement, self.components, &written, &touched);
        for &u in &touched {
            if self.in_mesh(u) {
                shared.keep(self.mesh, self.arrangement, u, self.current(u).expect("an object in the mesh"));
            }
        }
        self.shared = Some(shared);
    }

    /// Places a group, the affected objects of one sharing component (ascending, all out of the mesh), by the rungs.
    fn settle(&mut self, mut group: Vec<u32>) -> Result<(), Stop> {
        let mut report = ComponentReport { objects: group.clone(), rung: Rung::Local, reason: None, left: Vec::new() };
        let mut first = None;
        let mut retried = false;
        while !group.is_empty() {
            // The component's own mark of the journal: a failure takes back its writes only.
            let mark = self.mesh.journal_mark().expect("the local update runs with the journal on");
            first.get_or_insert(mark);
            match self.place(mark, &group, None) {
                Ok(_) => break,
                Err(Stop::Object(_, e)) => report.reason.get_or_insert_with(|| e.to_string()),
                Err(whole) => return Err(whole),
            };
            // The shells partly in the mesh near the group leave whole, once, and the first rung is tried again from a
            // mark after their removal (T1.26b; docs/mimari/yerinde-tasima.md "3.7").
            if !std::mem::replace(&mut retried, true) && self.parted_leave(&group)? {
                continue;
            }
            // The sub-scene; with the deep rung a placement that stalls in it goes on below the grid.
            let wide = self.around(&group);
            let (o, e) = match self.place(mark, &group, Some(&wide)) {
                Ok(below) => {
                    report.rung = report.rung.max(if below { Rung::Deep } else { Rung::Extended });
                    report.objects = wide;
                    break;
                }
                Err(Stop::Object(o, e)) => (o, e),
                Err(whole) => return Err(whole),
            };
            report.rung = Rung::Unmeshed;
            let k = self.leaving(Some(o as usize), &wide, e)?;
            report.left.push(k);
            group = self.without(k, group)?;
            report.objects = group.clone();
        }
        // The component is placed: no way back to its marks is taken any more, only the whole change's.
        if let Some(mark) = first {
            self.mesh.journal_compact(mark);
        }
        self.reports.push(report);
        Ok(())
    }

    /// Takes the shells partly in the mesh (`Input::parted`) whose boxes are within the components' gap of the box of
    /// an object of `group` out of the mesh, whole (`unplace`; the scene points stay): the fallback of a shell by its
    /// parts at the change (docs/mimari/yerinde-tasima.md "3.7"). Returns whether any left.
    fn parted_leave(&mut self, group: &[u32]) -> Result<bool, Stop> {
        let input = self.input;
        let mut near: BTreeSet<u32> = BTreeSet::new();
        let mut found = Vec::new();
        for &o in group {
            let Some(b) = input.boxes.get(o) else { continue };
            found.clear();
            input.boxes.query(&grown(b, COMPONENT_GAP), &mut found);
            near.extend(found.iter().copied().filter(|x| input.parted.binary_search(x).is_ok() && !self.parted_out.contains(x)));
        }
        if near.is_empty() {
            return Ok(false);
        }
        let list: Vec<(u32, &[u32], &[VertexId])> = near.iter().map(|&x| (x, &input.old[x as usize].facets[..], &input.old[x as usize].vertices[..])).collect();
        let scene_of = input.scene_of;
        let out = unplace(self.mesh, &mut self.remover, &list, &|v| scene_of(v).is_some())?;
        self.count(out);
        self.shared = None;
        self.parted_out.extend(near);
        Ok(true)
    }

    /// The objects around some objects of a component (K53, docs/mimari/yerel-guncelleme.md "7."): these and the
    /// objects in the arrangement whose boxes are within the components' gap of the box of one of them, ascending. For
    /// a group it is the sub-scene of the second rung. Whatever shares something with an object, holds it inside or
    /// stands inside it is around it: a representation lies within half the gap of its object's box
    /// (docs/mimari/olcek.md "5."). Costs a query of the box index per object, not the component.
    fn around(&self, objects: &[u32]) -> Vec<u32> {
        let mut wide: BTreeSet<u32> = objects.iter().copied().collect();
        let mut found = Vec::new();
        for &o in objects {
            let Some(b) = self.input.boxes.get(o) else { continue };
            found.clear();
            self.input.boxes.query(&grown(b, COMPONENT_GAP), &mut found);
            wide.extend(found.iter().copied().filter(|&x| self.components.part(x).is_some()));
        }
        wide.into_iter().collect()
    }

    /// One attempt to place a group from the mark of its component. With `wide` (the second rung; the group's
    /// sub-scene, `around`) the objects of it that are still in the mesh leave too, the free vertices of the region
    /// are taken out and all of `wide` is placed among the rest of the component; otherwise the group alone. On a
    /// failure the journal goes back to the mark; a failed placement comes as its object and error. Returns whether
    /// an object was placed below the grid (the deep rung, with `wide`).
    fn place(&mut self, mark: usize, group: &[u32], wide: Option<&[u32]>) -> Result<bool, Stop> {
        match self.try_place(group, wide) {
            Ok(below) => Ok(below),
            Err((neighbours, lifted, failure)) => {
                self.mesh.journal_undo_to(mark);
                self.lifter.lifted.truncate(lifted);
                for o in neighbours {
                    self.gone.remove(&o);
                }
                self.shared = None;
                Err(failure)
            }
        }
    }

    /// `place` without the way back: on a failure, the neighbours it took out, the length of the lifted list before it
    /// and the failure.
    fn try_place(&mut self, group: &[u32], wide: Option<&[u32]>) -> Result<bool, (Vec<u32>, usize, Stop)> {
        let lifted = self.lifter.lifted.len();
        let rung = wide.is_some() as usize;
        let objects = wide.unwrap_or(group);
        let mut neighbours = Vec::new();
        let mut cleared = 0;
        let mut taken = None;
        if wide.is_some() {
            // Every object of the sub-scene is placed again: they share what they hold with one another and with the
            // objects around them, which stay in the mesh and whose records may name them.
            self.written.extend(objects);
            let ring = self.around(objects);
            self.touched.extend(ring);
            neighbours = objects.iter().copied().filter(|&o| self.in_mesh(o)).collect();
            let fail = |e: MeshError| (neighbours.clone(), lifted, Stop::Whole(None, e));
            taken = Some(self.unplace(&neighbours).map_err(fail)?);
            cleared = self.clear_region(objects).map_err(fail)?;
        }
        if self.shared.is_none() {
            self.share();
        }
        let forced = &self.input.forced;
        let starved = forced.starve[rung] && forced.only.is_none_or(|o| self.components.part(o).is_some_and(|p| p.objects.binary_search(&objects[0]).is_ok()));
        // The deep rung: at the second rung a placement that stalls within the grid's depth goes on below it. A
        // starved attempt has none: a test's forced failure holds at every rung.
        let fallback = (wide.is_some() && self.input.deep && !starved).then_some(DEEP_STEINER);
        self.ins.set_steiner_budget(starved.then_some(0));
        let mut placed = Vec::with_capacity(objects.len());
        let mut failure = None;
        let mut below = false;
        for &o in objects {
            self.ins.set_deep_fallback(fallback);
            let mut stall = None;
            let made = self.place_one(o, &mut stall);
            let went_below = self.ins.end_deep_fallback();
            below |= went_below;
            let at = if went_below { Rung::Deep } else if rung == 0 { Rung::Local } else { Rung::Extended };
            let made = match made {
                Ok(_) if forced.fail.is_some_and(|(x, at)| x == o && at[rung]) => Err(MeshError::new("ek-nokta-butcesi", format!("object {o}: a failure forced for a test"))),
                made => made,
            };
            match made {
                Ok(placement) => placed.push(placement),
                Err(e) => {
                    if forced.diagnose {
                        self.keep_refusal(o, at, &e, stall);
                    }
                    failure = Some(Stop::Object(o, e));
                    break;
                }
            }
        }
        self.ins.set_steiner_budget(None);
        if let Some(failure) = failure {
            return Err((neighbours, lifted, failure));
        }
        if let Some(out) = taken {
            self.count(out);
        }
        self.report.lifted += cleared;
        self.affected.extend(objects);
        for placement in placed {
            self.report.absorbed += placement.stats.absorbed;
            self.report.absorbed_on_segments += placement.stats.absorbed_on_segments;
            self.report.absorbed_in_facets += placement.stats.absorbed_in_facets;
            self.report.lifted += placement.stats.lifted;
            self.gone.remove(&placement.object);
            self.new.insert(placement.object, placement);
        }
        Ok(below)
    }

    /// The placement of object o among what the mesh holds (`recover::place_local`), its first walk started near the
    /// object. On an error the mesh is as the failed operation left it.
    fn place_one(&mut self, o: u32, stall: &mut Option<Stall>) -> Result<Placement, MeshError> {
        let near = self.near(o);
        self.ins.set_near(near);
        let shared = self.shared.as_mut().expect("the shared records are built before the placements");
        place_local(self.mesh, &mut self.ins, o, &self.arrangement.representations[o as usize], shared, &mut self.lifter, stall)
    }

    /// Keeps a failed placement for a test (`World::diagnose_next_step`; T6.16a): the object, the rung, the error and
    /// the stall with a copy of the mesh as the failure left it (before the way back to the
    /// component's mark), and the arrangement and the surfaces it was built from at that moment: a later rung may
    /// change them. Only a change that was asked to copies; the copies cost the scene.
    fn keep_refusal(&mut self, object: u32, rung: Rung, error: &MeshError, stall: Option<Stall>) {
        let empty = Arc::new(Surface::empty());
        let (prepared, out) = (self.input.prepared, &self.out);
        let surfaces = (0..prepared.len() as u32).map(|o| meshed_surface(prepared, out, &empty, o).clone()).collect();
        self.refusals.push(LocalRefusal {
            object,
            rung,
            refusal: Refusal { error: error.clone(), mesh: Some(self.mesh.clone()), stats: PlacementStats::default(), stall },
            arrangement: self.arrangement.clone(),
            surfaces,
        });
    }

    /// The last rung: object k is out of the mesh (`leaving`). The arrangement is changed without it (an object the
    /// intersections then fail at goes out too), the objects this affects leave the mesh, and the group to place is
    /// what is left of the old one with them.
    fn without(&mut self, k: u32, group: Vec<u32>) -> Result<Vec<u32>, Stop> {
        let mut leaving = vec![k];
        let applied = loop {
            match self.rearrange(&leaving, false) {
                Ok(applied) => break applied,
                Err(e) => {
                    let among = self.around(&group);
                    let k = self.leaving(named_in(&e), &among, e)?;
                    leaving.push(k);
                }
            }
        };
        // Those whose representations change without them are affected; one that only shared a point keeps its place.
        let ids = self.applied(applied, &[]);
        self.take_out(&ids)?;
        for &o in &leaving {
            self.new.insert(o, Placement::none(o));
        }
        let held = |o: &u32| !self.arrangement.representations[*o as usize].surface.facets.is_empty();
        let next: BTreeSet<u32> = group.into_iter().chain(ids).filter(held).collect();
        Ok(next.into_iter().collect())
    }

    /// The second rung's clearing (docs/mimari/olcek.md "6."): the free vertices (scene points, residuals) in the box
    /// of the representations of `objects` (the sub-scene) grown by its longest side over `REGION_MARGIN` leave the
    /// mesh, as the rebuild places the objects before any of them. The vertices are found by a flood over the tets
    /// whose boxes meet the region, from the tet that holds its centre; the scene points among them go back in once
    /// every object is placed (`finish`). Returns the vertices taken out. Costs the tets of the region.
    fn clear_region(&mut self, objects: &[u32]) -> Result<u32, MeshError> {
        let mut region: Option<Aabb> = None;
        for &o in objects {
            let Some(b) = object_box(&self.arrangement.representations[o as usize].surface) else { continue };
            region = Some(match region {
                Some(r) => Aabb { lo: [0, 1, 2].map(|k| r.lo[k].min(b.lo[k])), hi: [0, 1, 2].map(|k| r.hi[k].max(b.hi[k])) },
                None => b,
            });
        }
        let Some(tight) = region else { return Ok(0) };
        let margin = (0..3).map(|k| tight.hi[k] - tight.lo[k]).max().expect("three axes") / REGION_MARGIN;
        let region = Aabb { lo: tight.lo.map(|x| (x - margin).max(0)), hi: tight.hi.map(|x| (x + margin).min(S)) };
        let centre: Point = [0, 1, 2].map(|k| tight.lo[k] + (tight.hi[k] - tight.lo[k]) / 2);
        let mesh = &*self.mesh;
        let hint = mesh.vertices.iter().rev().map(|v| v.raw_tet()).find(|&t| t >= 0).expect("the cube corners have tets") as TetId;
        let start = locate(mesh, &centre, hint, &mut Rng::new(self.input.seed ^ 0x6b61_6c64))?.tet;
        let meets = |t: TetId| {
            // A vertex below the grid counts at the corner of its grid cell: the bounds are grid coordinates.
            let p = mesh.tet(t).vertices().map(|v| mesh.near(v));
            (0..3).all(|k| p.iter().map(|x| x[k]).min().expect("four") <= region.hi[k] && p.iter().map(|x| x[k]).max().expect("four") >= region.lo[k])
        };
        let inside = |v: VertexId| (0..3).all(|k| (region.lo[k]..=region.hi[k]).contains(&mesh.near(v)[k]));
        let mut seen = Marks::default();
        seen.begin(mesh.tets.len());
        seen.set(start);
        let mut queue = vec![start];
        let mut found: Vec<VertexId> = Vec::new();
        while let Some(t) = queue.pop() {
            if !meets(t) {
                continue;
            }
            let r = mesh.tet(t);
            found.extend(r.vertices().into_iter().filter(|&v| inside(v)));
            for k in 0..4 {
                if let Neighbor::Tet(u) = r.neighbor(k)
                    && !seen.get(u)
                {
                    seen.set(u);
                    queue.push(u);
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        self.lifter.lift_all(self.mesh, &found)
    }

    /// The end of the change: the records of the touched components' points, the scene points taken out and those
    /// without a vertex put (back) in where they meet no vertex and no constraint, the oldest residuals tried again.
    fn finish(&mut self) -> Result<Done, Stop> {
        // What the filling of an object that stays met among the objects placed again is theirs to report now
        // (`find_overlaps`). Only an object of their components can have met them.
        let staying: Vec<u32> = self.touched.iter().copied().filter(|u| !self.affected.contains(u)).collect();
        for u in staying {
            let Some(placement) = self.current(u) else { continue };
            if placement.crossed.iter().chain(&placement.outside).any(|x| self.affected.contains(x)) {
                let mut placement = placement.clone();
                placement.crossed.retain(|x| !self.affected.contains(x));
                placement.outside.retain(|x| !self.affected.contains(x));
                self.new.insert(u, placement);
            }
        }
        for &o in &self.affected {
            if self.arrangement.representations[o as usize].surface.facets.is_empty() {
                self.new.insert(o, Placement::none(o));
            }
        }
        if self.shared.is_none() {
            self.share();
        }
        let shared = self.shared.as_ref().expect("shared above");
        let (new, old) = (&self.new, self.input.old);
        let placement_of = |o: u32| new.get(&o).or_else(|| old.get(o as usize));
        self.report.records = shared.write_records(self.mesh) + own_records(self.mesh, shared, &placement_of, &self.kept);
        // The scene points taken out, and those absent before that the change may have freed, go (back) in by scene
        // order where they meet no vertex and no constraint, as the rebuild inserts them after the objects.
        let scene_of = self.input.scene_of;
        let absent = self.freed_points();
        self.report.scene_tried = absent.len() as u32;
        let mut points: Vec<(u32, Point)> = self.lifter.lifted.iter().filter_map(|&(v, p)| scene_of(v).map(|i| (i, p))).chain(absent).collect();
        points.sort_unstable();
        let mut scene = Vec::with_capacity(points.len());
        for (i, p) in points {
            let v = match self.ins.insert_point(self.mesh, p, None, VertexKind::Input.flags(), -1, -1) {
                Ok((v, _)) => Some(v),
                Err(e) if e.rule == "ayni-konum" || e.rule == "kisit-ustu" => None,
                Err(e) => return Err(MeshError::new(e.rule, format!("scene point {i}: {}", e.message)).into()),
            };
            self.report.scene_absent += v.is_none() as u32;
            scene.push((i, v));
        }
        #[cfg(debug_assertions)]
        self.untried_stay_out(&scene);
        // The residuals ("5."): the first N_KALINTI of the world's list and then the new ones of this change are looked
        // at; one that is no residual any more leaves the list, the first N_KALINTI that are get tried again, and what
        // stays goes to the end of the list, so that every residual has its turn. The rest of the list is not read:
        // the work does not grow with it (T6.4c, K46).
        let is_residual = |m: &Mesh, v: VertexId| {
            let r = m.vertices[v as usize];
            !r.is_free() && r.kind() == VertexKind::VolumeSteiner as i32 && r.source_index() == reason::RESIDUAL
        };
        let old = self.input.residuals;
        let taken = old.len().min(RESIDUAL_RETRY);
        let mut seen = BTreeSet::new();
        let mut back = Vec::new();
        let mut freed = Vec::new();
        let mut tries = 0;
        for v in old.iter().take(taken).chain(&self.residuals).copied() {
            if !is_residual(self.mesh, v) || !seen.insert(v) {
                continue;
            }
            if tries < RESIDUAL_RETRY {
                tries += 1;
                let p = self.mesh.near(v);
                match self.remover.remove(self.mesh, v) {
                    Ok(_) => {
                        self.report.cleaned += 1;
                        freed.push(p);
                        continue;
                    }
                    Err(e) if e.rule == "silme-basarisiz" || e.rule == "kose-kisitli" => {}
                    Err(e) => return Err(e.into()),
                }
            }
            back.push(v);
        }
        self.report.residual_total = (old.len() - taken + back.len()) as u32;
        let removed = (self.report.removed.iter().sum::<u32>() + self.report.cleaned) as i64;
        let put_in = scene.iter().filter(|(_, v)| v.is_some()).count() as i64;
        self.report.added = (live(self.mesh) - self.live + removed + self.lifter.lifted.len() as i64 - put_in) as u32;
        self.report.components = self.reports.len() as u32;
        Ok(Done {
            placements: std::mem::take(&mut self.new),
            residuals: (taken, back),
            scene,
            freed,
            affected: self.affected.iter().copied().collect(),
            out: std::mem::take(&mut self.out),
            attempts: self.attempts,
            report: self.report.clone(),
            components: std::mem::take(&mut self.reports),
            patches: self.patches,
            refusals: std::mem::take(&mut self.refusals),
            parted_out: std::mem::take(&mut self.parted_out),
        })
    }
}

/// A tet near object o, where the walks of its placement start (T6.8b, docs/mimari/yerel-guncelleme.md "6."): the tet
/// of a vertex of one of the nearest other objects in the mesh. The box index is asked for the boxes that meet o's box,
/// then its box grown by a quarter of its size, by a half, by its size and so on, doubled until the cube is covered;
/// of the objects the first reach finds the one with the smallest box is taken (the smallest id among equals), so that
/// its vertex is near whichever it is. `vertex_of(x)` is a vertex of x if x is in the mesh. None when o has no box or
/// no other object is in the mesh: the walks then start at the mesh's newest vertex. Costs the queries (at most the
/// number of doublings, about forty) and the objects of the reach that finds one.
pub(super) fn near_tet(mesh: &Mesh, boxes: &BoxIndex, o: u32, vertex_of: &dyn Fn(u32) -> Option<VertexId>) -> Option<TetId> {
    let extent = |b: &Aabb| (0..3).map(|k| b.hi[k] - b.lo[k]).max().unwrap_or(0);
    let b = *boxes.get(o)?;
    let (mut reach, mut found) = (0, Vec::new());
    loop {
        found.clear();
        boxes.query(&grown(&b, reach), &mut found);
        let nearest = found.iter().filter(|&&x| x != o).filter_map(|&x| Some((extent(boxes.get(x)?), x, vertex_of(x)?))).min();
        if let Some((_, _, v)) = nearest {
            return u32::try_from(mesh.vertices[v as usize].raw_tet()).ok();
        }
        if reach > S {
            return None;
        }
        reach = if reach == 0 { (extent(&b) / 4).max(1) } else { reach * 2 };
    }
}

/// The affected objects that the arrangement holds (`ids`, ascending), by sharing component (K48,
/// `intersect::Components`): each group ascending, the groups by their smallest object (T6.4a, docs/mimari/olcek.md
/// "6."). Objects of two components share no curve, facet, edge or point, and no overlap either (overlapping boxes are
/// neighbours): the placements of a group read and write nothing of another. Costs the affected objects.
pub(super) fn affected_groups(components: &Components, arrangement: &Arrangement, ids: &[u32]) -> Vec<Vec<u32>> {
    let mut by_part: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &o in ids {
        if arrangement.representations[o as usize].surface.facets.is_empty() {
            continue;
        }
        let part = components.part(o).expect("an object with a representation is in a component");
        by_part.entry(part.objects[0]).or_default().push(o);
    }
    let mut groups: Vec<Vec<u32>> = by_part.into_values().collect();
    groups.sort_unstable();
    groups
}
