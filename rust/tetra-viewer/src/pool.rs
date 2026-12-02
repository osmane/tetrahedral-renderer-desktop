//! The workers of the camera view (T1.1b, T1.1c; docs/mimari/kabuk.md "5."; docs/mimari/paralellik.md P1): threads that live
//! as long as their pool and sleep on a condition variable until the core thread lends them a job. The core thread
//! takes a share of every job itself and returns only when every worker is done with it, so a job may borrow what
//! the core thread owns: the mesh and the flood are read in place, and the world never leaves the core thread. The
//! cells of a split scene carry out their orders on the same threads, each cell a unit (T1.8a; `sectors.rs`).
//!
//! The shells of a world's changes are built on the same threads too (T1.17; `ShellThreads`; docs/mimari/zarf-compute.md
//! "6."): those of the single world in a round of their own, those of a cell lent to the threads of the cells' round
//! that have no cell left (`Pool::lend`). A worker that has left the round takes lent units while it waits for the
//! next one, and so does the core thread while it waits for the round's end. The thread that lends units does them
//! too and returns when all are done, doing other lent units while it waits. So no more threads work at once than the
//! pool has, however the work nests (K26), and a round without lent units ends as before.
//!
//! A pool of n threads has n - 1 workers; the caller is the n-th. No timeout is waited on (docs/mimari/kabuk.md "5.":
//! on Windows a short one rounds up to the timer's step).
//!
//! This is the only module of the viewer where `unsafe` compiles (K14; `lib.rs`): the lifetime of a lent job is erased
//! in `Pool::broadcast` and `Pool::lend` and the job is called through it in `work` and `run_lent`. Each use says why
//! it holds; the waits that make it hold are tested below.

use std::any::Any;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::cmp::Reverse;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::Instant;

use tetra::error::MeshError;
use tetra::visibility::{
    Arranged, ArrangementJob, CoverJob, CoverScratch, FrontEdges, Lend, LinkJob, OneThread, RingJob, SectorArrangementJob, SectorWedge, SectorWedgeJob, SectorWork, SilhouetteJob, Sorted, ViewWork, VisiblePart, Wedge, WedgeFlood,
    WedgeJob,
};
use tetra::world::{BuiltShell, ShellJob, ShellWork, UnitRun, WriteArea, WriteJob, WriteWork};

/// The view threads of a window and of the frame measurement unless `--view-threads` gives them: the logical
/// processors but two, which the drawing thread and the system keep (chosen by the measurement, docs/mimari/kabuk.md
/// "10.7": on all of them a frame took up to 33 ms while a view ran). The cells' steps run on them too (T1.8a).
pub fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(2).max(1))
}

/// A job as the workers hold it: a closure lent by `Pool::broadcast` or `Pool::lend`, its lifetime erased.
#[derive(Clone, Copy)]
struct Job(*const (dyn Fn(usize) + Sync + 'static));

// SAFETY: the closure is `Sync`, so it may be called from several threads at once; the pointer is dereferenced only
// within the round of `Pool::broadcast` or the call of `Pool::lend` that lent it (see there).
unsafe impl Send for Job {}

/// Units lent to the round under way by a thread busy with one of its items (`Pool::lend`).
struct Lent {
    id: u64,
    /// `unit(i)` does unit i.
    unit: Job,
    len: usize,
    /// The next unit to take.
    next: usize,
    /// The units other threads took and have not finished.
    out: usize,
    /// The first panic of a unit another thread did.
    panic: Option<Box<dyn Any + Send>>,
}

#[derive(Default)]
struct State {
    /// The job of the round under way; None between rounds.
    job: Option<Job>,
    /// Rounds lent so far: every worker runs every round once.
    round: u64,
    /// Workers still in the round.
    running: usize,
    /// The first panic of a worker in the round (a build that unwinds; a release build aborts).
    panic: Option<Box<dyn Any + Send>>,
    closed: bool,
    /// The units lent to the round under way, in the order they were lent, and the id of the next lending.
    lent: Vec<Lent>,
    lendings: u64,
}

impl State {
    /// The next unit lent to the round that no thread has taken: its job, its index and the id of its lending; it is
    /// counted out until `finish` counts it back.
    fn take(&mut self) -> Option<(Job, usize, u64)> {
        let l = self.lent.iter_mut().find(|l| l.next < l.len)?;
        l.next += 1;
        l.out += 1;
        Some((l.unit, l.next - 1, l.id))
    }

    /// A unit taken from lending `id` is done (with its panic, if it had one): whether that lending has no unit out
    /// any more and none to take, so its thread may go on.
    fn finish(&mut self, id: u64, panic: Option<Box<dyn Any + Send>>) -> bool {
        let l = self.lent.iter_mut().find(|l| l.id == id).expect("a lending stays until its units are done");
        l.out -= 1;
        if let Some(panic) = panic {
            l.panic.get_or_insert(panic);
        }
        l.out == 0 && l.next == l.len
    }
}

struct Shared {
    state: Mutex<State>,
    /// Wakes the workers: a round, lent units, or the end.
    start: Condvar,
    /// Wakes the caller: the last worker left the round, or lent units.
    finished: Condvar,
    /// Wakes the threads that lent units: units of a lending done, or lent units.
    help: Condvar,
}

/// Runs a lent unit if one is left to take (`State::take`), the lock let go meanwhile: the lock again, and whether
/// a unit was run. The thread that lent it is woken when its lending is done.
fn run_lent<'a>(shared: &'a Shared, mut state: MutexGuard<'a, State>) -> (MutexGuard<'a, State>, bool) {
    let Some((job, i, id)) = state.take() else { return (state, false) };
    drop(state);
    // SAFETY: the unit is counted out of its lending (`State::take`), and `Pool::lend` does not return or unwind before
    // every unit counted out of its lending is counted back below.
    let result = catch_unwind(AssertUnwindSafe(|| unsafe { (*job.0)(i) }));
    let mut state = shared.state();
    if state.finish(id, result.err()) {
        shared.help.notify_all();
    }
    (state, true)
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Threads that run the share of a job the core thread lends them, and the core thread itself.
pub struct Pool {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

impl Pool {
    /// A pool of `threads` threads (at least 1): the caller and `threads - 1` workers.
    pub fn new(threads: usize) -> Self {
        let shared = Arc::new(Shared { state: Mutex::new(State::default()), start: Condvar::new(), finished: Condvar::new(), help: Condvar::new() });
        let workers = (1..threads.max(1))
            .map(|k| {
                let shared = Arc::clone(&shared);
                std::thread::Builder::new().name(format!("pool-{k}")).spawn(move || work(&shared, k)).expect("a worker of the pool starts")
            })
            .collect();
        Self { shared, workers }
    }

    /// The threads of the pool, the caller included.
    pub fn threads(&self) -> usize {
        self.workers.len() + 1
    }

    /// Calls `job(k)` once on every thread of the pool, k = 0 on the caller, and returns when every call has returned.
    /// A panic of a worker's call is raised again here once all have returned.
    pub fn broadcast(&self, job: &(dyn Fn(usize) + Sync)) {
        if self.workers.is_empty() {
            return job(0);
        }
        // SAFETY: the lifetime is erased so that the workers can hold the closure. The workers dereference it only
        // within this round, and the round ends before this function returns or unwinds: `Round` waits for every
        // worker to count itself out and takes the job back, on the way out of a panic of `job(0)` too.
        let lent: &'static (dyn Fn(usize) + Sync) = unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), &'static (dyn Fn(usize) + Sync)>(job) };
        {
            let mut state = self.shared.state();
            state.job = Some(Job(lent));
            state.round += 1;
            state.running = self.workers.len();
            state.panic = None;
        }
        self.shared.start.notify_all();
        let round = Round(&self.shared);
        job(0);
        if let Some(panic) = round.end() {
            resume_unwind(panic);
        }
    }
}

impl Drop for Pool {
    /// The workers wait between rounds (a round ends inside `broadcast`): they end at once.
    fn drop(&mut self) {
        self.shared.state().closed = true;
        self.shared.start.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// The round under way: it ends when every worker has left it, and the job is taken back.
struct Round<'a>(&'a Shared);

impl Round<'_> {
    /// Waits for the workers, doing the units lent meanwhile.
    fn end(&self) -> Option<Box<dyn Any + Send>> {
        let mut state = self.0.state();
        while state.running > 0 {
            let ran;
            (state, ran) = run_lent(self.0, state);
            if !ran {
                state = self.0.finished.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        }
        state.job = None;
        state.panic.take()
    }
}

impl Drop for Round<'_> {
    fn drop(&mut self) {
        self.end();
    }
}

/// A worker: it sleeps until a round comes, runs its share and counts itself out; it does the units lent to the round
/// while it waits for the next one.
fn work(shared: &Shared, k: usize) {
    let mut seen = 0;
    loop {
        let job = {
            let mut state = shared.state();
            loop {
                if state.closed {
                    return;
                }
                if state.round != seen
                    && let Some(job) = state.job
                {
                    seen = state.round;
                    break job;
                }
                let ran;
                (state, ran) = run_lent(shared, state);
                if !ran {
                    state = shared.start.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            }
        };
        // SAFETY: the round is under way: `broadcast` does not return before this worker counts itself out below.
        let result = catch_unwind(AssertUnwindSafe(|| unsafe { (*job.0)(k) }));
        let mut state = shared.state();
        if let Err(panic) = result {
            state.panic.get_or_insert(panic);
        }
        state.running -= 1;
        if state.running == 0 {
            shared.finished.notify_one();
        }
    }
}

impl Pool {
    /// `unit(k, i)` for every item i of `order` (a permutation of 0..n) on the threads of the pool, k being the
    /// thread: each thread takes the next item of `order` as soon as it is free. The results come back by item: the
    /// i-th is unit's result for i.
    pub fn map<T: Send>(&self, order: &[usize], unit: &(dyn Fn(usize, usize) -> T + Sync)) -> Vec<T> {
        let next = AtomicUsize::new(0);
        let done: Vec<Mutex<Vec<(usize, T)>>> = (0..self.threads()).map(|_| Mutex::new(Vec::new())).collect();
        self.broadcast(&|k| {
            let mut mine = Vec::new();
            loop {
                let j = next.fetch_add(1, Ordering::Relaxed);
                if j >= order.len() {
                    break;
                }
                mine.push((order[j], unit(k, order[j])));
            }
            *done[k].lock().unwrap_or_else(|e| e.into_inner()) = mine;
        });
        let mut slots: Vec<Option<T>> = (0..order.len()).map(|_| None).collect();
        for (i, x) in done.into_iter().flat_map(|d| d.into_inner().unwrap_or_else(|e| e.into_inner())) {
            slots[i] = Some(x);
        }
        slots.into_iter().map(|x| x.expect("every item is done once")).collect()
    }

    /// `unit(i)` for every i in 0..n, lent to the threads of the round under way that are free (T1.17): the caller,
    /// busy with an item of the round, does units too and returns when every unit is done, doing other lent units while
    /// it waits. Without a round under way, or on a pool of one thread, the caller does them all. A panic of a unit is
    /// raised here once every unit is done.
    pub fn lend(&self, n: usize, unit: &(dyn Fn(usize) + Sync)) {
        if self.workers.is_empty() || n < 2 {
            return (0..n).for_each(unit);
        }
        // SAFETY: the lifetime is erased so that the other threads can hold the closure. They call it only for a unit
        // they counted out of this lending (`State::take`), and the lending ends before this function returns or
        // unwinds: `Lending` waits until every unit counted out is counted back, on the way out of a panic too.
        let lent: &'static (dyn Fn(usize) + Sync) = unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), &'static (dyn Fn(usize) + Sync)>(unit) };
        let id = {
            let mut state = self.shared.state();
            if state.job.is_none() {
                drop(state);
                return (0..n).for_each(unit);
            }
            let id = state.lendings;
            state.lendings += 1;
            state.lent.push(Lent { id, unit: Job(lent), len: n, next: 0, out: 0, panic: None });
            id
        };
        // The threads that wait: the workers between their share and the next round, the core thread at the round's
        // end, and those that lent units before.
        self.shared.start.notify_all();
        self.shared.finished.notify_all();
        self.shared.help.notify_all();
        let lending = Lending { shared: &self.shared, id };
        loop {
            let i = {
                let mut state = self.shared.state();
                let l = state.lent.iter_mut().find(|l| l.id == id).expect("the lending is under way");
                if l.next == l.len {
                    break;
                }
                l.next += 1;
                l.next - 1
            };
            unit(i);
        }
        if let Some(panic) = lending.end(true) {
            resume_unwind(panic);
        }
    }

    /// `unit(i)` for every item i of `order` (a permutation of 0..n): in a round of its own (`map`) when none is under
    /// way, or lent to the free threads of the round under way (`lend`) when the caller is busy with one of its items.
    /// The results come back by item.
    pub fn share<T: Send>(&self, order: &[usize], unit: &(dyn Fn(usize) -> T + Sync)) -> Vec<T> {
        // Only the core thread starts a round: with none under way the caller is not in one.
        if self.workers.is_empty() || self.shared.state().job.is_none() {
            return self.map(order, &|_, i| unit(i));
        }
        let slots: Vec<Mutex<Option<T>>> = (0..order.len()).map(|_| Mutex::new(None)).collect();
        self.lend(order.len(), &|j| {
            let x = unit(order[j]);
            *slots[order[j]].lock().unwrap_or_else(|e| e.into_inner()) = Some(x);
        });
        slots.into_iter().map(|x| x.into_inner().unwrap_or_else(|e| e.into_inner()).expect("every item is done once")).collect()
    }
}

/// A lending under way (`Pool::lend`): it ends when no unit is left to take and every unit taken is done.
struct Lending<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Lending<'_> {
    /// Waits for the units other threads took, doing other lent units meanwhile if `help`, and ends the lending: the
    /// first panic of a unit another thread did.
    fn end(&self, help: bool) -> Option<Box<dyn Any + Send>> {
        let mut state = self.shared.state();
        loop {
            let at = state.lent.iter().position(|l| l.id == self.id)?;
            let l = &mut state.lent[at];
            l.next = l.len;
            if l.out == 0 {
                return state.lent.remove(at).panic;
            }
            let mut ran = false;
            if help {
                (state, ran) = run_lent(self.shared, state);
            }
            if !ran {
                state = self.shared.help.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

impl Drop for Lending<'_> {
    fn drop(&mut self) {
        self.end(false);
    }
}

/// When the parallel phases of the last view began and ended (the measurement's phases; docs/mimari/kabuk.md "10.7").
#[derive(Clone, Copy, Debug, Default)]
pub struct ViewTimes {
    pub covers: Option<(Instant, Instant)>,
    pub wedges: Option<(Instant, Instant)>,
    pub arrangements: Option<(Instant, Instant)>,
}

/// The threads of the camera views (`tetra::visibility::ViewWork`): a pool, and a workspace of the wedges and a scratch
/// of the cover for each of its workers (the core thread works with the view's own).
pub struct ViewThreads {
    pool: Arc<Pool>,
    workspaces: Vec<Mutex<WedgeFlood>>,
    scratches: Vec<Mutex<CoverScratch>>,
    pub times: ViewTimes,
}

impl ViewThreads {
    /// `threads` threads do the units of a view, the core thread one of them; 1 does them on the core thread.
    pub fn new(threads: usize) -> Self {
        let pool = Arc::new(Pool::new(threads));
        let workspaces = (1..pool.threads()).map(|_| Mutex::new(WedgeFlood::new(1))).collect();
        let scratches = (1..pool.threads()).map(|_| Mutex::new(CoverScratch::new())).collect();
        Self { pool, workspaces, scratches, times: ViewTimes::default() }
    }

    pub fn threads(&self) -> usize {
        self.pool.threads()
    }

    /// The pool itself: the cells of a split scene carry out their orders on it too (T1.8a; `sectors.rs`).
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// The shells of a world's changes on these threads (T1.17; `ShellThreads`).
    pub fn shell_work(&self) -> Arc<dyn ShellWork> {
        Arc::new(ShellThreads(Arc::downgrade(&self.pool)))
    }

    /// The units of the mesh's writing of a world's changes on these threads (T1.22c; `WriteThreads`); none on a
    /// single thread, where the world runs them on the mesh itself.
    pub fn write_work(&self) -> Option<Arc<dyn WriteWork>> {
        (self.threads() > 1).then(|| Arc::new(WriteThreads(Arc::downgrade(&self.pool))) as Arc<dyn WriteWork>)
    }
}

thread_local! {
    /// A thread's work areas for the units of the mesh's writing (`tetra::world::WriteArea`; T1.22c), kept between
    /// jobs: their stamped slots are as large as the largest mesh the thread worked on.
    static WRITE_AREA: RefCell<WriteArea> = RefCell::new(WriteArea::default());
}

/// The units of the mesh's writing of a world's changes on the threads of a pool (`tetra::world::WriteWork`; T1.22c;
/// docs/mimari/ag-yazimi.md "3.1"): each on a layer over the mesh, the single world's in a round of their own, a cell's
/// lent to the free threads of the cells' round (`Pool::share`); the largest first (`WriteJob::weight`). A run does
/// not depend on the thread (K4). The world does not keep the pool alive: without it the units run on the calling
/// thread.
pub struct WriteThreads(Weak<Pool>);

impl WriteWork for WriteThreads {
    fn runs(&self, job: &WriteJob) -> Vec<UnitRun> {
        match self.0.upgrade().filter(|pool| pool.threads() > 1) {
            Some(pool) => {
                let mut order: Vec<usize> = (0..job.len()).collect();
                order.sort_by_key(|&i| (Reverse(job.weight(i)), i));
                pool.share(&order, &|i| WRITE_AREA.with(|area| job.run(i, &mut area.borrow_mut())))
            }
            None => job.run_all(),
        }
    }
}

/// A job of fewer shells is built on the calling thread: a shell is 0.1–1 ms (docs/mimari/zarf-hizi.md "4."), waking
/// the pool's threads 0.03–0.3 ms (docs/mimari/zarf-compute.md "4.2"). A count, not a time (K4); it decides only
/// where the shells are built, never what they are.
pub const SHELLS_APART: usize = 4;

/// The shells of a world's changes on the threads of a pool (`tetra::world::ShellWork`; T1.17): the single world's in
/// a round of their own, a cell's lent to the free threads of the cells' round (`Pool::share`); the largest first
/// (`ShellJob::weight`). The world does not keep the pool alive: without it the shells are built on the calling
/// thread.
pub struct ShellThreads(Weak<Pool>);

impl ShellWork for ShellThreads {
    fn shells(&self, job: &ShellJob) -> Vec<BuiltShell> {
        match self.0.upgrade().filter(|pool| pool.threads() > 1 && job.len() >= SHELLS_APART) {
            Some(pool) => {
                let mut order: Vec<usize> = (0..job.len()).collect();
                order.sort_by_key(|&i| (Reverse(job.weight(i)), i));
                pool.share(&order, &|i| job.build(i))
            }
            None => job.build_all(),
        }
    }
}

/// The free threads of the round under way, to which a unit of a view lends parts of its work (`tetra::visibility::Lend`;
/// T1.25e): `Pool::lend`.
struct Lender<'p>(&'p Pool);

impl Lend for Lender<'_> {
    fn lend(&self, n: usize, unit: &(dyn Fn(usize) + Sync)) {
        self.0.lend(n, unit);
    }
}

/// The units of a view spread over the threads: each thread takes the next as soon as it is free, and the results come
/// back in the order of the single thread view. A unit does not depend on the thread or the workspace that did it.
impl ViewThreads {
    /// The cover's verdicts, in the order of the candidates, each sorted in the scratch of its thread; the largest first
    /// (`CoverJob::weight`).
    fn sort_covers(&mut self, job: &CoverJob, own: &mut CoverScratch) -> Vec<Sorted> {
        let start = Instant::now();
        let sorted = if self.scratches.is_empty() || job.len() < 2 {
            job.sort_all(own)
        } else {
            let own = Mutex::new(own);
            let mut order: Vec<usize> = (0..job.len()).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(job.weight(i)));
            let scratches = &self.scratches;
            self.pool.map(&order, &|k, i| {
                if k == 0 {
                    job.sort(&mut own.lock().unwrap_or_else(|e| e.into_inner()), i)
                } else {
                    job.sort(&mut scratches[k - 1].lock().unwrap_or_else(|e| e.into_inner()), i)
                }
            })
        };
        self.times.covers = Some((start, Instant::now()));
        sorted
    }
}

impl ViewWork for ViewThreads {
    fn covers(&mut self, job: &CoverJob, own: &mut CoverScratch) -> Vec<Sorted> {
        self.sort_covers(job, own)
    }

    /// The wedges, in the order of the silhouettes, each traced in the workspace of its thread.
    fn wedges(&mut self, job: &WedgeJob, own: &mut WedgeFlood) -> Result<Vec<Wedge>, MeshError> {
        let start = Instant::now();
        let wedges = if self.workspaces.is_empty() || job.len() < 2 {
            ViewWork::wedges(&mut OneThread, job, own)
        } else {
            let own = Mutex::new(own);
            let order: Vec<usize> = (0..job.len()).collect();
            let workspaces = &self.workspaces;
            self.pool
                .map(&order, &|k, i| {
                    if k == 0 {
                        job.trace(&mut own.lock().unwrap_or_else(|e| e.into_inner()), i)
                    } else {
                        job.trace(&mut workspaces[k - 1].lock().unwrap_or_else(|e| e.into_inner()), i)
                    }
                })
                .into_iter()
                .collect()
        };
        self.times.wedges = Some((start, Instant::now()));
        wedges
    }

    /// The arrangements, in the order of the candidates; the most cut first (`ArrangementJob::weight`), so that a
    /// large one does not start last.
    fn arrangements<'a>(&mut self, job: &ArrangementJob<'a>) -> Vec<Arranged<'a>> {
        let start = Instant::now();
        let arranged = if self.workspaces.is_empty() || job.len() < 2 {
            ViewWork::arrangements(&mut OneThread, job)
        } else {
            let mut order: Vec<usize> = (0..job.len()).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(job.weight(i)));
            let lend = Lender(&self.pool);
            self.pool.map(&order, &|_, i| job.cut_lent(i, &lend))
        };
        self.times.arrangements = Some((start, Instant::now()));
        arranged
    }

    /// The rings, in the order of the arranged facets; the most pieces first (`RingJob::weight`; T1.25d).
    fn rings(&mut self, job: &RingJob) -> Vec<Option<VisiblePart>> {
        if self.workspaces.is_empty() || job.len() < 2 {
            return job.ring_all();
        }
        let mut order: Vec<usize> = (0..job.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(job.weight(i)));
        self.pool.map(&order, &|_, i| job.ring(i))
    }

    /// The fronts' silhouette edges, in the order of the fronts; the most triangles first (`SilhouetteJob::weight`;
    /// T1.25f).
    fn silhouettes(&mut self, job: &SilhouetteJob) -> Vec<FrontEdges> {
        if self.workspaces.is_empty() || job.len() < 2 {
            return job.front_all();
        }
        let mut order: Vec<usize> = (0..job.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(job.weight(i)));
        self.pool.map(&order, &|_, i| job.front(i))
    }

    /// The joins across facets, in the order of the built facets; the most boundary first (`LinkJob::weight`; T1.25f).
    fn links(&mut self, job: &LinkJob) -> Vec<Vec<(usize, usize)>> {
        if self.workspaces.is_empty() || job.len() < 2 {
            return job.link_all();
        }
        let mut order: Vec<usize> = (0..job.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(job.weight(i)));
        self.pool.map(&order, &|_, i| job.link(i))
    }
}

/// The units of a view through the membranes of a scene of cells (T1.7c; docs/mimari/sahne-hucreleri.md "6.8") spread
/// over the same threads, as those of a single mesh: the results come back in the order of the single thread view.
impl SectorWork for ViewThreads {
    fn covers(&mut self, job: &CoverJob, own: &mut CoverScratch) -> Vec<Sorted> {
        self.sort_covers(job, own)
    }

    fn wedges(&mut self, job: &SectorWedgeJob, own: &mut WedgeFlood) -> Result<Vec<SectorWedge>, MeshError> {
        let start = Instant::now();
        let wedges = if self.workspaces.is_empty() || job.len() < 2 {
            SectorWork::wedges(&mut OneThread, job, own)
        } else {
            let own = Mutex::new(own);
            let order: Vec<usize> = (0..job.len()).collect();
            let workspaces = &self.workspaces;
            self.pool
                .map(&order, &|k, i| {
                    if k == 0 {
                        job.trace(&mut own.lock().unwrap_or_else(|e| e.into_inner()), i)
                    } else {
                        job.trace(&mut workspaces[k - 1].lock().unwrap_or_else(|e| e.into_inner()), i)
                    }
                })
                .into_iter()
                .collect()
        };
        self.times.wedges = Some((start, Instant::now()));
        wedges
    }

    fn arrangements<'a>(&mut self, job: &SectorArrangementJob<'a>) -> Vec<Arranged<'a>> {
        let start = Instant::now();
        let arranged = if self.workspaces.is_empty() || job.len() < 2 {
            SectorWork::arrangements(&mut OneThread, job)
        } else {
            let mut order: Vec<usize> = (0..job.len()).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(job.weight(i)));
            self.pool.map(&order, &|_, i| job.cut(i))
        };
        self.times.arrangements = Some((start, Instant::now()));
        arranged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_thread_runs_every_round_once() {
        let pool = Pool::new(4);
        assert_eq!(pool.threads(), 4);
        for _ in 0..200 {
            let calls: Vec<AtomicUsize> = (0..4).map(|_| AtomicUsize::new(0)).collect();
            pool.broadcast(&|k| {
                calls[k].fetch_add(1, Ordering::Relaxed);
            });
            assert!(calls.iter().all(|c| c.load(Ordering::Relaxed) == 1));
        }
        let alone = Pool::new(1);
        let count = AtomicUsize::new(0);
        alone.broadcast(&|k| {
            assert_eq!(k, 0);
            count.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!((alone.threads(), count.load(Ordering::Relaxed)), (1, 1));
    }

    #[test]
    fn a_job_borrows_what_the_caller_owns() {
        let pool = Pool::new(3);
        for round in 0..50usize {
            let data: Vec<usize> = (0..1000).map(|x| x * round).collect();
            let sums: Vec<Mutex<usize>> = (0..3).map(|_| Mutex::new(0)).collect();
            pool.broadcast(&|k| *sums[k].lock().unwrap() = data.iter().skip(k).step_by(3).sum());
            let total: usize = sums.iter().map(|s| *s.lock().unwrap()).sum();
            assert_eq!(total, data.iter().sum::<usize>());
        }
    }

    #[test]
    #[ignore]
    fn what_a_round_costs() {
        // Release, alone (docs/mimari/kabuk.md "10.7"; S9): a round of an empty job on the pool's sleeping workers
        // against threads started and joined for it (`std::thread::scope`, what a pool without `unsafe` would do).
        const ROUNDS: u32 = 2000;
        for threads in [2, 6, 12] {
            let pool = Pool::new(threads);
            let work = |_: usize| {
                std::hint::black_box(0);
            };
            let t = Instant::now();
            for _ in 0..ROUNDS {
                pool.broadcast(&work);
            }
            let pooled = t.elapsed().as_secs_f64() * 1e6 / ROUNDS as f64;
            let t = Instant::now();
            for _ in 0..ROUNDS / 10 {
                std::thread::scope(|scope| {
                    for k in 1..threads {
                        scope.spawn(move || work(k));
                    }
                    work(0);
                });
            }
            let scoped = t.elapsed().as_secs_f64() * 1e6 / (ROUNDS / 10) as f64;
            println!("{threads} threads: a round {pooled:.1} µs on the pool, {scoped:.1} µs with threads started for it");
        }
    }

    #[test]
    fn a_panic_of_a_worker_is_raised_by_the_caller_after_the_round() {
        let pool = Pool::new(3);
        let done = AtomicUsize::new(0);
        let caught = catch_unwind(AssertUnwindSafe(|| {
            pool.broadcast(&|k| {
                if k == 2 {
                    panic!("a worker's panic");
                }
                done.fetch_add(1, Ordering::Relaxed);
            })
        }));
        assert!(caught.is_err_and(|p| p.downcast_ref::<&str>() == Some(&"a worker's panic")));
        assert_eq!(done.load(Ordering::Relaxed), 2);
        // The pool goes on.
        let after = AtomicUsize::new(0);
        pool.broadcast(&|_| {
            after.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(after.load(Ordering::Relaxed), 3);
        // A panic of the caller's share waits for the workers too.
        let late = AtomicUsize::new(0);
        let caught = catch_unwind(AssertUnwindSafe(|| {
            pool.broadcast(&|k| {
                if k == 0 {
                    panic!("the caller's panic");
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                late.fetch_add(1, Ordering::Relaxed);
            })
        }));
        assert!(caught.is_err());
        assert_eq!(late.load(Ordering::Relaxed), 2, "the round ended before the caller went on");
    }

    #[test]
    fn the_items_of_a_round_lend_units_to_the_free_threads() {
        // T1.17: 3 items on a pool of 6 threads, each lending 40 units (`share`); the threads without an item, the
        // core thread among them once its item is done, take units. Every unit is done once, its result comes back
        // by its index, and no more threads work at once than the pool has (K26). Outside a round `share` is a `map`.
        let pool = Pool::new(6);
        for _ in 0..20 {
            let busy = AtomicUsize::new(0);
            let most = AtomicUsize::new(0);
            let others = AtomicUsize::new(0);
            let calls: Vec<AtomicUsize> = (0..120).map(|_| AtomicUsize::new(0)).collect();
            let items = pool.map(&[0, 1, 2], &|_, item| {
                let lender = std::thread::current().id();
                let order: Vec<usize> = (0..40).rev().collect();
                pool.share(&order, &|i| {
                    let now = busy.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(now, Ordering::SeqCst);
                    calls[item * 40 + i].fetch_add(1, Ordering::Relaxed);
                    if std::thread::current().id() != lender {
                        others.fetch_add(1, Ordering::Relaxed);
                    }
                    std::thread::sleep(std::time::Duration::from_micros(50));
                    busy.fetch_sub(1, Ordering::SeqCst);
                    item * 1000 + i
                })
            });
            for (item, results) in items.iter().enumerate() {
                assert_eq!(*results, (0..40).map(|i| item * 1000 + i).collect::<Vec<_>>());
            }
            assert!(calls.iter().all(|c| c.load(Ordering::Relaxed) == 1));
            assert!(most.load(Ordering::SeqCst) <= 6, "{} threads at once", most.load(Ordering::SeqCst));
            assert!(others.load(Ordering::Relaxed) > 0, "the free threads took lent units");
        }
        assert_eq!(pool.share(&[2, 0, 1], &|i| i * 10), [0, 10, 20], "outside a round");
    }

    #[test]
    fn a_panic_of_a_lent_unit_comes_back_to_the_lender_after_the_others() {
        let pool = Pool::new(4);
        let done = AtomicUsize::new(0);
        let caught = catch_unwind(AssertUnwindSafe(|| {
            pool.map(&[0, 1], &|_, item| {
                if item == 0 {
                    pool.lend(30, &|i| {
                        if i == 7 {
                            panic!("a lent unit's panic");
                        }
                        std::thread::sleep(std::time::Duration::from_micros(200));
                        done.fetch_add(1, Ordering::Relaxed);
                    });
                }
            })
        }));
        assert!(caught.is_err_and(|p| p.downcast_ref::<&str>() == Some(&"a lent unit's panic")));
        // The lending ended before the panic went on: no lent unit runs after it.
        let after = done.load(Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(done.load(Ordering::Relaxed), after);
        // The pool goes on.
        assert_eq!(pool.map(&[1, 0], &|_, i| i + 1), [1, 2]);
    }
}
