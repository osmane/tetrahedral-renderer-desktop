//! Scene cells (sectors), the ledger of the stage H2 (T1.3a; docs/mimari/sahne-hucreleri.md "2."-"5.", "8."): a
//! scene split into worlds by planes across its box, the membranes, each world holding every sharing component that
//! meets its sub-box, whole. The ledger is pure: no threads, no clock, no I/O. It prepares the objects at their poses
//! with the worlds' own function (`prepare_posed`) to know their boxes, finds the sharing components with the core's
//! rule (`intersect::components`), keeps which cells hold each object under which local id, plans a list of orders
//! for every cell (remove, add, pose), and joins the cells' reports by global ids. The caller carries a cell's orders
//! out on its world (`carry_out`), on whatever thread holds that world.
//!
//! A global id is the id the single world gives the object: the objects are numbered in the order they are added.
//! A cell's world numbers its objects by their global ids (K38 of this repository): the id of an object it does not
//! hold is an empty slot (`World::add_objects_at`), so its order is the global order and no object is added again.
//!
//! Membership ("3."): a cell holds a component whose box, grown by `REACH` and the entry distance, meets its closed
//! sub-box; a cell that holds part of a component keeps it while the box grown by `REACH` and the exit distance meets
//! the sub-box (the exit distance is not less than the entry distance: an object near a membrane is not carried at
//! every step). A component's home is the cell whose sub-box holds its smallest object's box centre (the smaller cell
//! on a membrane): the home holds it, and only the home reports its overlaps, contacts and objects out of the mesh.
//! An object with no box (its preparation rejected at its pose) belongs to no component and stays in the cells that
//! hold it.
//!
//! An object enters a cell at rest (`World::add_objects`) and takes its pose in the same frame (`World::set_poses`):
//! both are local changes of that world. The representation after the step depends only on the poses
//! (docs/mimari/hareket.md "2. Durumsuzluk"), so the cell shows what the single world shows.
//!
//! The gap mode (T1.14; docs/mimari/zarf-hizi.md "5." Z2): the ledger keeps the envelope's width and the objects' own
//! widths and gives them to every cell and to every object that enters one (`Order::Gap`, `Order::Width`); each cell's
//! world builds its shells itself (K6). The envelope is the gap mode of the cells (K32): its levels are not.
//!
//! The envelope's closure (T1.21, K38 of this repository; docs/mimari/zarf-birimi.md): while the gap mode is on a cell
//! holds its own objects (an object's box, grown by the entry distance, meets its sub-box; the exit distance keeps it)
//! and what their results depend on, not whole components. The ledger finds from the surfaces it prepares, with the
//! worlds' own tests (`intersect::crosses`, `meets`), which objects are held out of the arrangement and the earlier
//! object that crosses each (its witness), and the objects near each held one (its walls). The closure adds the walls
//! of an own held object, the arrangement component of an own one that is not held, and the witness of every held
//! object it holds. An own object's representation, gap and place in the mesh are then the single world's; those of
//! the other objects a cell holds may not be, and the cell neither draws nor reports them. An object's home is the cell
//! whose sub-box holds its box centre.
//!
//! Balance (T1.8b; docs/mimari/hucre-zamanlama.md "3."): a step in which more objects than a count take a pose in one
//! cell splits it, a membrane at a time across the split, through the median of those objects' centres; a membrane a
//! split added goes again when the cells across it stay quiet. The cells the change makes are built in the frame of
//! the step that decides it, on new worlds (`Plan::build`), instead of the cells they replace, and take over at its end
//! (`Plan::sources`). Counts, not times, decide: the same input gives the same splits (K4).

use std::collections::{BTreeMap, BTreeSet};

use crate::error::MeshError;
use crate::grid::{Point, S, SceneMap};
use std::sync::Arc;

use crate::intersect::{Aabb, BoxIndex, COMPONENT_GAP, Contact, components, crosses, grown, meets, object_box};
use crate::mesh::{Mesh, TetId};
use crate::surface::{ObjectInput, Prepared, Surface, prepare};
use crate::world::{GapEnvelope, Overlap, OverlapEvent, Pose, Unmeshed, World, observed_events, prepare_posed, rotation_centre};

/// How far an object's representation may lie outside the box of its prepared surface on an axis: the largest
/// rounding of the intersections, 2^7 (docs/mimari/olcek.md "5."). A cell holds what may meet its sub-box.
pub const REACH: i64 = COMPONENT_GAP / 2;

/// A cell's table of ids (`Ledger::ids`) at an id it does not hold: the slot is empty in its world.
pub const GONE: u32 = u32::MAX;

const NONE: u32 = u32::MAX;

/// The membranes: planes across the world box on x, y and z, in world units, each axis's strictly ascending. The cells
/// are the products of the slabs between them, the outer slabs open to the cube's faces; cell ix + nx (iy + ny iz),
/// nk being the membranes on axis k and one.
#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub membranes: [Vec<f64>; 3],
}

impl Split {
    /// The box [lo, hi] cut into n[k] equal slabs on axis k.
    pub fn even(lo: [f64; 3], hi: [f64; 3], n: [usize; 3]) -> Self {
        let membranes = [0, 1, 2].map(|k| (1..n[k].max(1)).map(|j| lo[k] + (hi[k] - lo[k]) * j as f64 / n[k] as f64).collect());
        Self { membranes }
    }

    /// The number of cells.
    pub fn cells(&self) -> usize {
        self.membranes.iter().map(|m| m.len() + 1).product()
    }
}

/// An order of the ledger to a cell's world (`carry_out`).
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// The world box (`World::set_frame`): the first order of every cell.
    Frame { lo: [f64; 3], hi: [f64; 3] },
    /// Remove the object of this local id (`World::remove_object`).
    Remove(u32),
    /// Add these objects at rest into their global ids, ascending (`World::add_objects_at`; K38).
    Add(Vec<(u32, ObjectInput)>),
    /// One step of the cell's world (`World::set_poses`), by local ids.
    Poses(Vec<(u32, Pose)>),
    /// The gap mode with the envelope at this width in world units, or off (`World::set_gap_mode`; T1.14): a built
    /// cell takes it after the world box, before its objects.
    Gap(Option<f64>),
    /// The own width of the envelope of the object of this local id in world units, or the mode's
    /// (`World::set_gap_width`; T1.14): an object that enters a cell takes it after its addition.
    Width(u32, Option<f64>),
}

/// The orders of a frame for every cell, and the transfers they make.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The orders of each cell, by cell: removals, then one addition, then one step; empty for a cell with nothing to
    /// do in the frame.
    pub orders: Vec<Vec<Order>>,
    /// The objects that entered a cell and those that left one, each counted once per cell. `again`, the objects
    /// removed and added again to keep the global order, stays 0 since the cells' worlds number their objects by
    /// their global ids (K38).
    pub entered: u32,
    pub left: u32,
    pub again: u32,
    /// The orders of the cells a change of the split builds in this frame, each on a new world of the seed (T1.8b):
    /// the world box, its objects at rest, their poses. Empty when the split stays.
    pub build: Vec<Vec<Order>>,
    /// Where each cell of the new split comes from once the frame is joined (`rearrange`); empty when the split
    /// stays. A replaced cell has no orders in the frame.
    pub sources: Vec<Source>,
    /// The objects the built cells hold, each counted once per cell.
    pub built: u32,
}

/// Where a cell of a changed split comes from (`Plan::sources`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The world of this cell of the old split: its sub-box is the same.
    Kept(u32),
    /// The world this order list of `Plan::build` was carried out on.
    Built(u32),
}

/// The worlds of a changed split (`Plan::sources`): a kept cell's from the old worlds, a built one's from the worlds
/// the plan's build orders were carried out on. The replaced worlds are dropped.
pub fn rearrange(old: Vec<World>, built: Vec<World>, sources: &[Source]) -> Vec<World> {
    let mut old: Vec<Option<World>> = old.into_iter().map(Some).collect();
    let mut built: Vec<Option<World>> = built.into_iter().map(Some).collect();
    sources
        .iter()
        .map(|s| match *s {
            Source::Kept(c) => old[c as usize].take(),
            Source::Built(i) => built[i as usize].take(),
        })
        .map(|w| w.expect("every world goes to one cell"))
        .collect()
}

/// When the cells are split and when a split is undone (T1.8b; docs/mimari/hucre-zamanlama.md "3."): counts, not
/// times (K4), and an input of the scene with its split.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Balance {
    /// A step in which more objects than this take a pose in one cell splits that cell; 0 never splits.
    pub split: u32,
    /// A membrane a split added goes after `quiet` steps in a row in which no two cells across it took more poses
    /// than this together.
    pub merge: u32,
    pub quiet: u32,
    /// The most cells a split makes.
    pub most: usize,
}

impl Balance {
    /// No split and no merge: the split given is kept.
    pub const OFF: Balance = Balance { split: 0, merge: 0, quiet: 0, most: 0 };
    /// The viewer's: a cell's step of 32 poses fits the core's frame of 50 ms (K7; docs/mimari/hucre-zamanlama.md
    /// "3.").
    pub const STEPS: Balance = Balance { split: 32, merge: 8, quiet: 16, most: 64 };
}

/// What a cell's world did with its orders (`carry_out`), by local ids.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectorReport {
    /// Whether the cell had orders: without them its world did not change and the lists below are empty.
    pub worked: bool,
    /// The error of the first order that failed (the rest were not carried out); the plan expects none.
    pub failed: Option<MeshError>,
    /// The local ids its addition gave, in order.
    pub added: Vec<u32>,
    /// The path of each object change and step, in order ("local", "extended", "deep", "unmeshed" or "rebuild").
    pub paths: Vec<&'static str>,
    /// The world's overlaps, contacts, objects out of the mesh and objects with a gap after the orders.
    pub overlaps: Vec<Overlap>,
    pub contacts: Vec<Contact>,
    pub unmeshed: Vec<Unmeshed>,
    pub gapped: Vec<u32>,
}

/// Carries a cell's orders out on its world, in order, and reports what the world shows after them. Stops at the
/// first order that fails.
pub fn carry_out(world: &mut World, orders: Vec<Order>) -> SectorReport {
    let mut report = SectorReport { worked: !orders.is_empty(), ..SectorReport::default() };
    for order in orders {
        let done = match order {
            Order::Frame { lo, hi } => world.set_frame(lo, hi),
            Order::Remove(k) => world.remove_object(k).map(|()| report.paths.push(world.change().map_or("-", |c| c.path()))),
            Order::Add(inputs) => {
                let mut first = Ok(());
                for result in world.add_objects_at(inputs) {
                    match result {
                        Ok(id) => report.added.push(id),
                        Err(e) if first.is_ok() => first = Err(e),
                        Err(_) => {}
                    }
                }
                report.paths.extend(world.change().map(|c| c.path()));
                first
            }
            Order::Poses(poses) => world.set_poses(&poses).map(|_| report.paths.push(world.report().map_or("-", |r| r.path()))),
            Order::Gap(width) => world.set_gap_mode(width.map(|_| 0), width.map(GapEnvelope::new)),
            Order::Width(l, width) => world.set_gap_width(l, width),
        };
        if let Err(e) = done {
            report.failed = Some(e);
            break;
        }
    }
    if report.worked {
        report.overlaps = world.overlaps();
        report.contacts = world.contacts();
        report.unmeshed = world.unmeshed().to_vec();
        report.gapped = world.gapped();
    }
    report
}

/// A sharing component: its objects ascending and its home cell.
#[derive(Clone, Debug)]
struct Component {
    objects: Vec<u32>,
    home: u32,
}

/// What a cell's world showed after its last orders, by global ids.
#[derive(Clone, Debug, Default)]
struct Shown {
    overlaps: Vec<Overlap>,
    contacts: Vec<Contact>,
    unmeshed: Vec<Unmeshed>,
    gapped: Vec<u32>,
}

/// A plan sent and not joined yet: whether it is a step, the local ids each cell's addition is to give, and the change
/// of the split it makes.
#[derive(Clone, Debug)]
struct Pending {
    step: bool,
    added: Vec<Vec<u32>>,
    change: Option<Change>,
}

/// A change of the split under way (T1.8b): the new split, where its cells come from, and the objects of each built
/// cell by local id (global ids, ascending).
#[derive(Clone, Debug)]
struct Change {
    split: GridSplit,
    sources: Vec<Source>,
    built: Vec<Vec<u32>>,
    /// The own objects of each built cell in the envelope's closure (T1.21).
    own: Vec<BTreeSet<u32>>,
}

/// What the envelope's closure knows of an object (T1.21; docs/mimari/zarf-birimi.md "2."): whether it is held out of
/// the arrangement (`world::gap::holds`), the earlier object that crosses it (its witness; none for open input, which is
/// held whatever comes before it), and for a held one the objects its shell may depend on (`Ledger::look`).
#[derive(Clone, Debug, Default)]
struct Held {
    held: bool,
    witness: Option<u32>,
    walls: Vec<u32>,
}

/// Whether some triangle of a, its box grown by d, meets the box of a triangle of b: a box test that keeps every b with
/// a triangle within d (L∞) of a triangle of a. A wall farther away cuts nothing of a's shell (`intersect::enveloped`).
fn near(a: &Surface, b: &Surface, d: i64) -> bool {
    let mut found = Vec::new();
    a.triangles.iter().any(|t| {
        found.clear();
        b.tree().query(&grown(&Aabb::of(&t.map(|v| a.vertices[v as usize])), d), &mut found);
        !found.is_empty()
    })
}

/// The split of a ledger on the grid (`Ledger::grid_split`): the membranes by axis and the cells they make. A plain
/// value: the view through the membranes reads it on any thread (docs/mimari/sahne-hucreleri.md "6.2").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GridSplit {
    /// The membranes on the grid, by axis, strictly ascending.
    planes: [Vec<i64>; 3],
}

impl GridSplit {
    /// The membranes on the grid, by axis, strictly ascending.
    pub fn membranes(&self) -> &[Vec<i64>; 3] {
        &self.planes
    }

    /// The number of cells.
    pub fn cells(&self) -> usize {
        self.planes.iter().map(|m| m.len() + 1).product()
    }

    /// The slabs of cell c on x, y and z: slab j of an axis lies between its membranes j - 1 and j.
    pub fn slabs(&self, c: u32) -> [usize; 3] {
        let n = [0, 1, 2].map(|k| self.planes[k].len() + 1);
        let c = c as usize;
        [c % n[0], c / n[0] % n[1], c / (n[0] * n[1])]
    }

    /// The closed sub-box of cell c on the grid, its lowest and its highest corner; an outer slab reaches the cube's
    /// face.
    pub fn sub_box(&self, c: u32) -> (Point, Point) {
        let s = self.slabs(c);
        let lo = [0, 1, 2].map(|k| if s[k] == 0 { 0 } else { self.planes[k][s[k] - 1] });
        let hi = [0, 1, 2].map(|k| self.planes[k].get(s[k]).copied().unwrap_or(S));
        (lo, hi)
    }

    /// The cell of the slabs on x, y and z.
    pub fn cell(&self, at: [usize; 3]) -> u32 {
        let n = [0, 1, 2].map(|k| self.planes[k].len() + 1);
        (at[0] + n[0] * (at[1] + n[1] * at[2])) as u32
    }

    /// The cell that draws tet t of a cell's mesh (docs/mimari/hucreli-oturum.md "6."): the cell whose closed sub-box
    /// holds the centroid of its corners, the smaller cell on a membrane. A deep corner counts at the grid point at or
    /// below it, where the draw data places it. Integers alone: the sum of the four corners against four times each
    /// membrane.
    pub fn cell_of_tet(&self, mesh: &Mesh, t: TetId) -> u32 {
        let mut sum = [0i64; 3];
        for v in mesh.tet(t).vertices() {
            let p = mesh.pos(v).near();
            for k in 0..3 {
                sum[k] += p[k];
            }
        }
        self.cell([0, 1, 2].map(|k| self.planes[k].partition_point(|&m| 4 * m < sum[k])))
    }

    /// The cell whose closed sub-box holds the point of twice the coordinates `twice` (the smaller cell on a
    /// membrane).
    fn cell_at(&self, twice: [i64; 3]) -> u32 {
        self.cell([0, 1, 2].map(|k| self.planes[k].partition_point(|&m| 2 * m < twice[k])))
    }

    /// The cells whose closed sub-boxes the box grown by d meets, ascending.
    fn cells_met(&self, b: &Aabb, d: i64) -> Vec<u32> {
        let span = |k: usize| {
            let planes = &self.planes[k];
            planes.partition_point(|&m| m < b.lo[k] - d)..=planes.partition_point(|&m| m <= b.hi[k] + d)
        };
        let mut out = Vec::new();
        for z in span(2) {
            for y in span(1) {
                for x in span(0) {
                    out.push(self.cell([x, y, z]));
                }
            }
        }
        out
    }

    /// The split with a membrane at m on axis k too, or without the one there.
    fn with(&self, k: usize, m: i64) -> Self {
        let mut split = self.clone();
        let at = split.planes[k].partition_point(|&x| x < m);
        split.planes[k].insert(at, m);
        split
    }

    fn without(&self, k: usize, m: i64) -> Self {
        let mut split = self.clone();
        split.planes[k].retain(|&x| x != m);
        split
    }
}

/// The ledger of a split scene: the split, the objects, their poses and boxes, the components with their homes, which
/// cells hold each object under which local id, and the cells' reports joined by global ids.
#[derive(Clone, Debug)]
pub struct Ledger {
    frame: ([f64; 3], [f64; 3]),
    map: SceneMap,
    split: GridSplit,
    /// The entry and the exit distance on the grid, `REACH` included.
    entry: i64,
    exit: i64,
    framed: bool,
    objects: Vec<ObjectInput>,
    rest: Vec<Prepared>,
    centres: Vec<[f64; 3]>,
    poses: Vec<Pose>,
    /// The box of each object's prepared surface at its pose; none for one rejected there.
    boxes: BoxIndex,
    /// Each object's prepared surface at its pose and whether it is open input (T1.21): the envelope's closure reads
    /// them.
    posed: Vec<Option<Arc<Surface>>>,
    open: Vec<bool>,
    /// Each object's state in the envelope's closure while the gap mode is on, and each cell's own objects (T1.21).
    held_state: Vec<Held>,
    own: Vec<BTreeSet<u32>>,
    /// The cells holding each object with its local id there, ascending by cell.
    held: Vec<Vec<(u32, u32)>>,
    /// Each cell's objects by local id: the global id, or `GONE`.
    ids: Vec<Vec<u32>>,
    /// The components by their smallest object, and each object's component (its smallest object; NONE without a
    /// box).
    components: BTreeMap<u32, Component>,
    component_of: Vec<u32>,
    shown: Vec<Shown>,
    /// The joined reports: by pair, by pair, by object; and the last observed overlaps of the pairs with an object out
    /// of the mesh, as the world carries them.
    overlaps: Vec<Overlap>,
    contacts: Vec<Contact>,
    unmeshed: Vec<Unmeshed>,
    carried: Vec<Overlap>,
    /// The objects with a gap, ascending, from their homes (T1.14).
    gapped: Vec<u32>,
    /// The width of the envelope in world units while the gap mode is on, and the objects' own widths (T1.14).
    gap: Option<f64>,
    widths: BTreeMap<u32, f64>,
    steps: u32,
    pending: Option<Pending>,
    /// When the split changes (T1.8b), the membranes given (never taken away), the quiet steps of each membrane a
    /// split added by axis and place, the objects the last step posed, and the changes so far.
    balance: Balance,
    base: [Vec<i64>; 3],
    quiet: BTreeMap<(usize, i64), u32>,
    given: Vec<u32>,
    changes: u32,
}

impl Ledger {
    /// A ledger of the world box [lo, hi] split by `split`, with the entry and the exit distance in world units. Fails
    /// with `sahne-olcegi` for a box without extent and with `hucre-bolme` for membranes that are not strictly
    /// ascending on the grid or not inside the cube, and for distances that are negative, not finite, or an exit less
    /// than the entry.
    pub fn new(frame: ([f64; 3], [f64; 3]), split: &Split, entry: f64, exit: f64) -> Result<Self, MeshError> {
        let map = SceneMap::from_points(&[frame.0, frame.1])?;
        let bad = |why: String| MeshError::new("hucre-bolme", why);
        if !(entry.is_finite() && exit.is_finite() && 0.0 <= entry && entry <= exit) {
            return Err(bad(format!("the entry distance {entry} and the exit distance {exit}: 0 <= entry <= exit")));
        }
        let mut planes: [Vec<i64>; 3] = Default::default();
        for k in 0..3 {
            for &x in &split.membranes[k] {
                let mut p = map.center;
                p[k] = x;
                let g = map.to_grid(p).map_err(|e| bad(format!("the membrane {x} on axis {k}: {}", e.message)))?[k];
                if planes[k].last().is_some_and(|&m| m >= g) {
                    return Err(bad(format!("the membranes on axis {k} are not strictly ascending on the grid at {x}")));
                }
                planes[k].push(g);
            }
        }
        let grid = |d: f64| REACH + (d * map.scale).round() as i64;
        let cells = split.cells();
        Ok(Self {
            frame,
            map,
            base: planes.clone(),
            split: GridSplit { planes },
            entry: grid(entry),
            exit: grid(exit),
            framed: false,
            objects: Vec::new(),
            rest: Vec::new(),
            centres: Vec::new(),
            poses: Vec::new(),
            boxes: BoxIndex::new(),
            posed: Vec::new(),
            open: Vec::new(),
            held_state: Vec::new(),
            own: vec![BTreeSet::new(); cells],
            held: Vec::new(),
            ids: vec![Vec::new(); cells],
            components: BTreeMap::new(),
            component_of: Vec::new(),
            shown: vec![Shown::default(); cells],
            overlaps: Vec::new(),
            contacts: Vec::new(),
            unmeshed: Vec::new(),
            carried: Vec::new(),
            gapped: Vec::new(),
            gap: None,
            widths: BTreeMap::new(),
            steps: 0,
            pending: None,
            balance: Balance::OFF,
            quiet: BTreeMap::new(),
            given: Vec::new(),
            changes: 0,
        })
    }

    /// The split changes with the steps by `balance` from the next step on (T1.8b); `Balance::OFF` keeps it.
    pub fn set_balance(&mut self, balance: Balance) {
        self.balance = balance;
    }

    pub fn balance(&self) -> Balance {
        self.balance
    }

    /// The changes of the split so far (T1.8b).
    pub fn changes(&self) -> u32 {
        self.changes
    }

    /// The objects the last step posed in each cell, by cell: the count that splits a cell (T1.8b).
    pub fn posed(&self) -> Vec<u32> {
        let mut posed = vec![0; self.cells()];
        for &o in &self.given {
            for &(c, _) in &self.held[o as usize] {
                posed[c as usize] += 1;
            }
        }
        posed
    }

    /// The number of cells.
    pub fn cells(&self) -> usize {
        self.ids.len()
    }

    /// The mapping of the world box: every cell's.
    pub fn map(&self) -> &SceneMap {
        &self.map
    }

    /// The objects by global id, at rest.
    pub fn objects(&self) -> &[ObjectInput] {
        &self.objects
    }

    pub fn poses(&self) -> &[Pose] {
        &self.poses
    }

    /// The split on the grid.
    pub fn grid_split(&self) -> &GridSplit {
        &self.split
    }

    /// The membranes on the grid, by axis, strictly ascending (`GridSplit::membranes`).
    pub fn membranes(&self) -> &[Vec<i64>; 3] {
        self.split.membranes()
    }

    /// The slabs of cell c on x, y and z (`GridSplit::slabs`).
    pub fn slabs(&self, c: u32) -> [usize; 3] {
        self.split.slabs(c)
    }

    /// The closed sub-box of cell c on the grid (`GridSplit::sub_box`).
    pub fn sub_box(&self, c: u32) -> (Point, Point) {
        self.split.sub_box(c)
    }

    /// The cell whose closed sub-box holds grid point p, the smaller cell on a membrane: the cell an eye at p is a
    /// vertex of (docs/mimari/sahne-hucreleri.md "6.2").
    pub fn cell_of(&self, p: &Point) -> u32 {
        self.split.cell_at(p.map(|x| 2 * x))
    }

    /// The steps planned so far.
    pub fn steps(&self) -> u32 {
        self.steps
    }

    /// The cells holding object o with its local id there, ascending by cell.
    pub fn held(&self, o: u32) -> &[(u32, u32)] {
        &self.held[o as usize]
    }

    /// The table of ids of cell c: at each global id the id itself if c holds that object, else `GONE` (K38: a
    /// cell's world numbers its objects by their global ids).
    pub fn ids(&self, c: u32) -> &[u32] {
        &self.ids[c as usize]
    }

    /// The objects of object o's component, ascending; None for an object without a box.
    pub fn component(&self, o: u32) -> Option<&[u32]> {
        self.components.get(&self.component_of[o as usize]).map(|c| &c.objects[..])
    }

    /// The home of object o: the cell that draws and reports it. Of its component's; in the envelope's closure (T1.21)
    /// its own, the cell whose sub-box holds its box centre. None for an object without a box.
    pub fn home(&self, o: u32) -> Option<u32> {
        if self.by_closure() {
            let b = self.boxes.get(o)?;
            return Some(self.cell_at([0, 1, 2].map(|k| b.lo[k] + b.hi[k])));
        }
        self.components.get(&self.component_of[o as usize]).map(|c| c.home)
    }

    /// Whether the cells hold the envelope's closure (T1.21, K38): the gap mode is on.
    pub fn by_closure(&self) -> bool {
        self.gap.is_some()
    }

    /// Whether cell c owns object o: its results there are the single world's (T1.21). In the envelope's closure the
    /// cell's own objects; otherwise every object it holds (whole components).
    pub fn owns(&self, c: u32, o: u32) -> bool {
        if self.by_closure() { self.own[c as usize].contains(&o) } else { self.local(o, c).is_some() }
    }

    /// The width of object o's envelope on the grid: its own or the mode's.
    fn envelope_width(&self, o: u32) -> i64 {
        let w = self.widths.get(&o).copied().or(self.gap).expect("the gap mode is on");
        GapEnvelope::new(w).in_grid(&self.map).width
    }

    /// The state of object x in the envelope's closure, as the worlds decide it (`world::gap::holds`, `walls_of`):
    /// held if it is open input, or if an earlier object whose box meets its box crosses it (or is open input and meets
    /// it), the first such object its witness; the walls of a held one are the objects whose box meets its box and that
    /// come near one of its triangles (`near`, at its width).
    fn look(&self, x: u32) -> Held {
        let (Some(sx), Some(bx)) = (self.posed[x as usize].as_deref(), self.boxes.get(x).copied()) else { return Held::default() };
        let mut found = Vec::new();
        self.boxes.query(&bx, &mut found);
        found.sort_unstable();
        let surface = |w: u32| self.posed[w as usize].as_deref();
        let witness = found.iter().copied().find(|&w| w < x && surface(w).is_some_and(|sw| if self.open[w as usize] { meets(sx, sw) } else { crosses(sx, sw) }));
        if !self.open[x as usize] && witness.is_none() {
            return Held::default();
        }
        let d = self.envelope_width(x);
        let walls = found.into_iter().filter(|&w| w != x && surface(w).is_some_and(|sw| near(sx, sw, d))).collect();
        Held { held: true, witness, walls }
    }

    /// Looks again at the objects whose surfaces or widths changed (`changed`), at those whose boxes meet theirs, and at
    /// those that had one of them as witness or wall (T1.21).
    fn relook(&mut self, changed: &BTreeSet<u32>) {
        let mut touched: BTreeSet<u32> = changed.clone();
        let mut found = Vec::new();
        for &o in changed {
            if let Some(b) = self.boxes.get(o).copied() {
                found.clear();
                self.boxes.query(&b, &mut found);
                touched.extend(&found);
            }
        }
        for (x, h) in self.held_state.iter().enumerate() {
            if h.witness.is_some_and(|w| changed.contains(&w)) || h.walls.iter().any(|w| changed.contains(w)) {
                touched.insert(x as u32);
            }
        }
        for x in touched {
            self.held_state[x as usize] = self.look(x);
        }
    }

    /// Each object's arrangement component in the envelope's closure, by object: the objects that are not held, have a
    /// box and are in the mesh, linked by boxes within the component gap (`intersect::components`); none for the others.
    fn arrangements(&self) -> Vec<Option<Arc<Vec<u32>>>> {
        let out: BTreeSet<u32> = self.unmeshed.iter().map(|u| u.object).collect();
        let present = |p: u32| self.boxes.get(p).is_some() && !self.held_state[p as usize].held && !out.contains(&p);
        let n = self.objects.len() as u32;
        let mut of: Vec<Option<Arc<Vec<u32>>>> = vec![None; n as usize];
        for objects in components(&self.boxes, (0..n).filter(|&p| present(p)), &present) {
            let objects = Arc::new(objects);
            for &o in objects.iter() {
                of[o as usize] = Some(Arc::clone(&objects));
            }
        }
        of
    }

    /// The own objects of every cell of a split: the objects whose box, grown by the entry distance, meets its sub-box;
    /// with the cells' own objects before (`before`), those that the exit distance keeps too, and an object without a
    /// box stays own where it is held.
    fn owners(&self, split: &GridSplit, before: Option<&[BTreeSet<u32>]>) -> Vec<BTreeSet<u32>> {
        let mut own = vec![BTreeSet::new(); split.cells()];
        for o in 0..self.objects.len() as u32 {
            match self.boxes.get(o) {
                Some(b) => {
                    for c in split.cells_met(b, self.entry) {
                        own[c as usize].insert(o);
                    }
                    if let Some(before) = before {
                        for c in split.cells_met(b, self.exit) {
                            if before[c as usize].contains(&o) {
                                own[c as usize].insert(o);
                            }
                        }
                    }
                }
                None if before.is_some() => {
                    for &(c, _) in &self.held[o as usize] {
                        own[c as usize].insert(o);
                    }
                }
                None => {}
            }
        }
        own
    }

    /// The closure of a cell's own objects (docs/mimari/zarf-birimi.md "2."): them; the walls of each held one; the
    /// arrangement component of each one that is not held; then, until nothing is added, the witness of every held
    /// object held so (all the earlier objects whose box meets its box for one without a witness that is not open).
    fn closure(&self, own: &BTreeSet<u32>, arrangements: &[Option<Arc<Vec<u32>>>]) -> BTreeSet<u32> {
        let mut s = own.clone();
        for &o in own {
            let h = &self.held_state[o as usize];
            if h.held {
                s.extend(&h.walls);
            } else if let Some(a) = &arrangements[o as usize] {
                s.extend(a.iter());
            }
        }
        let mut todo: Vec<u32> = s.iter().copied().collect();
        let mut found = Vec::new();
        while let Some(y) = todo.pop() {
            let h = &self.held_state[y as usize];
            if !h.held {
                continue;
            }
            found.clear();
            match h.witness {
                Some(w) => found.push(w),
                None if self.open[y as usize] => {}
                None => {
                    if let Some(b) = self.boxes.get(y) {
                        self.boxes.query(b, &mut found);
                        found.retain(|&p| p < y);
                    }
                }
            }
            for &p in &found {
                if s.insert(p) {
                    todo.push(p);
                }
            }
        }
        s
    }

    /// The joined overlaps (by pair), contacts (by pair) and objects out of the mesh (by object), by global ids, after
    /// the last joined plan.
    pub fn overlaps(&self) -> &[Overlap] {
        &self.overlaps
    }

    pub fn contacts(&self) -> &[Contact] {
        &self.contacts
    }

    pub fn unmeshed(&self) -> &[Unmeshed] {
        &self.unmeshed
    }

    /// The objects placed with a gap after the last joined plan, ascending (`World::gapped`), from their homes.
    pub fn gapped(&self) -> &[u32] {
        &self.gapped
    }

    /// The width of the envelope in world units while the gap mode is on (T1.14).
    pub fn gap(&self) -> Option<f64> {
        self.gap
    }

    /// The own width of object o's envelope, if it has one (`World::gap_width`).
    pub fn gap_width(&self, o: u32) -> Option<f64> {
        self.widths.get(&o).copied()
    }

    /// Turns the gap mode on with the envelope at a width in world units, changes the width, or turns it off (as
    /// `World::set_gap_mode` at level 0; T1.14): the plan that gives every cell the mode. Fails with `yarik-zarfi` for a
    /// width that is not finite and above 0; then nothing changes.
    pub fn set_gap(&mut self, width: Option<f64>) -> Result<Plan, MeshError> {
        assert!(self.pending.is_none(), "the last plan is joined before the next");
        if let Some(w) = width.filter(|w| !(w.is_finite() && *w > 0.0)) {
            return Err(MeshError::new("yarik-zarfi", format!("the width of the gap's envelope is {w}: it must be finite and above 0")));
        }
        if width == self.gap {
            return Ok(self.orders_to(|_| Vec::new()));
        }
        // The own objects start again when the closure starts.
        if self.gap.is_none() {
            self.own = vec![BTreeSet::new(); self.cells()];
        }
        self.gap = width;
        // The membership follows the mode (K38): every object is looked at again; each cell takes the mode first.
        let all: Vec<u32> = (0..self.objects.len() as u32).collect();
        let mut plan = self.plan(all, &[], false);
        for orders in &mut plan.orders {
            let at = matches!(orders.first(), Some(Order::Frame { .. })) as usize;
            orders.insert(at, Order::Gap(width));
        }
        Ok(plan)
    }

    /// Gives object o its own width of the envelope in world units, or the mode's again with None (as
    /// `World::set_gap_width`; T1.14): the plan that gives it to every cell holding o. Fails with `nesne-yok` for an
    /// unknown object and with `yarik-zarfi` for a width that is not finite and above 0; then nothing changes.
    pub fn set_gap_width(&mut self, o: u32, width: Option<f64>) -> Result<Plan, MeshError> {
        assert!(self.pending.is_none(), "the last plan is joined before the next");
        let Some(object) = self.objects.get(o as usize) else {
            return Err(MeshError::new("nesne-yok", format!("-: object {o} is not in the world ({} objects)", self.objects.len())));
        };
        if let Some(w) = width.filter(|w| !(w.is_finite() && *w > 0.0)) {
            return Err(MeshError::new("yarik-zarfi", format!("{}: the width of its envelope is {w}: it must be finite and above 0", object.name)));
        }
        let changed = width != self.gap_width(o);
        match width {
            Some(w) => self.widths.insert(o, w),
            None => self.widths.remove(&o),
        };
        if !changed {
            return Ok(self.orders_to(|_| Vec::new()));
        }
        // The walls of o may change with its width, and with them the closure (T1.21); an object it adds takes the width
        // with it, the cells that hold it still take it now.
        let mut plan = self.plan(vec![o], &[], false);
        let added = self.pending.as_ref().expect("the plan just made").added.clone();
        for (c, orders) in plan.orders.iter_mut().enumerate() {
            if self.local(o, c as u32).is_some() && !added[c].contains(&o) {
                orders.push(Order::Width(o, width));
            }
        }
        Ok(plan)
    }

    /// A plan of a change that is neither a load nor a step and moves no object: the orders of each cell.
    fn orders_to(&mut self, orders: impl Fn(u32) -> Vec<Order>) -> Plan {
        let cells = self.cells();
        self.pending = Some(Pending { step: false, added: vec![Vec::new(); cells], change: None });
        Plan { orders: (0..cells as u32).map(orders).collect(), ..Plan::default() }
    }

    /// The own widths of the objects added to a cell, by their local ids there: the orders after the addition.
    fn widths_of(&self, added: &[u32], c: u32) -> Vec<Order> {
        added.iter().filter_map(|&o| self.widths.get(&o).map(|&w| Order::Width(self.local(o, c).expect("added"), Some(w)))).collect()
    }

    /// Loads objects at rest (as `World::add_objects`): the result of each input in order, its global id or the error
    /// that refused it (an invalid input, or a preparation the world box rejects); and the plan that adds the accepted
    /// ones to the cells whose sub-boxes they meet. The first plan of a ledger gives every cell the world box.
    pub fn add_objects(&mut self, inputs: Vec<ObjectInput>) -> (Vec<Result<u32, MeshError>>, Plan) {
        assert!(self.pending.is_none(), "the last plan is joined before the next");
        let mut results = Vec::with_capacity(inputs.len());
        let mut seeds = Vec::new();
        for input in inputs {
            if let Err(e) = input.validate() {
                results.push(Err(e));
                continue;
            }
            let rest = prepare(&self.map, &input);
            if let Some(e) = &rest.report.rejected {
                results.push(Err(e.clone()));
                continue;
            }
            let o = self.objects.len() as u32;
            if let Some(b) = rest.surface.as_deref().and_then(object_box) {
                self.boxes.set(o, b);
            }
            let centre = rotation_centre(&input.positions);
            let posed = prepare_posed(&self.map, &input, &rest, &Pose::REST, centre).0;
            self.open.push(posed.surface.is_some() && posed.report.open > 0);
            self.posed.push(posed.surface);
            self.held_state.push(Held::default());
            self.centres.push(centre);
            self.objects.push(input);
            self.rest.push(rest);
            self.poses.push(Pose::REST);
            self.held.push(Vec::new());
            self.component_of.push(NONE);
            seeds.push(o);
            results.push(Ok(o));
        }
        for ids in &mut self.ids {
            ids.resize(self.objects.len(), GONE);
        }
        let plan = self.plan(seeds, &[], false);
        (results, plan)
    }

    /// One step (as `World::set_poses`): the plan that carries out the poses in every cell holding a given object,
    /// with the transfers the new boxes make. Only an invalid input rejects a step, with the world's rules
    /// (`poz-gecersiz`, `cerceve-disi`); then nothing changes. A cell holding an object out of the mesh steps in every
    /// frame, as the single world tries every such object again at every step: with no pose of its own it gives one of
    /// them its pose again.
    pub fn set_poses(&mut self, poses: &[(u32, Pose)]) -> Result<Plan, MeshError> {
        assert!(self.pending.is_none(), "the last plan is joined before the next");
        let step = self.steps + 1;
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
            pose.check().map_err(|e| invalid(&object.name, e.message))?;
        }
        // The boxes come from the preparation the worlds make (K6): the same function, the same mapping.
        let mut given: Vec<(u32, Pose, Prepared)> = poses
            .iter()
            .map(|&(o, pose)| {
                let k = o as usize;
                (o, pose, prepare_posed(&self.map, &self.objects[k], &self.rest[k], &pose, self.centres[k]).0)
            })
            .collect();
        given.sort_by_key(|g| g.0);
        // The lowest object out of the cube rejects the step, as in the world.
        let outside = given.iter().find_map(|(o, _, p)| p.report.rejected.as_ref().filter(|e| e.rule == "cerceve-disi").map(|e| (*o, e)));
        if let Some((o, e)) = outside {
            let name = &self.objects[o as usize].name;
            let message = e.message.strip_prefix(name.as_str()).and_then(|m| m.strip_prefix(": ")).unwrap_or(&e.message);
            return Err(MeshError::new(e.rule, format!("{name}: step {step}: {message}")));
        }
        let mut seeds = Vec::new();
        for (o, pose, prepared) in &given {
            let (o, b) = (*o, prepared.surface.as_deref().and_then(object_box));
            self.poses[o as usize] = *pose;
            self.posed[o as usize] = prepared.surface.clone();
            self.open[o as usize] = prepared.surface.is_some() && prepared.report.open > 0;
            if self.boxes.get(o).copied() != b {
                match b {
                    Some(b) => self.boxes.set(o, b),
                    None => {
                        self.boxes.remove(o);
                    }
                }
                seeds.push(o);
            }
        }
        self.steps = step;
        let given: Vec<(u32, Pose)> = given.into_iter().map(|(o, pose, _)| (o, pose)).collect();
        let mut plan = self.plan(seeds, &given, true);
        self.given = given.iter().map(|g| g.0).collect();
        self.rebalance(&mut plan);
        Ok(plan)
    }

    /// Whether the step just planned changes the split (T1.8b): a split by the poses of its cells first, else a merge
    /// of a quiet membrane; the change goes into the plan.
    fn rebalance(&mut self, plan: &mut Plan) {
        if self.balance.split == 0 {
            return;
        }
        let posed = self.posed();
        let merge = self.quiet_membrane(&posed);
        let new = self.split_by_poses().or_else(|| merge.map(|(k, m)| self.split.without(k, m)));
        if let Some(new) = new {
            self.change_to(new, plan);
        }
    }

    /// The split with membranes added until no cell has more posed objects than `Balance::split`, or `Balance::most`
    /// cells, or no membrane parts the posed objects of the cell that has the most so that each side counts at most
    /// three quarters of them (or no more than the threshold); None when none was added. A posed object counts in the cells its component's box, grown by the entry distance, meets.
    /// The membrane goes through that cell between the posed objects, ordered by their centres, near their middle
    /// (`middle_cut`): where none of them meets both sides if it can, else between the two middle centres; on the axis
    /// where it parts them nearest the middle, then where they spread the most; the first of these that relieves the
    /// cell (K35 of this repository).
    fn split_by_poses(&self) -> Option<GridSplit> {
        let boxes: Vec<Posed> = self
            .given
            .iter()
            .filter_map(|&o| {
                let own = *self.boxes.get(o)?;
                let reach = if self.by_closure() { own } else { self.components.get(&self.component_of[o as usize]).map_or(own, |c| self.component_box(c)) };
                Some(Posed { reach, centre: [0, 1, 2].map(|k| own.lo[k] + own.hi[k]) })
            })
            .collect();
        let mut split = self.split.clone();
        loop {
            let mut members: Vec<Vec<usize>> = vec![Vec::new(); split.cells()];
            for (i, posed) in boxes.iter().enumerate() {
                for c in split.cells_met(&posed.reach, self.entry) {
                    members[c as usize].push(i);
                }
            }
            let hot = (0..members.len()).max_by_key(|&c| (members[c].len(), std::cmp::Reverse(c))).expect("a cell");
            if members[hot].len() as u32 <= self.balance.split {
                break;
            }
            let (lo, hi) = split.sub_box(hot as u32);
            let posed: Vec<&Posed> = members[hot].iter().map(|&i| &boxes[i]).collect();
            let cuts = [0, 1, 2].map(|k| middle_cut(&posed, k, self.entry, lo[k], hi[k]));
            let spread = |k: usize| posed.iter().map(|p| p.centre[k]).max().unwrap_or(0) - posed.iter().map(|p| p.centre[k]).min().unwrap_or(0);
            let mut candidates: Vec<(usize, Cut)> = (0..3).filter_map(|k| cuts[k].map(|c| (k, c))).collect();
            candidates.sort_by_key(|&(k, c)| (!c.free, c.off, std::cmp::Reverse(spread(k)), k));
            // A membrane is added only if it relieves the hot cell (K35; B-12): each of the cells it makes of the hot
            // one counts at most three quarters of its posed objects, or no more than the balance's split. A posed
            // object whose component spans the cell counts on both sides: a membrane that parts few of them builds
            // cells that hold nearly all of it again.
            let n = members[hot].len();
            let relieves = |k: usize, m: i64| {
                let new = split.with(k, m);
                let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
                for &i in &members[hot] {
                    for c in new.cells_met(&boxes[i].reach, self.entry) {
                        let (a, b) = new.sub_box(c);
                        if (0..3).all(|j| lo[j] <= a[j] && b[j] <= hi[j]) {
                            *counts.entry(c).or_insert(0) += 1;
                        }
                    }
                }
                counts.values().all(|&side| 4 * side <= 3 * n || side <= self.balance.split as usize)
            };
            let Some((k, Cut { at: m, .. })) = candidates.into_iter().find(|&(k, c)| relieves(k, c.at)) else {
                break;
            };
            let n = &split.planes[k];
            if split.cells() / (n.len() + 1) * (n.len() + 2) > self.balance.most {
                break;
            }
            split = split.with(k, m);
        }
        (split != self.split).then_some(split)
    }

    /// The quiet steps of the membranes a split added, counted on with this step's posed objects by cell; the first
    /// membrane quiet for `Balance::quiet` steps, by axis and place.
    fn quiet_membrane(&mut self, posed: &[u32]) -> Option<(usize, i64)> {
        let split = &self.split;
        for k in 0..3 {
            for (j, &m) in split.planes[k].iter().enumerate() {
                if self.base[k].contains(&m) {
                    continue;
                }
                let calm = (0..split.cells() as u32).filter(|&c| split.slabs(c)[k] == j).all(|c| {
                    let mut across = split.slabs(c);
                    across[k] += 1;
                    posed[c as usize] + posed[split.cell(across) as usize] <= self.balance.merge
                });
                let count = self.quiet.entry((k, m)).or_insert(0);
                *count = if calm { *count + 1 } else { 0 };
            }
        }
        self.quiet.iter().find(|&(_, &n)| n >= self.balance.quiet).map(|(&km, _)| km)
    }

    /// The box of a component: the join of its objects' boxes.
    fn component_box(&self, c: &Component) -> Aabb {
        c.objects.iter().map(|&o| *self.boxes.get(o).expect("an object of a component has a box")).reduce(|a, b| a.join(&b)).expect("a component has objects")
    }

    /// Puts the change to the split `new` into the plan just made: each new cell whose sub-box is an old one's keeps
    /// that world; every other is built in this frame on a new world, with the components whose box grown by the
    /// entry distance meets its sub-box and the objects without a box of the old cells it overlaps, at rest and then
    /// at their poses. The old cells that no new cell keeps have no orders in the frame: the built ones replace them.
    fn change_to(&mut self, new: GridSplit, plan: &mut Plan) {
        let old: BTreeMap<(Point, Point), u32> = (0..self.cells() as u32).map(|c| (self.split.sub_box(c), c)).collect();
        let mut sources = Vec::new();
        let mut built: Vec<Vec<u32>> = Vec::new();
        let mut index: BTreeMap<u32, usize> = BTreeMap::new();
        for c in 0..new.cells() as u32 {
            match old.get(&new.sub_box(c)) {
                Some(&k) => sources.push(Source::Kept(k)),
                None => {
                    index.insert(c, built.len());
                    sources.push(Source::Built(built.len() as u32));
                    built.push(Vec::new());
                }
            }
        }
        let mut own_built: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); built.len()];
        if self.by_closure() {
            let own = self.owners(&new, None);
            let arrangements = self.arrangements();
            for (&c, &i) in &index {
                built[i].extend(self.closure(&own[c as usize], &arrangements));
                own_built[i] = own[c as usize].clone();
            }
        } else {
            for component in self.components.values() {
                for c in new.cells_met(&self.component_box(component), self.entry) {
                    if let Some(&i) = index.get(&c) {
                        built[i].extend(&component.objects);
                    }
                }
            }
        }
        let overlap = |a: (Point, Point), b: (Point, Point)| (0..3).all(|k| a.0[k] <= b.1[k] && b.0[k] <= a.1[k]);
        for (o, &component) in self.component_of.iter().enumerate() {
            if component != NONE || self.boxes.get(o as u32).is_some() {
                continue;
            }
            for &(c, _) in &self.held[o] {
                for (&n, &i) in &index {
                    if overlap(self.split.sub_box(c), new.sub_box(n)) {
                        built[i].push(o as u32);
                        own_built[i].insert(o as u32);
                    }
                }
            }
        }
        for objects in &mut built {
            objects.sort_unstable();
            objects.dedup();
        }
        let kept: BTreeSet<u32> = sources.iter().filter_map(|s| if let Source::Kept(c) = s { Some(*c) } else { None }).collect();
        let pending = self.pending.as_mut().expect("the plan just made");
        for c in 0..self.split.cells() {
            if !kept.contains(&(c as u32)) {
                plan.orders[c].clear();
                pending.added[c].clear();
            }
        }
        plan.build = built
            .iter()
            .map(|objects| {
                let mut orders = vec![Order::Frame { lo: self.frame.0, hi: self.frame.1 }];
                if self.gap.is_some() {
                    orders.push(Order::Gap(self.gap));
                }
                orders.push(Order::Add(objects.iter().map(|&o| (o, self.objects[o as usize].clone())).collect()));
                orders.extend(objects.iter().filter_map(|&o| self.widths.get(&o).map(|&w| Order::Width(o, Some(w)))));
                let poses: Vec<(u32, Pose)> = objects.iter().filter(|&&o| !self.poses[o as usize].is_identity()).map(|&o| (o, self.poses[o as usize])).collect();
                if !poses.is_empty() {
                    orders.push(Order::Poses(poses));
                }
                orders
            })
            .collect();
        plan.built = built.iter().map(|b| b.len() as u32).sum();
        plan.sources = sources.clone();
        pending.change = Some(Change { split: new, sources, built, own: own_built });
    }

    /// Joins the cells' reports of the last plan, by cell: what each world shows, by global ids, the overlaps, contacts
    /// and objects out of the mesh of each component from its home. Returns the overlap events of a step (none for a
    /// load), each pair against its last observed state as the world measures it (docs/mimari/hareket.md "2.
    /// Olaylar"). Fails with `hucre-plani` when a cell did not do what the plan said (an order failed, or its addition
    /// gave other ids); the ledger and the cells are then apart and cannot go on.
    ///
    /// A plan that changes the split (T1.8b) has the reports of the old cells and then those of the built ones, in
    /// the order of `Plan::build`; once they are joined the new split takes over (`Plan::sources`).
    pub fn join(&mut self, reports: Vec<SectorReport>) -> Result<Vec<OverlapEvent>, MeshError> {
        let pending = self.pending.take().expect("a plan to join");
        let apart = |c: usize, why: String| MeshError::new("hucre-plani", format!("cell {c}: {why}"));
        let built = pending.change.as_ref().map_or(0, |x| x.built.len());
        if reports.len() != self.cells() + built {
            return Err(MeshError::new("hucre-plani", format!("{} reports for {} cells and {built} built", reports.len(), self.cells())));
        }
        let mut reports = reports;
        let built_reports = reports.split_off(self.cells());
        for (c, report) in reports.into_iter().enumerate() {
            if let Some(e) = report.failed {
                return Err(apart(c, format!("an order failed: {}: {}", e.rule, e.message)));
            }
            if report.added != pending.added[c] {
                return Err(apart(c, format!("the addition gave the local ids {:?}, the plan {:?}", report.added, pending.added[c])));
            }
            if report.worked {
                self.shown[c] = shown_globally(report);
            }
        }
        if let Some(change) = pending.change {
            let mut shown = Vec::with_capacity(built);
            for (i, report) in built_reports.into_iter().enumerate() {
                let why = |w: String| MeshError::new("hucre-plani", format!("built cell {i}: {w}"));
                if let Some(e) = &report.failed {
                    return Err(why(format!("an order failed: {}: {}", e.rule, e.message)));
                }
                if report.added != change.built[i] {
                    return Err(why(format!("the addition gave the local ids {:?}", report.added)));
                }
                shown.push(shown_globally(report));
            }
            self.take_over(change, shown);
        }
        let at_home = |c: usize, o: u32| self.home(o) == Some(c as u32);
        let mut overlaps: Vec<Overlap> = Vec::new();
        let mut contacts: Vec<Contact> = Vec::new();
        let mut unmeshed: BTreeMap<u32, Unmeshed> = BTreeMap::new();
        let mut gapped: BTreeSet<u32> = BTreeSet::new();
        for (c, shown) in self.shown.iter().enumerate() {
            overlaps.extend(shown.overlaps.iter().filter(|x| at_home(c, x.objects[0])));
            contacts.extend(shown.contacts.iter().filter(|x| at_home(c, x.objects[0])));
            gapped.extend(shown.gapped.iter().filter(|&&o| at_home(c, o)));
            for u in &shown.unmeshed {
                // From the home; an object without a box from the first cell that holds it.
                if at_home(c, u.object) || (self.home(u.object).is_none() && !unmeshed.contains_key(&u.object)) {
                    unmeshed.insert(u.object, u.clone());
                }
            }
        }
        overlaps.sort_by_key(|x| x.pair());
        contacts.sort_unstable();
        let unmeshed: Vec<Unmeshed> = unmeshed.into_values().collect();
        let events = if pending.step {
            let (events, carried) = observed_events(&self.overlaps, &self.carried, &overlaps, &unmeshed);
            self.carried = carried;
            events
        } else {
            Vec::new()
        };
        (self.overlaps, self.contacts, self.unmeshed) = (overlaps, contacts, unmeshed);
        self.gapped = gapped.into_iter().collect();
        Ok(events)
    }

    /// The new split takes over (T1.8b): each cell's objects and what it showed from the old cell it keeps or from
    /// its build, the cells holding each object, and the homes on the new split. The quiet steps count again.
    fn take_over(&mut self, change: Change, built: Vec<Shown>) {
        let mut old_ids: Vec<Option<Vec<u32>>> = std::mem::take(&mut self.ids).into_iter().map(Some).collect();
        let mut old_shown: Vec<Option<Shown>> = std::mem::take(&mut self.shown).into_iter().map(Some).collect();
        let mut old_own: Vec<Option<BTreeSet<u32>>> = std::mem::take(&mut self.own).into_iter().map(Some).collect();
        let mut built_own: Vec<Option<BTreeSet<u32>>> = change.own.into_iter().map(Some).collect();
        let mut built: Vec<Option<Shown>> = built.into_iter().map(Some).collect();
        // A built cell's table of ids: its objects in their global ids.
        let n = self.objects.len();
        let mut lists: Vec<Option<Vec<u32>>> = change
            .built
            .into_iter()
            .map(|objects| {
                let mut ids = vec![GONE; n];
                for o in objects {
                    ids[o as usize] = o;
                }
                Some(ids)
            })
            .collect();
        for source in &change.sources {
            let (ids, shown, own) = match *source {
                Source::Kept(c) => (old_ids[c as usize].take(), old_shown[c as usize].take(), old_own[c as usize].take()),
                Source::Built(i) => (lists[i as usize].take(), built[i as usize].take(), built_own[i as usize].take()),
            };
            self.ids.push(ids.expect("one cell to a source"));
            self.shown.push(shown.expect("one cell to a source"));
            self.own.push(own.expect("one cell to a source"));
        }
        for held in &mut self.held {
            held.clear();
        }
        for (c, ids) in self.ids.iter().enumerate() {
            for (l, &o) in ids.iter().enumerate() {
                if o != GONE {
                    self.held[o as usize].push((c as u32, l as u32));
                }
            }
        }
        self.split = change.split;
        let homes: Vec<(u32, u32)> = self
            .components
            .iter()
            .map(|(&first, c)| {
                let own = self.boxes.get(c.objects[0]).expect("a box");
                (first, self.cell_at([0, 1, 2].map(|k| own.lo[k] + own.hi[k])))
            })
            .collect();
        for (first, home) in homes {
            self.components.get_mut(&first).expect("a component").home = home;
            debug_assert!(self.by_closure() || self.held[first as usize].iter().any(|&(c, _)| c == home), "the home of a component holds it");
        }
        self.quiet.clear();
        self.changes += 1;
    }

    /// The plan of a change whose `seeds` got new boxes (ascending or not): their old components dissolve, the new
    /// components that hold them are found, each takes its home and its cells, and every cell gets its removals, its
    /// addition and, for a step, the poses `given` (ascending) of the objects it holds.
    fn plan(&mut self, seeds: Vec<u32>, given: &[(u32, Pose)], step: bool) -> Plan {
        let cells = self.cells();
        let mut plan = Plan::default();
        let mut removals: Vec<Vec<u32>> = vec![Vec::new(); cells];
        let mut added: Vec<Vec<u32>> = vec![Vec::new(); cells];
        // The objects whose surfaces changed: the envelope's closure looks at them again (T1.21).
        let changed: BTreeSet<u32> = seeds.iter().copied().chain(given.iter().map(|g| g.0)).collect();
        // The old components of the seeds dissolve: their objects are found again.
        let mut start: BTreeSet<u32> = BTreeSet::new();
        for s in seeds {
            start.insert(s);
            if let Some(old) = self.components.remove(&self.component_of[s as usize]) {
                start.extend(old.objects);
            }
        }
        for &o in &start {
            self.component_of[o as usize] = NONE;
        }
        let boxes = &self.boxes;
        let found = components(boxes, start.iter().copied(), &|o| boxes.get(o).is_some());
        for objects in found {
            // A component the new one reached without a seed dissolves into it: none of its objects moved, so all of
            // them are in the new one.
            for &o in &objects {
                self.components.remove(&self.component_of[o as usize]);
            }
            let first = objects[0];
            for &o in &objects {
                self.component_of[o as usize] = first;
            }
            let b = objects.iter().map(|&o| self.boxes.get(o).copied().expect("an object of a component has a box")).reduce(|a, b| a.join(&b)).expect("a component has objects");
            let own = self.boxes.get(first).expect("a box");
            let home = self.cell_at([0, 1, 2].map(|k| own.lo[k] + own.hi[k]));
            let was: BTreeSet<u32> = objects.iter().flat_map(|&o| self.held[o as usize].iter().map(|&(c, _)| c)).collect();
            let near = self.cells_met(&b, self.entry);
            let kept = self.cells_met(&b, self.exit);
            let now: BTreeSet<u32> = near.iter().copied().chain(was.iter().copied().filter(|c| kept.contains(c))).collect();
            debug_assert!(now.contains(&home), "the home of a component meets its box");
            for &c in was.union(&now) {
                let here = |o: u32| self.local(o, c).is_some();
                for &o in &objects {
                    match (here(o), now.contains(&c)) {
                        (true, false) => {
                            removals[c as usize].push(o);
                            plan.left += 1;
                        }
                        (false, true) => {
                            added[c as usize].push(o);
                            plan.entered += 1;
                        }
                        _ => {}
                    }
                }
            }
            self.components.insert(first, Component { objects, home });
        }
        // In the envelope's closure the cells' objects follow it, not the components (T1.21).
        if self.by_closure() {
            self.relook(&changed);
            let own = self.owners(&self.split, Some(&self.own));
            let arrangements = self.arrangements();
            (removals, added) = (vec![Vec::new(); cells], vec![Vec::new(); cells]);
            (plan.entered, plan.left) = (0, 0);
            for (c, own_c) in own.iter().enumerate() {
                let target = self.closure(own_c, &arrangements);
                let now: BTreeSet<u32> = self.ids[c].iter().copied().filter(|&o| o != GONE).collect();
                removals[c] = now.difference(&target).copied().collect();
                added[c] = target.difference(&now).copied().collect();
                plan.left += removals[c].len() as u32;
                plan.entered += added[c].len() as u32;
            }
            self.own = own;
        }
        // The tables follow the orders: the removed objects' slots empty, the added objects take their global ids.
        for c in 0..cells {
            for &o in &removals[c] {
                self.ids[c][o as usize] = GONE;
                self.held[o as usize].retain(|&(x, _)| x != c as u32);
            }
            added[c].sort_unstable();
            for &o in &added[c] {
                self.ids[c][o as usize] = o;
                let held = &mut self.held[o as usize];
                let at = held.partition_point(|&(x, _)| x < c as u32);
                held.insert(at, (c as u32, o));
            }
        }
        let mut poses: Vec<Vec<(u32, Pose)>> = vec![Vec::new(); cells];
        for &(o, pose) in given {
            for &(c, l) in &self.held[o as usize] {
                poses[c as usize].push((l, pose));
            }
        }
        for c in 0..cells {
            for &o in &added[c] {
                let pose = self.poses[o as usize];
                if given.binary_search_by_key(&o, |g| g.0).is_err() && !pose.is_identity() {
                    poses[c].push((self.local(o, c as u32).expect("added"), pose));
                }
            }
            // A cell with an object out of the mesh tries it again at every step (as the single world does).
            if step && poses[c].is_empty() {
                let out = self.shown[c].unmeshed.iter().map(|u| u.object).find(|&o| self.local(o, c as u32).is_some());
                if let Some(o) = out {
                    poses[c].push((self.local(o, c as u32).expect("held"), self.poses[o as usize]));
                }
            }
            poses[c].sort_unstable_by_key(|p| p.0);
        }
        let first = !self.framed;
        self.framed = true;
        let mut pending = Pending { step, added: vec![Vec::new(); cells], change: None };
        plan.orders = (0..cells)
            .map(|c| {
                let mut orders = Vec::new();
                if first {
                    orders.push(Order::Frame { lo: self.frame.0, hi: self.frame.1 });
                }
                orders.extend(removals[c].iter().map(|&l| Order::Remove(l)));
                if !added[c].is_empty() {
                    pending.added[c] = added[c].clone();
                    orders.push(Order::Add(added[c].iter().map(|&o| (o, self.objects[o as usize].clone())).collect()));
                    orders.extend(self.widths_of(&added[c], c as u32));
                }
                if !poses[c].is_empty() {
                    orders.push(Order::Poses(std::mem::take(&mut poses[c])));
                }
                orders
            })
            .collect();
        self.pending = Some(pending);
        plan
    }

    /// The local id of object o in cell c, if c holds it.
    pub fn local(&self, o: u32, c: u32) -> Option<u32> {
        let held = &self.held[o as usize];
        held.binary_search_by_key(&c, |&(x, _)| x).ok().map(|i| held[i].1)
    }

    /// The cell whose closed sub-box holds the point of twice the coordinates `twice` (the smaller cell on a
    /// membrane).
    fn cell_at(&self, twice: [i64; 3]) -> u32 {
        self.split.cell_at(twice)
    }

    /// The cells whose closed sub-boxes the box grown by d meets, ascending.
    fn cells_met(&self, b: &Aabb, d: i64) -> Vec<u32> {
        self.split.cells_met(b, d)
    }

    /// The index of the cell of the slabs (ix, iy, iz).
    pub fn cell(&self, at: [usize; 3]) -> u32 {
        self.split.cell(at)
    }
}

/// What a cell's report shows: its local ids are the global ids (K38).
fn shown_globally(report: SectorReport) -> Shown {
    Shown { overlaps: report.overlaps, contacts: report.contacts, unmeshed: report.unmeshed, gapped: report.gapped }
}

/// A posed object as a split sees it: the box of its component and twice the centre of its own box, on the grid.
struct Posed {
    reach: Aabb,
    centre: [i64; 3],
}

/// A membrane through a cell: its place, whether no posed object grown by the entry distance meets both its sides,
/// and how far from the middle of the objects it parts them.
#[derive(Clone, Copy)]
struct Cut {
    at: i64,
    free: bool,
    off: usize,
}

/// The membrane on axis k strictly inside (lo, hi) that parts the posed objects, ordered by their centres, into the
/// first i and the rest, i as near the middle as it can be: at a gap of their centres; in the middle half of them,
/// first where the boxes grown by d of the two parts do not meet (half way between them), else between the two
/// centres. None when no membrane parts them.
fn middle_cut(posed: &[&Posed], k: usize, d: i64, lo: i64, hi: i64) -> Option<Cut> {
    let mut order: Vec<&Posed> = posed.to_vec();
    order.sort_by_key(|p| p.centre[k]);
    let n = order.len();
    let mut gaps: Vec<usize> = (1..n).filter(|&i| order[i - 1].centre[k] < order[i].centre[k]).collect();
    gaps.sort_by_key(|&i| (i.abs_diff(n / 2), i));
    let inside = |m: i64| lo < m && m < hi;
    let free = gaps.iter().filter(|&&i| i.abs_diff(n / 2) <= n / 4).find_map(|&i| {
        let below = order[..i].iter().map(|p| p.reach.hi[k] + d).max()?;
        let above = order[i..].iter().map(|p| p.reach.lo[k] - d).min()?;
        let m = (below + above).div_euclid(2);
        (below < m && m < above && inside(m)).then_some(Cut { at: m, free: true, off: i.abs_diff(n / 2) })
    });
    free.or_else(|| {
        gaps.iter().find_map(|&i| {
            let (a, b) = (order[i - 1].centre[k], order[i].centre[k]);
            let m = [(a + b).div_euclid(4), (a + 1).div_euclid(2)].into_iter().find(|&m| a <= 2 * m && 2 * m < b && inside(m))?;
            Some(Cut { at: m, free: false, off: i.abs_diff(n / 2) })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenes::{ObjectKind, object_scene};

    /// A box with the corners lo and hi.
    fn cuboid(name: &str, lo: [f64; 3], hi: [f64; 3]) -> ObjectInput {
        let mut o = object_scene(ObjectKind::Box, 0, 0).remove(0);
        o.positions = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] })).collect();
        o.name = name.into();
        o
    }

    #[test]
    fn a_tet_is_drawn_by_the_cell_of_its_centroid() {
        // The cube's six tets about its main diagonal: the centroids of their corners lie at multiples of S / 4. A
        // membrane at S / 2 on x passes through some of them (the smaller cell draws those); one at S / 4 + 1 on z
        // only splits them.
        let mesh = Mesh::new_cube(1);
        let split = GridSplit { planes: [vec![S / 2], vec![], vec![S / 4 + 1]] };
        let mut on = 0;
        for t in mesh.active_tets() {
            let sum = mesh.tet(t).vertices().iter().fold([0i64; 3], |acc, &v| {
                let p = mesh.position(v);
                [0, 1, 2].map(|k| acc[k] + p[k])
            });
            let x = (sum[0] > 4 * (S / 2)) as usize;
            let z = (sum[2] > 4 * (S / 4 + 1)) as usize;
            assert_eq!(split.cell_of_tet(&mesh, t), split.cell([x, 0, z]), "tet {t}, corners summing to {sum:?}");
            on += (sum[0] == 4 * (S / 2)) as usize;
        }
        assert!(on > 0, "a centroid lies on the membrane");
    }

    fn shift(x: f64, y: f64, z: f64) -> Pose {
        Pose { q: [0.0, 0.0, 0.0, 1.0], t: [x, y, z] }
    }

    /// A split scene on its worlds, beside the single world that takes the same loads and steps.
    struct Run {
        ledger: Ledger,
        worlds: Vec<World>,
        single: World,
    }

    impl Run {
        fn new(frame: ([f64; 3], [f64; 3]), split: &Split, entry: f64, exit: f64, objects: Vec<ObjectInput>) -> Self {
            let ledger = Ledger::new(frame, split, entry, exit).unwrap();
            let worlds = (0..ledger.cells()).map(|_| World::new(7)).collect();
            let mut single = World::new(7);
            single.set_frame(frame.0, frame.1).unwrap();
            let mut run = Self { ledger, worlds, single };
            let (results, plan) = run.ledger.add_objects(objects.clone());
            assert!(results.iter().all(|r| r.is_ok()));
            run.carry(plan);
            assert!(run.single.add_objects(objects).iter().all(|r| r.is_ok()));
            run.check();
            run
        }

        fn carry(&mut self, plan: Plan) -> Vec<OverlapEvent> {
            let mut reports: Vec<SectorReport> = self.worlds.iter_mut().zip(plan.orders).map(|(w, orders)| carry_out(w, orders)).collect();
            let mut built = Vec::new();
            for orders in plan.build {
                let mut world = World::new(7);
                reports.push(carry_out(&mut world, orders));
                built.push(world);
            }
            for r in &reports {
                assert!(r.paths.iter().all(|&p| p != "rebuild"), "a cell's change is local: {:?}", r.paths);
            }
            let events = self.ledger.join(reports).unwrap();
            if !plan.sources.is_empty() {
                self.worlds = rearrange(std::mem::take(&mut self.worlds), built, &plan.sources);
            }
            assert_eq!(self.worlds.len(), self.ledger.cells());
            events
        }

        /// One step in the cells and in the single world; the plan's transfers (entered, left, again).
        fn step(&mut self, poses: &[(u32, Pose)]) -> [u32; 3] {
            self.step_with_events(poses).0
        }

        fn step_with_events(&mut self, poses: &[(u32, Pose)]) -> ([u32; 3], Vec<OverlapEvent>) {
            let plan = self.ledger.set_poses(poses).unwrap();
            let moved = [plan.entered, plan.left, plan.again];
            let events = self.carry(plan);
            self.single.set_poses(poses).unwrap();
            assert_eq!(events, self.single.report().unwrap().events, "the events of step {}", self.ledger.steps());
            self.check();
            (moved, events)
        }

        /// Every copy of every object shows the single world's representation; the joined lists are the single
        /// world's; every cell holds the components that meet its sub-box with their local ids in global order.
        fn check(&self) {
            for (c, w) in self.worlds.iter().enumerate() {
                for (l, &o) in self.ledger.ids(c as u32).iter().enumerate() {
                    if o != GONE {
                        assert_eq!(w.representation(l as u32), self.single.representation(o), "object {o} in cell {c}");
                    }
                }
            }
            assert_eq!(self.ledger.overlaps(), &self.single.overlaps()[..]);
            assert_eq!(self.ledger.contacts(), &self.single.contacts()[..]);
            assert_eq!(self.ledger.unmeshed(), self.single.unmeshed());
            for o in 0..self.ledger.objects().len() as u32 {
                let Some(objects) = self.ledger.component(o) else { continue };
                let home = self.ledger.home(o).unwrap();
                assert!(self.ledger.held(o).iter().any(|&(c, _)| c == home), "object {o} is held at its home");
                for &(c, _) in self.ledger.held(o) {
                    let locals: Vec<u32> = objects.iter().map(|&x| self.ledger.local(x, c).expect("the component is whole")).collect();
                    assert!(locals.windows(2).all(|w| w[0] < w[1]), "cell {c} keeps the order of {objects:?}: {locals:?}");
                }
            }
        }

        fn cells_of(&self, o: u32) -> Vec<u32> {
            self.ledger.held(o).iter().map(|&(c, _)| c).collect()
        }
    }

    const FRAME: ([f64; 3], [f64; 3]) = ([0.0, 0.0, 0.0], [40.0, 40.0, 10.0]);

    #[test]
    fn a_split_puts_a_centre_on_a_membrane_in_the_smaller_cell() {
        let ledger = Ledger::new(([0.0; 3], [4.0, 3.0, 1.0]), &Split::even([0.0; 3], [4.0, 3.0, 1.0], [4, 3, 1]), 0.0, 0.0).unwrap();
        assert_eq!(ledger.cells(), 12);
        let g = |x: f64, y: f64| ledger.map.to_grid([x, y, 0.5]).unwrap();
        let at = |x: f64, y: f64| {
            let p = g(x, y);
            ledger.cell_at(p.map(|c| 2 * c))
        };
        assert_eq!([at(0.0, 0.0), at(0.5, 0.5), at(1.0, 0.5), at(1.001, 0.5), at(4.0, 3.0), at(3.5, 1.0), at(3.5, 1.001)], [0, 0, 0, 1, 11, 3, 7]);
        let met = |lo: [f64; 2], hi: [f64; 2], d: i64| ledger.cells_met(&Aabb { lo: g(lo[0], lo[1]), hi: g(hi[0], hi[1]) }, d);
        assert_eq!(met([0.5, 0.5], [1.5, 0.9], 0), vec![0, 1]);
        assert_eq!(met([0.5, 0.5], [1.5, 1.5], 0), vec![0, 1, 4, 5]);
        assert_eq!(met([0.5, 0.5], [0.9, 0.9], 0), vec![0]);
        // Grown, the box reaches the next sub-box.
        let tenth = (0.1 * ledger.map.scale) as i64 + 1;
        assert_eq!(met([0.5, 0.5], [0.9, 0.9], tenth), vec![0, 1, 4, 5]);
        assert_eq!(met([0.0, 0.0], [4.0, 3.0], 0).len(), 12);
        assert!(Ledger::new(([0.0; 3], [4.0; 3]), &Split { membranes: [vec![2.0, 1.0], vec![], vec![]] }, 0.0, 0.0).is_err());
        assert!(Ledger::new(([0.0; 3], [4.0; 3]), &Split::even([0.0; 3], [4.0; 3], [2, 1, 1]), 1.0, 0.5).is_err());
    }

    #[test]
    fn a_box_crosses_a_membrane_and_comes_back() {
        // Two cells across x = 20, entry 1, exit 3. A box 4 wide at x 4..8 moves to x 32..36 and back, in steps of 2.
        let objects = vec![cuboid("a", [4.0, 4.0, 0.0], [8.0, 8.0, 4.0]), cuboid("b", [30.0, 30.0, 0.0], [34.0, 34.0, 6.0])];
        let mut run = Run::new(FRAME, &Split::even(FRAME.0, FRAME.1, [2, 1, 1]), 1.0, 3.0, objects);
        assert_eq!((run.cells_of(0), run.cells_of(1)), (vec![0], vec![1]));
        let mut path = Vec::new();
        for k in (1..=14).chain((0..14).rev()) {
            let moved = run.step(&[(0, shift(2.0 * k as f64, 0.0, 0.0))]);
            path.push((k, run.cells_of(0), moved));
        }
        let at = |k: i32| path.iter().find(|p| p.0 == k).map(|p| (p.1.clone(), p.2)).unwrap();
        // Going: the box's right side at 8 + 2k enters at 19 (k = 6: 20 > 19), the left side at 4 + 2k leaves at 23
        // (k = 10: 24 > 23; k = 9: 22 stays).
        assert_eq!(at(5).0, vec![0]);
        assert_eq!(path[5], (6, vec![0, 1], [1, 0, 0]));
        assert_eq!(path[8], (9, vec![0, 1], [0, 0, 0]));
        assert_eq!(path[9], (10, vec![1], [0, 1, 0]));
        // Coming back the box enters cell 0 at its left side's 21 (k = 8) and leaves cell 1 at its right side's 17.
        let back = |k: i32| path.iter().rev().find(|p| p.0 == k).map(|p| (p.1.clone(), p.2)).unwrap();
        assert_eq!(back(9), (vec![1], [0, 0, 0]));
        assert_eq!(back(8), (vec![0, 1], [1, 0, 0]));
        assert_eq!(back(5), (vec![0, 1], [0, 0, 0]));
        assert_eq!(back(4), (vec![0], [0, 1, 0]));
        assert_eq!(run.ledger.home(0), Some(0));
    }

    #[test]
    fn a_box_on_a_membrane_is_not_carried() {
        // A box over x = 20 is in both cells; small steps along the membrane and back carry nothing.
        let objects = vec![cuboid("a", [18.0, 4.0, 0.0], [22.0, 8.0, 4.0])];
        let mut run = Run::new(FRAME, &Split::even(FRAME.0, FRAME.1, [2, 1, 1]), 1.0, 3.0, objects);
        assert_eq!(run.cells_of(0), vec![0, 1]);
        for k in [1, 2, 3, 2, 1, 2, 3, 4] {
            assert_eq!(run.step(&[(0, shift(0.4 * k as f64, 0.5 * k as f64, 0.0))]), [0, 0, 0], "step to {k}");
        }
        // Between the entry and the exit distance a box neither enters nor leaves.
        let objects = vec![cuboid("a", [10.0, 4.0, 0.0], [17.5, 8.0, 4.0])];
        let mut run = Run::new(FRAME, &Split::even(FRAME.0, FRAME.1, [2, 1, 1]), 1.0, 3.0, objects);
        assert_eq!(run.cells_of(0), vec![0]);
        for k in [1, 2, 1, 2, 1] {
            assert_eq!(run.step(&[(0, shift(0.5 * k as f64, 0.0, 0.0))]), [0, 0, 0], "step to {k}");
            assert_eq!(run.cells_of(0), vec![0]);
        }
        assert_eq!(run.step(&[(0, shift(2.0, 0.0, 0.0))]), [1, 0, 0]);
        for k in [3, 2, 3, 2] {
            assert_eq!(run.step(&[(0, shift(0.5 * k as f64, 0.0, 0.0))]), [0, 0, 0], "step to {k}");
            assert_eq!(run.cells_of(0), vec![0, 1]);
        }
        assert_eq!(run.step(&[(0, shift(-1.0, 0.0, 0.0))]), [0, 1, 0]);
    }

    #[test]
    fn two_boxes_cross_on_a_corner_and_keep_their_order() {
        // Four cells around (20, 20). Box 0 starts in cell 3, box 1 in cell 0. Box 1 comes near the corner in cell 0,
        // then box 0 goes over the corner into all four cells. A cell's world numbers them by their global ids (K38):
        // cell 0 adds box 0 into its id 0 before box 1. Box 1 goes through box 0: their component is whole in all
        // four cells, box 1 enters cells 1, 2 and 3 and nothing is added again; the overlap starts and ends; both go
        // back.
        let objects = vec![cuboid("a", [30.0, 30.0, 0.0], [34.0, 34.0, 4.0]), cuboid("b", [4.0, 4.0, 1.0], [8.0, 7.0, 3.0])];
        let mut run = Run::new(FRAME, &Split::even(FRAME.0, FRAME.1, [2, 2, 1]), 1.0, 3.0, objects);
        assert_eq!((run.cells_of(0), run.cells_of(1)), (vec![3], vec![0]));
        assert_eq!(run.step(&[(1, shift(10.0, 10.0, 0.0))]), [0, 0, 0]);
        assert_eq!(run.step(&[(0, shift(-12.0, -12.0, 0.0))]), [3, 0, 0]);
        assert_eq!(run.cells_of(0), vec![0, 1, 2, 3]);
        assert_eq!(run.ledger.ids(0), &[0, 1]);
        let (moved, events) = run.step_with_events(&[(1, shift(12.0, 12.0, 0.0))]);
        assert_eq!(moved, [3, 0, 0], "box 1 enters cells 1, 2 and 3");
        assert_eq!(run.ledger.ids(0), &[0, 1]);
        assert_eq!(run.ledger.component(0), Some(&[0, 1][..]));
        assert_eq!(events.iter().map(|e| e.change).collect::<Vec<_>>(), [crate::world::OverlapChange::Started]);
        let (_, events) = run.step_with_events(&[(1, shift(16.0, 16.0, 0.0))]);
        assert!(events.is_empty());
        let (_, events) = run.step_with_events(&[(1, shift(20.0, 20.0, 0.0))]);
        assert_eq!(events.iter().map(|e| e.change).collect::<Vec<_>>(), [crate::world::OverlapChange::Ended]);
        run.step(&[(0, Pose::REST)]);
        run.step(&[(1, Pose::REST)]);
        assert_eq!((run.cells_of(0), run.cells_of(1)), (vec![3], vec![0]));
        assert!(run.ledger.overlaps().is_empty());
    }

    #[test]
    fn a_crowd_splits_its_cell_and_the_quiet_cells_merge_again() {
        // Two cells across x = 20. Ten boxes in cell 0, two rows of five, step together: more than four poses in one
        // cell split it until no cell has more, through the middle of the crowd. Then only a box of cell 1 steps: the
        // membranes the splits added go again, one at a time, each after three quiet steps.
        let balance = Balance { split: 4, merge: 1, quiet: 3, most: 16 };
        let mut objects: Vec<ObjectInput> = (0..10).map(|k| {
            let (x, y) = (2.0 + 3.0 * (k % 5) as f64, 10.0 + 12.0 * (k / 5) as f64);
            cuboid(&format!("c{k}"), [x, y, 0.0], [x + 2.0, y + 2.0, 3.0])
        }).collect();
        objects.push(cuboid("far", [30.0, 30.0, 0.0], [34.0, 34.0, 4.0]));
        let base = Split::even(FRAME.0, FRAME.1, [2, 1, 1]);
        let run_once = || {
            let mut run = Run::new(FRAME, &base, 1.0, 3.0, objects.clone());
            run.ledger.set_balance(balance);
            let mut cells = Vec::new();
            for k in 1..=4 {
                let poses: Vec<(u32, Pose)> = (0..10).map(|o| (o, shift(0.0, 0.0, 0.5 * k as f64))).collect();
                run.step(&poses);
                cells.push(run.ledger.cells());
                assert!(run.ledger.posed().iter().all(|&n| n <= 4), "step {k}: {:?}", run.ledger.posed());
            }
            for k in 1..=30 {
                run.step(&[(10, shift(0.1 * (k % 2) as f64, 0.0, 0.0))]);
                cells.push(run.ledger.cells());
            }
            (run.ledger.membranes().clone(), cells, run.worlds.iter().map(|w| w.mesh().digest()).collect::<Vec<_>>(), run.ledger.changes())
        };
        let (membranes, cells, digests, changes) = run_once();
        println!("cells by step: {cells:?}; {changes} changes");
        // The first step splits: the crowd's two rows and its columns part; the next steps keep the split.
        assert!(cells[0] > 2 && cells[..4].iter().all(|&n| n == cells[0]), "{cells:?}");
        // Back to the split given, one membrane at a time.
        assert_eq!(membranes, [vec![run_once_grid(&base)], vec![], vec![]]);
        assert_eq!(*cells.last().unwrap(), 2);
        assert!(cells.windows(2).skip(4).all(|w| w[1] <= w[0]), "{cells:?}");
        assert!(changes >= 3, "a split, then merges: {changes}");
        // The same input, the same splits and meshes (K4).
        assert_eq!(run_once(), (membranes, cells, digests, changes));
    }

    /// The membrane of `Split::even` over FRAME in two cells on x, on the grid.
    fn run_once_grid(split: &Split) -> i64 {
        Ledger::new(FRAME, split, 0.0, 0.0).unwrap().membranes()[0][0]
    }

    #[test]
    fn a_rejected_step_changes_nothing() {
        let objects = vec![cuboid("a", [4.0, 4.0, 0.0], [8.0, 8.0, 4.0])];
        let mut run = Run::new(FRAME, &Split::even(FRAME.0, FRAME.1, [2, 1, 1]), 1.0, 3.0, objects);
        for poses in [vec![], vec![(1, Pose::REST)], vec![(0, Pose::REST), (0, Pose::REST)], vec![(0, shift(f64::NAN, 0.0, 0.0))], vec![(0, shift(-500.0, 0.0, 0.0))]] {
            let ours = run.ledger.set_poses(&poses).unwrap_err();
            let single = run.single.set_poses(&poses).unwrap_err();
            assert_eq!((ours.rule, &ours.message), (single.rule, &single.message));
        }
        assert_eq!(run.ledger.steps(), 0);
        assert_eq!(run.step(&[(0, shift(1.0, 0.0, 0.0))]), [0, 0, 0]);
    }
}
