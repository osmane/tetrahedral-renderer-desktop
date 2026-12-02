//! World (T5.1a, T5.2b): the objects at rest and their poses, the scene mapping fixed by the rest geometry, the
//! prepared surfaces, their intersections and representations and the placements of these, the overlaps of the
//! objects and their events, the scene points, the step and the stable vertex keys. docs/mimari/hareket.md,
//! docs/mimari/ic-ice-gecme.md; K14, K16, K27, K28.
//!
//! In the rebuild mode the mesh is a pure function of the poses, the scene points and the seed ("5. Baştan kurma"):
//! every applied step rebuilds it from the cube: the intersections of the posed surfaces, the objects'
//! representations in id order (K9) and then the scene points in BRIO order (K11). In the local mode (the default,
//! T5.3b) a step takes the affected objects out of the mesh and places their new representations again, the scene
//! points staying where they are (docs/mimari/yerel-guncelleme.md); the representations are the same, the mesh
//! depends on the history, and a failure stays in its sharing component (`local`, docs/mimari/olcek.md "6."): the
//! rebuild is the oracle of the tests and an explicit call. Adding and removing objects take the same path
//! (T6.2d, docs/mimari/olcek.md "4."): the new objects and the neighbours whose representations change are placed
//! again, and the ids of the other objects stay (a removed object keeps its id, empty). A step with
//! valid poses is always applied (T5.16, docs/mimari/kanitli-yerlestirme.md "9. Tam adım"): an object that cannot be
//! prepared at its pose or placed with the others stays out of the mesh for that step (`Unmeshed`) and is tried again
//! at the next. f64 is used only to pose rest positions before they are rounded to the grid; no topology decision is
//! taken with it.

mod gap;
mod local;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use crate::error::MeshError;
use crate::grid::{Point, SceneMap};
use crate::intersect::{Aabb, Applied, Arrangement, BoxIndex, Components, GRIDS, Undo, arrange, contacts_of, object_box};
pub use gap::{BuiltShell, GapEnvelope, InPlaceCounts, OPEN_LEVEL, ShellJob, ShellPartCounts, ShellWork, UnitPath, UnitRun, WriteArea, WriteCounts, WriteJob, WriteWork};
pub use local::{AbsentRetry, DEEP_STEINER, REGION_MARGIN};
use local::Forced;
pub use crate::intersect::{Contact, Element};
use crate::mesh::{CUBE_CORNERS, LayerSpace, Mesh, OpKind, TetId, VertexId, VertexKind, VertexRecord};
use crate::ops::{Inserter, brio_permutation, mesh_op};
use crate::predicates::{PlaneFrame, orient2d_in_plane};
use crate::recover::{Placement, Refusal, Shared, place_representation_diagnosed};
use crate::surface::{ObjectInput, Prepared, Surface, prepare, prepare_scene};

/// N_KALINTI: the residuals whose removal is tried again at the end of a local step, oldest first
/// (docs/mimari/yerel-guncelleme.md "9. Bütçeler").
pub const RESIDUAL_RETRY: usize = 64;

/// R_EN_ÇOK: the bound the tests hold the residuals of the long sequences under (docs/mimari/yerel-guncelleme.md "9.
/// Bütçeler"). The number of residuals does not change a step's path (T6.4c).
pub const RESIDUAL_MAX: usize = 1024;

/// The stages of a change a probe is told of (`World::set_probe`; the measurement of the envelope's step, T1.13 of this
/// repository, docs/mimari/zarf-hizi.md "4."). The core reads no clock: the probe's caller does. A stage lasts until
/// the next one is told; a step tells `Prepare` first and `End` last, an object change only the gap mode's stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// The poses given are checked and the posed surfaces prepared, with their boxes.
    Prepare,
    /// The gap mode looks again at the objects the change may turn (`holds`) and builds the shells beside it to
    /// compare them with those in the mesh.
    Holds,
    /// The shells the change makes stale leave the mesh.
    Removal,
    /// The arrangement of the objects that are not held and their placement: the local update or a rebuild.
    Change,
    /// A shell is built (the envelope or the cells, `intersect::enveloped`), with the parts inside solid walls left out.
    Build,
    /// A shell is placed into the mesh as an open object.
    Placement,
    /// The scene points taken out of the way go back in; the report.
    Points,
    /// The change ended.
    End,
}

/// What a world tells its stages to (`World::set_probe`).
pub type Probe = Box<dyn FnMut(Stage) + Send + Sync>;

/// The units of the gap mode's writing a unit probe is told of (`World::set_unit_probe`; the measurement of T1.26 of
/// this repository, the work of the shells beside a step: docs/mimari/yerinde-tasima.md "5.5"). The core reads no
/// clock: the probe's caller does. A unit lasts from its start to the next `Done`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitPart {
    /// The shell of the object starts to leave the mesh.
    Lift(u32),
    /// The shell of the object starts to be placed into the mesh, with its tries.
    Place(u32),
    /// The shell of the moved object starts to move in place (T1.27 of this repository; `World::set_in_place`).
    Move(u32),
    /// The unit ended.
    Done,
}

/// What a world tells the units of its gap mode's writing to (`World::set_unit_probe`).
pub type UnitProbe = Box<dyn FnMut(UnitPart) + Send + Sync>;

/// A rigid pose (docs/mimari/hareket.md "1. Hareket modeli"): the rotation of a quaternion about the object's rotation
/// centre, then a translation in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// (x, y, z, w); normalised when applied.
    pub q: [f64; 4],
    pub t: [f64; 3],
}

impl Pose {
    /// The rest pose: the object stands where its input put it.
    pub const REST: Pose = Pose { q: [0.0, 0.0, 0.0, 1.0], t: [0.0; 3] };

    /// Fails with `poz-gecersiz` for a non-finite component or a zero quaternion.
    pub fn check(&self) -> Result<(), MeshError> {
        if self.q.iter().chain(&self.t).any(|x| !x.is_finite()) {
            return Err(MeshError::new("poz-gecersiz", format!("{self:?} is not finite")));
        }
        if !(self.norm2() > 0.0 && self.norm2().is_finite()) {
            return Err(MeshError::new("poz-gecersiz", format!("the quaternion {:?} cannot be normalised", self.q)));
        }
        Ok(())
    }

    fn norm2(&self) -> f64 {
        let [x, y, z, w] = self.q;
        x * x + y * y + z * z + w * w
    }

    /// No rotation and no translation: q = (0, 0, 0, w) and t = 0. Such a pose leaves the rest positions as they are.
    pub fn is_identity(&self) -> bool {
        self.q[..3] == [0.0; 3] && self.t == [0.0; 3]
    }

    /// The rotation matrix of the normalised quaternion, built with multiplications and additions only (and one square
    /// root and division for the norm), so every IEEE platform gives the same bits.
    pub fn rotation(&self) -> [[f64; 3]; 3] {
        let n = self.norm2().sqrt();
        let [x, y, z, w] = self.q.map(|c| c / n);
        let (xx, yy, zz) = (x * x, y * y, z * z);
        let (xy, xz, yz) = (x * y, x * z, y * z);
        let (xw, yw, zw) = (x * w, y * w, z * w);
        [
            [1.0 - 2.0 * (yy + zz), 2.0 * (xy - zw), 2.0 * (xz + yw)],
            [2.0 * (xy + zw), 1.0 - 2.0 * (xx + zz), 2.0 * (yz - xw)],
            [2.0 * (xz - yw), 2.0 * (yz + xw), 1.0 - 2.0 * (xx + yy)],
        ]
    }

    /// Posed positions p = R(q)(p₀ − c) + (c + t), in this order; the rest positions themselves for an identity pose.
    pub fn apply(&self, positions: &[[f64; 3]], c: [f64; 3]) -> Vec<[f64; 3]> {
        if self.is_identity() {
            return positions.to_vec();
        }
        let r = self.rotation();
        let shift = [0, 1, 2].map(|k| c[k] + self.t[k]);
        positions
            .iter()
            .map(|p| {
                let d = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
                [0, 1, 2].map(|k| r[k][0] * d[0] + r[k][1] * d[1] + r[k][2] * d[2] + shift[k])
            })
            .collect()
    }
}

/// The rotation centre of an object: the centre of its rest positions' bounding box.
pub fn rotation_centre(positions: &[[f64; 3]]) -> [f64; 3] {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in positions {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    if positions.is_empty() {
        return [0.0; 3];
    }
    [0, 1, 2].map(|k| min[k] + (max[k] - min[k]) / 2.0)
}

/// The stable key of a mesh vertex across steps (docs/mimari/hareket.md "4. Kararlı köşe anahtarı"). Steiner points
/// have no key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum VertexKey {
    /// Cube corner 0-7.
    Corner(u32),
    /// An input vertex of an object: the object's id and the vertex's index in its input (glb) order.
    Input { object: u32, vertex: u32 },
    /// A scene point by its index in the scene's order.
    ScenePoint(u32),
}

impl VertexKey {
    /// The Wasm code (kind, a, b): 0 corner a, 1 input vertex b of object a, 2 scene point a.
    pub fn code(&self) -> (u32, u32, u32) {
        match *self {
            Self::Corner(k) => (0, k, 0),
            Self::Input { object, vertex } => (1, object, vertex),
            Self::ScenePoint(i) => (2, i, 0),
        }
    }

    pub fn from_code(kind: u32, a: u32, b: u32) -> Option<Self> {
        match kind {
            0 => Some(Self::Corner(a)),
            1 => Some(Self::Input { object: a, vertex: b }),
            2 => Some(Self::ScenePoint(a)),
            _ => None,
        }
    }
}

/// A vertex held across steps, as a tet mesh camera holds its eye (K23, docs/mimari/hareket.md "4."): by its key, or
/// for a vertex without one only as long as the objects' placement does not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldVertex {
    pub key: Option<VertexKey>,
    pub vertex: VertexId,
    generation: u32,
}

/// How the world carries out its steps (docs/mimari/yerel-guncelleme.md "8. Eşdeğerlik ve belirlenimcilik").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateMode {
    /// Every step rebuilds the mesh from the cube ("5. Baştan kurma").
    Rebuild = 0,
    /// A step takes the affected objects out and places them again (T5.3b); a failure stays in its sharing component
    /// (T6.4, docs/mimari/olcek.md "6.").
    Local = 1,
}

impl UpdateMode {
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Rebuild),
            1 => Some(Self::Local),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Rebuild => "rebuild",
            Self::Local => "local",
        }
    }
}

/// How a step was carried out: the path (docs/mimari/yerel-guncelleme.md "7. Geri alma ve hata basamakları").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StepMode {
    /// The mesh was rebuilt from the cube ("5. Baştan kurma").
    #[default]
    Rebuild,
    /// The affected objects were taken out and placed again, component by component (`ComponentReport`).
    Local,
}

impl StepMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rebuild => "rebuild",
            Self::Local => "local",
        }
    }
}

/// The rung a sharing component of a local change was placed by (docs/mimari/olcek.md "6."): the lowest it went down
/// to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rung {
    /// Its affected objects were placed among what the mesh held.
    #[default]
    Local,
    /// The objects around its affected ones left too (the sub-scene, K53), the free vertices of their region were
    /// taken out of the way, and all of them were placed in id order.
    Extended,
    /// The sub-scene was placed as at the rung above, and a placement of it that stalled within the grid's depth
    /// went on with Steiner points below the grid (the depth unbounded, K56).
    Deep,
    /// An object of it stays out of the mesh for this change; the rest was placed.
    Unmeshed,
}

impl Rung {
    pub fn name(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Extended => "extended",
            Self::Deep => "deep",
            Self::Unmeshed => "unmeshed",
        }
    }
}

/// How a sharing component of a local change was placed (docs/mimari/olcek.md "6."): the objects placed in the end
/// (its affected ones, or their sub-scene when it was extended; ascending), the rung, the error of its first failed attempt
/// and the objects that left the mesh, in the order they left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentReport {
    pub objects: Vec<u32>,
    pub rung: Rung,
    pub reason: Option<String>,
    pub left: Vec<u32>,
}

/// A placement that failed in a local change, kept when a test asked for it (`World::diagnose_next_step`; T6.16a,
/// docs/mimari/yerel-guncelleme.md "7."): the object, the rung whose placement it was (`Rung::Local` or
/// `Rung::Extended`), the refusal (the error, the stall of an `ek-nokta-butcesi`, and the mesh as the failure left
/// it), and the arrangement and the surfaces it was built from at that moment (an object out of the mesh has an empty
/// one). The measurement of B-5 reads it as it reads a refusal of the rebuild (`tests/common/stall.rs`).
#[derive(Clone, Debug)]
pub struct LocalRefusal {
    pub object: u32,
    pub rung: Rung,
    pub refusal: Refusal,
    pub arrangement: Arrangement,
    pub surfaces: Vec<Arc<Surface>>,
}

/// The path of a change in a word: "rebuild", or for a local one the lowest rung its components went down to
/// ("local", "extended", "deep", "unmeshed").
fn path_name(mode: StepMode, components: &[ComponentReport]) -> &'static str {
    match mode {
        StepMode::Rebuild => "rebuild",
        StepMode::Local => components.iter().map(|c| c.rung).max().unwrap_or_default().name(),
    }
}

/// What the local update of a step did to the mesh's vertices (docs/mimari/yerel-guncelleme.md "3.", "5.").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalReport {
    /// Vertices of the objects taken out that were removed: by the fill, by flips and the fill, by the cone
    /// (docs/mimari/ag-islemleri.md "Köşe silme").
    pub removed: [u32; 3],
    /// Vertices that stayed because an object that was not taken out holds them.
    pub kept: u32,
    /// Vertices the placements inserted (Steiner points among them; absorbed ones not).
    pub added: u32,
    /// Free vertices (scene points, residuals) that vertices of the placed objects became, those their segments were
    /// split at, and those F2 took as facet Steiner points.
    pub absorbed: u32,
    pub absorbed_on_segments: u32,
    pub absorbed_in_facets: u32,
    /// Free vertices taken out of the way of the placements (`recover::Lifter`; those of an extended component's
    /// region among them), and scene points without a vertex after the step (on a vertex or a constraint, as the
    /// rebuild skips them).
    pub lifted: u32,
    pub scene_absent: u32,
    /// Absent scene points the change tried again: those it may have freed (T6.8a).
    pub scene_tried: u32,
    /// Residuals: new in this step, removed by the cleanup at its end, and in the world's list after it (the residuals
    /// in the mesh; with more than N_KALINTI of them an upper bound: an entry that is no residual any more leaves the
    /// list when its turn comes, docs/mimari/yerel-guncelleme.md "5.").
    pub residuals: u32,
    pub cleaned: u32,
    pub residual_total: u32,
    /// Vertex records written again to name the points of this step's arrangement and their objects.
    pub records: u32,
    /// The sharing components the affected objects were placed in, each under its own mark of the journal
    /// (docs/mimari/olcek.md "6."; `StepReport::components` has their rungs).
    pub components: u32,
}

/// How two objects overlap (docs/mimari/ic-ice-gecme.md "7. Örtüşme olayları").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Relation {
    /// Their surfaces cross along intersection curves.
    Crossing,
    /// One holds the other inside, no curve between them.
    Containing,
}

impl Relation {
    pub fn name(self) -> &'static str {
        match self {
            Self::Crossing => "crossing",
            Self::Containing => "containing",
        }
    }
}

/// Two objects whose insides share a region: some tet's owner set holds both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Overlap {
    /// Ascending when crossing; the outer object first when containing.
    pub objects: [u32; 2],
    pub relation: Relation,
}

impl Overlap {
    /// The two objects ascending: the pair the events follow.
    pub fn pair(&self) -> [u32; 2] {
        let [a, b] = self.objects;
        [a.min(b), a.max(b)]
    }
}

/// Whether an overlap started or ended at a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OverlapChange {
    Started,
    Ended,
}

impl OverlapChange {
    pub fn name(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Ended => "ended",
        }
    }
}

/// An overlap event of a step: the pair began or ceased to overlap since the previous step (an ended overlap with the
/// relation it had). An overlap that begins and ends within one step writes none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OverlapEvent {
    pub change: OverlapChange,
    pub overlap: Overlap,
}

/// The events between the overlaps of two steps, by pair.
pub fn overlap_events(before: &[Overlap], after: &[Overlap]) -> Vec<OverlapEvent> {
    let pairs = |list: &[Overlap]| list.iter().map(|o| (o.pair(), *o)).collect::<BTreeMap<_, _>>();
    let (old, new) = (pairs(before), pairs(after));
    let mut events: Vec<OverlapEvent> = old.iter().filter(|(p, _)| !new.contains_key(*p)).map(|(_, &overlap)| OverlapEvent { change: OverlapChange::Ended, overlap }).collect();
    events.extend(new.iter().filter(|(p, _)| !old.contains_key(*p)).map(|(_, &overlap)| OverlapEvent { change: OverlapChange::Started, overlap }));
    events.sort_by_key(|e| (e.overlap.pair(), e.change));
    events
}

/// An object the mesh does not hold after a step (docs/mimari/kanitli-yerlestirme.md "9. Tam adım"): it could not be
/// prepared at its pose, or the step could not be placed with it. The mesh has no vertex, mark or owner of it; its
/// overlaps and contacts are not reported; an eye at one of its vertices does not resolve (`kose-yok`). The error
/// starts with the rule, the object's name and the step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unmeshed {
    pub object: u32,
    pub error: MeshError,
}

/// The report of the last step (docs/mimari/hareket.md "9. Wasm", `world_text` kind 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepReport {
    /// The number of the step: the new step count if it was applied, the attempted one if it was rejected.
    pub step: u32,
    /// The path the step took (for a rejected step, the one it tried last).
    pub mode: StepMode,
    /// What the local update did, when it carried out the step.
    pub local: Option<LocalReport>,
    /// The sharing components a local step placed, by their smallest object, each with the rung it went down to (none
    /// for a rebuild and for a rejected step).
    pub components: Vec<ComponentReport>,
    /// The objects the step gave a pose, ascending.
    pub moved: Vec<u32>,
    /// The objects placed again: every object in a rebuild, the affected ones in a local step
    /// (docs/mimari/yerel-guncelleme.md "2."); none for a rejected step.
    pub affected: Vec<u32>,
    /// The intersection grid's exponent k and the numbers of intersection points and curves after the step (as
    /// before it for a rejected step).
    pub k: u32,
    pub points: u32,
    pub curves: u32,
    /// The overlap events of the step (none for a rejected step). The overlaps and the contacts after it are the
    /// world's (`World::overlaps`, `World::contacts`): the report does not copy them (T6.3d4).
    pub events: Vec<OverlapEvent>,
    /// The objects out of the mesh after the step, ascending (as before it for a rejected step), and the object sets
    /// the step tried: one, and one more for each object it took out to place the rest (at most the objects + 1).
    pub unmeshed: Vec<Unmeshed>,
    pub attempts: u32,
    pub rejected: Option<MeshError>,
}

impl StepReport {
    /// The path in a word: "rebuild", or the lowest rung of a local step's components (`Rung::name`).
    pub fn path(&self) -> &'static str {
        path_name(self.mode, &self.components)
    }
}

/// What an object change is (`ChangeReport`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// Objects added (`add_object`, `add_objects`).
    Add,
    /// An object removed (`remove_object`).
    Remove,
}

impl ChangeKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Remove => "remove",
        }
    }
}

/// The report of the last object change (docs/mimari/olcek.md "4.", `world_text` kind 5): the objects added (their ids,
/// in order) or the one removed, the path as in a step (`StepReport`), the objects placed again and
/// what the local update did. A change that refuses every input writes none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeReport {
    pub kind: ChangeKind,
    pub objects: Vec<u32>,
    pub mode: StepMode,
    pub affected: Vec<u32>,
    pub local: Option<LocalReport>,
    /// The sharing components a local change placed, as in a step.
    pub components: Vec<ComponentReport>,
    /// The objects out of the mesh after the change, ascending: those out before, and for a removal the objects that
    /// could not be placed without the removed one.
    pub unmeshed: Vec<Unmeshed>,
    /// The attempts: one, and for a removal one more for each object it took out of the mesh.
    pub attempts: u32,
}

impl ChangeReport {
    /// The path in a word, as `StepReport::path`.
    pub fn path(&self) -> &'static str {
        path_name(self.mode, &self.components)
    }
}

/// The mesh with the scene points built on the base so far, and where each scene point went.
struct Filled {
    mesh: Mesh,
    inserter: Inserter,
    /// Scene points processed (inserted or skipped), in BRIO order.
    built: usize,
    /// The scene points processed that have no vertex now (skipped: on a vertex or on a constraint), by scene index,
    /// and the same points indexed by their positions: a local change tries again those it may have freed and asks
    /// the index for them (T6.3d3, T6.8a).
    absent: BTreeSet<u32>,
    absent_at: BoxIndex,
    /// Where the last local change removed residuals: the next one tries the absent points there.
    freed: Vec<Point>,
    /// The vertex of each scene point (by scene index) once inserted; None while not built or when skipped.
    scene_vertex: Vec<Option<VertexId>>,
    vertex_scene: BTreeMap<VertexId, u32>,
}

impl Filled {
    fn new(base: &Mesh, seed: u64, points: usize) -> Self {
        Self::on(base.clone(), seed, points)
    }

    /// The mesh `base` itself, no scene point processed yet: without a copy (T6.6b).
    fn on(base: Mesh, seed: u64, points: usize) -> Self {
        Self {
            mesh: base,
            inserter: Inserter::new(seed),
            built: 0,
            absent: BTreeSet::new(),
            absent_at: BoxIndex::new(),
            freed: Vec::new(),
            scene_vertex: vec![None; points],
            vertex_scene: BTreeMap::new(),
        }
    }

    /// Scene point i at p has no vertex (`absent`), or has one again.
    fn set_absent(&mut self, i: u32, p: &Point, absent: bool) {
        if absent {
            if self.absent.insert(i) {
                self.absent_at.set(i, Aabb { lo: *p, hi: *p });
            }
        } else if self.absent.remove(&i) {
            self.absent_at.remove(i);
        }
    }

    /// Takes a local step's changes of the scene points' vertices: the ones taken out lose theirs, the ones put back
    /// (or still absent) get theirs.
    fn apply(&mut self, scene: &[Point], changes: &[(u32, Option<VertexId>)]) {
        for &(i, _) in changes {
            if let Some(v) = self.scene_vertex[i as usize].take() {
                self.vertex_scene.remove(&v);
            }
        }
        for &(i, v) in changes {
            if let Some(v) = v {
                self.scene_vertex[i as usize] = Some(v);
                self.vertex_scene.insert(v, i);
            }
            self.set_absent(i, &scene[i as usize], v.is_none());
        }
    }

    /// Processes scene points in `order` until `target` have been. A point on a vertex or on a constraint of an object
    /// is skipped. The same sequence of insertions gives the same mesh, so a rebuild to N equals stepping forward to N.
    /// On another error the mesh stays as built so far.
    fn advance(&mut self, scene: &[Point], order: &[u32], target: usize) -> Result<(), MeshError> {
        while self.built < target {
            let i = order[self.built];
            match self.inserter.insert_point(&mut self.mesh, scene[i as usize], None, 0, -1, -1) {
                Ok((v, _)) => {
                    self.scene_vertex[i as usize] = Some(v);
                    self.vertex_scene.insert(v, i);
                }
                Err(e) if e.rule == "ayni-konum" || e.rule == "kisit-ustu" => self.set_absent(i, &scene[i as usize], true),
                Err(e) => return Err(MeshError::new(e.rule, format!("scene point {i}: {}", e.message))),
            }
            self.built += 1;
        }
        Ok(())
    }
}

/// The objects, their poses and the mesh that represents them (docs/mimari/hareket.md "5. Dünya katmanı").
pub struct World {
    seed: u64,
    /// Accepted object inputs at rest, their rotation centres and poses. A removed object keeps its id and name; its
    /// geometry, preparation and placement are empty (`removed`).
    objects: Vec<ObjectInput>,
    removed: Vec<bool>,
    centres: Vec<[f64; 3]>,
    poses: Vec<Pose>,
    /// The mapping of all rest positions (K14); None without objects.
    map: Option<SceneMap>,
    /// Each object prepared at rest, prepared at its pose (`prepare_posed`) with the origin of each of its triangles,
    /// the intersections of the posed surfaces with each object's representation, and the placement of these.
    rest: Vec<Prepared>,
    prepared: Vec<Prepared>,
    origins: Vec<Vec<Origin>>,
    /// The objects whose preparation at their pose is rejected: they are out of the mesh (T6.3d3). A step reads
    /// these and the objects it is given, not every object.
    rejected: BTreeSet<u32>,
    /// The box of each prepared surface (T6.3b, docs/mimari/olcek.md "5."), by object: a change sets only the boxes of
    /// the objects it prepares anew, and takes them back if it fails.
    boxes: BoxIndex,
    /// The arrangement and its sharing components (T6.3c2, docs/mimari/olcek.md "5."): a change intersects again only
    /// the components it changes.
    arrangement: Arrangement,
    components: Components,
    placements: Vec<Placement>,
    overlaps: OverlapSet,
    /// The objects out of the mesh, ascending; and the overlaps last observed of the pairs with one of them, which
    /// the events of the step that brings the pair back are measured against.
    unmeshed: Vec<Unmeshed>,
    carried: Vec<Overlap>,
    /// The cube with the objects placed in order, kept beside the mesh only for building the scene points step by
    /// step (docs/mimari/bellek.md "1."; T6.6b). None after a local step and after a rebuild of a world without scene
    /// points: it is placed again when the scene points are given or built anew (`ensure_base`).
    base: Option<Mesh>,
    generation: u32,
    /// Scene points in scene order and their insertion (BRIO) order.
    scene: Vec<Point>,
    order: Vec<u32>,
    filled: Filled,
    steps: u32,
    report: Option<StepReport>,
    mode: UpdateMode,
    /// The residual vertices in the mesh, those to be tried next first (docs/mimari/yerel-guncelleme.md "5."): a local
    /// change tries the first N_KALINTI again and puts those it cannot remove at the end (T6.4c).
    residuals: VecDeque<VertexId>,
    /// A test's forced failure of the next step or object change.
    forced: Forced,
    /// The failed placements of the last local change that was asked to keep them (`diagnose_next_step`).
    refusals: Vec<LocalRefusal>,
    /// How a local change picks the absent scene points it tries again (`set_absent_retry`).
    absent_retry: AbsentRetry,
    /// Whether a placement that stalls within the grid's depth goes on below it (`set_deep_rung`).
    deep_rung: bool,
    /// The rebuilds so far: every placement of all the objects on the cube, failed attempts included.
    rebuilds: u64,
    /// The local changes' patches of a sharing component so far (`patches`).
    patches: u64,
    /// The report of the last object change.
    change: Option<ChangeReport>,
    /// The gap mode (`set_gap`; docs/mimari/yarik.md "14."): off in a new world.
    gap: gap::Gap,
    /// What the stages of the changes are told to (`set_probe`): none in a new world.
    probe: Option<Probe>,
    /// What the units of the gap mode's writing are told to (`set_unit_probe`): none in a new world.
    unit_probe: Option<UnitProbe>,
    /// Who builds the shells of the changes (`set_shell_work`; T1.17 of this repository): none in a new world, which
    /// builds them on its calling thread.
    shell_work: Option<Arc<dyn ShellWork>>,
    /// How the units of the gap mode's batches run (`set_unit_path`; T1.22 of this repository).
    unit_path: gap::UnitPath,
    /// The work areas of the layers the units run on (`mesh::Layer`).
    layer_space: LayerSpace,
    /// Who runs the units on layers (`set_write_work`; T1.22c of this repository): none in a new world.
    write_work: Option<Arc<dyn WriteWork>>,
    /// What the units committed so far in a batch wrote (T1.22c).
    written: gap::Written,
    /// The units run on layers and run again (`write_counts`).
    write_counts: WriteCounts,
}

impl World {
    /// A world holding the cube's initial mesh (K10).
    pub fn new(seed: u64) -> Self {
        let base = Mesh::new_cube(seed);
        let filled = Filled::new(&base, seed, 0);
        Self {
            seed,
            objects: Vec::new(),
            removed: Vec::new(),
            centres: Vec::new(),
            poses: Vec::new(),
            map: None,
            rest: Vec::new(),
            prepared: Vec::new(),
            origins: Vec::new(),
            rejected: BTreeSet::new(),
            boxes: BoxIndex::new(),
            arrangement: no_arrangement(),
            components: Components::default(),
            placements: Vec::new(),
            overlaps: OverlapSet::default(),
            unmeshed: Vec::new(),
            carried: Vec::new(),
            base: Some(base),
            generation: 0,
            scene: Vec::new(),
            order: Vec::new(),
            filled,
            steps: 0,
            report: None,
            mode: UpdateMode::Local,
            residuals: VecDeque::new(),
            forced: Forced::default(),
            refusals: Vec::new(),
            absent_retry: AbsentRetry::default(),
            deep_rung: true,
            rebuilds: 0,
            patches: 0,
            change: None,
            gap: gap::Gap::default(),
            probe: None,
            unit_probe: None,
            shell_work: None,
            unit_path: gap::UnitPath::Direct,
            layer_space: LayerSpace::default(),
            write_work: None,
            written: gap::Written::default(),
            write_counts: WriteCounts::default(),
        }
    }

    /// Tells the stages of the next changes to `probe`, or to none (T1.13 of this repository): a measurement's hook.
    /// The probe is called at the start of each stage (`Stage`) and changes nothing of the world.
    pub fn set_probe(&mut self, probe: Option<Probe>) {
        self.probe = probe;
    }

    /// Tells a stage to the probe, if there is one.
    fn tell(&mut self, stage: Stage) {
        if let Some(probe) = &mut self.probe {
            probe(stage);
        }
    }

    /// Tells the units of the gap mode's writing to `probe` from now on, or to none (T1.26 of this repository): a
    /// measurement's hook. The probe is called at the start of each shell's removal and placement and at its end
    /// (`UnitPart`), on the thread that writes the mesh, and changes nothing of the world.
    pub fn set_unit_probe(&mut self, probe: Option<UnitProbe>) {
        self.unit_probe = probe;
    }

    /// The way the next steps are carried out (`world_set_mode`).
    pub fn set_mode(&mut self, mode: UpdateMode) {
        self.mode = mode;
    }

    pub fn mode(&self) -> UpdateMode {
        self.mode
    }

    /// The residual vertices in the mesh, those to be tried next first (docs/mimari/yerel-guncelleme.md "5.").
    pub fn residuals(&self) -> &VecDeque<VertexId> {
        &self.residuals
    }

    /// How a local change picks the absent scene points it tries again (T6.8a): those it may have freed, or every
    /// one (the scan, for a test's oracle).
    pub fn set_absent_retry(&mut self, retry: AbsentRetry) {
        self.absent_retry = retry;
    }

    /// Takes the deep rung away from the changes from now on, or gives it back (a new world has it; T6.16c,
    /// docs/mimari/yerel-guncelleme.md "7."): a placement of a component's sub-scene that stalls within the grid's
    /// depth goes on with the depth unbounded (K56), and so does a placement of a rebuild, before an object is left
    /// out of the mesh. Off, a change is as before the rung: for the tests of the rung below it and the measurements.
    pub fn set_deep_rung(&mut self, on: bool) {
        self.deep_rung = on;
    }

    /// Forces the failure of the next step or object change for a test (arsiv/gorevler/T5.3.md, T5.3b2; T6.4): the
    /// placements of its first attempt (`first`: a local world's first rung) and of its second resort (`second`: the
    /// extended component of a local world, the rebuild of a world in the rebuild mode) get a zero Steiner budget. One
    /// whose placements need no Steiner point is not affected.
    pub fn starve_next_step(&mut self, first: bool, second: bool) {
        self.forced = Forced { starve: [first, second], ..Forced::default() };
    }

    /// As `starve_next_step` for the sharing component of `object` alone (a local world).
    pub fn starve_component_next_step(&mut self, object: u32, first: bool, second: bool) {
        self.forced = Forced { starve: [first, second], only: Some(object), ..Forced::default() };
    }

    /// Forces the placement of `object` to fail once it is made (with `ek-nokta-butcesi`) at the next step or object
    /// change of a local world: at its component's first rung and at the second. The failure costs the whole placement
    /// and its way back (the measurement of docs/mimari/olcek.md "6.").
    pub fn fail_next_step(&mut self, object: u32, first: bool, second: bool) {
        self.forced = Forced { fail: Some((object, [first, second])), ..Forced::default() };
    }

    /// Asks the next step or object change of a local world to keep every placement that fails in it (`refusals`): a
    /// test's call (T6.16a). Each one copies the mesh and the arrangement, so it costs the scene; the change itself is
    /// as without it.
    pub fn diagnose_next_step(&mut self) {
        self.forced.diagnose = true;
    }

    /// The placements that failed in the last local change asked to keep them (`diagnose_next_step`), in order: for
    /// a component that left the first rung, its first rung's and then those of the rungs below. Empty otherwise.
    pub fn refusals(&self) -> &[LocalRefusal] {
        &self.refusals
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// The rebuilds so far (docs/mimari/olcek.md "2."): every placement of all the objects on the cube, failed
    /// attempts included. A step or an object change rebuilds once in the rebuild mode (once more for each object it
    /// then takes out, or for each input an addition refuses) and never in the local mode (T6.4); remapping rebuilds,
    /// and so does giving a scene or building it when the world keeps no base (after local work, or after a rebuild
    /// without scene points: the base is placed again). Clearing the objects places none.
    pub fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// How often a local step or object change intersected only a part of a sharing component again, the rest of the
    /// component keeping its records (T6.5b, docs/mimari/parca-guncelleme.md "6.2"); a change that intersects its
    /// components whole counts none.
    pub fn patches(&self) -> u64 {
        self.patches
    }

    pub fn mesh(&self) -> &Mesh {
        &self.filled.mesh
    }

    /// The mesh for operations that keep the world's objects (random flips); the next rebuild drops their effect.
    /// Vertex removals and insertions here are not tracked by the world.
    pub fn mesh_mut(&mut self) -> &mut Mesh {
        &mut self.filled.mesh
    }

    /// The objects by id; a removed one keeps its name and has no geometry (`is_removed`).
    pub fn objects(&self) -> &[ObjectInput] {
        &self.objects
    }

    /// Whether object o was removed (`remove_object`): its id stays, it holds nothing.
    pub fn is_removed(&self, o: u32) -> bool {
        self.removed.get(o as usize).copied().unwrap_or(false)
    }

    /// The report of the last object change, if any.
    pub fn change(&self) -> Option<&ChangeReport> {
        self.change.as_ref()
    }

    pub fn poses(&self) -> &[Pose] {
        &self.poses
    }

    pub fn centre(&self, object: u32) -> [f64; 3] {
        self.centres[object as usize]
    }

    pub fn map(&self) -> Option<&SceneMap> {
        self.map.as_ref()
    }

    pub fn prepared(&self) -> &[Prepared] {
        &self.prepared
    }

    /// Each object prepared at rest, by id (the measurement of memory weighs it, docs/mimari/bellek.md "2.").
    pub fn rest(&self) -> &[Prepared] {
        &self.rest
    }

    /// The base mesh if the world keeps one: the cube with the objects placed, before the scene points. None after
    /// local work (docs/mimari/yerel-guncelleme.md "8.").
    pub fn base(&self) -> Option<&Mesh> {
        self.base.as_ref()
    }

    pub fn placements(&self) -> &[Placement] {
        &self.placements
    }

    /// The intersections of the posed surfaces: the grid, the points, the curves and each object's representation,
    /// the surface the mesh holds (docs/mimari/ic-ice-gecme.md "3.", "4.").
    pub fn arrangement(&self) -> &Arrangement {
        &self.arrangement
    }

    /// The sharing components of the arrangement (T6.3c2).
    pub fn components(&self) -> &Components {
        &self.components
    }

    /// The surface of object o in the mesh: its representation, or in the gap mode the shell of an object placed
    /// with a gap (`gapped`).
    pub fn representation(&self, o: u32) -> &Surface {
        match self.gap.shells.get(&o) {
            Some(shell) => shell,
            None => &self.arrangement.representations[o as usize].surface,
        }
    }

    /// The overlapping pairs now, by pair (docs/mimari/ic-ice-gecme.md "7."): a list made for the caller, as long as
    /// the overlaps of the scene.
    pub fn overlaps(&self) -> Vec<Overlap> {
        self.overlaps.list()
    }

    /// The objects out of the mesh now, ascending, each with the error that kept it out ("9. Tam adım"). An object
    /// placed with a gap is in the mesh (`gapped`).
    pub fn unmeshed(&self) -> &[Unmeshed] {
        if self.gap.held.is_empty() { &self.unmeshed } else { &self.gap.shown }
    }

    /// The pairs in exact contact now, by pair (docs/mimari/kesin-temas.md "7.").
    pub fn contacts(&self) -> Vec<Contact> {
        self.components.contacts()
    }

    /// The origin of each triangle of each object's representation (its input triangle in the representation's
    /// order): the glb triangle and the rest facet. The viewer colours a triangle by its rest facet
    /// (docs/mimari/hareket.md "1.", docs/mimari/kirik-parcalar.md "5.").
    pub fn origins(&self) -> &[Vec<Origin>] {
        &self.origins
    }

    /// Applied steps so far.
    pub fn steps(&self) -> u32 {
        self.steps
    }

    pub fn report(&self) -> Option<&StepReport> {
        self.report.as_ref()
    }

    pub fn scene_len(&self) -> usize {
        self.scene.len()
    }

    pub fn scene_point(&self, i: u32) -> Option<&Point> {
        self.scene.get(i as usize)
    }

    /// Scene points processed and, of them, skipped (on a vertex or a constraint).
    pub fn built(&self) -> usize {
        self.filled.built
    }

    pub fn skipped(&self) -> usize {
        self.filled.absent.len()
    }

    /// The scene points processed that have no vertex (on a vertex or on a constraint), ascending by scene index.
    pub fn absent_points(&self) -> impl Iterator<Item = u32> + '_ {
        debug_assert_eq!(self.filled.absent.len(), self.filled.absent_at.len());
        self.filled.absent.iter().copied()
    }

    /// The tet where the walks of object o's next local placement would start (`local::near_tet`, T6.8b): a
    /// measurement's handle. None for an object without a box, and when no other object is in the mesh.
    pub fn near_tet(&self, o: u32) -> Option<TetId> {
        let vertex_of = |x: u32| self.placements.get(x as usize).filter(|p| !p.facets.is_empty())?.vertices.first().copied();
        local::near_tet(&self.filled.mesh, &self.boxes, o, &vertex_of)
    }

    /// Takes the points of a point scene (in scene order) and resets the mesh to the base. Returns their number. Fails
    /// only when the base, stale after local steps, cannot be placed again (then nothing changes).
    pub fn set_scene(&mut self, points: Vec<Point>) -> Result<usize, MeshError> {
        self.ensure_base()?;
        let filled = Filled::new(self.base.as_ref().expect("ensured"), self.seed, points.len());
        self.order = brio_permutation(&points, self.seed).into_iter().map(|i| i as u32).collect();
        self.scene = points;
        self.filled = filled;
        self.gap.stale = true;
        self.gap_after(gap::Reported::Neither);
        Ok(self.scene.len())
    }

    /// Rebuilds the mesh from the base with the first `limit` scene points in BRIO order (all if None). Returns the
    /// number processed; on an error the mesh stays as built so far.
    pub fn build(&mut self, limit: Option<usize>) -> Result<usize, MeshError> {
        let target = limit.unwrap_or(self.scene.len()).min(self.scene.len());
        self.ensure_base()?;
        self.filled = Filled::new(self.base.as_ref().expect("ensured"), self.seed, self.scene.len());
        // The shells of the gap mode go in before the scene points, as the objects do (K11).
        self.gap.stale = true;
        self.gap_after(gap::Reported::Neither);
        self.filled.advance(&self.scene, &self.order, target)?;
        Ok(self.filled.built)
    }

    /// The base, placed again from the arrangement if the world keeps none (local steps made it stale, or the last
    /// rebuild had no scene points and its mesh was the base); the placements are then the new base's and the
    /// residuals gone with the old mesh. An object the rebuild cannot place (one only the local update
    /// placed) leaves the mesh as in a step ("9. Tam adım") and the others are intersected and placed again.
    fn ensure_base(&mut self) -> Result<(), MeshError> {
        if self.base.is_some() {
            return Ok(());
        }
        let empty = Arc::new(Surface::empty());
        let mut out = self.unmeshed.clone();
        // The arrangement is changed in place for each object taken out; all of it is taken back on a failure.
        let mut undos: Vec<Undo> = Vec::new();
        let mut next: Result<(), MeshError> = Ok(());
        loop {
            if next.is_ok() {
                self.rebuilds += 1;
            }
            let (named, e) = match next {
                Ok(()) => match place_all_budget(self.seed, &self.arrangement, None, false, self.deep_rung).map_err(|(k, r)| (k, r.error)) {
                    Ok((base, placements)) => {
                        let overlaps = find_overlaps(&self.arrangement, &placements);
                        let (_, carried) = observed_events(&self.overlaps.list(), &self.carried, &overlaps, &out);
                        (self.placements, self.overlaps, self.carried) = (placements, OverlapSet::of(overlaps), carried);
                        self.unmeshed = out;
                        self.residuals.clear();
                        self.generation += 1;
                        self.base = Some(base);
                        return Ok(());
                    }
                    Err((k, e)) => (Some(k), e),
                },
                Err(e) => (named_in(&e), e),
            };
            let Some(k) = object_to_leave(&self.prepared, &out, named) else {
                for undo in undos.into_iter().rev() {
                    undo.revert(&mut self.arrangement, &mut self.components);
                }
                return Err(e);
            };
            out.push(Unmeshed { object: k as u32, error: object_error(&self.objects, k, &format!("step {}", self.steps), &e) });
            out.sort_by_key(|u| u.object);
            let surface_of = |o: u32| meshed_surface(&self.prepared, &out, &empty, o);
            next = rearrange(&mut self.arrangement, &mut self.components, &self.boxes, self.prepared.len(), &surface_of, &[k as u32], None).map(|applied| undos.push(applied.undo));
        }
    }

    /// Processes the next `count` scene points without rebuilding. Returns the number processed in all.
    pub fn advance(&mut self, count: usize) -> Result<usize, MeshError> {
        let target = (self.filled.built + count).min(self.scene.len());
        self.filled.advance(&self.scene, &self.order, target)?;
        Ok(self.filled.built)
    }

    /// Adds an object at rest (`add_objects` with one input): into a world with a mapping (docs/mimari/olcek.md "4.
    /// Sabit eşleme") the object alone is prepared with it and the others keep their preparation; into a world without
    /// one its own geometry fixes the mapping (K14). Returns the object's id. The error starts with the rule and the
    /// object's name: the object is rejected in preparation (`cerceve-disi` when it does not map strictly inside the
    /// cube) or placement, or adding it would reject an object added before; then nothing changes.
    pub fn add_object(&mut self, input: ObjectInput) -> Result<u32, MeshError> {
        self.add_objects(vec![input]).pop().expect("one result for one input")
    }

    /// Loads objects in one call (docs/mimari/olcek.md "4.", T6.2c, T6.2d): the result of each input in order, its id
    /// or the error that refused it (the message starts with the rule and the object's name). The mapping is the
    /// world's (T6.2b: fixed by the first load or by `set_frame`); a world without one takes it from every object
    /// loaded (K14). The new objects are prepared with it (the others keep their preparation) and the objects are
    /// intersected once. In the local mode the new objects and the neighbours whose representations they change are
    /// placed in the mesh as it is, component by component and by the rungs (`local_change`), the scene points
    /// staying; in the rebuild mode every object is placed in order on the cube and the scene points follow
    /// (`attempt`). An object that preparation rejects is refused and the rest loaded; one whose placement or
    /// intersections fail (locally: at its component's last rung) is refused and the rest placed again. In the rebuild
    /// mode the mesh of a load without refusals is the one adding the objects one by one gives. The objects out of the
    /// mesh stay out.
    pub fn add_objects(&mut self, inputs: Vec<ObjectInput>) -> Vec<Result<u32, MeshError>> {
        self.add_into(inputs, None)
    }

    /// Adds objects into the ids given (T1.21 of this repository, K38: a cell's world numbers its objects by their
    /// global ids): each id is past the last object, the ids between staying empty, or that of a removed object (an
    /// empty slot, `is_removed`). The order of the objects is that of their ids, as if the world had added the absent
    /// ones and removed them. Otherwise as `add_objects`; the world needs its mapping (`set_frame`). An id that holds an
    /// object, repeats, or does not ascend is refused with `nesne-yuvasi`, and every input of a world without a
    /// mapping with `sahne-olcegi`.
    pub fn add_objects_at(&mut self, objects: Vec<(u32, ObjectInput)>) -> Vec<Result<u32, MeshError>> {
        let (ids, inputs): (Vec<u32>, Vec<ObjectInput>) = objects.into_iter().unzip();
        self.add_into(inputs, Some(ids))
    }

    /// An empty slot: the tables of a removed object (`remove_object`) under the name `name`.
    fn empty_slot(name: &str) -> (ObjectInput, Prepared) {
        let input = ObjectInput { name: name.to_string(), positions: Vec::new(), triangles: Vec::new() };
        let report = crate::surface::Report {
            name: name.to_string(),
            input_vertices: 0,
            input_triangles: 0,
            welded_vertices: 0,
            dropped_repeated: 0,
            dropped_collinear: 0,
            facets: 0,
            segments: 0,
            flipped: false,
            open: 0,
            rejected: None,
        };
        (input, Prepared { report, surface: None })
    }

    /// `add_objects`, or `add_objects_at` with the ids `slots` (one for each input).
    fn add_into(&mut self, inputs: Vec<ObjectInput>, slots: Option<Vec<u32>>) -> Vec<Result<u32, MeshError>> {
        let n0 = self.objects.len();
        let forced = std::mem::take(&mut self.forced);
        let mut added = false;
        let mut results: Vec<Option<Result<u32, MeshError>>> = vec![None; inputs.len()];
        let refused = |i: usize, e: &MeshError| {
            let name = &inputs[i].name;
            Some(Err(MeshError::new(e.rule, format!("{name}: {}", strip_name(&e.message, name)))))
        };
        // Malformed inputs are refused alone: the whole scene's preparation would fail on them.
        for (i, o) in inputs.iter().enumerate() {
            if let Err(e) = o.validate() {
                results[i] = refused(i, &e);
            }
        }
        // The slots: past the last object or empty, ascending; in a world with its mapping.
        if let Some(slots) = &slots {
            let mut last: Option<u32> = None;
            for (i, &id) in slots.iter().enumerate() {
                let why = if self.map.is_none() {
                    Some(MeshError::new("sahne-olcegi", "objects go into ids only in a world with its mapping".to_string()))
                } else if last.is_some_and(|l| id <= l) {
                    Some(MeshError::new("nesne-yuvasi", format!("the id {id} does not ascend")))
                } else if (id as usize) < n0 && !self.removed[id as usize] {
                    Some(MeshError::new("nesne-yuvasi", format!("the id {id} holds an object")))
                } else {
                    None
                };
                last = Some(id);
                if let Some(e) = why
                    && results[i].is_none()
                {
                    results[i] = refused(i, &e);
                }
            }
        }
        // The id of each input, and the length of the tables once they hold every input.
        let id_of = |i: usize, kept: &[usize]| -> u32 {
            match &slots {
                Some(slots) => slots[i],
                None => (n0 + kept.iter().position(|&k| k == i).expect("a kept input")) as u32,
            }
        };
        loop {
            // The inputs still in: each refusal takes one out, so the loop ends.
            let kept: Vec<usize> = (0..inputs.len()).filter(|&i| results[i].is_none()).collect();
            let Some(&last) = kept.last() else { break };
            let objects: Vec<ObjectInput> = kept.iter().map(|&i| inputs[i].clone()).collect();
            let (map, rest) = match self.map {
                Some(map) => (map, objects.iter().map(|o| prepare(&map, o)).collect::<Vec<_>>()),
                None => match prepare_scene(&objects) {
                    Ok(prepared) => prepared,
                    Err(e) => {
                        // Only a scene without extent fails as a whole (`sahne-olcegi`): the last object goes.
                        results[last] = refused(last, &e);
                        continue;
                    }
                },
            };
            let rejected: Vec<usize> = (0..kept.len()).filter(|&k| rest[k].report.rejected.is_some()).collect();
            if !rejected.is_empty() {
                // Without a fixed mapping it is that of the objects loaded: it is built again without these.
                for k in rejected {
                    results[kept[k]] = refused(kept[k], rest[k].report.rejected.as_ref().expect("rejected"));
                }
                continue;
            }
            let centres: Vec<[f64; 3]> = objects.iter().map(|o| rotation_centre(&o.positions)).collect();
            let (posed, origins): (Vec<Prepared>, Vec<Vec<Origin>>) =
                (0..objects.len()).map(|k| prepare_posed(&map, &objects[k], &rest[k], &Pose::REST, centres[k])).unzip();
            let new: Vec<u32> = kept.iter().map(|&i| id_of(i, &kept)).collect();
            let n = n0.max(new.iter().map(|&id| id as usize + 1).max().unwrap_or(0));
            // The objects already in the world keep their preparation; the list is taken out for the attempt, not copied.
            // The slots between stay empty.
            let mut prepared = std::mem::take(&mut self.prepared);
            for k in n0..n {
                prepared.push(Self::empty_slot(&format!("slot {k}")).1);
            }
            // A removed object's slot keeps its tables until the new object is in.
            let mut saved: Vec<(usize, Prepared)> = Vec::new();
            for (&id, p) in new.iter().zip(posed) {
                let old = std::mem::replace(&mut prepared[id as usize], p);
                if (id as usize) < n0 {
                    saved.push((id as usize, old));
                }
            }
            set_boxes(&mut self.boxes, &prepared, new.iter().map(|&id| id as usize));
            let mut path = self.path();
            // The gap mode holds the objects it gives a gap out of the arrangement (none while it is off).
            let mut out = self.unmeshed.clone();
            let freed = self.gap_before(&prepared, &new, &[], &mut out, "adding");
            let attempt = if self.mode == UpdateMode::Local {
                self.local_change(&prepared, &new, &freed, out, true, forced, "adding", &mut path)
            } else {
                let empty = Arc::new(Surface::empty());
                let surface_of = |o: u32| meshed_surface(&prepared, &out, &empty, o);
                let mut changed = changed_out(&self.unmeshed, &out);
                changed.extend(&new);
                match rearrange(&mut self.arrangement, &mut self.components, &self.boxes, prepared.len(), &surface_of, &changed, None) {
                    Ok(applied) => {
                        let unmeshed = out.clone();
                        let rebuilt = self.attempt(forced.starve[1], &mut path).map(|arranged| arranged.with(unmeshed));
                        rebuilt.inspect_err(|_| applied.undo.revert(&mut self.arrangement, &mut self.components))
                    }
                    Err(e) => Err((None, e)),
                }
            };
            match attempt {
                Ok(built) => {
                    let ids = new.clone();
                    for (&i, &id) in kept.iter().zip(&ids) {
                        results[i] = Some(Ok(id));
                    }
                    self.prepared = prepared;
                    // The tables grow to the new length with empty slots, then take the new objects in their ids.
                    for k in n0..n {
                        let (input, empty) = Self::empty_slot(&format!("slot {k}"));
                        self.objects.push(input);
                        self.rest.push(empty);
                        self.origins.push(Vec::new());
                        self.poses.push(Pose::REST);
                        self.removed.push(true);
                        self.centres.push([0.0; 3]);
                    }
                    for ((((&id, o), r), g), c) in ids.iter().zip(objects).zip(rest).zip(origins).zip(centres) {
                        let k = id as usize;
                        (self.objects[k], self.rest[k], self.origins[k], self.centres[k]) = (o, r, g, c);
                        (self.poses[k], self.removed[k]) = (Pose::REST, false);
                    }
                    self.map = Some(map);
                    self.commit(built);
                    self.change = Some(path.report(ChangeKind::Add, ids, &self.unmeshed));
                    added = true;
                    break;
                }
                Err((k, e)) => {
                    self.gap_abort();
                    for &id in &new {
                        self.boxes.remove(id);
                    }
                    for (k, old) in saved {
                        prepared[k] = old;
                    }
                    prepared.truncate(n0);
                    self.prepared = prepared;
                    // The object the error names; an earlier object that the new ones would reject, or a rounding of
                    // the intersections that names none, is the last new object's (as when it was added last).
                    match k.or_else(|| named_in(&e)).filter(|&k| k < n) {
                        Some(k) if new.contains(&(k as u32)) => {
                            let i = kept[new.iter().position(|&id| id == k as u32).expect("a new id")];
                            results[i] = refused(i, &e);
                        }
                        Some(k) => {
                            let other = &self.objects[k].name;
                            let why = MeshError::new(e.rule, format!("adding it would reject {other}: {}", strip_name(&e.message, other)));
                            results[last] = refused(last, &why);
                        }
                        None => results[last] = refused(last, &e),
                    }
                }
            }
        }
        self.gap_after(if added { gap::Reported::Change } else { gap::Reported::Neither });
        results.into_iter().map(|r| r.expect("every input has a result")).collect()
    }

    /// Fixes the mapping by a world box (docs/mimari/olcek.md "4. Sabit eşleme"): the box's longest side maps to half
    /// the cube's edge and its centre to the cube's centre, as K14 maps the box of a scene. The objects in the world are
    /// prepared again with it and the mesh rebuilt (`remap_to`); in an empty world the mapping only is set. Fails with
    /// `sahne-olcegi` for a box without extent and with the error of an object the mapping would reject; then nothing
    /// changes.
    pub fn set_frame(&mut self, lo: [f64; 3], hi: [f64; 3]) -> Result<(), MeshError> {
        let map = SceneMap::from_points(&[lo, hi])?;
        self.remap_through(map)
    }

    /// `remap_to` in a world whose gap mode may be on: the mode is off while the objects are prepared again and comes
    /// back on the new mapping.
    fn remap_through(&mut self, map: SceneMap) -> Result<(), MeshError> {
        let level = self.gap.level;
        if level.is_some() {
            self.set_gap(None)?;
        }
        let done = self.remap_to(map);
        if level.is_some() {
            self.set_gap(level)?;
        }
        done
    }

    /// The explicit remapping (docs/mimari/olcek.md "4."): the mapping is built again from every object's rest
    /// geometry (K14), the objects are prepared again at their poses and the mesh rebuilt. A world without objects
    /// keeps no mapping. Proportional to the whole scene: it is a rebuild.
    pub fn remap(&mut self) -> Result<(), MeshError> {
        if self.removed.iter().all(|&r| r) {
            self.map = None;
            return Ok(());
        }
        // A removed object has no positions.
        let all: Vec<[f64; 3]> = self.objects.iter().flat_map(|o| o.positions.iter().copied()).collect();
        let map = SceneMap::from_points(&all)?;
        self.remap_through(map)
    }

    /// Prepares every object again with `map` at its pose and rebuilds; nothing changes when the mapping is the
    /// world's, or on an error: an object the new mapping rejects at rest or at its pose (one already out of the mesh
    /// may stay out), or the rebuild's placement.
    fn remap_to(&mut self, map: SceneMap) -> Result<(), MeshError> {
        if self.map == Some(map) {
            return Ok(());
        }
        if self.removed.iter().all(|&r| r) {
            self.map = Some(map);
            return Ok(());
        }
        let names: Vec<String> = self.objects.iter().map(|o| o.name.clone()).collect();
        let rejects = |k: usize, e: &MeshError| {
            let name = &names[k];
            MeshError::new(e.rule, format!("{name}: the mapping would reject it: {}", strip_name(&e.message, name)))
        };
        // A removed object stays empty.
        let n = self.objects.len();
        let rest: Vec<Prepared> = (0..n).map(|k| if self.removed[k] { self.rest[k].clone() } else { prepare(&map, &self.objects[k]) }).collect();
        if let Some(k) = rest.iter().position(|p| p.report.rejected.is_some()) {
            return Err(rejects(k, rest[k].report.rejected.as_ref().expect("rejected")));
        }
        let (prepared, origins): (Vec<Prepared>, Vec<Vec<Origin>>) = (0..n)
            .map(|k| {
                if self.removed[k] {
                    (rest[k].clone(), Vec::new())
                } else {
                    prepare_posed(&map, &self.objects[k], &rest[k], &self.poses[k], self.centres[k])
                }
            })
            .unzip();
        let is_out = |k: usize| self.unmeshed.iter().any(|u| u.object as usize == k);
        if let Some(k) = (0..n).find(|&k| prepared[k].report.rejected.is_some() && !is_out(k)) {
            return Err(rejects(k, prepared[k].report.rejected.as_ref().expect("rejected")));
        }
        let last = (0..n).rev().find(|&k| !self.removed[k]).expect("an object that is not removed");
        let empty = Arc::new(Surface::empty());
        // Every object is prepared anew: the boxes are indexed anew.
        let mut boxes = BoxIndex::new();
        set_boxes(&mut boxes, &prepared, 0..n);
        // The objects held out of the arrangement on the new preparation (open input and what it meets, K66; the gap
        // mode is off here, `remap_through`): `gap_after` places their shells in the new mesh.
        let mut held = BTreeSet::new();
        let mut unmeshed = self.unmeshed.clone();
        if !self.gap.held.is_empty() || (0..n as u32).any(|k| gap::is_open(&prepared, k)) {
            let mut found = Vec::new();
            held = (0..n as u32).filter(|&k| gap::holds(self.gap.level, &prepared, &boxes, k, &mut found)).collect();
            unmeshed.retain(|u| u.error.rule != gap::HELD && !held.contains(&u.object));
            for &x in &held {
                unmeshed.push(Unmeshed { object: x, error: MeshError::new(gap::HELD, format!("{}: remapping: held out of the arrangement, placed with a gap", names[x as usize])) });
            }
            unmeshed.sort_by_key(|u| u.object);
        }
        let (arrangement, components) = arrange(&meshed_surfaces(&prepared, &unmeshed, &empty), &boxes).map_err(|e| rejects(named_in(&e).unwrap_or(last), &e))?;
        let old = (std::mem::replace(&mut self.arrangement, arrangement), std::mem::replace(&mut self.components, components));
        let mut path = self.path();
        let arranged = match self.attempt(false, &mut path) {
            Ok(arranged) => arranged,
            Err((k, e)) => {
                (self.arrangement, self.components) = old;
                return Err(rejects(k.unwrap_or(last), &e));
            }
        };
        self.rejected = (0..n as u32).filter(|&k| prepared[k as usize].report.rejected.is_some()).collect();
        (self.rest, self.prepared, self.origins, self.boxes) = (rest, prepared, origins, boxes);
        self.map = Some(map);
        let placed_with_gaps = !held.is_empty() || !self.gap.held.is_empty();
        self.gap.held = held;
        self.commit(arranged.with(unmeshed));
        if placed_with_gaps {
            self.gap_after(gap::Reported::Neither);
        }
        Ok(())
    }

    /// Removes object o (docs/mimari/olcek.md "4. Çıkarma", T6.2d): its id stays, empty; the ids of the other objects
    /// and their vertices' stable keys do not change. The objects are intersected without it; in the local mode it and
    /// the neighbours whose representations it changes leave the mesh and those neighbours are placed again
    /// (`local_change`), in the rebuild mode every object is placed again on the cube. An object that cannot be placed
    /// without it goes out of the mesh, as in a step ("9. Tam adım"); the change report lists it.
    /// Fails with `nesne-yok` for an unknown or removed object; then nothing changes.
    pub fn remove_object(&mut self, o: u32) -> Result<(), MeshError> {
        let Some(object) = self.objects.get(o as usize) else {
            return Err(MeshError::new("nesne-yok", format!("-: object {o} is not in the world ({} objects)", self.objects.len())));
        };
        if self.removed[o as usize] {
            return Err(MeshError::new("nesne-yok", format!("{}: object {o} is removed already", object.name)));
        }
        let when = format!("removing {}", object.name);
        let forced = std::mem::take(&mut self.forced);
        // The list is taken out for the attempts, not copied; it gets the surface back if the removal fails.
        let mut prepared = std::mem::take(&mut self.prepared);
        let surface = prepared[o as usize].surface.take();
        let mut out: Vec<Unmeshed> = self.unmeshed.iter().filter(|u| u.object != o).cloned().collect();
        let old_box: Vec<(u32, Aabb)> = self.boxes.get(o).map(|b| (o, *b)).into_iter().collect();
        let freed = self.gap_before(&prepared, &[o], &old_box, &mut out, &when);
        let mut path = self.path();
        match self.full(&prepared, &[o], &freed, out, forced, &when, &mut path) {
            Ok(built) => {
                self.prepared = prepared;
                self.boxes.remove(o);
                let k = o as usize;
                self.removed[k] = true;
                // A removed object is not out of the mesh: what rejected its preparation goes with it.
                self.rejected.remove(&o);
                self.prepared[k].report.rejected = None;
                (self.objects[k].positions, self.objects[k].triangles) = (Vec::new(), Vec::new());
                self.rest[k].surface = None;
                self.origins[k] = Vec::new();
                self.poses[k] = Pose::REST;
                self.carried.retain(|x| !x.objects.contains(&o));
                self.gap_removed(o);
                self.commit(built);
                self.change = Some(path.report(ChangeKind::Remove, vec![o], &self.unmeshed));
                self.gap_after(gap::Reported::Change);
                Ok(())
            }
            Err(e) => {
                prepared[o as usize].surface = surface;
                self.prepared = prepared;
                self.gap_abort();
                self.gap_after(gap::Reported::Neither);
                Err(e)
            }
        }
    }

    /// Removes every object: the base is the cube again and the mesh is rebuilt on it with the scene points.
    pub fn clear_objects(&mut self) {
        let base = Mesh::new_cube(self.seed);
        let filled = self.fill(&base).expect("scene points fit the cube alone");
        self.objects.clear();
        self.removed.clear();
        self.centres.clear();
        self.poses.clear();
        self.rest.clear();
        self.prepared.clear();
        self.origins.clear();
        self.rejected.clear();
        self.boxes = BoxIndex::new();
        self.map = None;
        self.change = None;
        (self.arrangement, self.components) = (no_arrangement(), Components::default());
        let built = Built {
            placements: Placements::All(Vec::new()),
            overlaps: NewOverlaps::All(Vec::new()),
            base: Some(base),
            filled: Some(filled),
            residuals: Residuals::None,
            unmeshed: Vec::new(),
            parted_out: Vec::new(),
        };
        self.commit(built);
        self.carried.clear();
        self.gap.reset();
    }

    /// One step (docs/mimari/hareket.md "2. Adım"): new poses for one or more objects. In the local mode the affected
    /// objects are taken out and placed again, component by component (docs/mimari/yerel-guncelleme.md,
    /// docs/mimari/olcek.md "6."); in the rebuild mode the mesh is rebuilt ("5."). Returns the new step count.
    ///
    /// A step with valid poses is always applied (docs/mimari/kanitli-yerlestirme.md "9. Tam adım"). An object that a
    /// rule of preparation rejects at its pose is out of the mesh; when the intersections (`kesisim-yuvarlama`) or a
    /// placement (`kisit-cakismasi`, `ek-nokta-butcesi`) fail, the object the error names goes out and the rest is
    /// intersected and placed again, until that succeeds: in the local mode in the object's sharing component alone,
    /// after its extended attempt; in the rebuild mode by rebuilding every object (there, an error that names no
    /// object takes out the largest id in the mesh). The report lists the objects out of the mesh with their errors;
    /// every object is tried again at the next step.
    ///
    /// Only an invalid input rejects a step, which then leaves the poses, the mesh and the step count as they were;
    /// the error starts with the rule, the object's name and the step: `poz-gecersiz` (an unknown or repeated object, a
    /// non-finite pose, a zero quaternion, no pose) or `cerceve-disi` (a posed vertex is not strictly inside the cube).
    /// The report has the path; that of an applied step has the overlap events
    /// (docs/mimari/ic-ice-gecme.md "7.").
    pub fn set_poses(&mut self, poses: &[(u32, Pose)]) -> Result<u32, MeshError> {
        self.step(poses, &[])
    }

    /// As `set_poses`, with the objects of `out` out of the mesh from the start, each with the error given (one that
    /// preparation rejects keeps that error; an object without a surface is not listed). The oracle of a local world
    /// in the tests is the rebuild with the same objects out (docs/mimari/olcek.md "6.").
    pub fn set_poses_without(&mut self, poses: &[(u32, Pose)], out: &[Unmeshed]) -> Result<u32, MeshError> {
        self.step(poses, out)
    }

    fn step(&mut self, poses: &[(u32, Pose)], held: &[Unmeshed]) -> Result<u32, MeshError> {
        self.tell(Stage::Prepare);
        let step = self.steps + 1;
        let mut moved: Vec<u32> = poses.iter().map(|&(o, _)| o).collect();
        moved.sort_unstable();
        moved.dedup();
        let arrangement = &self.arrangement;
        let mut report = StepReport {
            step,
            mode: StepMode::Rebuild,
            local: None,
            components: Vec::new(),
            moved,
            affected: Vec::new(),
            k: arrangement.k,
            points: self.components.points(arrangement) as u32,
            curves: arrangement.curves.len() as u32,
            events: Vec::new(),
            unmeshed: self.unmeshed.clone(),
            attempts: 0,
            rejected: None,
        };
        let forced = std::mem::take(&mut self.forced);
        match self.try_step(step, poses, held, forced) {
            Ok((built, path)) => {
                // A local step's events are among the overlaps of the objects it affected: the others did not change.
                (report.events, self.carried) = match &built.overlaps {
                    NewOverlaps::All(after) => observed_events(&self.overlaps.list(), &self.carried, after, &built.unmeshed),
                    NewOverlaps::Changed { before, after } => observed_events(before, &self.carried, after, &built.unmeshed),
                };
                self.commit(built);
                self.steps = step;
                let arrangement = &self.arrangement;
                report.affected = path.affected;
                report.unmeshed = self.unmeshed.clone();
                report.attempts = path.attempts;
                (report.mode, report.local, report.components) = (path.mode, path.local, path.components);
                (report.k, report.points, report.curves) = (arrangement.k, self.components.points(arrangement) as u32, arrangement.curves.len() as u32);
                self.report = Some(report);
                self.gap_after(gap::Reported::Step);
                self.tell(Stage::End);
                Ok(step)
            }
            Err(failed) => {
                let (e, path) = *failed;
                (report.mode, report.attempts) = (path.mode, path.attempts);
                report.rejected = Some(e.clone());
                self.report = Some(report);
                self.gap_after(gap::Reported::Neither);
                self.tell(Stage::End);
                Err(e)
            }
        }
    }

    /// The prepared surfaces of every object at the poses the next step would give, without changing the world: what
    /// that step intersects and places (the measurement of B-5 places them with `place_all_diagnosed`, T5.6). Errors
    /// are those of `set_poses` before the intersections.
    pub fn posed_surfaces(&self, poses: &[(u32, Pose)]) -> Result<Vec<Arc<Surface>>, MeshError> {
        let step = self.steps + 1;
        let given = self.step_input(step, poses)?;
        let at = |k: usize| given.binary_search_by_key(&(k as u32), |g| g.object).map_or(&self.prepared[k], |i| &given[i].prepared);
        let n = self.objects.len();
        if let Some(k) = (0..n).find(|&k| at(k).report.rejected.is_some()) {
            return Err(object_error(&self.objects, k, &format!("step {step}"), at(k).report.rejected.as_ref().unwrap()));
        }
        // A removed object has an empty surface.
        Ok((0..n).map(|k| at(k).surface.clone().unwrap_or_else(|| Arc::new(Surface::empty()))).collect())
    }

    /// A step tried (`set_poses`): the objects it is given take their poses, preparations and origins in place (the
    /// others are not read or copied), the rest is `full`; `held` are out of the mesh from the start
    /// (`set_poses_without`). Returns what it built and the path it took; on an error (an invalid input, or `full`'s)
    /// the given objects get back what they had, and the error comes with the path so far.
    fn try_step(&mut self, step: u32, poses: &[(u32, Pose)], held: &[Unmeshed], forced: Forced) -> Result<(Built, Path), Box<(MeshError, Path)>> {
        let mut path = self.path();
        // The set is the scan it replaces (checked in debug builds only: the scan is proportional to the scene).
        debug_assert!(self.rejected.iter().map(|&o| o as usize).eq((0..self.prepared.len()).filter(|&k| self.prepared[k].report.rejected.is_some())));
        let mut given = self.step_input(step, poses).map_err(|e| Box::new((e, path.clone())))?;
        let when = format!("step {step}");
        // The list is taken out for the attempts, not copied (as an object change does).
        let mut prepared = std::mem::take(&mut self.prepared);
        // The given objects whose prepared surfaces changed, ascending; and whether each given object was rejected.
        let mut moved: Vec<u32> = Vec::new();
        let mut was_rejected: Vec<bool> = Vec::with_capacity(given.len());
        for g in &mut given {
            let k = g.object as usize;
            if g.prepared.surface != prepared[k].surface {
                moved.push(g.object);
            }
            std::mem::swap(&mut g.prepared, &mut prepared[k]);
            std::mem::swap(&mut g.pose, &mut self.poses[k]);
            std::mem::swap(&mut g.origins, &mut self.origins[k]);
            was_rejected.push(if prepared[k].report.rejected.is_some() { !self.rejected.insert(g.object) } else { self.rejected.remove(&g.object) });
        }
        // The boxes the moved objects leave: a local change looks there for what it frees (T6.8a) and for the objects
        // that were near them (T6.5b).
        let mut before: Vec<(u32, Aabb)> = moved.iter().filter_map(|&o| self.boxes.get(o).map(|b| (o, *b))).collect();
        set_boxes(&mut self.boxes, &prepared, moved.iter().map(|&o| o as usize));
        // The objects that cannot be prepared at their poses are out from the start, and those the caller holds out.
        let mut out: Vec<Unmeshed> = self
            .rejected
            .iter()
            .map(|&o| Unmeshed { object: o, error: object_error(&self.objects, o as usize, &when, prepared[o as usize].report.rejected.as_ref().expect("a rejected object")) })
            .collect();
        out.extend(held.iter().filter(|u| prepared.get(u.object as usize).is_some_and(|p| p.surface.is_some())).cloned());
        out.sort_by_key(|u| u.object);
        out.dedup_by_key(|u| u.object);
        // The gap mode holds the objects it gives a gap out of the arrangement (none while it is off); the boxes of
        // the shells it lifts are places the change frees.
        // The surfaces the moved objects had before the step: the move in place maps their shells' points (T1.27).
        let old: Vec<(u32, Arc<Surface>)> = given.iter().filter(|g| moved.binary_search(&g.object).is_ok()).filter_map(|g| Some((g.object, g.prepared.surface.clone()?))).collect();
        let freed = self.gap_before_step(&prepared, &moved, &before, &mut out, &when, &old);
        before.extend(freed);
        self.tell(Stage::Change);
        match self.full(&prepared, &moved, &before, out, forced, &when, &mut path) {
            Ok(built) => {
                self.prepared = prepared;
                Ok((built, path))
            }
            Err(e) => {
                self.gap_abort();
                for (g, was) in given.iter_mut().zip(was_rejected) {
                    let k = g.object as usize;
                    std::mem::swap(&mut g.prepared, &mut prepared[k]);
                    std::mem::swap(&mut g.pose, &mut self.poses[k]);
                    std::mem::swap(&mut g.origins, &mut self.origins[k]);
                    if was {
                        self.rejected.insert(g.object);
                    } else {
                        self.rejected.remove(&g.object);
                    }
                }
                set_boxes(&mut self.boxes, &prepared, moved.iter().map(|&o| o as usize));
                self.prepared = prepared;
                Err(Box::new((e, path)))
            }
        }
    }

    /// A step or a removal carried out (`self.boxes` holds the boxes of `prepared`; `moved` are the objects whose
    /// prepared surfaces changed, ascending; `out` are out of the mesh from the start; `when` names the change in the
    /// errors, "step 5"). In the local mode by the local update (`local_change`). In the rebuild mode by the paper's
    /// loop ("9. Tam adım"): the objects that are not out are intersected and rebuilt (`attempt`); a failure takes the
    /// object it is about out of the mesh (the largest id in the mesh if it names none) and the rest is tried again.
    /// Every attempt is whole: it builds its mesh apart. Fails only when no object is left to take out (the cube and
    /// the scene points alone, never expected).
    #[allow(clippy::too_many_arguments)]
    fn full(&mut self, prepared: &[Prepared], moved: &[u32], before: &[(u32, Aabb)], mut out: Vec<Unmeshed>, forced: Forced, when: &str, path: &mut Path) -> Result<Built, MeshError> {
        if self.mode == UpdateMode::Local {
            return self.local_change(prepared, moved, before, out, false, forced, when, path).map_err(|(_, e)| MeshError::new(e.rule, format!("-: {when}: {}", e.message)));
        }
        let empty = Arc::new(Surface::empty());
        loop {
            path.attempts += 1;
            let mut changed = changed_out(&self.unmeshed, &out);
            changed.extend(moved);
            let surface_of = |o: u32| meshed_surface(prepared, &out, &empty, o);
            let (named, e) = match rearrange(&mut self.arrangement, &mut self.components, &self.boxes, prepared.len(), &surface_of, &changed, None) {
                Err(e) => (named_in(&e), e),
                Ok(applied) => match self.attempt(forced.starve[1], path) {
                    Ok(arranged) => return Ok(arranged.with(out)),
                    Err(failed) => {
                        applied.undo.revert(&mut self.arrangement, &mut self.components);
                        failed
                    }
                },
            };
            let Some(k) = object_to_leave(prepared, &out, named) else {
                return Err(MeshError::new(e.rule, format!("-: {when}: {}", e.message)));
            };
            out.push(Unmeshed { object: k as u32, error: object_error(&self.objects, k, when, &e) });
            out.sort_by_key(|u| u.object);
        }
    }

    /// The path of a change before its first attempt: local in the local mode.
    fn path(&self) -> Path {
        Path { mode: if self.mode == UpdateMode::Local { StepMode::Local } else { StepMode::Rebuild }, ..Path::default() }
    }

    /// One rebuild of the arrangement as it is (`rebuild`, with a zero Steiner budget if `starve`): every object is
    /// placed on the cube. The path is written in `path`. On an error, the object the rebuild could not place (None for
    /// a scene point) and the error.
    fn attempt(&mut self, starve: bool, path: &mut Path) -> Result<Arranged, (Option<usize>, MeshError)> {
        path.mode = StepMode::Rebuild;
        self.rebuilds += 1;
        let (base, placements, filled) = self.rebuild(starve)?;
        let overlaps = NewOverlaps::All(find_overlaps(&self.arrangement, &placements));
        path.affected = (0..placements.len() as u32).filter(|&o| !placements[o as usize].facets.is_empty()).collect();
        Ok(Arranged { placements: Placements::All(placements), overlaps, base, filled: Some(filled), residuals: Residuals::None })
    }

    /// A step or an object change of a local world (`local::change`; docs/mimari/yerel-guncelleme.md "2."-"7.",
    /// docs/mimari/olcek.md "6."): the arrangement is changed in place for the objects `moved` (ascending) and those
    /// whose being out of the mesh changes (`out` are out from the start), the affected objects leave the mesh and
    /// are placed again component by component, each down the rungs until it is placed; an object that cannot be
    /// stays out, or with `refuse` (an addition) fails the change. The mesh is not rebuilt. On an error (a refused
    /// change, or one never expected) nothing has changed, and the error comes with the object it is about. Costs the
    /// affected objects and, where a component goes down the rungs, its objects and its region.
    #[allow(clippy::too_many_arguments)]
    fn local_change(
        &mut self,
        prepared: &[Prepared],
        moved: &[u32],
        before: &[(u32, Aabb)],
        out: Vec<Unmeshed>,
        refuse: bool,
        forced: Forced,
        when: &str,
        path: &mut Path,
    ) -> Result<Built, (Option<usize>, MeshError)> {
        let parted = self.gap_parted();
        let Filled { mesh, vertex_scene, scene_vertex, built, absent, absent_at, freed, .. } = &mut self.filled;
        // The set is the scan it replaces (checked in debug builds only: the scan is proportional to the scene).
        debug_assert!(absent.iter().copied().eq(self.order[..*built].iter().copied().filter(|&i| scene_vertex[i as usize].is_none()).collect::<BTreeSet<u32>>()));
        let scene_of = |v: VertexId| vertex_scene.get(&v).copied();
        let input = local::Input {
            seed: self.seed,
            objects: &self.objects,
            prepared,
            boxes: &self.boxes,
            old: &self.placements,
            residuals: &self.residuals,
            unmeshed: &self.unmeshed,
            scene_of: &scene_of,
            absent: absent_at,
            scene: &self.scene,
            before,
            freed,
            retry: self.absent_retry,
            deep: self.deep_rung,
            parted: &parted,
            when,
            refuse,
            forced,
        };
        self.refusals.clear();
        let mut done = local::change(mesh, &mut self.arrangement, &mut self.components, &input, moved, out)?;
        self.refusals = std::mem::take(&mut done.refusals);
        let placement_of = |o: u32| done.placements.get(&o).or_else(|| self.placements.get(o as usize));
        let [before, after] = changed_overlaps(&self.overlaps, &self.components, &done.affected, &placement_of);
        self.filled.apply(&self.scene, &done.scene);
        self.filled.freed = done.freed;
        self.patches += done.patches;
        // The report counts every absent point, as when the change tried them all.
        let report = LocalReport { scene_absent: self.filled.absent.len() as u32, ..done.report };
        (path.affected, path.local, path.components, path.attempts) = (done.affected, Some(report), done.components, done.attempts);
        Ok(Built {
            placements: Placements::Changed(done.placements),
            overlaps: NewOverlaps::Changed { before, after },
            base: None,
            filled: None,
            residuals: Residuals::Tried(done.residuals),
            unmeshed: done.out,
            parted_out: done.parted_out,
        })
    }

    /// A step's poses checked and the objects they are given to prepared at them, ascending by object (T6.3d3: the
    /// objects not given keep their preparation; nothing of them is read or copied). An object with a vertex outside
    /// the cube rejects the step (`cerceve-disi`: one given, or one whose preparation was rejected so before); one that
    /// another rule of preparation rejects at its pose is returned so (the step leaves it out of the mesh).
    fn step_input(&self, step: u32, poses: &[(u32, Pose)]) -> Result<Vec<Given>, MeshError> {
        let invalid = |name: &str, message: String| MeshError::new("poz-gecersiz", format!("{name}: step {step}: {message}"));
        if poses.is_empty() {
            return Err(invalid("-", "a step gives at least one pose".into()));
        }
        let mut seen = BTreeSet::new();
        for &(o, pose) in poses {
            let Some(object) = self.objects.get(o as usize) else {
                return Err(invalid("-", format!("object {o} is not in the world ({} objects)", self.objects.len())));
            };
            if !seen.insert(o) {
                return Err(invalid(&object.name, format!("object {o} is given twice")));
            }
            if self.removed[o as usize] {
                return Err(invalid(&object.name, format!("object {o} is removed")));
            }
            pose.check().map_err(|e| invalid(&object.name, e.message))?;
        }
        let map = self.map.as_ref().expect("a world with objects has a mapping");
        let mut given: Vec<Given> = poses
            .iter()
            .map(|&(o, pose)| {
                let k = o as usize;
                let (prepared, origins) = prepare_posed(map, &self.objects[k], &self.rest[k], &pose, self.centres[k]);
                Given { object: o, pose, prepared, origins }
            })
            .collect();
        given.sort_by_key(|g| g.object);
        // The lowest object out of the cube: among the given ones, and those rejected before that are not given now.
        let outside = |p: &Prepared| p.report.rejected.as_ref().is_some_and(|e| e.rule == "cerceve-disi");
        let of_given = given.iter().find(|g| outside(&g.prepared)).map(|g| (g.object, &g.prepared));
        let of_others = self.rejected.iter().filter(|o| !seen.contains(o)).map(|&o| (o, &self.prepared[o as usize])).find(|(_, p)| outside(p));
        let first = match (of_given, of_others) {
            (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
            (a, b) => a.or(b),
        };
        if let Some((o, p)) = first {
            return Err(object_error(&self.objects, o as usize, &format!("step {step}"), p.report.rejected.as_ref().unwrap()));
        }
        Ok(given)
    }

    /// The rebuild on an arrangement: its representations placed in id order on the cube (with a zero Steiner budget
    /// if `starve`) and the mesh with as many scene points as now. The base comes with it only when the world has
    /// scene points: without them the base is the mesh, and no second copy is kept (T6.6b). On an error, the object it
    /// is about (None for a scene point) and the error.
    #[allow(clippy::type_complexity)]
    fn rebuild(&self, starve: bool) -> Result<(Option<Mesh>, Vec<Placement>, Filled), (Option<usize>, MeshError)> {
        let (base, placements) = place_all_budget(self.seed, &self.arrangement, starve.then_some(0), false, self.deep_rung).map_err(|(k, r)| (Some(k), r.error))?;
        if self.scene.is_empty() {
            return Ok((None, placements, Filled::on(base, self.seed, 0)));
        }
        let filled = self.fill(&base).map_err(|e| (None, e))?;
        Ok((Some(base), placements, filled))
    }

    /// The mesh on a new base with as many scene points as now.
    fn fill(&self, base: &Mesh) -> Result<Filled, MeshError> {
        let mut filled = Filled::new(base, self.seed, self.scene.len());
        filled.advance(&self.scene, &self.order, self.filled.built)?;
        Ok(filled)
    }

    /// Takes what a step or an object change built (the caller takes the prepared objects). A local update keeps the
    /// mesh in place and leaves the base stale.
    fn commit(&mut self, built: Built) {
        match built.placements {
            Placements::All(placements) => self.placements = placements,
            Placements::Changed(changed) => {
                let n = self.objects.len().max(self.placements.len());
                let len = self.placements.len() as u32;
                self.placements.extend((len..n as u32).map(Placement::none));
                for (o, placement) in changed {
                    self.placements[o as usize] = placement;
                }
            }
        }
        match built.overlaps {
            NewOverlaps::All(overlaps) => self.overlaps = OverlapSet::of(overlaps),
            NewOverlaps::Changed { before, after } => {
                before.iter().for_each(|o| self.overlaps.remove(o.pair()));
                after.into_iter().for_each(|o| self.overlaps.insert(o));
                // The list is the one read from the whole arrangement (checked in debug builds only).
                debug_assert_eq!(self.overlaps.list(), find_overlaps(&self.arrangement, &self.placements));
            }
        }
        self.base = built.base;
        if let Some(filled) = built.filled {
            self.filled = filled;
            // A new mesh holds no shell of the gap mode: `gap_after` places them again.
            self.gap.stale = true;
        }
        match built.residuals {
            Residuals::None => self.residuals.clear(),
            Residuals::Tried((tried, back)) => {
                self.residuals.drain(..tried);
                self.residuals.extend(back);
            }
        }
        self.unmeshed = built.unmeshed;
        self.gap_parted_out(&built.parted_out);
        self.generation += 1;
    }

    /// The key of vertex v, or None for a Steiner point or a vertex not in the mesh. A scene point that a local step
    /// made an object's vertex (absorbed) has that vertex's key, as the rebuild would give it.
    pub fn vertex_key(&self, v: VertexId) -> Option<VertexKey> {
        let record = self.mesh().vertices.get(v as usize)?;
        if v < CUBE_CORNERS {
            return Some(VertexKey::Corner(v));
        }
        let scene = self.filled.vertex_scene.get(&v).map(|&i| VertexKey::ScenePoint(i));
        // An intersection point (its source is a point id) has no key either (docs/mimari/hareket.md "4.").
        let is_input = record.kind() == VertexKind::Input as i32;
        let (Ok(object), Ok(k)) = (u32::try_from(record.source()), u32::try_from(record.source_index())) else { return scene };
        // The vertices of an object placed with a gap are those of its shell (a corner of a kept cell has no key).
        let shell = self.gap.shells.get(&object).map(|s| &**s);
        let Some(surface) = shell.or_else(|| self.prepared.get(object as usize).and_then(|p| p.surface.as_deref())) else { return scene };
        // A star's centre comes after the input positions and has no key (K30).
        let Some(&vertex) = surface.source.get(k as usize) else { return scene };
        let input = (vertex as usize) < self.objects[object as usize].positions.len();
        let held = is_input && input && self.placements[object as usize].vertices.get(k as usize) == Some(&v);
        if held { Some(VertexKey::Input { object, vertex }) } else { scene }
    }

    /// Today's vertex of a key, or None: an input vertex no kept triangle uses, a scene point skipped or not built.
    pub fn vertex_by_key(&self, key: VertexKey) -> Option<VertexId> {
        match key {
            VertexKey::Corner(k) => (k < CUBE_CORNERS).then_some(k),
            VertexKey::Input { object, vertex } => {
                if vertex as usize >= self.objects.get(object as usize)?.positions.len() {
                    return None;
                }
                let shell = self.gap.shells.get(&object).map(|s| &**s);
                let surface = match shell {
                    Some(shell) => shell,
                    None => self.prepared.get(object as usize)?.surface.as_deref()?,
                };
                let k = *surface.vertex_of.get(vertex as usize)?;
                self.placements[object as usize].vertices.get(k as usize).copied()
            }
            VertexKey::ScenePoint(i) => self.filled.scene_vertex.get(i as usize).copied().flatten(),
        }
    }

    /// Holds vertex v across steps by its key.
    pub fn hold(&self, v: VertexId) -> HeldVertex {
        HeldVertex { key: self.vertex_key(v), vertex: v, generation: self.generation }
    }

    /// The vertex a held vertex is today. Fails with `kose-yok` when its key has no vertex now, or when it has no key
    /// and the objects were placed again since it was held.
    pub fn resolve(&self, held: &HeldVertex) -> Result<VertexId, MeshError> {
        let gone = |why: String| MeshError::new("kose-yok", format!("vertex {}: {why}", held.vertex));
        match held.key {
            Some(key) => self.vertex_by_key(key).ok_or_else(|| gone(format!("its key {key:?} has no vertex now"))),
            None if held.generation == self.generation && (held.vertex as usize) < self.mesh().vertices.len() => Ok(held.vertex),
            None => Err(gone("it has no key and the objects were placed again".into())),
        }
    }
}

/// An object a step gives a pose (`World::step_input`): the pose, the object prepared at it and the origins of its
/// triangles. While the step is tried they are in the world's lists and this holds what the object had.
struct Given {
    object: u32,
    pose: Pose,
    prepared: Prepared,
    origins: Vec<Origin>,
}

/// What a step or an object change makes before it is committed: a rebuild has a new base and mesh, a local update
/// (None for both) changed the mesh in place and leaves the base stale.
struct Built {
    placements: Placements,
    overlaps: NewOverlaps,
    base: Option<Mesh>,
    filled: Option<Filled>,
    residuals: Residuals,
    unmeshed: Vec<Unmeshed>,
    /// The shells partly in the mesh that the change took out whole (`local::Done::parted_out`).
    parted_out: Vec<u32>,
}

/// The residuals an attempt gives: none in the mesh (a rebuild), or what a local change did to the world's list: the
/// entries it took from the front, and those that go to the end (`local::Done::residuals`).
enum Residuals {
    None,
    Tried((usize, Vec<VertexId>)),
}

/// The placements an attempt gives: all of them (a rebuild), or those it changed (a local update).
enum Placements {
    All(Vec<Placement>),
    Changed(BTreeMap<u32, Placement>),
}

/// The overlaps an attempt gives: all of them (a rebuild), or for a local update those of the objects it affected,
/// before and after it (the other pairs stay as they are).
enum NewOverlaps {
    All(Vec<Overlap>),
    Changed { before: Vec<Overlap>, after: Vec<Overlap> },
}

/// The overlapping pairs of a world by pair, with the objects each object overlaps (T6.3d4): a local change rewrites
/// only the pairs of the objects it affects, and no step copies the list.
#[derive(Clone, Debug, Default)]
struct OverlapSet {
    by_pair: BTreeMap<[u32; 2], Overlap>,
    /// (object, other) for both objects of every pair.
    partners: BTreeSet<(u32, u32)>,
}

impl OverlapSet {
    fn of(list: Vec<Overlap>) -> Self {
        let mut set = Self::default();
        list.into_iter().for_each(|o| set.insert(o));
        set
    }

    /// The overlaps by pair.
    fn list(&self) -> Vec<Overlap> {
        self.by_pair.values().copied().collect()
    }

    fn insert(&mut self, overlap: Overlap) {
        let [a, b] = overlap.pair();
        self.by_pair.insert([a, b], overlap);
        self.partners.extend([(a, b), (b, a)]);
    }

    fn remove(&mut self, pair: [u32; 2]) {
        if self.by_pair.remove(&pair).is_some() {
            self.partners.remove(&(pair[0], pair[1]));
            self.partners.remove(&(pair[1], pair[0]));
        }
    }

    /// The overlaps with one of `objects`, by pair. Costs those overlaps.
    fn with(&self, objects: &[u32]) -> Vec<Overlap> {
        let mut pairs: BTreeSet<[u32; 2]> = BTreeSet::new();
        for &o in objects {
            pairs.extend(self.partners.range((o, 0)..=(o, u32::MAX)).map(|&(a, b)| [a.min(b), a.max(b)]));
        }
        pairs.iter().map(|pair| self.by_pair[pair]).collect()
    }
}

/// What one attempt placed (`World::attempt`): a `Built` without the objects out of the mesh.
struct Arranged {
    placements: Placements,
    overlaps: NewOverlaps,
    base: Option<Mesh>,
    filled: Option<Filled>,
    residuals: Residuals,
}

impl Arranged {
    fn with(self, unmeshed: Vec<Unmeshed>) -> Built {
        let Arranged { placements, overlaps, base, filled, residuals } = self;
        Built { placements, overlaps, base, filled, residuals, unmeshed, parted_out: Vec::new() }
    }
}

/// The path of a step or an object change for its report.
#[derive(Clone, Debug, Default)]
struct Path {
    mode: StepMode,
    local: Option<LocalReport>,
    components: Vec<ComponentReport>,
    affected: Vec<u32>,
    attempts: u32,
}

impl Path {
    /// The report of an object change that took this path.
    fn report(self, kind: ChangeKind, objects: Vec<u32>, unmeshed: &[Unmeshed]) -> ChangeReport {
        let Path { mode, local, components, affected, attempts } = self;
        ChangeReport { kind, objects, mode, affected, local, components, unmeshed: unmeshed.to_vec(), attempts: attempts.max(1) }
    }
}

/// The surface a change intersects for object o: its prepared one, and an empty one in the place of an object that is
/// out of the mesh (rejected in preparation, removed, or in `out`, ascending), so that the objects keep their ids.
fn meshed_surface<'a>(prepared: &'a [Prepared], out: &[Unmeshed], empty: &'a Arc<Surface>, o: u32) -> &'a Arc<Surface> {
    match prepared.get(o as usize).and_then(|p| p.surface.as_ref()) {
        Some(s) if out.binary_search_by_key(&o, |u| u.object).is_err() => s,
        _ => empty,
    }
}

/// The surfaces of a whole scene as a change intersects them (`meshed_surface` of every object): the remapping's.
fn meshed_surfaces<'a>(prepared: &'a [Prepared], out: &[Unmeshed], empty: &'a Arc<Surface>) -> Vec<&'a Arc<Surface>> {
    (0..prepared.len() as u32).map(|o| meshed_surface(prepared, out, empty, o)).collect()
}

/// The objects out of the mesh in one list and not the other, ascending.
fn changed_out(a: &[Unmeshed], b: &[Unmeshed]) -> Vec<u32> {
    let (a, b): (BTreeSet<u32>, BTreeSet<u32>) = (a.iter().map(|u| u.object).collect(), b.iter().map(|u| u.object).collect());
    a.symmetric_difference(&b).copied().collect()
}

/// Sets the boxes of the objects `which` to those of their prepared surfaces (none for an object without one): O(log n)
/// per object (T6.3b).
fn set_boxes(boxes: &mut BoxIndex, prepared: &[Prepared], which: impl IntoIterator<Item = usize>) {
    for k in which {
        match prepared[k].surface.as_deref().and_then(object_box) {
            Some(b) => boxes.set(k as u32, b),
            None => {
                boxes.remove(k as u32);
            }
        }
    }
}

/// The object a failed attempt takes out of the mesh ("9. Tam adım"): the one the error is about if it is in the mesh,
/// the largest id in the mesh otherwise; None when no object is in the mesh. An object without a surface (removed, or
/// rejected in preparation) is not in it.
fn object_to_leave(prepared: &[Prepared], out: &[Unmeshed], named: Option<usize>) -> Option<usize> {
    let meshed = |k: &usize| prepared[*k].surface.is_some() && out.iter().all(|u| u.object as usize != *k);
    named.filter(|k| *k < prepared.len() && meshed(k)).or_else(|| (0..prepared.len()).rev().find(meshed))
}

/// The object an error of the intersections names (`kesisim-yuvarlama`), if any.
fn named_in(e: &MeshError) -> Option<usize> {
    (e.rule == "kesisim-yuvarlama").then(|| named_object(&e.message))
}

/// An object's error at a step or a change: the rule, then the object's name, the change ("step 5") and the message.
fn object_error(objects: &[ObjectInput], k: usize, when: &str, e: &MeshError) -> MeshError {
    let name = &objects[k].name;
    MeshError::new(e.rule, format!("{name}: {when}: {}", strip_name(&e.message, name)))
}

/// The events of a step among the pairs it observes (both objects in the mesh after it), each against its last
/// observed state: the overlaps before the step, and those carried for the pairs that had an object out of the mesh.
/// Returns the events and the overlaps to carry on: the last observed state of the pairs with an object in `out`.
pub(crate) fn observed_events(before: &[Overlap], carried: &[Overlap], after: &[Overlap], out: &[Unmeshed]) -> (Vec<OverlapEvent>, Vec<Overlap>) {
    let hidden = |o: &Overlap| o.objects.iter().any(|&x| out.iter().any(|u| u.object == x));
    let (mut carry, seen): (Vec<Overlap>, Vec<Overlap>) = before.iter().chain(carried).copied().partition(hidden);
    carry.sort_by_key(|o| o.pair());
    (overlap_events(&seen, after), carry)
}

/// Changes the arrangement and its components in place after the objects `changed` changed (`surface_of` gives the
/// meshed surface of each of the n objects now, `boxes` holds their boxes; `Components::change`, `Change::apply`).
/// With `kept` (the local update; it gives the box a changed object had before) the ids of the arrangement's points
/// are kept and the component of the changed objects is patched where it can be: the work is that of the objects
/// written and those near them (T6.5b). Otherwise the components of the changed objects before and after are
/// intersected again whole and the points numbered in the scene's order: the work is those components' sizes and the
/// arrangement's elements (the rebuild's way). On an error nothing changes.
fn rearrange<'a>(
    arrangement: &mut Arrangement,
    components: &mut Components,
    boxes: &BoxIndex,
    n: usize,
    surface_of: &dyn Fn(u32) -> &'a Arc<Surface>,
    changed: &[u32],
    kept: Option<&dyn Fn(u32) -> Option<Aabb>>,
) -> Result<Applied, MeshError> {
    let change = components.change(arrangement, n, surface_of, boxes, changed, kept)?;
    Ok(change.apply(arrangement, components))
}

/// The objects a change affects (docs/mimari/yerel-guncelleme.md "2."): those whose prepared surface it changed
/// (`moved`, ascending), those sharing a curve, a facet, an edge or a point with one of these before or after it, and
/// those whose representation's surface changed all the same (a cluster of coplanar facets triangulated anew; a
/// renamed point changes only the records); ascending. Read from the change (`Applied`): costs its components' sizes.
fn affected(moved: &[u32], applied: &Applied) -> Vec<u32> {
    let is_moved = |o: u32| moved.binary_search(&o).is_ok();
    let mut affected: BTreeSet<u32> = moved.iter().copied().collect();
    for &[a, b] in &applied.shares {
        if is_moved(a) || is_moved(b) {
            affected.extend([a, b]);
        }
    }
    affected.extend(&applied.changed);
    affected.into_iter().collect()
}

/// Writes the records of the vertices kept for the objects that stay and that this arrangement has no point at: the
/// own vertex of its one holder, named by that object and its vertex, as its insertion would name it. One constraint
/// operation; returns the number of vertices written.
fn own_records<'a>(mesh: &mut Mesh, shared: &Shared, placement_of: &dyn Fn(u32) -> Option<&'a Placement>, kept: &[VertexId]) -> u32 {
    let mut changes = Vec::new();
    for &v in kept {
        // A kept vertex below the grid is a Steiner point: the arrangement has no point there.
        if mesh.vertices[v as usize].is_free() || mesh.pos(v).grid().is_some_and(|p| shared.point_at(p).is_some()) {
            continue;
        }
        let owners = mesh.vertex_objects(v);
        let [o] = owners[..] else { continue };
        let Some(k) = placement_of(o).and_then(|p| p.vertices.iter().position(|&x| x == v)) else { continue };
        let old = mesh.vertices[v as usize];
        let mut record = VertexRecord::new(VertexKind::Input.flags(), o as i32, k as i32, old.born());
        record.0[0] = old.0[0];
        if record != old || mesh.vertex_owners.contains_key(&v) {
            changes.push((v, record));
        }
    }
    let n = changes.len() as u32;
    if n > 0 {
        mesh_op(
            mesh,
            OpKind::Constraint,
            &format!("{n} vertex records"),
            |_| Ok(()),
            |w, ()| {
                for (v, record) in changes {
                    w.vertex_rewrite(v, record, None);
                }
            },
        )
        .expect("a record write has no plan to fail");
    }
    n
}

/// The arrangement of a world without objects.
fn no_arrangement() -> Arrangement {
    Arrangement { k: GRIDS[0], points: Vec::new(), curves: Vec::new(), representations: Vec::new(), shared_facets: Vec::new(), shared_edges: Vec::new() }
}

/// The base mesh, as a world's rebuild builds it: the cube with every object's representation placed in id order,
/// sharing their intersection points and the subsegments of their curves (docs/mimari/ic-ice-gecme.md "6."); an empty
/// representation (an object out of the mesh) is not placed. A placement that can go no further within the grid's
/// depth goes on below it (K56; docs/mimari/yerel-guncelleme.md "7."). On a failed placement, the index of the
/// object and the error.
pub fn place_all(seed: u64, arrangement: &Arrangement) -> Result<(Mesh, Vec<Placement>), (usize, MeshError)> {
    place_all_budget(seed, arrangement, None, false, true).map_err(|(k, r)| (k, r.error))
}

/// The placement of `place_all` within the grid's depth alone: a refusal gives the mesh it left, the statistics and
/// the stall (`recover::Refusal`; the measurement of B-5, T5.6), which say why the grid's depth was not enough. Only
/// this call copies the refused mesh.
pub fn place_all_diagnosed(seed: u64, arrangement: &Arrangement) -> Result<(Mesh, Vec<Placement>), (usize, Box<Refusal>)> {
    place_all_budget(seed, arrangement, None, true, false)
}

/// The objects of an arrangement placed in id order on the cube, with a Steiner budget for the whole placement
/// (`Inserter::set_steiner_budget`; a test's starving) or none; the refused mesh only with `keep_mesh`. With `deep`
/// and no budget, a placement that can go no further within the grid's depth goes on below it, within `DEEP_STEINER`
/// points (the deep rung of a rebuild, K56; `Inserter::escalate`). Proportional to the whole scene: the rebuild
/// itself (docs/mimari/olcek.md "3.").
fn place_all_budget(seed: u64, arrangement: &Arrangement, budget: Option<u32>, keep_mesh: bool, deep: bool) -> Result<(Mesh, Vec<Placement>), (usize, Box<Refusal>)> {
    let mut mesh = Mesh::new_cube(seed);
    let mut ins = Inserter::new(seed);
    ins.set_steiner_budget(budget);
    let mut shared = Shared::new(arrangement);
    let mut placements = Vec::with_capacity(arrangement.representations.len());
    for (k, rep) in arrangement.representations.iter().enumerate() {
        // An object out of the mesh (an empty representation, "9. Tam adım") has no placement.
        if rep.surface.facets.is_empty() {
            placements.push(Placement::none(k as u32));
            continue;
        }
        ins.set_deep_fallback((deep && budget.is_none()).then_some(DEEP_STEINER));
        let placed = place_representation_diagnosed(&mut mesh, &mut ins, k as u32, rep, &mut shared, keep_mesh);
        ins.end_deep_fallback();
        placements.push(placed.map_err(|r| (k, r))?);
    }
    // The placements' journals are done: their storage does not stay with the base (docs/mimari/bellek.md "1.").
    mesh.journal_release();
    Ok((mesh, placements))
}

/// The overlapping pairs of a placed scene, by pair (docs/mimari/ic-ice-gecme.md "7. Örtüşme olayları"): the pairs
/// with an intersection curve cross; of the others, an earlier object whose walls a later one's filling crossed lies
/// inside it, and an earlier object in the owner set just outside a later one holds it. Earlier means placed before
/// it: in id order in a rebuild; a local step places the affected objects after the others and drops what the others'
/// records say of them (`local_update`). Only the placements' records are read; there is no scan of the mesh.
pub fn find_overlaps(arrangement: &Arrangement, placements: &[Placement]) -> Vec<Overlap> {
    let crossing: BTreeSet<[u32; 2]> = arrangement.curves.iter().map(|c| c.objects).collect();
    let mut overlaps: BTreeMap<[u32; 2], Overlap> = crossing.iter().map(|&objects| (objects, Overlap { objects, relation: Relation::Crossing })).collect();
    for p in placements {
        let y = p.object;
        let inside = p.crossed.iter().map(|&x| [y, x]);
        let holding = p.outside.iter().filter(|&&x| x != y).map(|&x| [x, y]);
        for objects in inside.chain(holding) {
            let pair = [objects[0].min(objects[1]), objects[0].max(objects[1])];
            if !crossing.contains(&pair) {
                overlaps.insert(pair, Overlap { objects, relation: Relation::Containing });
            }
        }
    }
    overlaps.into_values().collect()
}

/// What a local change does to the overlaps, as `find_overlaps` gives them on the placements after it but read only
/// where they can differ: the overlaps of the affected objects (`ids`, ascending) before it, and theirs after it. The
/// pairs without an affected object stay (their curves and records did not change). A pair with one crosses if its
/// component has a curve of the pair, and is held from the records of the affected objects' placements (a later
/// object's record overwrites, as in `find_overlaps`), the others' records having dropped them. Costs the affected
/// objects' overlaps, components and records.
fn changed_overlaps<'a>(overlaps: &OverlapSet, components: &Components, ids: &[u32], placement_of: &dyn Fn(u32) -> Option<&'a Placement>) -> [Vec<Overlap>; 2] {
    let mut crossing: BTreeSet<[u32; 2]> = BTreeSet::new();
    for &o in ids {
        if let Some(part) = components.part(o) {
            crossing.extend(part.crossing.with(o).map(|x| [o.min(x), o.max(x)]));
        }
    }
    let mut after: BTreeMap<[u32; 2], Overlap> = crossing.iter().map(|&objects| (objects, Overlap { objects, relation: Relation::Crossing })).collect();
    for &y in ids {
        let Some(p) = placement_of(y) else { continue };
        let inside = p.crossed.iter().map(|&x| [y, x]);
        let holding = p.outside.iter().filter(|&&x| x != y).map(|&x| [x, y]);
        for objects in inside.chain(holding) {
            let pair = [objects[0].min(objects[1]), objects[0].max(objects[1])];
            if !crossing.contains(&pair) {
                after.insert(pair, Overlap { objects, relation: Relation::Containing });
            }
        }
    }
    [overlaps.with(ids), after.into_values().collect()]
}

/// The contacts of a scene by pair (docs/mimari/kesin-temas.md "7. Temaslar"), read from the whole arrangement
/// (`intersect::contacts_of`); the world keeps them by component (`World::contacts`).
pub fn find_contacts(arrangement: &Arrangement) -> Vec<Contact> {
    let objects: Vec<u32> = (0..arrangement.representations.len() as u32).collect();
    contacts_of(arrangement, &objects)
}

/// The object an error of the intersections is about: the lowest "object N" its message names (0 if none).
fn named_object(message: &str) -> usize {
    message
        .match_indices("object ")
        .filter_map(|(at, word)| {
            let digits: String = message[at + word.len()..].chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse().ok()
        })
        .min()
        .unwrap_or(0)
}

/// Where each triangle of an object's representation comes from: its glb triangle (`u32::MAX` for a star triangle)
/// and its rest facet (`u32::MAX` for a glb triangle dropped at rest).
pub type Origin = [u32; 2];

/// The least number of corners of a broken rest facet that is represented as a star (K30).
pub const STAR_CORNERS: usize = 5;

/// The origins of a rest preparation: each glb triangle with its rest facet.
fn rest_origins(rest: &Prepared, triangles: usize) -> Vec<Origin> {
    let mut origins: Vec<Origin> = (0..triangles as u32).map(|t| [t, u32::MAX]).collect();
    if let Some(s) = &rest.surface {
        for (t, &input) in s.input_triangle.iter().enumerate() {
            origins[input as usize][1] = s.facet_of[t];
        }
    }
    origins
}

/// An object prepared at a pose with the world's mapping, and the origin of each
/// triangle of its representation (docs/mimari/kirik-parcalar.md "5."). At the identity pose this is the rest
/// preparation. A rest facet that the pose breaks into several facets, with at least `STAR_CORNERS` corners, one
/// boundary loop, no inner vertex and star-shaped from the centre of its corners, is represented as a star from a new
/// vertex at that centre, posed and rounded with the object (K30). The new vertex comes after the input positions, so
/// it has no key.
pub fn prepare_posed(map: &SceneMap, object: &ObjectInput, rest: &Prepared, pose: &Pose, centre: [f64; 3]) -> (Prepared, Vec<Origin>) {
    let origins = rest_origins(rest, object.triangles.len());
    let Some(rest_surface) = rest.surface.as_ref().filter(|_| !pose.is_identity()) else {
        return (rest.clone(), origins);
    };
    let mut positions = pose.apply(&object.positions, centre);
    let posed = prepare(map, &ObjectInput { name: object.name.clone(), positions: positions.clone(), triangles: object.triangles.clone() });
    let Some(surface) = &posed.surface else { return (posed, origins) };
    let stars = broken_stars(map, object, rest_surface, surface);
    if stars.is_empty() {
        return (posed, origins);
    }
    let starred: Vec<u32> = stars.iter().map(|star| star.facet).collect();
    let (mut triangles, mut origin) = (Vec::new(), Vec::new());
    for (t, tri) in object.triangles.iter().enumerate() {
        if !starred.contains(&origins[t][1]) {
            triangles.push(*tri);
            origin.push(origins[t]);
        }
    }
    for star in &stars {
        positions.push(pose.apply(&[star.centre], centre)[0]);
        let c = (positions.len() - 1) as u32;
        for &(a, b) in &star.boundary {
            triangles.push([rest_surface.source[a as usize], rest_surface.source[b as usize], c]);
            origin.push([u32::MAX, star.facet]);
        }
    }
    (prepare(map, &ObjectInput { name: object.name.clone(), positions, triangles }), origin)
}

/// A broken rest facet represented as a star: its outward boundary edges (rest surface vertices) and the centre of
/// its corners (world units at rest).
struct Star {
    facet: u32,
    boundary: Vec<(u32, u32)>,
    centre: [f64; 3],
}

/// The rest facets a pose broke that become stars. Broken: the facet's glb triangles fall into more than one facet of
/// the posed preparation (or one is dropped there). Star-shaped: the grid point of the centre lies strictly on the
/// inner side of every boundary edge in the rest plane (`orient2d_in_plane`, exact).
fn broken_stars(map: &SceneMap, object: &ObjectInput, rest: &Surface, posed: &Surface) -> Vec<Star> {
    let mut posed_facet = vec![u32::MAX; object.triangles.len()];
    for (t, &input) in posed.input_triangle.iter().enumerate() {
        posed_facet[input as usize] = posed.facet_of[t];
    }
    let mut stars = Vec::new();
    for (f, facet) in rest.facets.iter().enumerate() {
        let pieces: BTreeSet<u32> = facet.triangles.iter().map(|&t| posed_facet[rest.input_triangle[t as usize] as usize]).collect();
        if pieces.len() < 2 {
            continue;
        }
        let edges: BTreeSet<(u32, u32)> = facet
            .triangles
            .iter()
            .flat_map(|&t| {
                let v = rest.triangles[t as usize];
                [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])]
            })
            .collect();
        let boundary: Vec<(u32, u32)> = edges.iter().copied().filter(|&(a, b)| !edges.contains(&(b, a))).collect();
        let next: BTreeMap<u32, u32> = boundary.iter().copied().collect();
        // Every vertex of the facet is a corner: an inner glb vertex (a centred cap's) would drop out of the star.
        let corners: BTreeSet<u32> = edges.iter().map(|&(a, _)| a).collect();
        if boundary.len() < STAR_CORNERS || next.len() != boundary.len() || corners.len() != boundary.len() {
            continue;
        }
        // One loop through every corner.
        let (first, mut v, mut length) = (boundary[0].0, boundary[0].0, 0);
        while let Some(&w) = next.get(&v) {
            v = w;
            length += 1;
            if v == first || length > boundary.len() {
                break;
            }
        }
        if v != first || length != boundary.len() {
            continue;
        }
        let n = boundary.len() as f64;
        let centre = [0, 1, 2].map(|k| boundary.iter().map(|&(a, _)| object.positions[rest.source[a as usize] as usize][k]).sum::<f64>() / n);
        let (Ok(c), Some(frame)) = (map.to_grid(centre), PlaneFrame::from_normal(facet.normal)) else { continue };
        let at = |v: u32| &rest.vertices[v as usize];
        if boundary.iter().all(|&(a, b)| orient2d_in_plane(&frame, at(a), at(b), &c) == 1) {
            stars.push(Star { facet: f as u32, boundary, centre });
        }
    }
    stars
}

/// A preparation message without the "name: " that `surface::prepare` puts in front.
fn strip_name<'a>(message: &'a str, name: &str) -> &'a str {
    message.strip_prefix(name).and_then(|m| m.strip_prefix(": ")).unwrap_or(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenes::{ObjectKind, object_scene};

    fn quarter_turn_z() -> Pose {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        Pose { q: [0.0, 0.0, s, s], t: [0.0; 3] }
    }

    #[test]
    fn a_pose_rotates_about_the_centre_then_translates() {
        let p = Pose { q: [0.0, 0.0, 1.0, 1.0], t: [10.0, 0.0, 0.0] }.apply(&[[2.0, 1.0, 5.0]], [1.0, 1.0, 0.0]);
        let [x, y, z] = p[0];
        assert!((x - 11.0).abs() < 1e-15 && (y - 2.0).abs() < 1e-15 && z == 5.0, "{p:?}");
        let r = quarter_turn_z().rotation();
        assert!((r[0][1] + 1.0).abs() < 1e-15 && (r[1][0] - 1.0).abs() < 1e-15 && r[2][2] == 1.0, "{r:?}");
        // The identity pose leaves the bits; any w of it is the identity.
        let odd = [[0.1, 0.7, 1e-300]];
        assert_eq!(Pose { q: [0.0, 0.0, 0.0, -3.0], t: [0.0; 3] }.apply(&odd, [0.3; 3]), odd);
        assert_eq!(rotation_centre(&[[0.0, -1.0, 2.0], [4.0, 1.0, 3.0]]), [2.0, 0.0, 2.5]);
    }

    #[test]
    fn invalid_poses_name_their_rule() {
        for q in [[0.0; 4], [f64::NAN, 0.0, 0.0, 1.0], [1e-200, 0.0, 0.0, 0.0], [1e200, 1e200, 0.0, 0.0]] {
            assert_eq!(Pose { q, t: [0.0; 3] }.check().unwrap_err().rule, "poz-gecersiz", "{q:?}");
        }
        assert!(Pose { q: [0.0, 0.0, 0.0, 1.0], t: [f64::INFINITY, 0.0, 0.0] }.check().is_err());
        assert!(quarter_turn_z().check().is_ok());
    }

    #[test]
    fn keys_round_trip_and_follow_a_turned_box() {
        let mut w = World::new(3);
        w.set_mode(UpdateMode::Rebuild);
        assert_eq!(w.add_object(object_scene(ObjectKind::Box, 0, 1).pop().unwrap()).unwrap(), 0);
        let s = crate::grid::S / 8;
        let points: Vec<Point> = vec![[s, s, s], [4 * s, 4 * s, 4 * s], [7 * s, s, 4 * s], [s, 7 * s, 6 * s], [6 * s, 6 * s, 7 * s]];
        w.set_scene(points.clone()).unwrap();
        assert_eq!(w.build(None).unwrap(), 5);
        let rest = w.mesh().digest();
        for v in 0..w.mesh().vertices.len() as VertexId {
            if let Some(key) = w.vertex_key(v) {
                assert_eq!(w.vertex_by_key(key), Some(v), "{key:?}");
                let (kind, a, b) = key.code();
                assert_eq!(VertexKey::from_code(kind, a, b), Some(key));
            }
        }
        let corner = w.hold(w.vertex_by_key(VertexKey::Input { object: 0, vertex: 7 }).unwrap());
        let point = w.hold(w.vertex_by_key(VertexKey::ScenePoint(2)).unwrap());
        assert_eq!(w.set_poses(&[(0, quarter_turn_z())]).unwrap(), 1);
        assert_ne!(w.mesh().digest(), rest);
        // Corner 7 is (1.5, 1, 2); turned a quarter about z through the centre it is at (-1, 1.5, 2).
        let map = *w.map().unwrap();
        assert_eq!(*w.mesh().position(w.resolve(&corner).unwrap()), map.to_grid([-1.0, 1.5, 2.0]).unwrap());
        assert_eq!(*w.mesh().position(w.resolve(&point).unwrap()), points[2]);
        let report = w.report().unwrap();
        assert_eq!((report.step, report.moved.as_slice(), report.affected.as_slice(), report.rejected.is_none()), (1, &[0][..], &[0][..], true));
        // Back at rest the mesh is the rest mesh again.
        assert_eq!(w.set_poses(&[(0, Pose::REST)]).unwrap(), 2);
        assert_eq!(w.mesh().digest(), rest);
        let e = w.set_poses(&[(0, Pose { q: [0.0; 4], t: [0.0; 3] })]).unwrap_err();
        assert!(e.to_string().starts_with("poz-gecersiz: box: step 3: "), "{e}");
        let e = w.set_poses(&[(1, Pose::REST)]).unwrap_err();
        assert!(e.to_string().starts_with("poz-gecersiz: -: step 3: object 1 is not in the world"), "{e}");
        assert_eq!((w.steps(), w.mesh().digest()), (2, rest));
    }
}
