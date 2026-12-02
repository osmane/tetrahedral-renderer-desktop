//! Scene cells, the first stage H1 (T1.2; docs/mimari/sahne-hucreleri.md): a city split into worlds by a fixed
//! partition of its box, without transfers. Every cell is a `World` that holds the objects whose box centre falls in
//! its sub-box; it builds its world on its own thread and keeps it there. The threads are the test's: the core starts
//! none. A world and the ledger may cross threads (K21): `worlds_and_the_ledger_cross_threads`.
//!
//! The oracle is the single world: with the city's box given to every world (`World::set_frame`), every object is
//! prepared the same and has the same representation in its cell as in the single world, and the overlaps and the
//! contacts of the cells together are the single world's, by global ids; after the steps too. A cell's mesh is a
//! function of its call sequence: two parallel runs and a run of the cells one after another give the same digests.
//!
//! The measurement (`#[ignore]`, release, alone) times the bulk load, the step frame balanced and unbalanced, the
//! barrier of a one box step, and weighs the memory of the cells; the count of the components (`#[ignore]`) tells how
//! far a partition can split the layouts of the city.
//!
//! The stage H2 (T1.3b): the ledger of the core (`tetra::sectors`) drives the cells. Its orders go to the cells'
//! threads, each cell carries its own out on its world (`sectors::carry_out`), and the ledger joins the reports. Boxes
//! go over the membranes, stand on them, go through each other on them and stand on a corner; at every step every copy
//! of every object is the single world's representation, and the joined overlaps, events, contacts and objects out of
//! the mesh are the single world's.
//!
//! The stage H4 (T1.8c): with a balance the ledger splits a cell in which a crowd steps and merges the quiet cells
//! again; the built cells take over the frame they are built in. The oracle stays the single world.
//!
//! The envelope (T1.14): the ledger gives the gap mode and the own widths to the cells; the sunk city and a small
//! clutter step, change their widths, split and merge with the envelope, and the oracle is the single world with it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use tetra::audit;
use tetra::scenes::{City, CityLayout, Clutter, city_scene, clutter_scene, clutter_walk};
use tetra::sectors::{self, Balance, GONE, Ledger, Plan, SectorReport, Source, Split};
use tetra::surface::{ObjectInput, Surface};
use tetra::world::{Contact, GapEnvelope, Overlap, OverlapEvent, Pose, Unmeshed, World};

// ---------------------------------------------------------------------------------------------------------------
// The memory of the worlds: an allocator that counts the live bytes and their peak (as rust/tetra/tests/scale.rs).

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as the caller guarantees for `GlobalAlloc::alloc`.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // SAFETY: as the caller guarantees for `GlobalAlloc::dealloc`.
        unsafe { System.dealloc(p, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: as the caller guarantees for `GlobalAlloc::realloc`.
        let q = unsafe { System.realloc(p, layout, size) };
        if !q.is_null() {
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
            let live = LIVE.fetch_add(size, Ordering::Relaxed) + size;
            PEAK.fetch_max(live, Ordering::Relaxed);
        }
        q
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn live() -> usize {
    LIVE.load(Ordering::Relaxed)
}

fn peak_from_now() -> usize {
    let now = live();
    PEAK.store(now, Ordering::Relaxed);
    now
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

// ---------------------------------------------------------------------------------------------------------------
// The partition.

/// The partitions of the task: cells along x and along y (1, 2, 4, 6 and 12 cells).
const PARTITIONS: [(usize, usize); 5] = [(1, 1), (2, 1), (2, 2), (3, 2), (4, 3)];

/// The box of a scene's rest positions: the city's box, given to every world.
fn frame(objects: &[ObjectInput]) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in objects.iter().flat_map(|o| &o.positions) {
        for k in 0..3 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    (lo, hi)
}

/// The box of an object's rest positions.
fn object_box(o: &ObjectInput) -> ([f64; 3], [f64; 3]) {
    frame(std::slice::from_ref(o))
}

/// A partition of the city's box into nx × ny equal sub-boxes along x and y; cell ix + nx · iy.
#[derive(Clone, Copy, Debug)]
struct Partition {
    lo: [f64; 3],
    hi: [f64; 3],
    n: [usize; 2],
}

impl Partition {
    fn cells(&self) -> usize {
        self.n[0] * self.n[1]
    }

    /// The index along axis k of the sub-box holding coordinate x; on a membrane the smaller one.
    fn along(&self, k: usize, x: f64) -> usize {
        let width = (self.hi[k] - self.lo[k]) / self.n[k] as f64;
        (((x - self.lo[k]) / width).ceil() as usize).clamp(1, self.n[k]) - 1
    }

    /// The cell of an object: the sub-box its box centre falls in (the smaller cell on a membrane).
    fn cell_of(&self, o: &ObjectInput) -> usize {
        let (lo, hi) = object_box(o);
        let c = [0, 1].map(|k| (lo[k] + hi[k]) / 2.0);
        self.along(0, c[0]) + self.n[0] * self.along(1, c[1])
    }

    /// The sub-boxes a box meets (closed), as cells.
    fn cells_met(&self, lo: [f64; 3], hi: [f64; 3]) -> Vec<usize> {
        let span = |k: usize| {
            let width = (self.hi[k] - self.lo[k]) / self.n[k] as f64;
            let first = (((lo[k] - self.lo[k]) / width).floor().max(0.0) as usize).min(self.n[k] - 1);
            let last = (((hi[k] - self.lo[k]) / width).ceil() as usize).clamp(1, self.n[k]) - 1;
            first..=last.max(first)
        };
        span(1).flat_map(|iy| span(0).map(move |ix| ix + self.n[0] * iy)).collect()
    }

    /// The global ids of each cell's objects, ascending: a cell's local id k is the k-th of its list.
    fn split(&self, objects: &[ObjectInput]) -> Vec<Vec<u32>> {
        let mut cells = vec![Vec::new(); self.cells()];
        for (o, input) in objects.iter().enumerate() {
            cells[self.cell_of(input)].push(o as u32);
        }
        cells
    }
}

// ---------------------------------------------------------------------------------------------------------------
// What a world shows of its objects, by global ids.

/// Each object's prepared surface at its pose and its representation; the overlaps and the contacts.
#[derive(Clone, Debug, PartialEq, Default)]
struct Seen {
    surfaces: BTreeMap<u32, (Option<Surface>, Surface)>,
    overlaps: Vec<Overlap>,
    contacts: Vec<Contact>,
}

impl Seen {
    /// What world w shows, its local id k being global id `ids[k]`.
    fn of(w: &World, ids: &[u32]) -> Self {
        let surfaces = ids.iter().enumerate().map(|(k, &g)| (g, (w.prepared()[k].surface.as_deref().cloned(), w.representation(k as u32).clone()))).collect();
        let global = |pair: [u32; 2]| pair.map(|k| ids[k as usize]);
        let overlaps = w.overlaps().into_iter().map(|x| Overlap { objects: global(x.objects), ..x }).collect();
        let contacts = w.contacts().into_iter().map(|x| Contact { objects: global(x.objects), ..x }).collect();
        Self { surfaces, overlaps, contacts }
    }

    /// The cells' views joined: the surfaces of all, the overlaps and the contacts sorted.
    fn join(parts: Vec<Seen>) -> Self {
        let mut all = Seen::default();
        for p in parts {
            all.surfaces.extend(p.surfaces);
            all.overlaps.extend(p.overlaps);
            all.contacts.extend(p.contacts);
        }
        all.overlaps.sort();
        all.contacts.sort();
        all
    }

    fn sorted(mut self) -> Self {
        self.overlaps.sort();
        self.contacts.sort();
        self
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The cells on their threads.

/// What a cell's thread is told.
enum Order {
    /// The city's box, then its objects in one call; the reply carries the milliseconds of the load.
    Load { frame: ([f64; 3], [f64; 3]), objects: Vec<ObjectInput> },
    /// One step of its objects, by global ids (an empty list is a step the cell sits out).
    Poses(Vec<(u32, Pose)>),
    /// What the world shows, and its digest.
    Look,
    /// The ledger's orders of a frame (T1.3b): the reply carries the cell's report and, in a debug build, what the
    /// audit of its mesh finds.
    Carry(Vec<sectors::Order>),
    /// The representation of every local id (empty for a removed object), and the digest.
    Show,
}

/// What a cell's thread answers: the milliseconds it worked; asked to look, what it shows and its digest (a digest
/// reads the whole mesh: not in a frame); after a load its tets and the bytes live and the peak while it loaded
/// (counted for the whole process: meaningful when the cell loads alone).
#[derive(Default)]
struct Reply {
    ms: f64,
    seen: Option<Seen>,
    digest: u64,
    tets: usize,
    bytes: [usize; 2],
    report: Option<SectorReport>,
    faults: Vec<String>,
    shown: Vec<Surface>,
}

/// A cell: a thread that owns a world of the city's seed and the global ids of its objects.
struct Sector {
    orders: Sender<Order>,
    replies: Receiver<Reply>,
    thread: Option<JoinHandle<()>>,
}

impl Sector {
    fn spawn(seed: u64, ids: Vec<u32>) -> Self {
        let (orders, inbox) = channel::<Order>();
        let (outbox, replies) = channel::<Reply>();
        let thread = std::thread::spawn(move || {
            let mut world = World::new(seed);
            let local: BTreeMap<u32, u32> = ids.iter().enumerate().map(|(k, &g)| (g, k as u32)).collect();
            for order in inbox {
                let t = Instant::now();
                let mut reply = Reply::default();
                let (mut seen, mut bytes, mut digest, mut tets) = (None, [0, 0], 0, 0);
                match order {
                    Order::Load { frame, objects } => {
                        let base = peak_from_now();
                        world.set_frame(frame.0, frame.1).unwrap();
                        assert!(world.add_objects(objects).iter().all(|r| r.is_ok()), "an object of the cell is refused");
                        bytes = [live().saturating_sub(base), PEAK.load(Ordering::Relaxed).saturating_sub(base)];
                        tets = world.mesh().tet_count();
                    }
                    Order::Poses(poses) => {
                        let poses: Vec<(u32, Pose)> = poses.into_iter().map(|(g, p)| (local[&g], p)).collect();
                        if !poses.is_empty() {
                            world.set_poses(&poses).unwrap();
                        }
                    }
                    Order::Look => (seen, digest) = (Some(Seen::of(&world, &ids)), world.mesh().digest()),
                    Order::Carry(orders) => {
                        reply.report = Some(sectors::carry_out(&mut world, orders));
                        if cfg!(debug_assertions) {
                            reply.faults = audit::errors(&audit::audit(world.mesh(), 2)).iter().map(|v| v.text()).collect();
                        }
                    }
                    Order::Show => {
                        reply.shown = (0..world.objects().len() as u32).map(|k| world.representation(k).clone()).collect();
                        digest = world.mesh().digest();
                    }
                }
                let reply = Reply { ms: ms(t), seen, digest, tets, bytes, ..reply };
                if outbox.send(reply).is_err() {
                    break;
                }
            }
        });
        Self { orders, replies, thread: Some(thread) }
    }

    fn send(&self, order: Order) {
        self.orders.send(order).expect("the cell's thread is there");
    }

    fn reply(&self) -> Reply {
        self.replies.recv().expect("the cell answers")
    }
}

impl Drop for Sector {
    fn drop(&mut self) {
        let (orders, _) = channel();
        drop(std::mem::replace(&mut self.orders, orders));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The cells of a partition of a city, their threads started.
struct Sectors {
    objects: Vec<ObjectInput>,
    frame: ([f64; 3], [f64; 3]),
    ids: Vec<Vec<u32>>,
    /// The cell of every object.
    home: Vec<usize>,
    cells: Vec<Sector>,
}

impl Sectors {
    fn new(city: &City, n: [usize; 2]) -> Self {
        let objects = city_scene(city);
        let frame = frame(&objects);
        let partition = Partition { lo: frame.0, hi: frame.1, n };
        let ids = partition.split(&objects);
        let mut home = vec![0; objects.len()];
        for (c, list) in ids.iter().enumerate() {
            for &o in list {
                home[o as usize] = c;
            }
        }
        let cells = ids.iter().map(|list| Sector::spawn(city.seed, list.clone())).collect();
        Self { objects, frame, ids, home, cells }
    }

    fn load_order(&self, c: usize) -> Order {
        Order::Load { frame: self.frame, objects: self.ids[c].iter().map(|&o| self.objects[o as usize].clone()).collect() }
    }

    /// Every cell loads at once; the replies in cell order.
    fn load(&self) -> Vec<Reply> {
        for c in 0..self.cells.len() {
            self.cells[c].send(self.load_order(c));
        }
        self.cells.iter().map(Sector::reply).collect()
    }

    /// The cells load one after another, each alone (for the memory of each).
    fn load_one_by_one(&self) -> Vec<Reply> {
        (0..self.cells.len())
            .map(|c| {
                self.cells[c].send(self.load_order(c));
                self.cells[c].reply()
            })
            .collect()
    }

    /// One step frame: every cell its objects' poses (an empty list for a cell without), then the barrier; the
    /// replies in cell order.
    fn step(&self, poses: &[(u32, Pose)]) -> Vec<Reply> {
        let mut by_cell = vec![Vec::new(); self.cells.len()];
        for &(o, p) in poses {
            by_cell[self.home[o as usize]].push((o, p));
        }
        for (cell, poses) in self.cells.iter().zip(by_cell) {
            cell.send(Order::Poses(poses));
        }
        self.cells.iter().map(Sector::reply).collect()
    }

    /// What the cells show together, and their digests.
    fn look(&self) -> (Seen, Vec<u64>) {
        for cell in &self.cells {
            cell.send(Order::Look);
        }
        let replies: Vec<Reply> = self.cells.iter().map(Sector::reply).collect();
        let digests = replies.iter().map(|r| r.digest).collect();
        (Seen::join(replies.into_iter().map(|r| r.seen.unwrap()).collect()), digests)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The single world and the steps.

/// The single world of a city: its box given, its objects in one call.
fn single(objects: &[ObjectInput], seed: u64) -> World {
    let mut w = World::new(seed);
    let (lo, hi) = frame(objects);
    w.set_frame(lo, hi).unwrap();
    assert!(w.add_objects(objects.to_vec()).iter().all(|r| r.is_ok()), "an object of the city is refused");
    w
}

/// Step k (1..=10) of a box (rust/tetra/tests/scale.rs `step`): a small turn about the vertical and 0.02 along x.
fn pose(k: u32) -> Pose {
    Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] }
}

/// Up to `count` boxes spread over the city (tools/olcek-adim.js; the viewer's `measure::step_row`), by id.
fn spread(objects: &[ObjectInput], count: usize) -> Vec<u32> {
    let boxes: Vec<u32> = (0..objects.len() as u32).filter(|&o| objects[o as usize].name.starts_with("box-")).collect();
    let n = count.min(boxes.len());
    (0..n).map(|b| boxes[((b as f64 + 0.5) * boxes.len() as f64 / n as f64) as usize]).collect()
}

/// The steps of the oracle: each spread box takes steps 1 to `steps`, one box a step.
fn steps_of(boxes: &[u32], steps: u32) -> Vec<(u32, Pose)> {
    boxes.iter().flat_map(|&o| (1..=steps).map(move |k| (o, pose(k)))).collect()
}

/// The cells of a partition loaded, stepped one box a step, and what they show after the load and after the steps,
/// with their digests; on threads, or (`one_thread`) on this thread one cell after another.
fn run_cells(city: &City, n: [usize; 2], steps: &[(u32, Pose)], one_thread: bool) -> (Seen, Seen, Vec<u64>) {
    if !one_thread {
        let sectors = Sectors::new(city, n);
        sectors.load();
        let (loaded, _) = sectors.look();
        for &step in steps {
            sectors.step(&[step]);
        }
        let (stepped, digests) = sectors.look();
        return (loaded, stepped, digests);
    }
    let objects = city_scene(city);
    let (lo, hi) = frame(&objects);
    let ids = Partition { lo, hi, n }.split(&objects);
    let (mut loaded, mut stepped, mut digests) = (Vec::new(), Vec::new(), Vec::new());
    for list in &ids {
        let mut w = World::new(city.seed);
        w.set_frame(lo, hi).unwrap();
        assert!(w.add_objects(list.iter().map(|&o| objects[o as usize].clone()).collect()).iter().all(|r| r.is_ok()));
        loaded.push(Seen::of(&w, list));
        for &(o, p) in steps {
            if let Ok(k) = list.binary_search(&o) {
                w.set_poses(&[(k as u32, p)]).unwrap();
            }
        }
        stepped.push(Seen::of(&w, list));
        digests.push(w.mesh().digest());
    }
    (Seen::join(loaded), Seen::join(stepped), digests)
}

#[test]
fn the_cells_show_what_the_single_world_shows() {
    // T1.2a (release): an apart city of 200 boxes, 200 boxes spread over it taking steps 1 to 6 each, one box a
    // step (rust/tetra/tests/scale.rs); every partition of the task.
    let city = City::boxes(CityLayout::Apart, 200, 1);
    let objects = city_scene(&city);
    let steps = steps_of(&spread(&objects, 200), 6);
    let mut w = single(&objects, city.seed);
    let ids: Vec<u32> = (0..objects.len() as u32).collect();
    let loaded = Seen::of(&w, &ids).sorted();
    for &(o, p) in &steps {
        w.set_poses(&[(o, p)]).unwrap();
    }
    let stepped = Seen::of(&w, &ids).sorted();
    assert_eq!(loaded.surfaces.len(), objects.len());
    for (nx, ny) in PARTITIONS {
        let what = format!("{nx} x {ny} cells");
        let (cells_loaded, cells_stepped, digests) = run_cells(&city, [nx, ny], &steps, false);
        assert!(cells_loaded == loaded, "{what}: after the load the cells show what the single world shows");
        assert!(cells_stepped == stepped, "{what}: after the steps the cells show what the single world shows");
        // The cells' meshes do not depend on the timing of the threads.
        let (_, _, again) = run_cells(&city, [nx, ny], &steps, false);
        let (_, _, alone) = run_cells(&city, [nx, ny], &steps, true);
        assert!(digests == again && digests == alone, "{what}: {digests:x?} / {again:x?} / {alone:x?}");
        if (nx, ny) == (1, 1) {
            assert_eq!(digests, vec![w.mesh().digest()], "one cell is the single world");
        }
        println!("{what}: {} objects, {} steps; digests {digests:x?}", objects.len(), steps.len());
    }
}

#[test]
fn a_partition_puts_an_object_on_a_membrane_in_the_smaller_cell() {
    let p = Partition { lo: [0.0; 3], hi: [4.0, 3.0, 1.0], n: [4, 3] };
    let at = |x: f64, y: f64| p.along(0, x) + p.n[0] * p.along(1, y);
    assert_eq!([at(0.0, 0.0), at(0.5, 0.5), at(1.0, 0.5), at(1.0001, 0.5), at(4.0, 3.0), at(3.5, 1.0), at(3.5, 1.5)], [0, 0, 0, 1, 11, 3, 7]);
    assert_eq!(p.cells_met([0.5, 0.5, 0.0], [1.5, 1.0, 1.0]), vec![0, 1]);
    assert_eq!(p.cells_met([0.5, 0.5, 0.0], [1.5, 1.5, 1.0]), vec![0, 1, 4, 5]);
    assert_eq!(p.cells_met([0.0, 0.0, 0.0], [4.0, 3.0, 1.0]).len(), 12);
}

// ---------------------------------------------------------------------------------------------------------------
// The ledger drives the cells (T1.3b).

/// The entry and the exit distance of the oracle, in world units (the parcels are 10 wide, the streets at least 1).
const ENTRY: f64 = 0.5;
const EXIT: f64 = 2.0;

/// The worlds of a ledger's cells: on their threads, or (`Here`) on this thread, one after another.
enum Worlds {
    Threads(Vec<Sector>),
    Here(Vec<World>),
}

/// What the audit of a mesh finds, in a debug build (nothing in a release build).
fn faults(w: &World) -> Vec<String> {
    if cfg!(debug_assertions) { audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect() } else { Vec::new() }
}

impl Worlds {
    fn new(cells: usize, seed: u64, threads: bool) -> Self {
        if threads {
            Self::Threads((0..cells).map(|_| Sector::spawn(seed, Vec::new())).collect())
        } else {
            Self::Here((0..cells).map(|_| World::new(seed)).collect())
        }
    }

    /// Every cell carries its orders out (on threads all at once, then the barrier), and so does every cell a change
    /// of the split builds (T1.8b), on a new world of the seed: each cell's report, what the audit of its mesh finds
    /// and the milliseconds it worked, the old cells first; and the built cells.
    fn carry(&mut self, orders: Vec<Vec<sectors::Order>>, build: Vec<Vec<sectors::Order>>, seed: u64) -> (Vec<(SectorReport, Vec<String>, f64)>, Worlds) {
        let threads = matches!(self, Self::Threads(_));
        let mut built = Worlds::new(build.len(), seed, threads);
        let mut replies = Vec::new();
        for (worlds, orders) in [(&mut *self, orders), (&mut built, build)] {
            match worlds {
                Self::Threads(cells) => {
                    for (cell, orders) in cells.iter().zip(orders) {
                        cell.send(Order::Carry(orders));
                    }
                    replies.extend(cells.iter().map(|cell| {
                        let reply = cell.reply();
                        (reply.report.expect("a cell's report"), reply.faults, reply.ms)
                    }));
                }
                Self::Here(worlds) => replies.extend(worlds.iter_mut().zip(orders).map(|(w, orders)| {
                    let t = Instant::now();
                    let report = sectors::carry_out(w, orders);
                    let took = ms(t);
                    (report, faults(w), took)
                })),
            }
        }
        (replies, built)
    }

    /// The cells of a changed split (`Plan::sources`): the kept ones and the built ones.
    fn take_over(&mut self, built: Worlds, sources: &[Source]) {
        fn arrange<T>(old: Vec<T>, built: Vec<T>, sources: &[Source]) -> Vec<T> {
            let mut old: Vec<Option<T>> = old.into_iter().map(Some).collect();
            let mut built: Vec<Option<T>> = built.into_iter().map(Some).collect();
            let take = |s: &Source| match *s {
                Source::Kept(c) => old[c as usize].take(),
                Source::Built(i) => built[i as usize].take(),
            };
            sources.iter().map(take).map(|x| x.expect("one cell to a source")).collect()
        }
        *self = match (std::mem::replace(self, Self::Here(Vec::new())), built) {
            (Self::Threads(old), Self::Threads(built)) => Self::Threads(arrange(old, built, sources)),
            (Self::Here(old), Self::Here(built)) => Self::Here(sectors::rearrange(old, built, sources)),
            _ => unreachable!("the built cells are where the old ones are"),
        };
    }

    /// The representation of every local id of every cell, and the cells' digests.
    fn show(&self) -> Vec<(Vec<Surface>, u64)> {
        match self {
            Self::Threads(cells) => {
                cells.iter().for_each(|cell| cell.send(Order::Show));
                cells
                    .iter()
                    .map(|cell| {
                        let reply = cell.reply();
                        (reply.shown, reply.digest)
                    })
                    .collect()
            }
            Self::Here(worlds) => worlds.iter().map(|w| ((0..w.objects().len() as u32).map(|k| w.representation(k).clone()).collect(), w.mesh().digest())).collect(),
        }
    }
}

/// The milliseconds of a frame of the cells: the ledger's plan, the orders sent until the last reply (the barrier),
/// the ledger's join, and each cell's own work.
#[derive(Clone, Debug, Default)]
struct Timing {
    plan: f64,
    wait: f64,
    join: f64,
    cells: Vec<f64>,
}

impl Timing {
    /// The whole frame: the plan, the wait and the join.
    fn frame(&self) -> f64 {
        self.plan + self.wait + self.join
    }
}

/// A city split by the ledger on the worlds of its cells, with the transfers of its steps so far (entered, left, again),
/// the paths of the cells' changes (the load's among them) and the times of the last frame.
struct Driven {
    ledger: Ledger,
    worlds: Worlds,
    seed: u64,
    moved: [u32; 3],
    paths: BTreeMap<&'static str, u32>,
    timing: Timing,
    /// The changes of the split (T1.8b): the cells before and after each, and the objects built.
    changes: Vec<(usize, usize, u32)>,
}

impl Driven {
    /// The city's objects loaded at rest into cells of n[0] x n[1] equal sub-boxes of its box, with the distances of
    /// the oracle.
    fn new(objects: &[ObjectInput], seed: u64, n: [usize; 2], threads: bool) -> Self {
        Self::with(objects, seed, n, threads, (ENTRY, EXIT))
    }

    /// The same with the entry and the exit distance given.
    fn with(objects: &[ObjectInput], seed: u64, n: [usize; 2], threads: bool, distances: (f64, f64)) -> Self {
        Self::balanced(objects, seed, n, threads, distances, Balance::OFF)
    }

    /// The same, the split changing with the steps by `balance` (T1.8b).
    fn balanced(objects: &[ObjectInput], seed: u64, n: [usize; 2], threads: bool, (entry, exit): (f64, f64), balance: Balance) -> Self {
        let (lo, hi) = frame(objects);
        let mut ledger = Ledger::new((lo, hi), &Split::even(lo, hi, [n[0], n[1], 1]), entry, exit).unwrap();
        ledger.set_balance(balance);
        let worlds = Worlds::new(ledger.cells(), seed, threads);
        let (results, plan) = ledger.add_objects(objects.to_vec());
        assert!(results.iter().all(|r| r.is_ok()), "the ledger takes every object of the city");
        let mut driven = Self { ledger, worlds, seed, moved: [0; 3], paths: BTreeMap::new(), timing: Timing::default(), changes: Vec::new() };
        driven.carry(plan);
        // The transfers are counted from the first step.
        driven.moved = [0; 3];
        driven
    }

    fn carry(&mut self, plan: Plan) -> Vec<OverlapEvent> {
        for (total, x) in self.moved.iter_mut().zip([plan.entered, plan.left, plan.again]) {
            *total += x;
        }
        let t = Instant::now();
        let before = self.ledger.cells();
        let (replies, built) = self.worlds.carry(plan.orders, plan.build, self.seed);
        self.timing.wait = ms(t);
        let mut reports = Vec::new();
        self.timing.cells.clear();
        for (c, (report, faults, took)) in replies.into_iter().enumerate() {
            assert!(faults.is_empty(), "cell {c}: the audit of its mesh: {faults:?}");
            for &p in &report.paths {
                *self.paths.entry(p).or_default() += 1;
            }
            reports.push(report);
            self.timing.cells.push(took);
        }
        let t = Instant::now();
        let events = self.ledger.join(reports).expect("the cells do what the ledger plans");
        self.timing.join = ms(t);
        if !plan.sources.is_empty() {
            self.worlds.take_over(built, &plan.sources);
            self.changes.push((before, plan.sources.len(), plan.built));
        }
        events
    }

    /// One step: the plan's transfers (entered, left, again) and the joined events.
    fn step(&mut self, poses: &[(u32, Pose)]) -> ([u32; 3], Vec<OverlapEvent>) {
        let t = Instant::now();
        let plan = self.ledger.set_poses(poses).expect("a valid step");
        let plan_ms = ms(t);
        let moved = [plan.entered, plan.left, plan.again];
        let events = self.carry(plan);
        self.timing.plan = plan_ms;
        (moved, events)
    }

    /// The share of the objects held by more than one cell, and the copies beyond one per object.
    fn doubled(&self) -> (f64, f64) {
        let n = self.ledger.objects().len();
        let held: Vec<usize> = (0..n as u32).map(|o| self.ledger.held(o).len()).collect();
        let more = held.iter().filter(|&&h| h > 1).count();
        let copies: usize = held.iter().sum();
        (more as f64 / n as f64, (copies - n) as f64 / n as f64)
    }

    /// The local id of object o in cell c.
    fn local(&self, o: u32, c: u32) -> Option<u32> {
        self.ledger.held(o).iter().find(|&&(x, _)| x == c).map(|&(_, l)| l)
    }

    fn digests(&self) -> Vec<u64> {
        self.worlds.show().into_iter().map(|(_, d)| d).collect()
    }

    /// Every copy of every object is the single world's representation; the joined overlaps, contacts and objects out
    /// of the mesh are the single world's, by global ids (an object out of the mesh with its rule: the message names
    /// the step of its own world); every component is held at its home, and whole in every cell that holds it, its
    /// local ids in global order.
    fn check(&self, single: &World, what: &str) {
        for (c, (shown, _)) in self.worlds.show().iter().enumerate() {
            // Every object the cell owns (in the envelope's closure its own objects, otherwise all it holds; T1.21).
            for (l, &o) in self.ledger.ids(c as u32).iter().enumerate() {
                if o != GONE && self.ledger.owns(c as u32, o) {
                    assert!(shown[l] == *single.representation(o), "{what}: object {o} in cell {c} (local {l})");
                }
            }
        }
        assert_eq!(self.ledger.overlaps(), &single.overlaps()[..], "{what}: the overlaps");
        assert_eq!(self.ledger.contacts(), &single.contacts()[..], "{what}: the contacts");
        let out = |list: &[Unmeshed]| list.iter().map(|u| (u.object, u.error.rule)).collect::<Vec<_>>();
        assert_eq!(out(self.ledger.unmeshed()), out(single.unmeshed()), "{what}: the objects out of the mesh");
        for o in 0..single.objects().len() as u32 {
            if self.ledger.by_closure() {
                // The envelope's closure: the home owns the object (T1.21).
                if let Some(home) = self.ledger.home(o) {
                    assert!(self.ledger.owns(home, o), "{what}: object {o} is owned by its home {home}");
                }
                continue;
            }
            let Some(objects) = self.ledger.component(o) else { continue };
            let home = self.ledger.home(o).expect("a component has a home");
            let cells: Vec<u32> = self.ledger.held(o).iter().map(|&(c, _)| c).collect();
            assert!(cells.contains(&home), "{what}: object {o} is held at its home {home}: {cells:?}");
            for &c in &cells {
                let locals: Vec<Option<u32>> = objects.iter().map(|&x| self.local(x, c)).collect();
                assert!(locals.iter().all(Option::is_some) && locals.windows(2).all(|w| w[0] < w[1]), "{what}: cell {c} holds {objects:?} whole and in order: {locals:?}");
            }
        }
    }
}

/// The steps of the oracle of T1.3b in the apart city of 49 boxes (7 x 7 parcels of 10 on x and y; every box stands
/// on z = 0 and is at most 25 high, a street at least 1 wide between two), each named by its travel:
/// - "cross": a box goes up over the roofs, across the city along x and back, and down;
/// - "stand": a box on the membrane x = 35 (of 2 x 2 cells) turns a little and rises, and comes back;
/// - "pass": two boxes of column 3 go up, onto x = 35, through each other along y over the corner (35, 35), and back;
/// - "corner": a box goes up onto the corner (35, 35) and back.
fn travels(objects: &[ObjectInput]) -> Vec<(&'static str, Vec<(u32, Pose)>)> {
    assert_eq!(objects.len(), 49, "the city of the oracle");
    let at = |row: u32, column: u32| row * 7 + column;
    let centre = |o: u32| {
        let (lo, hi) = object_box(&objects[o as usize]);
        [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0)
    };
    let to = |t: [f64; 3]| Pose { q: [0.0, 0.0, 0.0, 1.0], t };
    let mut steps: Vec<(&'static str, Vec<(u32, Pose)>)> = Vec::new();
    let a = at(1, 1);
    steps.extend([10.0, 20.0, 30.0].map(|z| ("cross", vec![(a, to([0.0, 0.0, z]))])));
    steps.extend((1..=14).chain((0..14).rev()).map(|k| ("cross", vec![(a, to([3.0 * k as f64, 0.0, 30.0]))])));
    steps.extend([20.0, 10.0, 0.0].map(|z| ("cross", vec![(a, to([0.0, 0.0, z]))])));
    // The box of column 3 whose x range holds 35 farthest inside, away from the rows of "pass" and from y = 35.
    let room = |o: u32| {
        let (lo, hi) = object_box(&objects[o as usize]);
        (35.0 - lo[0]).min(hi[0] - 35.0)
    };
    let s = [0, 2, 4, 6].map(|r| at(r, 3)).into_iter().max_by(|&x, &y| room(x).total_cmp(&room(y))).unwrap();
    assert!(room(s) > 1.0, "a box of the city stands on x = 35");
    steps.extend((1..=6).chain((0..6).rev()).map(|k| ("stand", vec![(s, Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.0, 0.0, 0.2 * k as f64] })])));
    let (b, c) = (at(5, 3), at(1, 3));
    let (xb, xc) = (35.0 - centre(b)[0], 35.0 - centre(c)[0]);
    let pass = |k: f64, on: bool, z: f64| {
        let on = if on { 1.0 } else { 0.0 };
        vec![(b, to([on * xb, -4.0 * k, z])), (c, to([on * xc, 4.0 * k, 1.05 * z]))]
    };
    steps.extend([pass(0.0, false, 15.0), pass(0.0, false, 30.0)].map(|p| ("pass", p)));
    steps.extend((0..=10).chain((0..10).rev()).map(|k| ("pass", pass(k as f64, true, 30.0))));
    steps.extend([pass(0.0, false, 30.0), pass(0.0, false, 15.0), pass(0.0, false, 0.0)].map(|p| ("pass", p)));
    let d = at(2, 2);
    let (dx, dy) = (35.0 - centre(d)[0], 35.0 - centre(d)[1]);
    steps.extend([15.0, 30.0].map(|z| ("corner", vec![(d, to([0.0, 0.0, z]))])));
    steps.extend((1..=4).chain((0..4).rev()).map(|k| ("corner", vec![(d, to([dx * k as f64 / 4.0, dy * k as f64 / 4.0, 30.0]))])));
    steps.extend([15.0, 0.0].map(|z| ("corner", vec![(d, to([0.0, 0.0, z]))])));
    steps
}

#[test]
fn the_ledger_carries_the_boxes_across_the_membranes() {
    // T1.3b (docs/mimari/sahne-hucreleri.md "3.", "5.", "8."): the apart city of 49 boxes in 1 x 1, 2 x 2 and 3 x 2
    // cells, each on a thread of its own, driven by the ledger through the travels; the single world takes the same
    // steps. After the load and after every step the cells show what the single world shows; a box standing on a
    // membrane is not carried; every change of a cell takes the local path; in a debug build every cell's mesh is
    // audited after every frame. The cells' meshes do not depend on the timing of the threads.
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let objects = city_scene(&city);
    let steps = travels(&objects);
    for n in [[1, 1], [2, 2], [3, 2]] {
        let what = format!("{} x {} cells", n[0], n[1]);
        let mut single = single(&objects, city.seed);
        let mut cells = Driven::new(&objects, city.seed, n, true);
        cells.check(&single, &format!("{what}, loaded"));
        let mut widest = 0;
        let mut events = 0;
        for (k, (travel, poses)) in steps.iter().enumerate() {
            let at = format!("{what}, step {} ({travel})", k + 1);
            let (moved, joined) = cells.step(poses);
            single.set_poses(poses).unwrap();
            assert_eq!(joined, single.report().unwrap().events, "{at}: the events");
            cells.check(&single, &at);
            if *travel == "stand" {
                assert_eq!(moved, [0, 0, 0], "{at}: a box on a membrane is not carried");
                if n == [2, 2] {
                    assert_eq!(cells.ledger.held(poses[0].0).len(), 2, "{at}: the box stands on the membrane");
                }
            }
            widest = widest.max(poses.iter().map(|&(o, _)| cells.ledger.held(o).len()).max().unwrap_or(0));
            events += joined.len();
        }
        assert!(events >= 2, "{what}: the boxes going through each other start and end an overlap");
        assert!(!cells.paths.contains_key("rebuild"), "{what}: every change of a cell is local: {:?}", cells.paths);
        let digests = cells.digests();
        if n == [1, 1] {
            assert_eq!(cells.moved, [0, 0, 0]);
            assert_eq!(digests, vec![single.mesh().digest()], "one cell is the single world");
        } else {
            assert!(cells.moved[0] > 0 && cells.moved[1] > 0, "{what}: boxes enter and leave cells: {:?}", cells.moved);
        }
        if n == [2, 2] {
            assert_eq!(widest, 4, "{what}: a box on the corner is in the four cells");
            assert_eq!(cells.moved[2], 0, "{what}: the cells number the objects by their global ids: nothing is added again (K38)");
        }
        // The cells' meshes do not depend on the timing of the threads: again on threads, and on this thread.
        for threads in [true, false] {
            let mut again = Driven::new(&objects, city.seed, n, threads);
            for (_, poses) in &steps {
                again.step(poses);
            }
            assert_eq!(again.digests(), digests, "{what}: the digests {}", if threads { "on threads again" } else { "on this thread" });
        }
        let [entered, left, again] = cells.moved;
        println!("{what}: {} steps, {events} events; entered {entered}, left {left}, again {again}; paths {:?}; digests {digests:x?}", steps.len(), cells.paths);
    }
}

/// The steps of the oracle of T1.8c in the apart city of 49 boxes, each named by its travel:
/// - "crowd": the nine boxes of rows and columns 0 to 2, in the first of 2 x 2 cells, rise and turn together;
/// - "cross": while they go on, a box goes up over the roofs and across the city along x and y, through the
///   membranes the crowd's split added, and back;
/// - "quiet": the crowd comes down to rest and only a box of the far corner turns.
fn crowd_travels(objects: &[ObjectInput]) -> Vec<(&'static str, Vec<(u32, Pose)>)> {
    assert_eq!(objects.len(), 49, "the city of the oracle");
    let at = |row: u32, column: u32| row * 7 + column;
    let crowd: Vec<u32> = (0..3).flat_map(|r| (0..3).map(move |c| at(r, c))).collect();
    let turn = |k: u32| Pose { q: [0.0, 0.0, (k % 7) as f64 / 300.0, 1.0], t: [0.0, 0.0, 0.5 + 0.2 * (k % 5) as f64] };
    let crowded = |k: u32| crowd.iter().map(|&o| (o, turn(k + o))).collect::<Vec<_>>();
    let to = |t: [f64; 3]| Pose { q: [0.0, 0.0, 0.0, 1.0], t };
    let a = at(4, 1);
    let mut steps: Vec<(&'static str, Vec<(u32, Pose)>)> = (0..4).map(|k| ("crowd", crowded(k))).collect();
    let mut cross: Vec<Pose> = [10.0, 30.0].map(|z| to([0.0, 0.0, z])).to_vec();
    cross.extend((1..=10).chain((0..10).rev()).map(|k| to([4.0 * k as f64, -2.5 * k as f64, 30.0])));
    cross.extend([10.0, 0.0].map(|z| to([0.0, 0.0, z])));
    for (k, pose) in cross.into_iter().enumerate() {
        let mut poses = crowded(4 + k as u32);
        poses.push((a, pose));
        poses.sort_by_key(|p| p.0);
        steps.push(("cross", poses));
    }
    steps.push(("quiet", crowd.iter().map(|&o| (o, Pose::REST)).collect()));
    let far = at(6, 6);
    steps.extend((1..=24).map(|k| ("quiet", vec![(far, Pose { q: [0.0, 0.0, (k % 2) as f64 / 200.0, 1.0], t: [0.0; 3] })])));
    steps
}

#[test]
fn the_ledger_splits_and_merges_the_cells_as_the_crowd_steps() {
    // T1.8c (docs/mimari/hucre-zamanlama.md "3.", "4."): the apart city of 49 boxes in 2 x 2 cells with a balance of
    // small counts; the single world takes the same steps. The crowd's poses split its cell; a box crosses the
    // membranes of the new split; once the crowd is quiet the membranes the splits added go again. After every step
    // the cells show what the single world shows; in a debug build every cell's mesh, the built ones too, is audited
    // after every frame. The splits and the meshes are the same on threads, again, and on this thread (K4).
    let city = City::boxes(CityLayout::Apart, 49, 1);
    let objects = city_scene(&city);
    let steps = crowd_travels(&objects);
    let balance = Balance { split: 4, merge: 1, quiet: 4, most: 32 };
    let mut single = single(&objects, city.seed);
    let mut cells = Driven::balanced(&objects, city.seed, [2, 2], true, (ENTRY, EXIT), balance);
    let mut counts = Vec::new();
    for (k, (travel, poses)) in steps.iter().enumerate() {
        let at = format!("step {} ({travel}), {} cells", k + 1, cells.ledger.cells());
        let (_, joined) = cells.step(poses);
        single.set_poses(poses).unwrap();
        assert_eq!(joined, single.report().unwrap().events, "{at}: the events");
        cells.check(&single, &at);
        assert!(*travel == "quiet" || cells.ledger.posed().iter().all(|&n| n <= balance.split), "{at}: the posed objects by cell {:?}", cells.ledger.posed());
        counts.push(cells.ledger.cells());
    }
    assert!(counts[0] > 4, "the crowd's first step splits its cell: {counts:?}");
    assert_eq!(*counts.last().unwrap(), 4, "the quiet cells merge back to the split given: {counts:?}");
    assert_eq!(cells.ledger.membranes(), Ledger::new(frame(&objects), &Split::even(frame(&objects).0, frame(&objects).1, [2, 2, 1]), ENTRY, EXIT).unwrap().membranes());
    assert!(cells.moved[0] > 0 && cells.moved[1] > 0, "the box crosses the membranes: {:?}", cells.moved);
    assert!(!cells.paths.contains_key("rebuild"), "every change of a cell is local: {:?}", cells.paths);
    let digests = cells.digests();
    for threads in [true, false] {
        let mut again = Driven::balanced(&objects, city.seed, [2, 2], threads, (ENTRY, EXIT), balance);
        for (_, poses) in &steps {
            again.step(poses);
        }
        assert_eq!((again.digests(), &again.changes), (digests.clone(), &cells.changes), "the digests and the changes {}", if threads { "on threads again" } else { "on this thread" });
    }
    println!("{} steps; cells by step {counts:?}; changes (before, after, objects built) {:?}; entered {}, left {}, again {}", steps.len(), cells.changes, cells.moved[0], cells.moved[1], cells.moved[2]);
}

// ---------------------------------------------------------------------------------------------------------------
// The measurement (T1.2b) and the count of the components (T1.2c).

fn median(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(f64::total_cmp);
    xs[xs.len() / 2]
}

/// The wall time of one frame of the cells, the orders sent and every reply taken, and the time the slowest cell
/// worked in it.
fn frame_ms(sectors: &Sectors, poses: &[(u32, Pose)]) -> (f64, f64) {
    let t = Instant::now();
    let replies = sectors.step(poses);
    (ms(t), replies.iter().map(|r| r.ms).fold(0.0, f64::max))
}

/// The frame of the single world: one `set_poses`.
fn single_ms(w: &mut World, poses: &[(u32, Pose)]) -> f64 {
    let t = Instant::now();
    w.set_poses(poses).unwrap();
    ms(t)
}

/// The frames of the measurement: the balanced ones (every spread box posed at step k), the unbalanced ones (the
/// boxes of cell 0 posed at step k) and the one box steps (box b of the spread ones at step k).
struct Frames {
    balanced: Vec<Vec<(u32, Pose)>>,
    unbalanced: Vec<Vec<(u32, Pose)>>,
    one: Vec<Vec<(u32, Pose)>>,
}

impl Frames {
    fn new(spread: &[u32], crowded: &[u32]) -> Self {
        let all = |boxes: &[u32], k: u32| boxes.iter().map(|&o| (o, pose(k))).collect::<Vec<_>>();
        Self {
            balanced: (1..=6).map(|k| all(spread, k)).collect(),
            unbalanced: (1..=6).map(|k| all(crowded, k)).collect(),
            one: spread.iter().take(10).flat_map(|&o| (1..=6).map(move |k| vec![(o, pose(k))])).collect(),
        }
    }
}

#[test]
#[ignore]
fn the_cells_measured() {
    // Release, alone (T1.2b; docs/mimari/sahne-hucreleri.md "9.", "11."): the apart city of 1,600 boxes (19,200
    // triangles) in the single world and in 2, 4, 6 and 12 cells, each cell on a thread of its own. The bulk load is
    // the best of three, until the last cell is done; a frame is the median of its frames, from the orders sent to the
    // last reply (the barrier); the memory is that of the cells loaded one after another, each alone.
    const BOXES: u32 = 1600;
    let city = City::boxes(CityLayout::Apart, BOXES, 1);
    let objects = city_scene(&city);
    let spread = spread(&objects, 200);
    let ids: Vec<u32> = (0..objects.len() as u32).collect();

    let base = peak_from_now();
    let w = single(&objects, city.seed);
    let single_bytes = [live().saturating_sub(base), PEAK.load(Ordering::Relaxed).saturating_sub(base)];
    let single_tets = w.mesh().tet_count();
    let single_seen = Seen::of(&w, &ids).sorted();
    drop(w);
    let single_load = (0..3)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(single(&objects, city.seed));
            ms(t)
        })
        .fold(f64::MAX, f64::min);

    println!(
        "cells | bulk load ms | speed-up | balanced frame ms (200 boxes) | speed-up | unbalanced frame ms (boxes) | speed-up | one box frame ms | of it the barrier | the single world's step ms | live MB | peak MB | live / single | tets per cell, mean | tets, all / single"
    );
    let mb = |b: usize| b as f64 / 1e6;
    for (nx, ny) in [(1, 1), (2, 1), (2, 2), (3, 2), (4, 3)] {
        let n = nx * ny;
        let crowded: Vec<u32>;
        let (load, frames_ms, barrier, bytes, tets) = if n == 1 {
            crowded = spread.clone();
            let frames = Frames::new(&spread, &crowded);
            let mut w = single(&objects, city.seed);
            let times = [&frames.balanced, &frames.unbalanced, &frames.one].map(|list| median(list.iter().map(|poses| single_ms(&mut w, poses)).collect()));
            (single_load, times, 0.0, single_bytes, vec![single_tets])
        } else {
            let partition = Partition { lo: frame(&objects).0, hi: frame(&objects).1, n: [nx, ny] };
            let cell0 = partition.split(&objects).swap_remove(0);
            crowded = cell0.into_iter().filter(|&o| objects[o as usize].name.starts_with("box-")).take(200).collect();
            let frames = Frames::new(&spread, &crowded);
            let load = (0..3)
                .map(|_| {
                    let sectors = Sectors::new(&city, [nx, ny]);
                    let t = Instant::now();
                    sectors.load();
                    let took = ms(t);
                    let (seen, _) = sectors.look();
                    assert!(seen == single_seen, "{n} cells: the cells show what the single world shows");
                    took
                })
                .fold(f64::MAX, f64::min);
            // The memory and the tets of the cells, each loaded alone; then the frames on the same cells.
            let sectors = Sectors::new(&city, [nx, ny]);
            let replies = sectors.load_one_by_one();
            let bytes = [replies.iter().map(|r| r.bytes[0]).sum(), replies.iter().map(|r| r.bytes[1]).sum()];
            let tets = replies.iter().map(|r| r.tets).collect();
            let timed = [&frames.balanced, &frames.unbalanced, &frames.one].map(|list| list.iter().map(|poses| frame_ms(&sectors, poses)).collect::<Vec<_>>());
            let times = [0, 1, 2].map(|k| median(timed[k].iter().map(|x| x.0).collect()));
            let barrier = median(timed[2].iter().map(|x| x.0 - x.1).collect());
            // After the frames the cells show what the single world shows after the same frames.
            let mut w = single(&objects, city.seed);
            for poses in frames.balanced.iter().chain(&frames.unbalanced).chain(&frames.one) {
                w.set_poses(poses).unwrap();
            }
            assert!(sectors.look().0 == Seen::of(&w, &ids).sorted(), "{n} cells: after the frames the cells show what the single world shows");
            (load, times, barrier, bytes, tets)
        };
        // The single world's frames again, for the speed-ups (the same poses from the rest).
        let single_frames = if n == 1 {
            frames_ms
        } else {
            let frames = Frames::new(&spread, &crowded);
            let mut w = single(&objects, city.seed);
            [&frames.balanced, &frames.unbalanced, &frames.one].map(|list| median(list.iter().map(|poses| single_ms(&mut w, poses)).collect()))
        };
        let all_tets: usize = tets.iter().sum();
        println!(
            "{} | {load:.0} | {:.2} | {:.1} | {:.2} | {:.1} ({}) | {:.2} | {:.2} | {barrier:.3} | {:.2} | {:.1} | {:.1} | {:.2} | {:.0} | {:.2}",
            if n == 1 { "single world".to_string() } else { format!("{n} ({nx} x {ny})") },
            single_load / load,
            frames_ms[0],
            single_frames[0] / frames_ms[0],
            frames_ms[1],
            crowded.len(),
            single_frames[1] / frames_ms[1],
            frames_ms[2],
            single_frames[2],
            mb(bytes[0]),
            mb(bytes[1]),
            bytes[0] as f64 / single_bytes[0] as f64,
            all_tets as f64 / tets.len() as f64,
            all_tets as f64 / single_tets as f64
        );
    }
    let empty = World::new(city.seed);
    println!("the empty cube: {} tets", empty.mesh().tet_count());
}

#[test]
#[ignore]
fn the_components_of_the_layouts() {
    // Release, alone (T1.2c; docs/mimari/sahne-hucreleri.md "11." 1): the sharing components of the five layouts at
    // 200 and 1,600 boxes, the largest one's share of the objects, and in the partition of 4 cells (2 x 2) the
    // components whose objects' boxes meet more than one sub-box, with their objects.
    println!("layout boxes | objects | components | the largest: objects (share) | meeting more than one of 4 sub-boxes: components (share), objects (share) | load ms");
    for layout in CityLayout::ALL.into_iter().chain(CityLayout::TILED) {
        for boxes in [200, 1600] {
            let city = City::boxes(layout, boxes, 1);
            let objects = city_scene(&city);
            let t = Instant::now();
            let w = single(&objects, city.seed);
            let load = ms(t);
            let (lo, hi) = frame(&objects);
            let partition = Partition { lo, hi, n: [2, 2] };
            let parts: Vec<&Vec<u32>> = w.components().parts().map(|p| &p.objects).collect();
            let largest = parts.iter().map(|p| p.len()).max().unwrap_or(0);
            let (mut wide, mut wide_objects) = (0, 0);
            for p in &parts {
                let (mut a, mut b) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
                for &o in p.iter() {
                    let (l, h) = object_box(&objects[o as usize]);
                    for k in 0..3 {
                        (a[k], b[k]) = (a[k].min(l[k]), b[k].max(h[k]));
                    }
                }
                if partition.cells_met(a, b).len() > 1 {
                    wide += 1;
                    wide_objects += p.len();
                }
            }
            let n = objects.len();
            let share = |x: usize, of: usize| 100.0 * x as f64 / of.max(1) as f64;
            println!(
                "{} {boxes} | {n} | {} | {largest} ({:.1}%) | {wide} ({:.1}%), {wide_objects} ({:.1}%) | {load:.0}",
                layout.name(),
                parts.len(),
                share(largest, n),
                share(wide, parts.len()),
                share(wide_objects, n)
            );
        }
    }
}

#[test]
#[ignore]
fn the_transfers_measured() {
    // Release, alone (T1.3c; docs/mimari/sahne-hucreleri.md "5.", "9."): the apart city of 1,600 boxes (19,200
    // triangles) in 2 x 2 cells, each on a thread of its own, beside the single world taking the same steps. The
    // membranes are x = 200 and y = 200; the boxes of column 19 stand left of x = 200, those of the rows by y = 200 are
    // left out. A frame is the ledger's plan, the orders sent until the last reply (the barrier), and the join; the
    // work is the sum of the cells' own times.
    // (1) Transfers: k boxes go over the roofs and through cycles of five measured frames: "within" (they rise 1,
    // nothing is carried), "onto" (centred on the membrane: each enters the next cell), "over" (past it: each leaves
    // its cell), "onto again" (each enters its first cell again), "home" (back: each leaves the next cell). The median
    // of three cycles.
    // (2) The distances: 20 boxes over the roofs walk at random along x within 12 of the membrane for 60 frames, with
    // five pairs of entry and exit distances: the transfers, the boxes held by two cells, and the frames.
    const BOXES: u32 = 1600;
    let city = City::boxes(CityLayout::Apart, BOXES, 1);
    let objects = city_scene(&city);
    let columns = city.columns();
    let (lo, hi) = frame(&objects);
    let membrane = (lo[0] + hi[0]) / 2.0;
    let column = columns / 2 - 1;
    let rows: Vec<u32> = (0..columns).filter(|&r| r + 3 < columns / 2 || r > columns / 2 + 2).collect();
    let pick = |k: usize| -> Vec<u32> { (0..k).map(|i| rows[i * rows.len() / k] * columns + column).collect() };
    let to = |t: [f64; 3]| Pose { q: [0.0, 0.0, 0.0, 1.0], t };
    // The centre and the half width of an object along x.
    let across = |o: u32| {
        let (l, h) = object_box(&objects[o as usize]);
        ((l[0] + h[0]) / 2.0, (h[0] - l[0]) / 2.0)
    };

    let loaded = Driven::new(&objects, city.seed, [2, 2], true);
    let (share, copies) = loaded.doubled();
    println!("the load, entry {ENTRY} and exit {EXIT}: objects held by more than one cell {:.2}%, copies beyond one per object {copies:.4}", 100.0 * share);
    drop(loaded);

    println!(
        "boxes | frame | entered, left | single world ms | frame ms | plan, wait, join ms | slowest cell ms | work of the cells ms | work per box ms | single world per box ms | held by two cells, of the boxes"
    );
    for k in [1usize, 10, 32] {
        let boxes = pick(k);
        let at = |f: &dyn Fn(u32) -> Pose| boxes.iter().map(|&o| (o, f(o))).collect::<Vec<_>>();
        let n = k as u32;
        let frames = [
            ("within", at(&|_| to([0.0, 0.0, 31.0])), [0, 0]),
            ("onto", at(&|o| to([membrane - across(o).0, 0.0, 30.0])), [n, 0]),
            (
                "over",
                at(&|o| {
                    let (c, h) = across(o);
                    to([membrane - c + h + EXIT + 1.0, 0.0, 30.0])
                }),
                [0, n],
            ),
            ("onto again", at(&|o| to([membrane - across(o).0, 0.0, 30.0])), [n, 0]),
            ("home", at(&|_| to([-(EXIT + 1.0), 0.0, 30.0])), [0, n]),
        ];
        let start = at(&|_| to([0.0, 0.0, 30.0]));
        let mut cells = Driven::new(&objects, city.seed, [2, 2], true);
        let mut w = single(&objects, city.seed);
        for poses in [at(&|_| to([0.0, 0.0, 15.0])), start.clone()] {
            cells.step(&poses);
            w.set_poses(&poses).unwrap();
        }
        let mut times: Vec<Vec<(f64, Timing, f64)>> = vec![Vec::new(); frames.len()];
        for _ in 0..3 {
            for (f, (name, poses, expected)) in frames.iter().enumerate() {
                let (moved, _) = cells.step(poses);
                assert_eq!([moved[0], moved[1]], *expected, "{k} boxes, {name}");
                let t = Instant::now();
                w.set_poses(poses).unwrap();
                let single_ms = ms(t);
                let two = boxes.iter().filter(|&&o| cells.ledger.held(o).len() > 1).count() as f64 / k as f64;
                times[f].push((single_ms, cells.timing.clone(), two));
            }
            cells.step(&start);
            w.set_poses(&start).unwrap();
        }
        cells.check(&w, &format!("{k} boxes, after the cycles"));
        for (f, (name, _, expected)) in frames.iter().enumerate() {
            let med = |g: &dyn Fn(&(f64, Timing, f64)) -> f64| median(times[f].iter().map(g).collect());
            let single_ms = med(&|x| x.0);
            let work = med(&|x| x.1.cells.iter().sum());
            println!(
                "{k} | {name} | {}, {} | {single_ms:.2} | {:.2} | {:.2}, {:.2}, {:.2} | {:.2} | {work:.2} | {:.3} | {:.3} | {:.0}%",
                expected[0],
                expected[1],
                med(&|x| x.1.frame()),
                med(&|x| x.1.plan),
                med(&|x| x.1.wait),
                med(&|x| x.1.join),
                med(&|x| x.1.cells.iter().copied().fold(0.0, f64::max)),
                work / k as f64,
                single_ms / k as f64,
                100.0 * med(&|x| x.2)
            );
        }
    }

    // (2) The walk: each box's x offset steps 1 left or right at random, turned back 12 from the membrane.
    let walkers = pick(20);
    let mut rng = tetra::rng::Rng::new(5);
    let mut offsets: Vec<f64> = walkers.iter().map(|&o| membrane - 6.0 - across(o).0).collect();
    let mut walk: Vec<Vec<(u32, Pose)>> = Vec::new();
    for _ in 0..60 {
        for (x, &o) in offsets.iter_mut().zip(&walkers) {
            let step = if rng.below(2) == 0 { -1.0 } else { 1.0 };
            *x += if (across(o).0 + *x + step - membrane).abs() <= 12.0 { step } else { -step };
        }
        walk.push(walkers.iter().zip(&offsets).map(|(&o, &x)| (o, to([x, 0.0, 30.0]))).collect());
    }
    let lift: Vec<Vec<(u32, Pose)>> = [15.0, 30.0].iter().map(|&z| walkers.iter().map(|&o| (o, to([0.0, 0.0, z]))).collect()).collect();
    let mut w = single(&objects, city.seed);
    lift.iter().for_each(|poses| _ = w.set_poses(poses).unwrap());
    let single_frames: Vec<f64> = walk
        .iter()
        .map(|poses| {
            let t = Instant::now();
            w.set_poses(poses).unwrap();
            ms(t)
        })
        .collect();
    println!("the walk of {} boxes, {} frames | single world ms: median {:.2}, all {:.0}", walkers.len(), walk.len(), median(single_frames.clone()), single_frames.iter().sum::<f64>());
    println!("entry, exit | entered, left, again | held by two cells, of the boxes (mean) | cells holding a box (mean) | frame ms: median, all | work of the cells ms: all");
    for distances in [(0.0, 0.0), (0.5, 0.5), (0.5, 2.0), (0.5, 5.0), (2.0, 8.0)] {
        let mut cells = Driven::with(&objects, city.seed, [2, 2], true, distances);
        lift.iter().for_each(|poses| _ = cells.step(poses));
        cells.moved = [0; 3];
        let (mut frames, mut work, mut two, mut holding) = (Vec::new(), 0.0, 0.0, 0.0);
        for poses in &walk {
            cells.step(poses);
            frames.push(cells.timing.frame());
            work += cells.timing.cells.iter().sum::<f64>();
            let held: Vec<usize> = walkers.iter().map(|&o| cells.ledger.held(o).len()).collect();
            two += held.iter().filter(|&&h| h > 1).count() as f64 / held.len() as f64;
            holding += held.iter().sum::<usize>() as f64 / held.len() as f64;
        }
        cells.check(&w, &format!("the walk with {distances:?}"));
        let [entered, left, again] = cells.moved;
        let frames_n = walk.len() as f64;
        println!(
            "{}, {} | {entered}, {left}, {again} | {:.0}% | {:.2} | {:.2}, {:.0} | {work:.0}",
            distances.0,
            distances.1,
            100.0 * two / frames_n,
            holding / frames_n,
            median(frames.clone()),
            frames.iter().sum::<f64>()
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The envelope in the cells (T1.14; docs/mimari/zarf-hizi.md "6."): the oracle is the single world with the envelope.

impl Driven {
    /// The objects loaded at rest into cells of n[0] x n[1] equal sub-boxes of their box, the gap mode on with the
    /// envelope at width w before them, the split changing by `balance`.
    fn enveloped(objects: &[ObjectInput], seed: u64, n: [usize; 2], threads: bool, balance: Balance, w: f64) -> Self {
        let (lo, hi) = frame(objects);
        let mut ledger = Ledger::new((lo, hi), &Split::even(lo, hi, [n[0], n[1], 1]), ENTRY, EXIT).unwrap();
        ledger.set_balance(balance);
        let worlds = Worlds::new(ledger.cells(), seed, threads);
        let mut driven = Self { ledger, worlds, seed, moved: [0; 3], paths: BTreeMap::new(), timing: Timing::default(), changes: Vec::new() };
        let plan = driven.ledger.set_gap(Some(w)).unwrap();
        driven.carry(plan);
        let (results, plan) = driven.ledger.add_objects(objects.to_vec());
        assert!(results.iter().all(|r| r.is_ok()), "the ledger takes every object");
        driven.carry(plan);
        driven.moved = [0; 3];
        driven
    }

    /// A change of the gap: the envelope's width, or an object's own width.
    fn gap(&mut self, change: Gap) {
        let plan = match change {
            Gap::Width(w) => self.ledger.set_gap(Some(w)),
            Gap::Own(o, w) => self.ledger.set_gap_width(o, w),
        }
        .unwrap();
        self.carry(plan);
    }

    /// `check`, and the objects with a gap are the single world's.
    fn check_gapped(&self, single: &World, what: &str) {
        self.check(single, what);
        assert_eq!(self.ledger.gapped(), &single.gapped()[..], "{what}: the objects with a gap");
    }
}

/// A change of the gap mode in the travels of the envelope.
#[derive(Clone, Copy, Debug)]
enum Gap {
    Width(f64),
    Own(u32, Option<f64>),
}

/// A step of the travels of the envelope: poses, or a change of the gap.
#[derive(Clone, Debug)]
enum Move {
    Poses(Vec<(u32, Pose)>),
    Gap(Gap),
}

/// The single world of a scene with the envelope at width w: its box given, the gap mode on, its objects in one call.
fn single_enveloped(objects: &[ObjectInput], seed: u64, w: f64) -> World {
    let mut world = World::new(seed);
    let (lo, hi) = frame(objects);
    world.set_frame(lo, hi).unwrap();
    world.set_gap_mode(Some(0), Some(GapEnvelope::new(w))).unwrap();
    assert!(world.add_objects(objects.to_vec()).iter().all(|r| r.is_ok()), "an object is refused");
    world
}

/// The travels of the envelope in the sunk city of 49 boxes (the standard scene's small size, z up; the floor is
/// object 0), each named:
/// - "slide": a box slides along x through the boxes of its row, over the membranes, and back, staying sunk;
/// - "pass": two boxes of a row go through each other and back;
/// - "rise": a box rises out of the floor (it has no gap there), goes along y and comes down into it again;
/// - "widths": the envelope's width changes and comes back, a box takes its own width and slides with it;
/// - "crowd": nine boxes of the first quarter rise and turn together within the floor (with a balance they split
///   their cell: the built cells take the gap and the own width), then come to rest; a box of the far corner turns
///   until the cells are quiet; the own width is given back.
fn envelope_travels(objects: &[ObjectInput]) -> Vec<(&'static str, Move)> {
    assert_eq!(objects.len(), 50, "the sunk city of the oracle");
    let at = |row: u32, column: u32| 1 + row * 7 + column;
    let turned = |k: u32, t: [f64; 3]| Pose { q: [0.0, 0.0, (k % 9) as f64 / 400.0, 1.0], t };
    let poses = |p: Vec<(u32, Pose)>| Move::Poses(p);
    let mut steps: Vec<(&'static str, Move)> = Vec::new();
    let a = at(1, 1);
    steps.extend((1..=10).chain((0..10).rev()).map(|k| ("slide", poses(vec![(a, turned(k, [3.0 * k as f64, 0.0, 0.0]))]))));
    let (b, c) = (at(3, 2), at(3, 4));
    steps.extend((1..=8).chain((0..8).rev()).map(|k| {
        let x = 2.5 * k as f64;
        ("pass", poses(vec![(b, turned(k, [x, 0.0, 0.0])), (c, turned(k + 1, [-x, 0.0, 0.0]))]))
    }));
    let d = at(5, 5);
    let mut rise: Vec<[f64; 3]> = [10.0, 30.0].map(|z| [0.0, 0.0, z]).to_vec();
    rise.extend((1..=3).chain((0..3).rev()).map(|k| [0.0, -6.0 * k as f64, 30.0]));
    rise.extend([[0.0, 0.0, 10.0], [0.0; 3]]);
    steps.extend(rise.into_iter().enumerate().map(|(k, t)| ("rise", poses(vec![(d, turned(k as u32, t))]))));
    let e = at(2, 5);
    steps.push(("widths", Move::Gap(Gap::Width(0.3))));
    steps.push(("widths", Move::Gap(Gap::Own(e, Some(0.05)))));
    steps.extend((1..=6).map(|k| ("widths", poses(vec![(e, turned(k, [-2.0 * k as f64, 0.0, 0.0]))]))));
    steps.push(("widths", Move::Gap(Gap::Width(0.1))));
    steps.push(("widths", poses(vec![(e, Pose::REST)])));
    let crowd: Vec<u32> = (0..3).flat_map(|r| (0..3).map(move |c| at(r, c))).collect();
    let crowded = |k: u32| crowd.iter().map(|&o| (o, turned(k + o, [0.0, 0.0, 0.04 * (k % 5) as f64]))).collect::<Vec<_>>();
    steps.extend((0..6).map(|k| ("crowd", poses(crowded(k)))));
    steps.push(("crowd", poses(crowd.iter().map(|&o| (o, Pose::REST)).collect())));
    let far = at(6, 6);
    steps.extend((1..=24).map(|k| ("crowd", poses(vec![(far, turned(k % 2, [0.0; 3]))]))));
    steps.push(("crowd", Move::Gap(Gap::Own(e, None))));
    steps
}

/// The walk of the small clutter without large bodies in the oracle of the envelope: 4 movers, 30 steps; the
/// envelope's width changes and a mover takes its own width half way.
fn clutter_travels(c: &Clutter) -> Vec<(&'static str, Move)> {
    let walk = clutter_walk(c, 4, 30);
    let mut steps: Vec<(&'static str, Move)> = walk[..15].iter().map(|p| ("walk", Move::Poses(p.clone()))).collect();
    steps.push(("widths", Move::Gap(Gap::Width(0.2))));
    steps.push(("widths", Move::Gap(Gap::Own(c.movers(4)[1], Some(0.05)))));
    steps.extend(walk[15..].iter().map(|p| ("walk", Move::Poses(p.clone()))));
    steps
}

/// Drives the cells and the single world through the travels: after the load and after every step or change of the
/// gap the cells show what the single world shows, the objects with a gap and their shells included. Returns the
/// cells.
fn envelope_oracle(objects: &[ObjectInput], seed: u64, n: [usize; 2], balance: Balance, travels: &[(&'static str, Move)], threads: bool) -> Driven {
    let what = format!("{} x {} cells", n[0], n[1]);
    let mut single = single_enveloped(objects, seed, 0.1);
    let mut cells = Driven::enveloped(objects, seed, n, threads, balance, 0.1);
    cells.check_gapped(&single, &format!("{what}, loaded"));
    assert!(!single.gapped().is_empty(), "{what}: objects have a gap");
    for (k, (travel, change)) in travels.iter().enumerate() {
        let at = format!("{what}, step {} ({travel}), {} cells", k + 1, cells.ledger.cells());
        match change {
            Move::Poses(poses) => {
                let (_, joined) = cells.step(poses);
                single.set_poses(poses).unwrap();
                assert_eq!(joined, single.report().unwrap().events, "{at}: the events");
            }
            Move::Gap(gap) => {
                cells.gap(*gap);
                match *gap {
                    Gap::Width(w) => single.set_gap_mode(Some(0), Some(GapEnvelope::new(w))).unwrap(),
                    Gap::Own(o, w) => single.set_gap_width(o, w).unwrap(),
                }
            }
        }
        cells.check_gapped(&single, &at);
    }
    cells
}

#[test]
fn the_cells_carry_the_envelope() {
    // T1.14d (docs/mimari/zarf-hizi.md "6."): the sunk city of 49 boxes with the envelope (w = 0.1) in 1 x 1, 2 x 2
    // and 3 x 2 cells, each on a thread of its own, and in 2 x 2 with a balance of small counts. The floor makes the
    // city one component, but with the envelope a cell holds its own boxes and their closure, not the whole city
    // (T1.21, K38): a pose counts in the cells that hold the box, so the crowd splits its cell and the quiet cells
    // merge again. The single world with the envelope takes the same steps and changes; every cell's own objects are
    // its. In a debug build every cell's mesh is audited after every frame. The meshes do not depend on the timing of
    // the threads (K4).
    let city = City::boxes(CityLayout::Sunk, 49, 1);
    let objects = city_scene(&city);
    let travels = envelope_travels(&objects);
    let balance = Balance { split: 4, merge: 2, quiet: 2, most: 16 };
    for (n, balance) in [([1, 1], Balance::OFF), ([2, 2], Balance::OFF), ([3, 2], Balance::OFF), ([2, 2], balance)] {
        let cells = envelope_oracle(&objects, city.seed, n, balance, &travels, true);
        let digests = cells.digests();
        if n != [1, 1] {
            let held: Vec<usize> = (0..cells.ledger.cells() as u32).map(|c| cells.ledger.ids(c).iter().filter(|&&o| o != GONE).count()).collect();
            assert!(held.iter().all(|&h| h < objects.len()), "{n:?}: a cell holds part of the city: {held:?}");
        }
        if balance != Balance::OFF {
            assert!(!cells.changes.is_empty(), "the crowd splits its cell: {:?}", cells.changes);
            assert_eq!(cells.ledger.cells(), 4, "the quiet cells merge back");
        }
        let again = envelope_oracle(&objects, city.seed, n, balance, &travels, false);
        assert_eq!(again.digests(), digests, "{n:?}: the digests on this thread");
        println!("{n:?}, balance {balance:?}: changes {:?}, paths {:?}", cells.changes, cells.paths);
    }
}

#[test]
fn the_cells_carry_the_envelope_of_a_clutter() {
    // T1.14d: the small clutter without large bodies (the general overlap scene, docs/mimari/zarf-hizi.md "3.") in
    // 2 x 2 and 3 x 2 cells walks with the envelope; its bodies enter and leave the cells. With a balance of small
    // counts in 2 x 2 the walkers split their cells, the built cells taking the gap and the own widths (T1.20: only
    // membranes that relieve a cell). The oracle is the single world with the envelope.
    let c = Clutter { bodies: 24, large: 0, neighbours: 1.5, seed: 5 };
    let objects = clutter_scene(&c);
    let travels = clutter_travels(&c);
    let balance = Balance { split: 1, merge: 1, quiet: 2, most: 16 };
    for (n, balance) in [([2, 2], Balance::OFF), ([3, 2], Balance::OFF), ([2, 2], balance)] {
        let cells = envelope_oracle(&objects, c.seed, n, balance, &travels, true);
        assert!(cells.moved[0] > 0 && cells.moved[1] > 0, "{n:?}: bodies enter and leave the cells: {:?}", cells.moved);
        if balance != Balance::OFF {
            assert!(!cells.changes.is_empty(), "the walkers split their cells: {:?}", cells.changes);
        }
        println!("{n:?}, balance {balance:?}: entered, left, again {:?}; changes {:?}; paths {:?}", cells.moved, cells.changes, cells.paths);
    }
}

/// A world and the ledger may move to another thread, and a mesh be read from several (K21; T1.7): the core shares
/// surfaces by `Arc`.
#[test]
fn worlds_and_the_ledger_cross_threads() {
    fn sendable<T: Send>() {}
    fn shared<T: Sync>() {}
    sendable::<World>();
    sendable::<Ledger>();
    shared::<tetra::mesh::Mesh>();
    let mut w = World::new(1);
    w.set_frame([0.0; 3], [1.0; 3]).unwrap();
    let digest = std::thread::spawn(move || w.mesh().digest()).join().unwrap();
    assert_ne!(digest, 0);
}
