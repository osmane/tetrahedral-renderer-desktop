//! A scene split into cells on the core thread (T1.7a, T1.8a; docs/mimari/hucreli-oturum.md, docs/mimari/hucre-zamanlama.md):
//! the core's ledger (`tetra::sectors::Ledger`) and the worlds of the cells.
//!
//! The core thread owns the worlds (K21). A plan is carried out on the threads of the session's pool (`pool.rs`), the
//! threads the camera views do their units on: each cell with orders is a unit, its world moved with its orders to
//! the thread that takes it and back with its report, the largest count of orders first. The core thread is one of the
//! threads and returns when the last unit is done (the barrier). So no more cells work at once than the pool has
//! threads, whatever their number, and the drawing thread keeps its processor (K26). Between the frames every world is
//! on the core thread again and is read there as the single world is. A world is moved, not lent (K14). A cell
//! without orders in a frame stays where it is.
//!
//! A cell's world builds the shells of its changes on the same threads (T1.17; `pool::ShellThreads`): lent to the
//! threads of the round that have no cell left, so the cells and their shells together never take more threads than
//! the pool has.
//!
//! A cell's call sequence is its orders, whatever thread carries them out and in whatever order the threads take them:
//! the cells give the meshes a run on one thread gives (K4). A panic of a unit is raised again on the core thread; a
//! release build ends the process at the first panic, after its record (K12).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tetra::error::MeshError;
use tetra::mesh::VertexId;
use tetra::sectors::{GONE, Ledger, Order, Plan, SectorReport, Source, carry_out, rearrange};
use tetra::surface::ObjectInput;
use tetra::visibility::SectorMesh;
use tetra::world::{ComponentReport, OverlapEvent, Pose, Rung, ShellWork, UpdateMode, World, rotation_centre};

use crate::measure::ms;
use crate::pool::Pool;

/// A world given back by the thread that carried its orders out, with its report and the milliseconds it worked.
struct Back {
    world: World,
    report: SectorReport,
    took: f64,
}

/// The components of a cell's world that left the first rung in its addition and in its step (T1.7c2), as `asked`
/// says it had them, by the global ids `ids` names; c is the cell.
fn components_of(world: &World, (added, stepped): (bool, bool), ids: &[u32], c: u32) -> Vec<(u32, ComponentReport)> {
    let given = [added.then(|| world.change().map(|r| &r.components)), stepped.then(|| world.report().map(|r| &r.components))];
    let global = |l: &Vec<u32>| l.iter().map(|&o| ids[o as usize]).collect();
    given
        .into_iter()
        .flatten()
        .flatten()
        .flatten()
        .filter(|x| x.rung != Rung::Local)
        .map(|component| (c, ComponentReport { objects: global(&component.objects), left: global(&component.left), ..component.clone() }))
        .collect()
}

/// A unit of a plan: a cell's world with its orders.
type Job = (World, Vec<Order>);

/// Carries a cell's orders out on its world, timed.
fn carry_timed(mut world: World, orders: Vec<Order>) -> Back {
    let t = Instant::now();
    let report = carry_out(&mut world, orders);
    Back { world, report, took: ms(t) }
}

/// The count that orders the units of a plan, largest first: the objects added and posed and the removals. A count,
/// not a time (K4); it decides only which unit a free thread takes next, never what a unit does.
fn weight(orders: &[Order]) -> usize {
    orders
        .iter()
        .map(|o| match o {
            Order::Frame { .. } => 0,
            Order::Remove(_) => 1,
            Order::Add(inputs) => inputs.len(),
            Order::Poses(poses) => poses.len(),
            Order::Gap(_) | Order::Width(..) => 1,
        })
        .sum()
}

/// What the last plan of the cells did: whether it was a step, its transfers, the cells that had orders with the paths
/// of their changes and steps, the components that went down from the first rung in a cell, the overlap events of a
/// step, and the times in milliseconds.
#[derive(Clone, Debug, Default)]
pub struct Carried {
    pub step: bool,
    /// The objects that entered a cell, those that left one, and those added again to keep the global order of their
    /// component (`tetra::sectors::Plan`); the objects of the cells a change of the split built (T1.8b).
    pub entered: u32,
    pub left: u32,
    pub again: u32,
    pub built: u32,
    /// The cells before and after a change of the split in this plan (T1.8b).
    pub split: Option<(usize, usize)>,
    /// The paths of each cell's changes and steps in order, by the old cells and then the built ones (empty for a cell
    /// without orders).
    pub paths: Vec<Vec<&'static str>>,
    /// Each cell's components that left the first rung in its addition and its step (T1.7c2), by global ids, in cell
    /// order: the same component may go down in several cells, each mesh decides for itself.
    pub components: Vec<(u32, ComponentReport)>,
    pub events: Vec<OverlapEvent>,
    /// The ledger's plan; the orders sent until the last report came back (the barrier); the ledger's join; and each
    /// cell's own work (0 for a cell without orders), as the paths.
    pub plan: f64,
    pub wait: f64,
    pub join: f64,
    pub cells: Vec<f64>,
}

impl Carried {
    /// The cells that had orders.
    pub fn worked(&self) -> usize {
        self.paths.iter().filter(|p| !p.is_empty()).count()
    }

    /// The frame on the core thread: the plan, the wait and the join.
    pub fn frame(&self) -> f64 {
        self.plan + self.wait + self.join
    }
}

/// The scene of cells: the ledger, the worlds of the cells by cell, their seed and their update mode.
pub struct Sectors {
    ledger: Ledger,
    worlds: Vec<World>,
    seed: u64,
    mode: UpdateMode,
    carried: Carried,
    /// The objects that entered a cell, left one and were added again in the steps since the scene was loaded (T1.7c2).
    moved: [u64; 3],
    /// The error that put the cells apart from the ledger (`hucre-plani`): the scene cannot go on.
    apart: Option<MeshError>,
    /// Each cell's stamp (`stamp`).
    stamps: Vec<u64>,
    /// Who builds the shells of the cells' worlds (T1.17), given to every world a plan builds too.
    shells: Option<Arc<dyn ShellWork>>,
}

/// The stamps given so far in this process (`Sectors::stamp`).
static STAMPS: AtomicU64 = AtomicU64::new(0);

/// n stamps no cell has had.
fn new_stamps(n: usize) -> Vec<u64> {
    (0..n).map(|_| STAMPS.fetch_add(1, Ordering::Relaxed)).collect()
}

impl Sectors {
    /// The cells of a ledger, each a new world of the seed whose shells `shells` builds (`World::set_shell_work`).
    pub fn new(seed: u64, ledger: Ledger, shells: Option<Arc<dyn ShellWork>>) -> Self {
        let worlds: Vec<World> = (0..ledger.cells()).map(|_| World::new(seed)).collect();
        let mode = worlds[0].mode();
        let stamps = new_stamps(worlds.len());
        let mut sectors = Self { ledger, worlds, seed, mode, carried: Carried::default(), moved: [0; 3], apart: None, stamps, shells: None };
        sectors.set_shell_work(shells);
        sectors
    }

    /// Who builds the shells of every cell's world from now on (`World::set_shell_work`; T1.17).
    pub fn set_shell_work(&mut self, shells: Option<Arc<dyn ShellWork>>) {
        self.worlds.iter_mut().for_each(|w| w.set_shell_work(shells.clone()));
        self.shells = shells;
    }

    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    /// The worlds of the cells, by cell.
    pub fn worlds(&self) -> &[World] {
        &self.worlds
    }

    /// The number of cells.
    pub fn cells(&self) -> usize {
        self.worlds.len()
    }

    /// What the last plan did.
    pub fn carried(&self) -> &Carried {
        &self.carried
    }

    /// The objects that entered a cell, those that left one and those added again in the steps since the scene was loaded.
    pub fn moved(&self) -> [u64; 3] {
        self.moved
    }

    /// The objects each cell holds, by cell.
    pub fn held(&self) -> Vec<usize> {
        (0..self.cells() as u32).map(|c| self.ledger.ids(c).iter().filter(|&&o| o != GONE).count()).collect()
    }

    /// The measurement's hook (`World::fail_next_step`) in every cell that holds the object, under its local id there:
    /// the next step of each of them that places the object fails as the single world's would (T1.7c2).
    pub fn fail_next_step(&mut self, object: u32, first: bool, second: bool) {
        for &(c, local) in self.ledger.held(object) {
            self.worlds[c as usize].fail_next_step(local, first, second);
        }
    }

    /// The error that put the cells apart from the ledger, if one did.
    pub fn apart(&self) -> Option<&MeshError> {
        self.apart.as_ref()
    }

    /// The update mode of every cell's steps and changes from now on.
    pub fn set_mode(&mut self, mode: UpdateMode) {
        self.mode = mode;
        self.worlds.iter_mut().for_each(|w| w.set_mode(mode));
    }

    /// Loads objects at rest (`Ledger::add_objects`) on the threads of `pool`: the result of each input in order, its
    /// global id or the error that refused it. Fails when the cells are apart from the ledger.
    pub fn add_objects(&mut self, inputs: Vec<ObjectInput>, pool: &Pool) -> Result<Vec<Result<u32, MeshError>>, MeshError> {
        self.whole()?;
        let t = Instant::now();
        let (results, plan) = self.ledger.add_objects(inputs);
        let planned = ms(t);
        self.carry(plan, false, planned, pool)?;
        Ok(results)
    }

    /// One step (`Ledger::set_poses`) on the threads of `pool`: the new step count. A step the ledger rejects changes
    /// nothing.
    pub fn set_poses(&mut self, poses: &[(u32, Pose)], pool: &Pool) -> Result<u32, MeshError> {
        self.whole()?;
        let t = Instant::now();
        let plan = self.ledger.set_poses(poses)?;
        let planned = ms(t);
        self.carry(plan, true, planned, pool)?;
        Ok(self.ledger.steps())
    }

    /// The gap mode with the envelope at a width in world units, or off (`Ledger::set_gap`; T1.14), on the threads of
    /// `pool`: every cell's world builds its shells. A width the ledger refuses changes nothing.
    pub fn set_gap(&mut self, width: Option<f64>, pool: &Pool) -> Result<(), MeshError> {
        self.whole()?;
        let t = Instant::now();
        let plan = self.ledger.set_gap(width)?;
        let planned = ms(t);
        self.carry(plan, false, planned, pool)
    }

    /// An object's own width of the envelope, or the mode's (`Ledger::set_gap_width`; T1.14), in every cell that holds
    /// it, on the threads of `pool`.
    pub fn set_gap_width(&mut self, object: u32, width: Option<f64>, pool: &Pool) -> Result<(), MeshError> {
        self.whole()?;
        let t = Instant::now();
        let plan = self.ledger.set_gap_width(object, width)?;
        let planned = ms(t);
        self.carry(plan, false, planned, pool)
    }

    fn whole(&self) -> Result<(), MeshError> {
        self.apart.as_ref().map_or(Ok(()), |e| Err(e.clone()))
    }

    /// Every cell with orders carries them out on the threads of `pool`, each cell a unit, the largest count first;
    /// so do the cells a change of the split builds (T1.8b), each on a new world of the seed. The reports are joined by
    /// the ledger once the last world is back; then a changed split takes over (`tetra::sectors::rearrange`). A cell
    /// that did not do what the plan said puts the cells apart (`hucre-plani`).
    fn carry(&mut self, plan: Plan, step: bool, planned: f64, pool: &Pool) -> Result<(), MeshError> {
        let t = Instant::now();
        let n = self.worlds.len();
        // What each cell is asked: an addition, a step (the reports whose components are read).
        let asks = |o: &Vec<Order>| (o.iter().any(|x| matches!(x, Order::Add(_))), o.iter().any(|x| matches!(x, Order::Poses(_))));
        let asked: Vec<(bool, bool)> = plan.orders.iter().chain(&plan.build).map(asks).collect();
        let mut here: Vec<Option<World>> = std::mem::take(&mut self.worlds).into_iter().map(Some).collect();
        // The units by their slot: the old cells', then the built ones'.
        let mut units: Vec<(usize, usize)> = Vec::new();
        let mut jobs: Vec<Mutex<Option<Job>>> = Vec::new();
        for (c, orders) in plan.orders.into_iter().enumerate() {
            if !orders.is_empty() {
                let world = here[c].take().expect("a cell's world is on the core thread between the frames");
                units.push((c, weight(&orders)));
                jobs.push(Mutex::new(Some((world, orders))));
            }
        }
        let built = plan.build.len();
        for (i, orders) in plan.build.into_iter().enumerate() {
            let mut world = World::new(self.seed);
            world.set_mode(self.mode);
            world.set_shell_work(self.shells.clone());
            units.push((n + i, weight(&orders)));
            jobs.push(Mutex::new(Some((world, orders))));
        }
        let unit = |i: usize| {
            let (world, orders) = jobs[i].lock().unwrap_or_else(|e| e.into_inner()).take().expect("every unit is done once");
            carry_timed(world, orders)
        };
        let done: Vec<Back> = if units.len() < 2 || pool.threads() == 1 {
            (0..units.len()).map(unit).collect()
        } else {
            let mut order: Vec<usize> = (0..units.len()).collect();
            order.sort_by_key(|&i| (std::cmp::Reverse(units[i].1), i));
            pool.map(&order, &|_, i| unit(i))
        };
        let mut given: Vec<Option<Back>> = (0..n + built).map(|_| None).collect();
        for (&(slot, _), back) in units.iter().zip(done) {
            given[slot] = Some(back);
        }
        here.resize_with(n + built, || None);
        let mut carried = Carried { step, entered: plan.entered, left: plan.left, again: plan.again, built: plan.built, plan: planned, ..Carried::default() };
        let mut reports = Vec::with_capacity(n + built);
        let mut worlds = Vec::with_capacity(n + built);
        for (slot, (world, back)) in here.into_iter().zip(given).enumerate() {
            let back = match (world, back) {
                (Some(world), None) => Back { world, report: SectorReport::default(), took: 0.0 },
                (None, Some(back)) => back,
                _ => unreachable!("a cell's world is on the core thread or given back, not both"),
            };
            // A built cell's local ids are known once the new split takes over.
            if slot < n {
                carried.components.extend(components_of(&back.world, asked[slot], self.ledger.ids(slot as u32), slot as u32));
            }
            worlds.push(back.world);
            carried.paths.push(back.report.paths.clone());
            carried.cells.push(back.took);
            reports.push(back.report);
        }
        carried.wait = ms(t);
        let t = Instant::now();
        let joined = self.ledger.join(reports);
        carried.join = ms(t);
        let built_worlds = worlds.split_off(n);
        carried.split = (!plan.sources.is_empty()).then_some((n, plan.sources.len()));
        if !plan.sources.is_empty() {
            self.worlds = rearrange(worlds, built_worlds, &plan.sources);
            self.stamps = new_stamps(self.worlds.len());
        } else {
            self.worlds = worlds;
        }
        for (c, source) in plan.sources.iter().enumerate() {
            if let Source::Built(i) = *source {
                carried.components.extend(components_of(&self.worlds[c], asked[n + i as usize], self.ledger.ids(c as u32), c as u32));
            }
        }
        match joined {
            Ok(events) => {
                carried.events = events;
                // A load places the objects; only a step moves them between the cells.
                if step {
                    for (total, x) in self.moved.iter_mut().zip([carried.entered, carried.left, carried.again]) {
                        *total += x as u64;
                    }
                }
                self.carried = carried;
                Ok(())
            }
            Err(e) => {
                self.apart = Some(e.clone());
                Err(e)
            }
        }
    }

    /// The hook of the tests and of `--panic-test-cell` (K12): a unit of cell c panics on a thread of `pool`, a worker
    /// when the pool has one, and the core thread raises it again once the round is over.
    pub fn panic_in(&mut self, c: u32, pool: &Pool) -> ! {
        let on = pool.threads().min(2) - 1;
        pool.broadcast(&|k| {
            if k == on {
                panic!("the panic asked for in cell {c}");
            }
        });
        unreachable!("the round raises the panic of its unit")
    }

    /// The mesh digest of every cell, by cell.
    pub fn digests(&self) -> Vec<u64> {
        self.worlds.iter().map(|w| w.mesh().digest()).collect()
    }

    /// One digest of the cells' digests in cell order (FNV-1a over their bytes): what the panels show of a scene of
    /// cells for the mesh digest.
    pub fn digest(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in self.digests().iter().flat_map(|d| d.to_le_bytes()) {
            h = (h ^ byte as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    /// Cell c's stamp: it changes when the cell's world is another world or its sub-box changes (a new scene, a change
    /// of the split), and no other cell in this process has had it. With the mesh's version it names what the cell's
    /// draw data was filled from (`draw::KeptPieces`; T1.15c).
    pub fn stamp(&self, c: usize) -> u64 {
        self.stamps[c]
    }

    /// The sum of the cells' mesh versions: it grows with every change of a cell's mesh.
    pub fn version(&self) -> u64 {
        self.worlds.iter().map(|w| w.mesh().mesh_version).sum()
    }

    /// The cube's centre and half edge in world units: the mapping of the world box, every cell's.
    pub fn scene(&self) -> ([f64; 3], f64) {
        let map = self.ledger.map();
        (map.center, (tetra::grid::S / 2) as f64 / map.scale)
    }

    /// The rotation centre of an object (`World::centre`).
    pub fn centre(&self, object: u32) -> [f64; 3] {
        rotation_centre(&self.ledger.objects()[object as usize].positions)
    }

    /// The objects held by more than one cell.
    pub fn held_twice(&self) -> usize {
        (0..self.ledger.objects().len() as u32).filter(|&o| self.ledger.held(o).len() > 1).count()
    }

    /// The tets and the vertices of the cells' meshes, summed.
    pub fn tets(&self) -> usize {
        self.worlds.iter().map(|w| w.mesh().tet_count()).sum()
    }

    pub fn vertices(&self) -> usize {
        self.worlds.iter().map(|w| w.mesh().vertices.len()).sum()
    }

    /// What the view through the membranes reads of every cell (T1.7c): its mesh, its placements and its local ids.
    pub fn meshes(&self) -> Vec<SectorMesh<'_>> {
        self.worlds.iter().enumerate().map(|(c, w)| SectorMesh { mesh: w.mesh(), placements: w.placements(), ids: self.ledger.ids(c as u32) }).collect()
    }

    /// The number of the first vertex of cell c: the cells' vertices are numbered cell after cell, as the draw data
    /// numbers them (T1.7b). The camera's eye is named by this number.
    pub fn first_vertex(&self, c: usize) -> u32 {
        self.worlds[..c].iter().map(|w| w.mesh().vertices.len() as u32).sum()
    }

    /// The cell and the vertex of its mesh that number n names; none past the last cell's vertices.
    pub fn vertex(&self, n: u32) -> Option<(usize, VertexId)> {
        let mut first = 0;
        for (c, w) in self.worlds.iter().enumerate() {
            let count = w.mesh().vertices.len() as u32;
            if n < first + count {
                return Some((c, n - first));
            }
            first += count;
        }
        None
    }
}
