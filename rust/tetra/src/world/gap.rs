//! The gap mode of a world (T6.19c; docs/mimari/yarik.md "14. Yarık kipi", K62) and the path of open input (T6.21c,
//! K66; docs/mimari/acik-yuzeyler.md "6."). The mode is off by default; a world that never turns it on and holds no
//! open object does nothing here.
//!
//! With the mode on, an object that another object before it in the order crosses is not in the arrangement: it is
//! held out of it, as an object out of the mesh is, and the others are intersected and placed without it, as ever.
//! Its surface goes into the mesh afterwards with a gap along the surfaces it meets (`intersect::gapped`), as an open
//! object (`Mesh::open_objects`): no curve is a constraint, nothing is rounded.
//!
//! Open input (a surface with an open boundary: a plane, a single wall, a surface with a hole) is held always, the
//! mode on or off: the arrangement knows closed surfaces only. So is an object that an open object before it in the
//! order touches or crosses (`intersect::meets`). With the mode off their gaps are at `OPEN_LEVEL`.
//!
//! - *The order* is that of the ids: of two objects that cross, the one that came into the world later takes the
//!   gap. A scene that lists its ground and its walls first keeps them whole. (K62 names the smaller object. By the
//!   size of the rest boxes a tall box is larger than the tile it stands in, and the tile, which touches the tiles
//!   around it, would take the gap: a contact is not kept apart from a crossing yet. The order is an open question,
//!   S53.)
//! - *The walls* of a held object: the objects in the mesh whose boxes meet its box and that are not held, and the
//!   held ones before it in the order whose shells are in the mesh; all with their whole surfaces. A shell depends on
//!   the poses and on which objects are out of the mesh, not on the history.
//! - *A change* (a step, an addition, a removal) looks again at the objects it moves and at those whose boxes meet
//!   theirs, before or after. The shells of the objects it moves, of those whose state it changes, of the objects
//!   out of the mesh that it tries again, and of the held objects whose boxes meet one of these leave the mesh
//!   before the change and are placed again after it, in the order; so are the shells beside an object that the
//!   change takes out of the mesh or brings back. A moved object held before (or new) and after is a wall of no
//!   earlier shell: only the later shells beside it go. The work is that of these objects (K46).
//! - *A shell beside a change by its parts* (T1.26b of this repository; docs/mimari/yerinde-tasima.md "3."): with the
//!   envelope, a shell lifted only for its box meeting a changed object's is compared with the one it will have after
//!   the change part by part (`intersect::shell_parts`; a part is a facet of the object's posed surface). Only the
//!   facets of the parts that change leave the mesh; the others stay, and after the change the new shell's other facets
//!   are placed beside them (`recover::place_open_part`). Where the shell built then keeps less of the old one than
//!   stayed, or that placement fails, the facets that stayed leave too and the shell is placed whole, as ever: the
//!   shells are those of the whole placement. `World::set_shell_parts` turns it off.
//! - *A shell that cannot be placed* at the mode's level is tried with the cut triangles left out whole; if that
//!   fails too the object is out of the mesh at this change and is tried again at the next.
//! - *The shells are built before they are placed* (T1.17 of this repository; docs/mimari/zarf-compute.md "2."): a
//!   shell is a pure function of the object's surface, its walls and w, so the shells of a change are units of work
//!   (`ShellJob`) the caller may do on its threads (`ShellWork`; the core starts no thread). Each is built against the
//!   walls it has if every shell before it in the order is placed; they are placed one by one in the order, by this
//!   thread alone. When its turn comes a shell's walls are found again as ever: if they are not those it was built
//!   against (a shell before it beside it could not be placed, and is no wall), it is built again here, in the order.
//!   So are the tries after a failed placement. The shells beside a change that are built to compare them with those
//!   in the mesh are units too.
//! - *Own widths* (T6.23e; `World::set_gap_width`): an object may carry its own width of the envelope; the others
//!   take the mode's. Choosing a width by the camera is the caller's (K21, K23).
//! - *Solid walls* (K72, T6.23c2; `World::set_solid`): the components of a shell that lie inside a solid closed wall
//!   are left out (`intersect::outside_solid`). A shell with nothing left outside is empty: the object is placed with
//!   a gap and has nothing in the mesh.
//!
//! Not there yet (docs/mimari/yarik.md "14."): a contact of a held object is not kept apart from a crossing (the cell
//! that touches is left out too; T6.21d); the overlaps and contacts of a held object are not reported.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::error::MeshError;
use crate::inplace::{ShellMove, move_in_place, same_structure, shell_moves};
use crate::grid::{Point, SceneMap};
use crate::intersect::{Aabb, BoxIndex, Envelope, crosses, enveloped, gapped, meets, outside_solid, shell_parts};
use crate::mesh::{Layer, LayerOut, LayerSpace, Mesh, MeshWrite, Pool, TetId, VertexId, VertexKind};
use crate::ops::{Inserter, Remover};
use crate::recover::{Kept, Lifter, Placement, place_open, place_open_part};
use crate::surface::{Prepared, Surface};
use crate::unplace::{unplace, unplace_facets};

use super::{DEEP_STEINER, Stage, UnitPart, UnitProbe, Unmeshed, UpdateMode, World, local};

/// The rule of the entry that holds an object with a gap out of the arrangement (`World::unmeshed` does not show it
/// while the object's shell is in the mesh).
pub(super) const HELD: &str = "yarik";

/// The pool a shell's removal takes (`Mesh::pools`; T1.22 of this repository): tets, vertices, facets, segment ids. Its
/// removals free more than they take; a flip takes a tet before any is freed.
const LIFT_POOL: [usize; 4] = [16, 0, 0, 0];

/// The fewest units of a batch the world gives to its write work (`WriteWork`): one runs on the mesh.
const WRITE_APART: usize = 2;

/// The pool a shell's placement takes (`Mesh::pools`; T1.22 of this repository), from the shell built for it: tets,
/// vertices, facets and segment ids with room for the Steiner points of its recovery. Past the pool a slot is added
/// at the end of its array.
fn place_pool(built: &BuiltShell) -> [usize; 4] {
    let Some((_, shell)) = built else { return [16, 0, 0, 0] };
    let v = shell.vertices.len();
    [12 * v + 64, v + v / 2 + 16, shell.facets.len() + 4, 4 * shell.segments.len() + 64]
}

/// The level of the gap's boundary while the mode is off: the gaps of open input and of the objects it meets (K66;
/// docs/mimari/acik-yuzeyler.md "6.").
pub const OPEN_LEVEL: u32 = 2;

/// The envelope boundary of the gap mode (K68; docs/mimari/yarik-zarfi.md): the shell keeps clear of the envelope of
/// its walls at width w, given in world units and turned into grid units by the world's mapping when a shell is built.
/// The cut runs in chords and the kept part of each facet is triangulated as a whole (K72, T6.23c; for drawing it is
/// clipped by the input triangles, `intersect::drawn`); the other shapes are T6.22a's experiments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GapEnvelope {
    /// w in world units: finite and above 0.
    pub width: f64,
    pub chords: bool,
    pub per_facet: bool,
}

impl GapEnvelope {
    /// The envelope of K68 and K72 at a width in world units.
    pub fn new(width: f64) -> Self {
        GapEnvelope { width, chords: true, per_facet: true }
    }

    /// The settings of `intersect::enveloped` in a mapping: w in grid units, at least 1.
    pub fn in_grid(&self, map: &SceneMap) -> Envelope {
        let width = (self.width * map.scale).round().clamp(1.0, crate::grid::S as f64) as i64;
        Envelope { width, finer: 0, chords: self.chords, per_facet: self.per_facet }
    }
}

/// A prepared object with a surface that has an open boundary (K66).
pub(super) fn is_open(prepared: &[Prepared], o: u32) -> bool {
    prepared.get(o as usize).is_some_and(|p| p.surface.is_some() && p.report.open > 0)
}

/// Whether object x is held out of the arrangement (K62, K66): it is open, or an object before it in the order whose
/// box meets its box is open and meets it, or the mode is on and one crosses it. `boxes` holds the boxes of `prepared`.
pub(super) fn holds(level: Option<u32>, prepared: &[Prepared], boxes: &BoxIndex, x: u32, found: &mut Vec<u32>) -> bool {
    let surface = |o: u32| prepared.get(o as usize).and_then(|p| p.surface.as_ref());
    let (Some(sx), Some(bx)) = (surface(x), boxes.get(x).copied()) else { return false };
    if is_open(prepared, x) {
        return true;
    }
    found.clear();
    boxes.query(&bx, found);
    found.iter().any(|&w| {
        w < x && surface(w).is_some_and(|sw| if is_open(prepared, w) { meets(sx, sw) } else { level.is_some() && crosses(sx, sw) })
    })
}

/// The state of a world's gap mode.
#[derive(Default)]
pub(super) struct Gap {
    /// The level of the gap's boundary while the mode is on (`intersect::gapped`).
    pub level: Option<u32>,
    /// The envelope boundary instead of the cells while the mode is on (K68; `intersect::enveloped`).
    pub envelope: Option<GapEnvelope>,
    /// The objects held out of the arrangement: an object before them in the order crosses them.
    pub held: BTreeSet<u32>,
    /// The open surfaces in the mesh, by object; their placements are the world's.
    pub shells: BTreeMap<u32, Arc<Surface>>,
    /// The held objects whose shell the last change could not place, with the error.
    failed: BTreeMap<u32, MeshError>,
    /// The objects the next change looks at again whatever it moves: those whose shell could not be placed.
    dirty: BTreeSet<u32>,
    /// The objects out of the mesh for another reason than the gap when the shells were last built: no walls.
    out: BTreeSet<u32>,
    /// The next change looks at every object and places every shell again (the mode or its level changed).
    all: bool,
    /// The mesh was replaced (a rebuild, the scene points built anew): no shell is in it.
    pub stale: bool,
    /// The held set and the dirty set before the change in progress: what a failed change goes back to.
    before: Option<(BTreeSet<u32>, BTreeSet<u32>)>,
    /// The objects out of the mesh as a caller sees them: without the held ones whose shell is in the mesh.
    pub shown: Vec<Unmeshed>,
    /// The shells the last change took out of the mesh (and placed again), in the order they went (`World::gap_lifted`).
    lifted: Vec<u32>,
    /// The objects marked solid (K72): the part of a shell inside one of them is left out.
    solid: BTreeSet<u32>,
    /// The objects own widths of the envelope, in world units (T6.23e): their shells keep that far from their walls.
    widths: BTreeMap<u32, f64>,
    /// The shells partly out of the mesh in the change in progress (T1.26b of this repository): `gap_after` places
    /// the rest of each.
    parts: BTreeMap<u32, Parted>,
    /// The shells beside a change are placed whole only, as before T1.26b (`World::set_shell_parts`).
    whole_only: bool,
    /// The shells placed by their parts so far (`World::shell_part_counts`).
    part_counts: ShellPartCounts,
    /// The moved shells are not tried in place, as before T1.27 of this repository (`World::set_in_place`).
    no_moves: bool,
    /// The shells the change in progress moved in place, with their placements: these are kept aside till `gap_after`,
    /// so that the change sees none (as it sees none of a shell out of the mesh); a failed change takes the shells out
    /// (`gap_abort`).
    moved_in_place: Vec<(u32, Placement)>,
    /// The shells tried and moved in place so far (`World::in_place_counts`).
    in_place_counts: InPlaceCounts,
    /// The shells the change in progress built for a move in place that did not take place, with the walls they were
    /// built against: `gap_after` takes one where its walls are these (docs/mimari/yerinde-tasima-tasarim.md "2." 2).
    prebuilt: BTreeMap<u32, (Vec<u32>, Surface)>,
}

impl Gap {
    /// The state of a world without objects: the mode keeps its level and its settings.
    pub(super) fn reset(&mut self) {
        *self = Gap {
            level: self.level,
            envelope: self.envelope,
            whole_only: self.whole_only,
            part_counts: self.part_counts,
            no_moves: self.no_moves,
            in_place_counts: self.in_place_counts,
            ..Gap::default()
        };
    }
}

/// A shell partly out of the mesh (`Gap::parts`; docs/mimari/yerinde-tasima.md "3.3"): the shell and its placement
/// before the change, and the facets of that shell that stayed in the mesh, ascending.
struct Parted {
    old: Arc<Surface>,
    placement: Placement,
    stay: Vec<u32>,
}

/// How a shell partly out of the mesh is placed again (`World::part_plan`): the mesh facets of it that stayed, and
/// what the new shell keeps of them (the mesh vertex of each of its vertices and the mesh facet of each of its facets
/// that stayed), or None: the facets that stayed leave too and the shell is placed whole.
pub(super) struct PartPlan {
    stay: Vec<u32>,
    kept: Option<KeptIds>,
}

/// The mesh vertex of each vertex of a shell and the mesh facet of each of its facets in the mesh (`recover::Kept`).
type KeptIds = (Vec<Option<VertexId>>, Vec<Option<u32>>);

/// The shells beside the changes that were placed by their parts (T1.26b of this repository; `World::shell_part_counts`)
/// since the world was made: those partly taken out of the mesh, those of these placed by their parts, and those placed
/// whole after all (their facets that stayed left too: the fallback of docs/mimari/yerinde-tasima.md "3.7").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InPlaceCounts {
    /// Moved shells whose structure, places and scene points let them be tried (`inplace::shell_moves`).
    pub tried: u64,
    /// Those whose star stayed positive: moved in place.
    pub moved: u64,
}

/// The shells beside the changes that were placed by their parts (counts in `ShellPartCounts`; see below).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellPartCounts {
    pub lifted: u64,
    pub placed: u64,
    pub whole: u64,
}

/// A shell to build (`ShellJob`): an object's whole surface against its walls (their whole surfaces, in id order) with
/// the solid ones among them, and the envelope its shell keeps clear by.
#[derive(Clone)]
struct ShellUnit {
    object: u32,
    whole: Arc<Surface>,
    walls: Vec<u32>,
    surfaces: Vec<Arc<Surface>>,
    solid: Vec<Arc<Surface>>,
    envelope: Option<Envelope>,
}

impl ShellUnit {
    /// The shell at the first of `tries` from `start` that leaves something of the object (`BuiltShell`).
    fn build_from(&self, tries: &[Option<u32>], start: usize) -> BuiltShell {
        let walls: Vec<&Surface> = self.surfaces.iter().map(|s| &**s).collect();
        let solid: Vec<&Surface> = self.solid.iter().map(|s| &**s).collect();
        for (t, &l) in tries.iter().enumerate().skip(start) {
            let g = match (l, self.envelope) {
                (Some(l), _) => gapped(&self.whole, &walls, l),
                (None, Some(e)) => enveloped(&self.whole, &walls, &e),
                (None, None) => unreachable!("the envelope is tried only when it is set"),
            };
            if g.surface.triangles.is_empty() {
                continue;
            }
            // Inside solid walls only: an empty shell.
            let g = outside_solid(&self.whole, g, &solid);
            return Some((t, if g.surface.triangles.is_empty() { Surface::empty() } else { g.surface }));
        }
        None
    }
}

/// A shell built (`ShellJob::build`): the try it was built at (an index into the boundaries the world tries, the
/// envelope or a level first, then the cut triangles left out whole) and the shell, without the parts inside solid
/// walls (an empty surface if nothing is left outside them); None if no try leaves anything of the object.
pub type BuiltShell = Option<(usize, Surface)>;

/// The shells of a change as units of work (T1.17 of this repository; docs/mimari/zarf-compute.md "2."): each is a
/// pure function of an object's surface, its walls and the envelope, built alone on any thread; the results go back to
/// the world in the order of the units, which places them by itself. The core starts no thread (`ShellWork`).
pub struct ShellJob {
    tries: Vec<Option<u32>>,
    units: Vec<ShellUnit>,
}

impl ShellJob {
    /// The units: the shells to build.
    pub fn len(&self) -> usize {
        self.units.len()
    }

    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    /// The object whose shell unit i builds.
    pub fn object(&self, i: usize) -> u32 {
        self.units[i].object
    }

    /// A count that orders the units for the threads, the largest first: the triangles of the object and of its walls.
    /// It decides only which unit a free thread takes next, never what a unit builds (K4).
    pub fn weight(&self, i: usize) -> usize {
        let u = &self.units[i];
        u.whole.triangles.len() + u.surfaces.iter().map(|s| s.triangles.len()).sum::<usize>()
    }

    /// The shell of unit i.
    pub fn build(&self, i: usize) -> BuiltShell {
        self.units[i].build_from(&self.tries, 0)
    }

    /// Every shell on the calling thread, in order.
    pub fn build_all(&self) -> Vec<BuiltShell> {
        (0..self.len()).map(|i| self.build(i)).collect()
    }
}

/// Who builds the shells of a world's changes (T1.17 of this repository; `World::set_shell_work`): the units of a job
/// on any of the caller's threads, the results given back in the order of the units. A unit does not depend on the
/// thread that builds it, so the mesh does not either (K4). A world without one builds them on its calling thread.
pub trait ShellWork: Send + Sync {
    /// The shell of every unit of `job`, in their order.
    fn shells(&self, job: &ShellJob) -> Vec<BuiltShell>;
}

/// How the units of the gap mode's batches (a shell's removal, a shell's placement) run (T1.22 of this repository;
/// docs/mimari/ag-yazimi.md "3."): on the mesh, one after the other (a new world), or each on a layer over the mesh the
/// units before it left, committed into it once it ends (`mesh::Layer`; T1.22b's path, which gives the same mesh).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnitPath {
    #[default]
    Direct,
    Layered,
}

/// A thread's work areas for the units of the mesh's writing (`WriteJob::run`; T1.22c of this repository): the
/// layer's stamped slots and the workspaces of removal, insertion and of the free vertices taken out of the way. A
/// unit seeds them anew: it does not depend on the area it runs in.
pub struct WriteArea {
    space: LayerSpace,
    ins: Inserter,
    remover: Remover,
    lifter: Lifter,
}

impl Default for WriteArea {
    fn default() -> Self {
        Self { space: LayerSpace::default(), ins: Inserter::new(0), remover: Remover::new(0), lifter: Lifter::new(0) }
    }
}

/// A unit of a batch (`WriteJob`): a shell's removal (of all its facets, or of those not in `stay`), or a shell's
/// placement with its tries (by its parts with a plan); with its pool.
enum WriteUnit<'a> {
    Lift { x: u32, placement: &'a Placement, stay: Option<&'a [u32]>, pool: &'a Pool },
    Place { unit: &'a ShellUnit, first: &'a BuiltShell, plan: Option<&'a PartPlan>, start: TetId, pool: &'a Pool },
}

/// What a unit did on its layer (`WriteJob::run`): what it wrote and read, and its outcome.
pub struct UnitRun {
    out: LayerOut,
    done: Done,
}

impl UnitRun {
    /// What the unit wrote on its layer and read of the mesh.
    pub fn layer(&self) -> &LayerOut {
        &self.out
    }
}

/// A unit's outcome: a removal's residual vertices; a placement (`ShellPlaced`) with the free vertices it took out of
/// the way.
enum Done {
    Lift(Vec<VertexId>),
    Place(Box<ShellPlaced>, Vec<(VertexId, Point)>),
}

/// A shell's placement (`place_shell`): the placement and its shell, or the last try's error; the residual vertices of
/// the facets that stayed if they left after all; and how it went with the parts.
struct ShellPlaced {
    placed: Result<(Placement, Surface), MeshError>,
    residuals: Vec<VertexId>,
    parts: PartsWent,
}

/// How a shell's placement went with its parts: it had none in the mesh, it was placed by its parts, or its facets
/// that stayed left and it was placed whole.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PartsWent {
    None,
    Parts,
    Whole,
}

/// The units of a batch of the gap mode as work (T1.22c of this repository; docs/mimari/ag-yazimi.md "3.1"): each
/// runs on a layer over the mesh as it is before the batch's first unit, on any thread (`WriteWork`), and the world
/// commits them in their order. A unit whose reads a unit before it wrote, or that took what those left
/// (`LayerOut::late`), runs again over the mesh when its turn comes. The mesh is that of the units run one after the
/// other on the mesh (K4).
pub struct WriteJob<'a> {
    mesh: &'a Mesh,
    scene: &'a BTreeMap<VertexId, u32>,
    seed: u64,
    deep: bool,
    tries: &'a [Option<u32>],
    units: Vec<WriteUnit<'a>>,
}

impl WriteJob<'_> {
    /// The units.
    pub fn len(&self) -> usize {
        self.units.len()
    }

    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    /// A count that orders the units for the threads, the largest first: the triangles of the shell a unit places, the
    /// facets of the one it takes out. It decides only which unit a free thread takes next, never what a unit does (K4).
    pub fn weight(&self, i: usize) -> usize {
        match &self.units[i] {
            WriteUnit::Lift { placement, stay, .. } => placement.facets.len() - stay.map_or(0, <[u32]>::len),
            WriteUnit::Place { first, .. } => first.as_ref().map_or(0, |(_, s)| s.triangles.len()),
        }
    }

    /// The object of unit i: the one whose shell it takes out or places.
    pub fn object(&self, i: usize) -> u32 {
        match &self.units[i] {
            WriteUnit::Lift { x, .. } => *x,
            WriteUnit::Place { unit, .. } => unit.object,
        }
    }

    /// Unit i on a layer over the mesh, in a thread's work areas.
    pub fn run(&self, i: usize, area: &mut WriteArea) -> UnitRun {
        let scene = self.scene;
        let keep = |v: VertexId| scene.contains_key(&v);
        match self.units[i] {
            WriteUnit::Lift { x, placement, stay, pool } => {
                area.remover.reseed(self.seed);
                let mut layer = Layer::new(self.mesh, &mut area.space, pool.clone());
                let residuals = lift_unit(&mut layer, &mut area.remover, x, placement, stay, &keep);
                UnitRun { out: layer.finish(), done: Done::Lift(residuals) }
            }
            WriteUnit::Place { unit, first, plan, start, pool } => {
                area.ins.reseed(self.seed);
                area.lifter.reseed(self.seed);
                area.remover.reseed(self.seed);
                area.lifter.lifted.clear();
                let mut layer = Layer::new(self.mesh, &mut area.space, pool.clone());
                let mut tools = Tools { ins: &mut area.ins, lifter: &mut area.lifter, remover: &mut area.remover };
                let placed = place_shell(&mut layer, &mut tools, unit, first.clone(), plan, self.tries, start, self.deep, &keep, &mut |_| {});
                UnitRun { out: layer.finish(), done: Done::Place(Box::new(placed), std::mem::take(&mut area.lifter.lifted)) }
            }
        }
    }

    /// Every unit on the calling thread, in order.
    pub fn run_all(&self) -> Vec<UnitRun> {
        let mut area = WriteArea::default();
        (0..self.len()).map(|i| self.run(i, &mut area)).collect()
    }
}

/// Who runs the units of a world's batches on layers (T1.22c of this repository; `World::set_write_work`): every unit
/// of a job, on any of the caller's threads, the runs given back in the order of the units. A run does not depend on
/// the thread, so the mesh does not either (K4). A world without one runs its units on the mesh itself.
pub trait WriteWork: Send + Sync {
    /// The run of every unit of `job`, in their order.
    fn runs(&self, job: &WriteJob) -> Vec<UnitRun>;
}

/// How many units the batches ran on layers and how many of those ran again over the mesh (`World::write_counts`): the
/// conflicts of T1.22c (docs/mimari/ag-yazimi.md "3.6"). `again` counts the units whose reads a unit before them wrote,
/// `late` those that took what the units before them left; a unit both is counted late.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteCounts {
    pub units: u64,
    pub again: u64,
    pub late: u64,
}

/// What the units committed so far in a batch wrote (T1.22c of this repository): a later unit that read any of it runs
/// again. The tets and vertices carry the batch's stamp.
#[derive(Debug, Default)]
pub(super) struct Written {
    stamp: u32,
    tets: Vec<u32>,
    vertices: Vec<u32>,
    facets: BTreeSet<u32>,
    segments: BTreeSet<(VertexId, VertexId)>,
    owners: BTreeSet<VertexId>,
    deep: BTreeSet<VertexId>,
    open: BTreeSet<u32>,
    owner_sets: BTreeSet<u32>,
}

impl WriteCounts {
    /// Counts a unit's run on a layer; true if it may be committed: it took nothing the units before it left, its
    /// reads meet none of their writes and what it ran is still its unit (not `stale`).
    fn commits(&mut self, written: &Written, out: &LayerOut, stale: bool) -> bool {
        self.units += 1;
        if out.late {
            self.late += 1;
            return false;
        }
        if stale || written.meets(out) {
            self.again += 1;
            return false;
        }
        true
    }
}

impl Written {
    /// A new batch: nothing written.
    fn begin(&mut self) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.tets.iter_mut().chain(&mut self.vertices).for_each(|s| *s = 0);
            self.stamp = 1;
        }
        self.facets.clear();
        self.segments.clear();
        self.owners.clear();
        self.deep.clear();
        self.open.clear();
        self.owner_sets.clear();
    }

    fn mark(stamps: &mut Vec<u32>, stamp: u32, i: usize) {
        if stamps.len() <= i {
            stamps.resize((i + 1).max(stamps.len() + stamps.len() / 8), 0);
        }
        stamps[i] = stamp;
    }

    /// The writes of a committed unit; the owner sets it counted may be freed.
    fn add(&mut self, out: &LayerOut) {
        for t in out.written_tets() {
            Self::mark(&mut self.tets, self.stamp, t as usize);
        }
        for v in out.written_vertices() {
            Self::mark(&mut self.vertices, self.stamp, v as usize);
        }
        self.facets.extend(out.written_facets());
        self.segments.extend(out.written_segments());
        self.owners.extend(out.written_owners());
        self.deep.extend(out.written_deep());
        self.open.extend(out.written_open());
        self.owner_sets.extend(out.written_owner_sets().chain(out.counted_owner_sets()));
    }

    /// Whether a unit read what the units committed before it wrote.
    fn meets(&self, out: &LayerOut) -> bool {
        let marked = |stamps: &Vec<u32>, i: u32| stamps.get(i as usize) == Some(&self.stamp);
        out.tet_reads.iter().any(|&t| marked(&self.tets, t))
            || out.vertex_reads.iter().any(|&v| marked(&self.vertices, v))
            || !out.facet_reads.is_disjoint(&self.facets)
            || !out.segment_reads.is_disjoint(&self.segments)
            || !out.owner_reads.is_disjoint(&self.owners)
            || !out.deep_reads.is_disjoint(&self.deep)
            || !out.open_reads.is_disjoint(&self.open)
            || !out.owner_set_reads.is_disjoint(&self.owner_sets)
    }
}

/// Whose list of objects out of the mesh a change writes (`World::gap_after`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reported {
    Step,
    Change,
    Neither,
}

impl World {
    /// Turns the gap mode on with a level of the gap's boundary (0: the cut triangles are left out whole; d up to 16:
    /// the cells of their midpoint lattice at level d that meet a wall are), changes its level, or turns it off
    /// (docs/mimari/yarik.md "14."; K62). A new world has it off. Open input and the later objects it meets have a gap
    /// whether the mode is on or off: at the mode's level, or at `OPEN_LEVEL` while it is off (K66). Every object is
    /// looked at again and the objects whose state changes are placed again: an explicit call, proportional to the
    /// scene. Fails only as a change that cannot be carried out at all does (never expected); then nothing changes.
    pub fn set_gap(&mut self, level: Option<u32>) -> Result<(), MeshError> {
        self.set_gap_mode(level, self.gap.envelope)
    }

    /// The envelope boundary at its settings while the mode is on (K68; docs/mimari/yarik-zarfi.md), or None for the
    /// cells of `set_gap`'s level (a new world). A shell the envelope cannot place is tried with the cut triangles
    /// left out whole. With the mode on every object is looked at again, as `set_gap` does; with it off the setting
    /// waits for the mode. Fails with `yarik-zarfi` for a width that is not finite and above 0.
    pub fn set_gap_envelope(&mut self, envelope: Option<GapEnvelope>) -> Result<(), MeshError> {
        self.set_gap_mode(self.gap.level, envelope)
    }

    /// The mode's level and boundary at once (`set_gap`, `set_gap_envelope`): the shells are placed again once.
    pub fn set_gap_mode(&mut self, level: Option<u32>, envelope: Option<GapEnvelope>) -> Result<(), MeshError> {
        if let Some(e) = envelope.filter(|e| !(e.width.is_finite() && e.width > 0.0)) {
            return Err(MeshError::new("yarik-zarfi", format!("the width of the gap's envelope is {}: it must be finite and above 0", e.width)));
        }
        let level = level.map(|l| l.min(crate::grid::MAX_DEPTH));
        if level == self.gap.level && envelope == self.gap.envelope {
            return Ok(());
        }
        let old = (std::mem::replace(&mut self.gap.level, level), std::mem::replace(&mut self.gap.envelope, envelope));
        if old.0.is_none() && level.is_none() {
            // The mode stays off: the envelope waits for it.
            return Ok(());
        }
        self.gap_again(|gap| (gap.level, gap.envelope) = old)
    }

    /// The envelope boundary of the mode, or None for the cells.
    pub fn gap_envelope(&self) -> Option<GapEnvelope> {
        self.gap.envelope
    }

    /// Every object looked at again and every shell placed again after a change of the mode's settings; on a failure
    /// `undo` puts the settings back.
    fn gap_again(&mut self, undo: impl FnOnce(&mut Gap)) -> Result<(), MeshError> {
        self.gap.all = true;
        let forced = std::mem::take(&mut self.forced);
        let mut prepared = std::mem::take(&mut self.prepared);
        let mut out = self.unmeshed.clone();
        let freed = self.gap_before(&prepared, &[], &[], &mut out, "the gap mode");
        let mut path = self.path();
        let done = self.full(&prepared, &[], &freed, out, forced, "the gap mode", &mut path);
        std::mem::swap(&mut self.prepared, &mut prepared);
        match done {
            Ok(built) => {
                self.commit(built);
                self.gap_after(Reported::Neither);
                Ok(())
            }
            Err(e) => {
                undo(&mut self.gap);
                self.gap_abort();
                self.gap_after(Reported::Neither);
                Err(e)
            }
        }
    }

    /// The level of the gap mode, or None while it is off.
    pub fn gap(&self) -> Option<u32> {
        self.gap.level
    }

    /// The objects placed with a gap now, ascending: their shells are in the mesh (`representation`); a shell inside
    /// solid walls is empty.
    pub fn gapped(&self) -> Vec<u32> {
        self.gap.shells.keys().copied().collect()
    }

    /// Marks objects solid or not (K72, T6.23c2; docs/mimari/yarik-zarfi.md "14.5"): the components of a shell that lie
    /// inside a solid closed wall are left out, so an eye inside the wall does not see them; an unmarked wall is hollow
    /// and its inside clear (K26). A new object is not solid; an open one is never a solid wall. Only the shells whose
    /// boxes meet the box of an object whose mark changes are built again, each once (K46): a scene marks its walls in
    /// one call. Fails with `nesne-yok` for an unknown or removed object; then nothing changes.
    pub fn set_solid(&mut self, objects: &[u32], solid: bool) -> Result<(), MeshError> {
        for &o in objects {
            let Some(object) = self.objects.get(o as usize) else {
                return Err(MeshError::new("nesne-yok", format!("-: object {o} is not in the world ({} objects)", self.objects.len())));
            };
            if self.removed[o as usize] {
                return Err(MeshError::new("nesne-yok", format!("{}: object {o} is removed", object.name)));
            }
        }
        let changed: Vec<u32> = objects.iter().copied().filter(|o| self.gap.solid.contains(o) != solid).collect();
        if changed.is_empty() {
            return Ok(());
        }
        let mut lift: BTreeSet<u32> = BTreeSet::new();
        let mut found = Vec::new();
        for &o in &changed {
            if solid {
                self.gap.solid.insert(o);
            } else {
                self.gap.solid.remove(&o);
            }
            if let Some(b) = self.boxes.get(o).copied() {
                found.clear();
                self.boxes.query(&b, &mut found);
                lift.extend(found.iter().filter(|&&x| x != o && self.gap.shells.contains_key(&x)));
            }
        }
        self.gap.lifted.clear();
        self.gap_lifts(&lift.into_iter().collect::<Vec<u32>>(), &BTreeMap::new());
        self.gap_after(Reported::Neither);
        Ok(())
    }

    /// Whether object o is marked solid (`set_solid`).
    pub fn is_solid(&self, o: u32) -> bool {
        self.gap.solid.contains(&o)
    }

    /// The objects marked solid, ascending.
    pub fn solid(&self) -> Vec<u32> {
        self.gap.solid.iter().copied().collect()
    }

    /// A removed object is no longer solid and has no own width.
    pub(super) fn gap_removed(&mut self, o: u32) {
        self.gap.solid.remove(&o);
        self.gap.widths.remove(&o);
    }

    /// Gives object o its own width of the envelope in world units, or the mode's again with None (T6.23e;
    /// docs/mimari/yarik-zarfi.md "14.7"): its shell keeps that far from its walls while the mode is on with the
    /// envelope. Only its own shell is built again (K46); with the mode off or on the cells the width waits. Choosing
    /// a width by the camera is the caller's. Fails with `nesne-yok` for an unknown or removed object and with
    /// `yarik-zarfi` for a width that is not finite and above 0; then nothing changes.
    pub fn set_gap_width(&mut self, o: u32, width: Option<f64>) -> Result<(), MeshError> {
        let Some(object) = self.objects.get(o as usize) else {
            return Err(MeshError::new("nesne-yok", format!("-: object {o} is not in the world ({} objects)", self.objects.len())));
        };
        if self.removed[o as usize] {
            return Err(MeshError::new("nesne-yok", format!("{}: object {o} is removed", object.name)));
        }
        if let Some(w) = width.filter(|w| !(w.is_finite() && *w > 0.0)) {
            return Err(MeshError::new("yarik-zarfi", format!("{}: the width of its envelope is {w}: it must be finite and above 0", object.name)));
        }
        if width == self.gap.widths.get(&o).copied() {
            return Ok(());
        }
        let before = self.shell_envelope(o);
        match width {
            Some(w) => self.gap.widths.insert(o, w),
            None => self.gap.widths.remove(&o),
        };
        self.gap.lifted.clear();
        if self.shell_envelope(o) != before && self.gap.shells.contains_key(&o) {
            self.gap_lifts(&[o], &BTreeMap::new());
            self.gap_after(Reported::Neither);
        }
        Ok(())
    }

    /// The own width of object o's envelope in world units, if it has one (`set_gap_width`).
    pub fn gap_width(&self, o: u32) -> Option<f64> {
        self.gap.widths.get(&o).copied()
    }

    /// The envelope object o's shell keeps clear of its walls by, in grid units, while the mode is on with the
    /// envelope: its own width or the mode's (T6.23e).
    pub fn shell_envelope(&self, o: u32) -> Option<Envelope> {
        let e = self.gap.envelope.filter(|_| self.gap.level.is_some())?;
        let e = GapEnvelope { width: self.gap.widths.get(&o).copied().unwrap_or(e.width), ..e };
        self.map.as_ref().map(|map| e.in_grid(map))
    }

    /// Whether the shells beside a change are placed by their parts from now on (T1.26b of this repository;
    /// docs/mimari/yerinde-tasima.md "3."): on in a new world, with the envelope only. Off, every shell beside a change
    /// that changes leaves the mesh whole and is placed whole, as before T1.26b. The shells, the representations and
    /// the objects out of the mesh are the same either way; the mesh is not.
    pub fn set_shell_parts(&mut self, on: bool) {
        self.gap.whole_only = !on;
    }

    /// Whether the moved shells are tried in place from now on (T1.27 of this repository;
    /// docs/mimari/yerinde-tasima-tasarim.md): on in a new world. With the envelope, in the local mode, a moved object
    /// held with its shell before and after a step whose structure stays moves its shell's points in place if the star
    /// stays positive (`inplace`); else the shell leaves and is placed again, as ever. The shells, representations and
    /// objects out of the mesh are the same either way; the mesh is not.
    pub fn set_in_place(&mut self, on: bool) {
        self.gap.no_moves = !on;
    }

    /// How many shells were tried and moved in place since the world was made (`InPlaceCounts`).
    pub fn in_place_counts(&self) -> InPlaceCounts {
        self.gap.in_place_counts
    }

    /// The objects whose shells are partly in the mesh in the change in progress, ascending (`local::Input::parted`).
    pub(super) fn gap_parted(&self) -> Vec<u32> {
        self.gap.parts.keys().copied().collect()
    }

    /// The shells partly in the mesh that the change took out whole (`local::Done::parted_out`; T1.26b,
    /// docs/mimari/yerinde-tasima.md "3.7"): nothing of them is in the mesh now, and `gap_after` places them whole.
    pub(super) fn gap_parted_out(&mut self, out: &[u32]) {
        for &x in out {
            if self.gap.parts.remove(&x).is_some() {
                self.placements[x as usize] = Placement::none(x);
                self.filled.mesh.set_open(x, false);
                self.gap.part_counts.whole += 1;
            }
        }
    }

    /// How many shells beside the changes were placed by their parts since the world was made (`ShellPartCounts`).
    pub fn shell_part_counts(&self) -> ShellPartCounts {
        self.gap.part_counts
    }

    /// How the units of the gap mode's batches run from now on (T1.22 of this repository; `UnitPath`). The mesh is the
    /// same either way.
    pub fn set_unit_path(&mut self, path: UnitPath) {
        self.unit_path = path;
    }

    /// Who runs the units of the gap mode's batches on layers from now on (T1.22c of this repository; `WriteWork`), or
    /// None: on the mesh itself (a new world; `set_unit_path`). The mesh is the same either way (K4).
    pub fn set_write_work(&mut self, work: Option<Arc<dyn WriteWork>>) {
        self.write_work = work;
    }

    /// How many units ran on layers and how many of those ran again over the mesh, since the world was made
    /// (`WriteCounts`).
    pub fn write_counts(&self) -> WriteCounts {
        self.write_counts
    }

    /// Who builds the shells of the changes from now on (T1.17 of this repository; `ShellWork`), or the calling thread
    /// alone with None (a new world). The mesh is the same either way (K4).
    pub fn set_shell_work(&mut self, work: Option<Arc<dyn ShellWork>>) {
        self.shell_work = work;
    }

    /// The shells of a job: by the world's `ShellWork`, or on this thread.
    fn build_shells(&self, job: &ShellJob) -> Vec<BuiltShell> {
        match &self.shell_work {
            Some(work) if !job.is_empty() => {
                let built = work.shells(job);
                assert_eq!(built.len(), job.len(), "the shell work gives back a shell for every unit");
                built
            }
            _ => job.build_all(),
        }
    }

    /// The shells the last step or object change took out of the mesh before it and placed again after it, in the
    /// order they went (the measurement of T6.23a; docs/mimari/yarik-zarfi.md "14.4"). A rebuild takes none out.
    pub fn gap_lifted(&self) -> &[u32] {
        &self.gap.lifted
    }

    /// The part of the gap mode before a change (`self.boxes` holds the boxes of `prepared`; `moved` are the objects
    /// whose prepared surfaces changed, `old_boxes` the boxes they had): the objects the change may turn are looked
    /// at, the shells that it makes stale leave the mesh, and `out` gets the held objects of the state after it (and
    /// loses those no longer held). Returns the boxes the shells left, for the change to try the scene points there
    /// again.
    pub(super) fn gap_before(&mut self, prepared: &[Prepared], moved: &[u32], old_boxes: &[(u32, Aabb)], out: &mut Vec<Unmeshed>, when: &str) -> Vec<(u32, Aabb)> {
        self.gap_before_step(prepared, moved, old_boxes, out, when, &[])
    }

    /// `gap_before` for a step, with the surfaces the moved objects had before it (`old`): their shells may move in
    /// place (T1.27; `World::set_in_place`).
    pub(super) fn gap_before_step(
        &mut self,
        prepared: &[Prepared],
        moved: &[u32],
        old_boxes: &[(u32, Aabb)],
        out: &mut Vec<Unmeshed>,
        when: &str,
        old: &[(u32, Arc<Surface>)],
    ) -> Vec<(u32, Aabb)> {
        debug_assert!(self.gap.moved_in_place.is_empty(), "the shells moved in place get their placements back after each change");
        self.gap.prebuilt.clear();
        let all = std::mem::take(&mut self.gap.all);
        self.gap.lifted.clear();
        // With the mode off and nothing held the world has no open object: only a new or moved open one adds work.
        if !all && self.gap.level.is_none() && self.gap.held.is_empty() && !moved.iter().any(|&m| is_open(prepared, m)) {
            return Vec::new();
        }
        self.tell(Stage::Holds);
        let old_box = |o: u32| old_boxes.iter().find(|(x, _)| *x == o).map(|(_, b)| *b);
        let mut found: Vec<u32> = Vec::new();
        // The objects to look at: those moved or left dirty and the ones whose boxes meet theirs, before or after.
        let dirty = std::mem::take(&mut self.gap.dirty);
        let mut look: BTreeSet<u32> = if all { (0..prepared.len() as u32).collect() } else { moved.iter().chain(&dirty).copied().collect() };
        if !all {
            for &m in moved {
                for b in [self.boxes.get(m).copied(), old_box(m)].into_iter().flatten() {
                    found.clear();
                    self.boxes.query(&b, &mut found);
                    look.extend(&found);
                }
            }
        }
        // The state of each (`holds`).
        let mut held = self.gap.held.clone();
        let mut turned: Vec<u32> = Vec::new();
        for &x in &look {
            let now = holds(self.gap.level, prepared, &self.boxes, x, &mut found);
            if now != held.contains(&x) {
                turned.push(x);
                if now {
                    held.insert(x);
                } else {
                    held.remove(&x);
                }
            }
        }
        // The objects out of the mesh that the change tries again (a step does): a shell in their way would keep them
        // out, and one that comes back is a wall.
        let retried: Vec<u32> = self.unmeshed.iter().filter(|u| u.error.rule != HELD && out.iter().all(|v| v.object != u.object)).map(|u| u.object).collect();
        // The shells that go: of the objects moved, turned, dirty or tried again, and of those whose boxes meet one of
        // these. A moved object that is held before the change (or is new) and after it is a wall of no shell before
        // it in the order: of those near it only the later shells go (K66: a box that moves on the ground rewrites
        // itself, not the ground).
        let mut lift: BTreeSet<u32> = BTreeSet::new();
        // The shells beside the change that leave by their parts: the facets of each that stay (T1.26b).
        let mut parts: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        if all {
            lift.extend(self.gap.shells.keys());
        } else {
            for &c in moved.iter().chain(&turned).chain(&dirty).chain(&retried) {
                lift.insert(c);
                let new = c as usize >= self.objects.len();
                let stays = moved.contains(&c) && held.contains(&c) && (new || self.gap.held.contains(&c));
                for b in [self.boxes.get(c).copied(), old_box(c)].into_iter().flatten() {
                    found.clear();
                    self.boxes.query(&b, &mut found);
                    lift.extend(found.iter().filter(|&&y| !stays || y > c));
                }
            }
            lift.retain(|x| self.gap.shells.contains_key(x));
            // A shell lifted only for its box meeting the box of a changed object stays where its shell after the
            // change is the one in the mesh (T6.23d; docs/mimari/yarik-zarfi.md "14.4"): built now, with the poses after.
            let own: BTreeSet<u32> = moved.iter().chain(&turned).chain(&dirty).chain(&retried).copied().collect();
            let beside: Vec<u32> = lift.iter().copied().filter(|x| !own.contains(x) && held.contains(x)).collect();
            let job = self.shells_after(prepared, &beside, &held, out);
            // By its parts (T1.26b; docs/mimari/yerinde-tasima.md "3.2"): with the envelope, the facets of the parts
            // of a shell that do not change stay in the mesh.
            let by_parts = !self.gap.whole_only && job.tries.first() == Some(&None);
            for (i, after) in self.build_shells(&job).into_iter().enumerate() {
                let x = job.object(i);
                let Some((_, shell)) = after else { continue };
                let old = &self.gap.shells[&x];
                if shell == **old {
                    lift.remove(&x);
                    continue;
                }
                if by_parts && !shell.triangles.is_empty() && !self.placements[x as usize].facets.is_empty() {
                    let whole = prepared[x as usize].surface.as_deref().expect("a held object has a surface");
                    let diff = shell_parts(whole, old, &shell);
                    if !diff.none_kept() {
                        parts.insert(x, diff.stay);
                    }
                }
            }
        }
        // The moved shells tried in place (T1.27; docs/mimari/yerinde-tasima-tasarim.md "2."): their shells at the new
        // poses are built now; they leave the batch, and move once the other shells of the step are out.
        let trying = if all { Vec::new() } else { self.in_place_trials(prepared, moved, &turned, &dirty, &retried, &held, out, old) };
        for (x, ..) in &trying {
            lift.remove(x);
        }
        self.tell(Stage::Removal);
        let lift: Vec<u32> = lift.into_iter().collect();
        self.gap_lifts(&lift, &parts);
        for (x, shell, moves, walls) in trying {
            tell_unit(&mut self.unit_probe, UnitPart::Move(x));
            let done = move_in_place(&mut self.filled.mesh, x, &moves);
            tell_unit(&mut self.unit_probe, UnitPart::Done);
            match done {
                Ok(()) => {
                    self.gap.shells.insert(x, Arc::new(shell));
                    let placement = std::mem::replace(&mut self.placements[x as usize], Placement::none(x));
                    self.gap.moved_in_place.push((x, placement));
                    self.gap.in_place_counts.moved += 1;
                }
                // The star turned: the shell leaves and is placed again, as ever, with the shell built now.
                Err(_) => {
                    self.gap.prebuilt.insert(x, (walls, shell));
                    self.gap_lifts(&[x], &BTreeMap::new());
                }
            }
        }
        let freed = lift.iter().filter(|x| !moved.contains(x)).filter_map(|&x| Some((x, *self.boxes.get(x)?))).collect();
        // The held objects are out of the arrangement of the change, whatever kept one of them out of the mesh before:
        // it was intersected with the objects it crosses then.
        out.retain(|u| u.error.rule != HELD && !held.contains(&u.object));
        for &x in &held {
            let name = self.objects.get(x as usize).map_or("-", |o| o.name.as_str());
            out.push(Unmeshed { object: x, error: MeshError::new(HELD, format!("{name}: {when}: held out of the arrangement, placed with a gap")) });
        }
        out.sort_by_key(|u| u.object);
        self.gap.before = Some((std::mem::replace(&mut self.gap.held, held), dirty));
        freed
    }

    /// Takes the shells of `objects` out of the mesh, in their order (`gap_lift`), each a unit of the mesh's writing
    /// (T1.22 of this repository; docs/mimari/ag-yazimi.md "3."): with its own pool of slots, handed out before the
    /// first, and its walks seeded anew, so that it does not depend on the units before it. A shell in `parts` leaves
    /// by its parts (T1.26b): the facets of it listed there stay in the mesh, and `Gap::parts` holds it until
    /// `gap_after` places the rest.
    fn gap_lifts(&mut self, objects: &[u32], parts: &BTreeMap<u32, Vec<u32>>) {
        if objects.is_empty() {
            return;
        }
        let pools = self.filled.mesh.pools(&vec![LIFT_POOL; objects.len()]);
        // The mesh facets that stay of each shell leaving by its parts.
        let stays: Vec<Option<Vec<u32>>> =
            objects.iter().map(|x| parts.get(x).map(|stay| stay.iter().map(|&f| self.placements[*x as usize].facets[f as usize]).collect())).collect();
        // With the world's write work, every unit first runs on a layer over the mesh as it is now (T1.22c).
        let mut runs = self.write_work.clone().filter(|_| objects.len() >= WRITE_APART).map(|work| {
            let units = objects
                .iter()
                .zip(&pools)
                .zip(&stays)
                .map(|((&x, pool), stay)| WriteUnit::Lift { x, placement: &self.placements[x as usize], stay: stay.as_deref(), pool })
                .collect();
            let job = WriteJob { mesh: &self.filled.mesh, scene: &self.filled.vertex_scene, seed: self.seed, deep: self.deep_rung, tries: &[], units };
            let runs = work.runs(&job);
            assert_eq!(runs.len(), job.len(), "the write work gives back a run for every unit");
            runs.into_iter()
        });
        self.written.begin();
        let mut remover = Remover::new(self.seed);
        let mut left = Vec::with_capacity(objects.len());
        for ((&x, pool), stay) in objects.iter().zip(pools).zip(&stays) {
            tell_unit(&mut self.unit_probe, UnitPart::Lift(x));
            // The object stays held: `gap_after` gives it a shell again.
            remover.reseed(self.seed);
            let placement = std::mem::replace(&mut self.placements[x as usize], Placement::none(x));
            let stay = stay.as_deref();
            let scene = &self.filled.vertex_scene;
            let keep = |v: VertexId| scene.contains_key(&v);
            let run = runs.as_mut().map(|r| r.next().expect("a run for every unit"));
            let ran = run.is_some();
            let residuals = match run.filter(|r| self.write_counts.commits(&self.written, &r.out, false)) {
                Some(UnitRun { out, done: Done::Lift(residuals) }) => {
                    self.written.add(&out);
                    left.push(self.filled.mesh.commit_layer(out));
                    residuals
                }
                _ if ran || self.unit_path == UnitPath::Layered => {
                    // Again over the mesh as it is now: on a layer, to know what it writes.
                    let mut layer = Layer::new(&self.filled.mesh, &mut self.layer_space, pool);
                    let residuals = lift_unit(&mut layer, &mut remover, x, &placement, stay, &keep);
                    let out = layer.finish();
                    self.written.add(&out);
                    left.push(self.filled.mesh.commit_layer(out));
                    residuals
                }
                _ => {
                    let lists = self.filled.mesh.unit_begin(pool);
                    let residuals = lift_unit(&mut self.filled.mesh, &mut remover, x, &placement, stay, &keep);
                    left.push(self.filled.mesh.unit_end(lists));
                    residuals
                }
            };
            self.residuals.extend(residuals);
            let old = self.gap.shells.remove(&x);
            if let (Some(stay), Some(old)) = (parts.get(&x), old) {
                // What stays in the mesh is the shell's placement till `gap_after` (a walk may start at its vertices).
                let mut held: Vec<u32> = stay.iter().flat_map(|&f| old.facets[f as usize].triangles.iter().flat_map(|&t| old.triangles[t as usize])).collect();
                held.sort_unstable();
                held.dedup();
                let vertices = held.iter().map(|&v| placement.vertices[v as usize]).collect();
                let facets = stay.iter().map(|&f| placement.facets[f as usize]).collect();
                self.placements[x as usize] = Placement { vertices, facets, ..Placement::none(x) };
                self.gap.parts.insert(x, Parted { old, placement, stay: stay.clone() });
                self.gap.part_counts.lifted += 1;
            }
            self.gap.lifted.push(x);
            tell_unit(&mut self.unit_probe, UnitPart::Done);
        }
        self.filled.mesh.pools_return(left);
    }

    /// The change in progress failed and nothing of it stays: the held objects are those before it. The shells it
    /// lifted are placed again by `gap_after`.
    pub(super) fn gap_abort(&mut self) {
        if let Some((held, dirty)) = self.gap.before.take() {
            self.gap.held = held;
            self.gap.dirty.extend(dirty);
        }
        // The shells built for the poses the step does not take are none of the change's.
        self.gap.prebuilt.clear();
        // A shell moved in place is at the pose the step does not take: it leaves, and is placed again at the old one.
        let moved: Vec<u32> = std::mem::take(&mut self.gap.moved_in_place).into_iter().map(|(x, p)| {
            self.placements[x as usize] = p;
            x
        }).collect();
        if !moved.is_empty() {
            self.gap_lifts(&moved, &BTreeMap::new());
        }
    }

    /// The part of the gap mode after a change: every held object without a shell in the mesh gets one, in the order
    /// (`gapped` against its walls, placed as an open object among what the mesh holds); the scene points taken out
    /// of the way go back in. `reported` says whose list of the objects out of the mesh the change wrote.
    pub(super) fn gap_after(&mut self, reported: Reported) {
        self.gap.before = None;
        // The shells moved in place get their placements back, unless the mesh is another one now (T1.27).
        let moved = std::mem::take(&mut self.gap.moved_in_place);
        if !self.gap.stale {
            for (x, p) in moved {
                self.placements[x as usize] = p;
            }
        }
        if self.gap.level.is_none() && self.gap.held.is_empty() && self.gap.shells.is_empty() && self.gap.parts.is_empty() {
            self.gap.stale = false;
            return;
        }
        if std::mem::take(&mut self.gap.stale) {
            // The mesh is another one: no shell is in it, and a placement of one names nothing in it.
            for &x in self.gap.shells.keys() {
                if let Some(p) = self.placements.get_mut(x as usize) {
                    *p = Placement::none(x);
                }
            }
            for &x in self.gap.parts.keys() {
                if let Some(p) = self.placements.get_mut(x as usize) {
                    *p = Placement::none(x);
                }
            }
            self.gap.shells.clear();
            self.gap.parts.clear();
            self.gap.lifted.clear();
            self.filled.mesh.open_objects.clear();
        }
        let mut found: Vec<u32> = Vec::new();
        // An object that left the mesh at this change is a wall no longer, and one that came back is one now: the
        // shells whose boxes meet theirs are built again.
        let out: BTreeSet<u32> = self.unmeshed.iter().filter(|u| u.error.rule != HELD).map(|u| u.object).collect();
        let mut again: BTreeSet<u32> = BTreeSet::new();
        for &w in out.symmetric_difference(&self.gap.out) {
            if let Some(b) = self.boxes.get(w).copied() {
                found.clear();
                self.boxes.query(&b, &mut found);
                again.extend(found.iter().filter(|x| self.gap.shells.contains_key(x)));
            }
        }
        self.gap.out = out;
        let relifted = !again.is_empty();
        if relifted {
            self.tell(Stage::Removal);
            self.gap_lifts(&again.iter().copied().collect::<Vec<u32>>(), &BTreeMap::new());
        }
        let todo: Vec<u32> = self.gap.held.iter().copied().filter(|x| !self.gap.shells.contains_key(x)).collect();
        self.gap.failed.clear();
        if !todo.is_empty() || relifted {
            let mut ins = Inserter::new(self.seed);
            let mut lifter = Lifter::new(self.seed);
            let tries = self.shell_tries();
            // The shells are built first, as units of work (T1.17). An object with a shell is a wall with its whole
            // surface if it is before x in the order (one after x keeps clear of x itself); one in `todo` before x is
            // taken to have one, as it has once placed. An object that is out of the mesh is no wall: a held one whose
            // shell could not be placed is listed there too.
            self.tell(Stage::Build);
            let units: Vec<ShellUnit> = todo
                .iter()
                .filter(|&&x| self.boxes.get(x).is_some())
                .filter_map(|&x| {
                    let is_wall = |w: u32| if self.gap.shells.contains_key(&w) || todo.binary_search(&w).is_ok() { w < x } else { self.unmeshed.binary_search_by_key(&w, |u| u.object).is_err() };
                    self.shell_unit(&self.prepared, x, is_wall)
                })
                .collect();
            let job = ShellJob { tries, units };
            // A shell built for a move in place that did not take place is taken where its walls are these (T1.27).
            let prebuilt = std::mem::take(&mut self.gap.prebuilt);
            let reused: Vec<Option<BuiltShell>> =
                job.units.iter().map(|u| prebuilt.get(&u.object).filter(|(walls, _)| *walls == u.walls).map(|(_, shell)| Some((0, shell.clone())))).collect();
            let built = if reused.iter().all(Option::is_none) {
                self.build_shells(&job)
            } else {
                let rest = ShellJob { tries: job.tries.clone(), units: job.units.iter().zip(&reused).filter(|(_, r)| r.is_none()).map(|(u, _)| u.clone()).collect() };
                let mut fresh = self.build_shells(&rest).into_iter();
                reused.into_iter().map(|r| r.unwrap_or_else(|| fresh.next().expect("a shell for every unit"))).collect()
            };
            // A shell partly in the mesh without a unit (never expected: it stays held) leaves whole.
            let orphans: Vec<u32> = self.gap.parts.keys().copied().filter(|&x| job.units.iter().all(|u| u.object != x)).collect();
            if !orphans.is_empty() {
                self.gap.parts.retain(|x, _| !orphans.contains(x));
                self.gap_lifts(&orphans, &BTreeMap::new());
            }
            // How each shell partly in the mesh is placed again (T1.26b): by the shell built for it.
            let plans: Vec<Option<PartPlan>> = job.units.iter().zip(&built).map(|(u, first)| self.part_plan(u.object, first)).collect();
            // Each placement is a unit of the mesh's writing (T1.22 of this repository; docs/mimari/ag-yazimi.md
            // "3."): its pool of slots and the tet its first walk starts from are those of the mesh before the first,
            // and its walks are seeded anew, so that it does not depend on the units before it.
            let fallback = crate::ops::default_hint(&self.filled.mesh);
            let starts: Vec<TetId> = job.units.iter().map(|u| self.near_start(u.object).unwrap_or(fallback)).collect();
            let sizes: Vec<[usize; 4]> = built.iter().map(place_pool).collect();
            let pools = self.filled.mesh.pools(&sizes);
            // With the world's write work, every unit first runs on a layer over the mesh as it is now (T1.22c).
            let mut runs = self.write_work.clone().filter(|_| pools.len() >= WRITE_APART).map(|work| {
                let units = job
                    .units
                    .iter()
                    .zip(&built)
                    .zip(&plans)
                    .zip(&pools)
                    .zip(&starts)
                    .map(|((((unit, first), plan), pool), &start)| WriteUnit::Place { unit, first, plan: plan.as_ref(), start, pool })
                    .collect();
                let write = WriteJob { mesh: &self.filled.mesh, scene: &self.filled.vertex_scene, seed: self.seed, deep: self.deep_rung, tries: &job.tries, units };
                let runs = work.runs(&write);
                assert_eq!(runs.len(), write.len(), "the write work gives back a run for every unit");
                runs.into_iter()
            });
            self.written.begin();
            let mut left = Vec::with_capacity(pools.len());
            let mut remover = Remover::new(self.seed);
            for ((((unit, first), plan), pool), start) in job.units.iter().zip(built).zip(plans).zip(pools).zip(starts) {
                let x = unit.object;
                tell_unit(&mut self.unit_probe, UnitPart::Place(x));
                ins.reseed(self.seed);
                lifter.reseed(self.seed);
                remover.reseed(self.seed);
                let run = runs.as_mut().map(|r| r.next().expect("a run for every unit"));
                // The walls x has now. A shell built against others (one before it beside it could not be placed) is
                // built again against these.
                let is_wall = |w: u32| if self.gap.shells.contains_key(&w) { w < x } else { self.unmeshed.binary_search_by_key(&w, |u| u.object).is_err() };
                let rebuilt = (self.walls_of(&self.prepared, x, is_wall) != unit.walls).then(|| self.shell_unit(&self.prepared, x, is_wall).expect("a held object with a surface"));
                let unit = rebuilt.as_ref().unwrap_or(unit);
                let first = if rebuilt.is_some() {
                    self.tell(Stage::Build);
                    unit.build_from(&job.tries, 0)
                } else {
                    first
                };
                // The plan of a shell built again is that of the new shell.
                let plan = if rebuilt.is_some() { self.part_plan(x, &first) } else { plan };
                let parted = self.gap.parts.remove(&x).is_some();
                debug_assert_eq!(parted, plan.is_some(), "a shell partly in the mesh has a plan");
                let scene = &self.filled.vertex_scene;
                let keep = |v: VertexId| scene.contains_key(&v);
                let probe = &mut self.probe;
                let mut tell = |stage: Stage| {
                    if let Some(p) = probe.as_mut() {
                        p(stage);
                    }
                };
                let ran = run.is_some();
                // A shell built again for other walls is not the one its run placed.
                let stale = rebuilt.is_some();
                let mut tools = Tools { ins: &mut ins, lifter: &mut lifter, remover: &mut remover };
                let done = match run.filter(|r| self.write_counts.commits(&self.written, &r.out, stale)) {
                    Some(UnitRun { out, done: Done::Place(done, lifted) }) => {
                        self.written.add(&out);
                        left.push(self.filled.mesh.commit_layer(out));
                        tools.lifter.lifted.extend(lifted);
                        *done
                    }
                    _ if ran || self.unit_path == UnitPath::Layered => {
                        // Again over the mesh as it is now: on a layer, to know what it writes.
                        let mut layer = Layer::new(&self.filled.mesh, &mut self.layer_space, pool);
                        let done = place_shell(&mut layer, &mut tools, unit, first, plan.as_ref(), &job.tries, start, self.deep_rung, &keep, &mut tell);
                        let out = layer.finish();
                        self.written.add(&out);
                        left.push(self.filled.mesh.commit_layer(out));
                        done
                    }
                    _ => {
                        let lists = self.filled.mesh.unit_begin(pool);
                        let done = place_shell(&mut self.filled.mesh, &mut tools, unit, first, plan.as_ref(), &job.tries, start, self.deep_rung, &keep, &mut tell);
                        left.push(self.filled.mesh.unit_end(lists));
                        done
                    }
                };
                self.residuals.extend(done.residuals);
                match done.parts {
                    PartsWent::None => {}
                    PartsWent::Parts => self.gap.part_counts.placed += 1,
                    PartsWent::Whole => self.gap.part_counts.whole += 1,
                }
                match done.placed {
                    Ok((placement, shell)) => {
                        self.placements[x as usize] = placement;
                        self.gap.shells.insert(x, Arc::new(shell));
                    }
                    Err(error) => {
                        // Nothing of the shell is in the mesh: the facets that stayed left too.
                        self.placements[x as usize] = Placement::none(x);
                        let name = &self.objects[x as usize].name;
                        self.gap.failed.insert(x, MeshError::new(error.rule, format!("{name}: its shell: {}", error.message)));
                        self.gap.dirty.insert(x);
                    }
                }
                tell_unit(&mut self.unit_probe, UnitPart::Done);
            }
            self.filled.mesh.pools_return(left);
            // The scene points taken out of the way go back in where they meet no vertex and no constraint.
            self.tell(Stage::Points);
            debug_assert!(self.gap.parts.is_empty(), "every shell partly in the mesh is placed again");
            let mut points: Vec<(u32, Point)> = lifter.lifted.iter().filter_map(|&(v, p)| self.filled.vertex_scene.get(&v).map(|&i| (i, p))).collect();
            points.sort_unstable();
            ins.set_near(None);
            let mut changes: Vec<(u32, Option<VertexId>)> = Vec::with_capacity(points.len());
            for (i, p) in points {
                let v = ins.insert_point(&mut self.filled.mesh, p, None, VertexKind::Input.flags(), -1, -1).ok().map(|(v, _)| v);
                changes.push((i, v));
            }
            self.filled.apply(&self.scene, &changes);
            self.generation += 1;
        }
        // What a caller sees out of the mesh: not the held objects whose shell is in it.
        let shown: Vec<Unmeshed> = self
            .unmeshed
            .iter()
            .filter(|u| u.error.rule != HELD || !self.gap.shells.contains_key(&u.object))
            .map(|u| match self.gap.failed.get(&u.object) {
                Some(e) if u.error.rule == HELD => Unmeshed { object: u.object, error: e.clone() },
                _ => u.clone(),
            })
            .collect();
        match reported {
            Reported::Step => {
                if let Some(r) = &mut self.report {
                    r.unmeshed = shown.clone();
                }
            }
            Reported::Change => {
                if let Some(r) = &mut self.change {
                    r.unmeshed = shown.clone();
                }
            }
            Reported::Neither => {}
        }
        self.gap.shown = shown;
    }

    /// The moved shells that may move in place in this step (T1.27; docs/mimari/yerinde-tasima-tasarim.md "1.", "2."),
    /// in id order, each with its shell at the new pose and what its move writes: with the move in place on, the
    /// envelope and the local mode, an object moved, held before and after, not turned, dirty or tried again, with a
    /// shell in the mesh, whose posed surface keeps its structure (sinama 1); its shell at the new pose (built now, at the
    /// first try, against the walls after the step) keeps the old one's structure and every point has its place on the
    /// grid (2, 5); none of its vertices is a scene point (3). The star is tested by the move itself.
    #[allow(clippy::too_many_arguments)]
    fn in_place_trials(
        &mut self,
        prepared: &[Prepared],
        moved: &[u32],
        turned: &[u32],
        dirty: &BTreeSet<u32>,
        retried: &[u32],
        held: &BTreeSet<u32>,
        out: &[Unmeshed],
        old: &[(u32, Arc<Surface>)],
    ) -> Vec<(u32, Surface, ShellMove, Vec<u32>)> {
        if self.gap.no_moves || self.mode != UpdateMode::Local || self.shell_tries().first() != Some(&None) {
            return Vec::new();
        }
        let old_of = |x: u32| old.iter().find(|(o, _)| *o == x).map(|(_, s)| s.clone());
        let candidates: Vec<u32> = moved
            .iter()
            .copied()
            .filter(|&x| held.contains(&x) && self.gap.held.contains(&x) && !turned.contains(&x) && !dirty.contains(&x) && !retried.contains(&x))
            .filter(|&x| self.gap.shells.get(&x).is_some_and(|s| !s.triangles.is_empty()) && !self.placements[x as usize].facets.is_empty())
            .filter(|&x| old_of(x).zip(prepared[x as usize].surface.as_ref()).is_some_and(|(a, b)| same_structure(&a, b)))
            .collect();
        if candidates.is_empty() {
            return Vec::new();
        }
        let job = self.shells_after(prepared, &candidates, held, out);
        let built = self.build_shells(&job);
        let mut trying = Vec::new();
        for (i, built) in built.into_iter().enumerate() {
            let x = job.object(i);
            let Some((0, shell)) = built else { continue };
            let walls = job.units[i].walls.clone();
            let (Some(before), Some(after)) = (old_of(x), prepared[x as usize].surface.as_ref()) else { continue };
            let moves = shell_moves(&self.filled.mesh, &self.placements[x as usize], &before, after, &self.gap.shells[&x], &shell);
            match moves.filter(|m| m.vertices.iter().all(|(v, _)| !self.filled.vertex_scene.contains_key(v))) {
                Some(moves) => {
                    self.gap.in_place_counts.tried += 1;
                    trying.push((x, shell, moves, walls));
                }
                // No move: the shell built is the one `gap_after` would build against these walls.
                None => {
                    self.gap.prebuilt.insert(x, (walls, shell));
                }
            }
        }
        trying
    }

    /// How the shell of object x, partly in the mesh (`Gap::parts`), is placed again with the shell `first` built for it
    /// (docs/mimari/yerinde-tasima.md "3.6"); None if x is not partly in the mesh. By its parts if the shell is the
    /// envelope's (the first try), not empty, and keeps every facet that stayed: those are then its facets in the mesh,
    /// with the vertices they hold. Otherwise the facets that stayed leave too and the shell is placed whole.
    fn part_plan(&self, x: u32, first: &BuiltShell) -> Option<PartPlan> {
        let parted = self.gap.parts.get(&x)?;
        let stay: Vec<u32> = parted.stay.iter().map(|&f| parted.placement.facets[f as usize]).collect();
        let kept = match first {
            Some((0, shell)) if !shell.triangles.is_empty() && self.shell_tries().first() == Some(&None) => {
                let whole = self.prepared[x as usize].surface.as_deref().expect("a held object has a surface");
                let diff = shell_parts(whole, &parted.old, shell);
                let mut facets = vec![None; shell.facets.len()];
                let mut covered = 0;
                for (g, k) in diff.kept.iter().enumerate() {
                    if let Some(f) = k.filter(|f| parted.stay.binary_search(f).is_ok()) {
                        facets[g] = Some(parted.placement.facets[f as usize]);
                        covered += 1;
                    }
                }
                (covered == parted.stay.len()).then(|| {
                    let mut vertices = vec![None; shell.vertices.len()];
                    for (g, _) in facets.iter().enumerate().filter(|(_, f)| f.is_some()) {
                        for &t in &shell.facets[g].triangles {
                            for v in shell.triangles[t as usize] {
                                let old = diff.vertices[v as usize].expect("a kept facet's vertex is the old shell's");
                                vertices[v as usize] = Some(parted.placement.vertices[old as usize]);
                            }
                        }
                    }
                    (vertices, facets)
                })
            }
            _ => None,
        };
        Some(PartPlan { stay, kept })
    }

    /// The shell unit of a held object x: its whole surface (None without one) against its walls among the objects
    /// whose boxes meet its box (in id order; `is_wall` says which count), with their whole surfaces, the solid ones
    /// among them (closed, marked solid; K72), and the envelope of x.
    fn shell_unit(&self, prepared: &[Prepared], x: u32, is_wall: impl Fn(u32) -> bool) -> Option<ShellUnit> {
        let whole = prepared.get(x as usize)?.surface.clone()?;
        let walls = self.walls_of(prepared, x, is_wall);
        let surface = |w: &u32| prepared[*w as usize].surface.clone().expect("a wall has a surface");
        let surfaces = walls.iter().map(surface).collect();
        let solid = walls.iter().filter(|&&w| self.gap.solid.contains(&w) && !is_open(prepared, w)).map(surface).collect();
        Some(ShellUnit { object: x, whole, walls, surfaces, solid, envelope: self.shell_envelope(x) })
    }

    /// The walls of object x among the objects with a surface whose boxes meet its box, in id order (`is_wall` says
    /// which count).
    fn walls_of(&self, prepared: &[Prepared], x: u32, is_wall: impl Fn(u32) -> bool) -> Vec<u32> {
        let Some(bx) = self.boxes.get(x).copied() else { return Vec::new() };
        let mut found = Vec::new();
        self.boxes.query(&bx, &mut found);
        found.sort_unstable();
        found.retain(|&w| w != x && prepared.get(w as usize).is_some_and(|p| p.surface.is_some()) && is_wall(w));
        found
    }

    /// The boundaries a shell is tried with, in order: the envelope (`None`) or the cells at the level of the mode
    /// (with the mode off `OPEN_LEVEL`), then the cut triangles left out whole.
    fn shell_tries(&self) -> Vec<Option<u32>> {
        let level = self.gap.level.unwrap_or(OPEN_LEVEL);
        if self.gap.envelope.is_some() && self.gap.level.is_some() && self.map.is_some() {
            vec![None, Some(0)]
        } else if level == 0 {
            vec![Some(0)]
        } else {
            vec![Some(level), Some(0)]
        }
    }

    /// The shells the held objects `beside` would get after a change, to be built before it (T6.23d;
    /// docs/mimari/yarik-zarfi.md "14.4"): with the surfaces after it (`prepared`, `self.boxes`), the objects held
    /// after it (`held`) and those out of the mesh going into it (`out`), at the first try only (a shell that try
    /// leaves nothing of is None: the world tries on). One unit each, in the order of `beside`.
    fn shells_after(&self, prepared: &[Prepared], beside: &[u32], held: &BTreeSet<u32>, out: &[Unmeshed]) -> ShellJob {
        let units = beside
            .iter()
            .filter_map(|&x| self.shell_unit(prepared, x, |w| if held.contains(&w) { w < x } else { out.iter().all(|u| u.object != w || u.error.rule == HELD) }))
            .collect();
        ShellJob { tries: self.shell_tries()[..1].to_vec(), units }
    }

    /// The tet near object x where the first walk of its shell's placement starts (`local::near_tet`): of the
    /// objects whose placements are in the mesh now, near its box. Taken for every unit of a batch before the first.
    fn near_start(&self, x: u32) -> Option<TetId> {
        let placements = &self.placements;
        let vertex_of = |o: u32| placements.get(o as usize).filter(|p| !p.facets.is_empty())?.vertices.first().copied();
        local::near_tet(&self.filled.mesh, &self.boxes, x, &vertex_of)
    }
}

/// Tells a part of a unit of the mesh's writing to the world's unit probe, if it has one (`World::set_unit_probe`).
fn tell_unit(probe: &mut Option<UnitProbe>, part: UnitPart) {
    if let Some(probe) = probe {
        probe(part);
    }
}

/// A shell's removal, a unit of the mesh's writing (T1.22 of this repository): its records leave the mesh (or the
/// layer the unit runs on) and the object is no longer open; with `stay` (T1.26b) only the facets not in it leave and
/// the object stays open. Returns the vertices that could not be removed (`Unplaced::residuals`); `keep` names the
/// scene points.
fn lift_unit<M: MeshWrite>(mesh: &mut M, remover: &mut Remover, x: u32, placement: &Placement, stay: Option<&[u32]>, keep: &dyn Fn(VertexId) -> bool) -> Vec<VertexId> {
    if let Some(stay) = stay {
        let gone: Vec<u32> = placement.facets.iter().copied().filter(|f| !stay.contains(f)).collect();
        return unplace_facets(mesh, remover, x, &gone, stay, keep).expect("an open shell's facets leave the mesh").residuals;
    }
    // An empty shell (inside solid walls) has nothing in the mesh.
    let residuals = if placement.facets.is_empty() {
        Vec::new()
    } else {
        unplace(mesh, remover, &[(x, &placement.facets, &placement.vertices)], keep).expect("an open shell leaves the mesh").residuals
    };
    mesh.set_open(x, false);
    residuals
}

/// The workspaces of a shell's placement: insertion, the free vertices taken out of the way, and the removal of the
/// facets that stayed when the shell is placed whole after all.
struct Tools<'a> {
    ins: &'a mut Inserter,
    lifter: &'a mut Lifter,
    remover: &'a mut Remover,
}

/// A shell's placement, a unit of the mesh's writing (T1.22 of this repository), with a plan if the shell is partly in
/// the mesh (T1.26b; docs/mimari/yerinde-tasima.md "3.6", "3.7"): by its parts first; if the plan keeps nothing or that
/// placement fails, the facets that stayed leave and the shell is placed whole with its tries (`place_unit`).
#[allow(clippy::too_many_arguments)]
fn place_shell<M: MeshWrite>(
    mesh: &mut M,
    tools: &mut Tools,
    unit: &ShellUnit,
    first: BuiltShell,
    plan: Option<&PartPlan>,
    tries: &[Option<u32>],
    start: TetId,
    deep: bool,
    keep: &dyn Fn(VertexId) -> bool,
    tell: &mut dyn FnMut(Stage),
) -> ShellPlaced {
    let x = unit.object;
    let Some(plan) = plan else {
        let placed = place_unit(mesh, tools.ins, tools.lifter, unit, first, tries, start, deep, tell);
        return ShellPlaced { placed, residuals: Vec::new(), parts: PartsWent::None };
    };
    if let (Some((vertices, facets)), Some((_, shell))) = (&plan.kept, &first) {
        tell(Stage::Placement);
        if let Ok(placement) = place_part_try(mesh, x, shell, &Kept { vertices, facets }, start, tools.ins, tools.lifter, deep) {
            return ShellPlaced { placed: Ok((placement, shell.clone())), residuals: Vec::new(), parts: PartsWent::Parts };
        }
    }
    // The fallback: the facets that stayed leave, and the shell is placed whole as ever.
    tell(Stage::Removal);
    let rest = Placement { facets: plan.stay.clone(), ..Placement::none(x) };
    let residuals = lift_unit(mesh, tools.remover, x, &rest, None, keep);
    let placed = place_unit(mesh, tools.ins, tools.lifter, unit, first, tries, start, deep, tell);
    ShellPlaced { placed, residuals, parts: PartsWent::Whole }
}

/// One placement of the facets of `shell` that are not in the mesh beside those that are (`recover::place_open_part`),
/// as `place_try` places a whole shell: on a failure the mesh is as before.
#[allow(clippy::too_many_arguments)]
fn place_part_try<M: MeshWrite>(mesh: &mut M, x: u32, shell: &Surface, kept: &Kept, start: TetId, ins: &mut Inserter, lifter: &mut Lifter, deep: bool) -> Result<Placement, MeshError> {
    ins.set_near(Some(start));
    ins.set_deep_fallback(deep.then_some(DEEP_STEINER));
    let lifted = lifter.lifted.len();
    mesh.journal_begin();
    let mut stall = None;
    let placed = place_open_part(mesh, ins, x, shell, kept, lifter, &mut stall);
    ins.end_deep_fallback();
    match placed {
        Ok(placement) => {
            mesh.journal_end();
            Ok(placement)
        }
        Err(e) => {
            mesh.journal_undo();
            lifter.lifted.truncate(lifted);
            Err(e)
        }
    }
}

/// A shell's placement with its tries, a unit of the mesh's writing (T1.22 of this repository): the envelope or the
/// cells at a level, then the cut triangles left out whole; the first try that leaves something is placed, and a try
/// after a failed placement is built here. Returns the placement and the shell placed (an empty one inside solid
/// walls only), or the error of the last try; the mesh is then as before.
#[allow(clippy::too_many_arguments)]
fn place_unit<M: MeshWrite>(
    mesh: &mut M,
    ins: &mut Inserter,
    lifter: &mut Lifter,
    unit: &ShellUnit,
    first: BuiltShell,
    tries: &[Option<u32>],
    start: TetId,
    deep: bool,
    tell: &mut dyn FnMut(Stage),
) -> Result<(Placement, Surface), MeshError> {
    let x = unit.object;
    let mut error = MeshError::new("yarik-bos", "nothing of the object is left outside its gap");
    let mut next = first;
    while let Some((t, shell)) = next.take() {
        // Inside solid walls only: an empty shell, nothing to place.
        if shell.triangles.is_empty() {
            return Ok((Placement::none(x), Surface::empty()));
        }
        tell(Stage::Placement);
        match place_try(mesh, x, &shell, start, ins, lifter, deep) {
            Ok(placement) => return Ok((placement, shell)),
            Err(e) => error = e,
        }
        if t + 1 < tries.len() {
            tell(Stage::Build);
            next = unit.build_from(tries, t + 1);
        }
    }
    Err(error)
}

/// One placement of a shell as the open object x among what the mesh holds (`recover::place_open`), its walks started
/// at `start` (`World::near_start`; where it is no longer active, at the mesh's newest vertex); with the deep fallback
/// if `deep`. On a failure the mesh is as before.
fn place_try<M: MeshWrite>(mesh: &mut M, x: u32, shell: &Surface, start: TetId, ins: &mut Inserter, lifter: &mut Lifter, deep: bool) -> Result<Placement, MeshError> {
    ins.set_near(Some(start));
    ins.set_deep_fallback(deep.then_some(DEEP_STEINER));
    let lifted = lifter.lifted.len();
    mesh.journal_begin();
    mesh.set_open(x, true);
    let mut stall = None;
    let placed = place_open(mesh, ins, x, shell, lifter, &mut stall);
    ins.end_deep_fallback();
    match placed {
        Ok(placement) => {
            mesh.journal_end();
            Ok(placement)
        }
        Err(e) => {
            mesh.journal_undo();
            mesh.set_open(x, false);
            lifter.lifted.truncate(lifted);
            Err(e)
        }
    }
}
