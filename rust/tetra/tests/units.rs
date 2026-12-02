//! The envelope's dependency unit (T1.16 of this repository; docs/mimari/zarf-birimi.md): a sample of the membership
//! in a test driver. With the gap mode on and the envelope, a cell holds the objects whose box, grown by the entry
//! distance, meets its sub-box (its own) and what their results depend on (`closure`), not their whole sharing
//! component. The oracle is the single world with the envelope: after the load and after every step every object a
//! cell owns has the single world's representation (its shell for a held object), gap and place in the mesh.
//!
//! The driver reads the states it needs (boxes at the poses, the held objects, the objects out of the mesh) from the
//! single world, as a ledger would compute them before the step from its prepared surfaces; the cells' worlds are
//! loaded once with the closure over every state of the run, their objects in the global order.

use std::collections::BTreeSet;
use std::time::Instant;

use tetra::intersect::{Aabb, COMPONENT_GAP, crosses, enveloped, grown};
use tetra::scenes::{City, CityLayout, Clutter, city_scene, clutter_scene, clutter_walk};
use tetra::surface::ObjectInput;
use tetra::world::{GapEnvelope, Pose, World};

/// The entry distance of the viewer's cells in world units (`session::CELL_ENTRY`).
const ENTRY: f64 = 0.5;

/// The box of a scene's rest positions: the frame every world is given.
fn frame(objects: &[ObjectInput]) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in objects.iter().flat_map(|o| &o.positions) {
        for k in 0..3 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    (lo, hi)
}

/// A world with the envelope at w = 0.1 given before the objects, as the measurements load the standard scene.
fn single_world(objects: &[ObjectInput], seed: u64) -> World {
    let mut world = World::new(seed);
    let (lo, hi) = frame(objects);
    world.set_frame(lo, hi).unwrap();
    world.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    assert!(world.add_objects(objects.to_vec()).iter().all(|r| r.is_ok()), "an object is refused");
    world
}

/// What the closure reads of the single world at one moment: each object's box on the grid at its pose (none out of
/// the mesh or without a surface), whether it is held, and for a held one its witness: the first object before it
/// whose box meets its box and that crosses it (`world::gap::holds`).
struct State {
    boxes: Vec<Option<Aabb>>,
    held: Vec<bool>,
    witness: Vec<Option<u32>>,
    /// The walls of each held object that its shell depends on: among the objects whose box meets its box, those
    /// whose envelope meets one of its triangles (`intersect::enveloped`, `Gapped::cut`). A farther wall cuts nothing
    /// and does not change the shell: the envelope is a union over the walls' triangles.
    near_walls: Vec<Vec<u32>>,
}

impl State {
    fn of(world: &World) -> Self {
        let n = world.objects().len();
        let out: BTreeSet<u32> = world.unmeshed().iter().map(|u| u.object).collect();
        let boxes = (0..n as u32)
            .map(|o| world.prepared()[o as usize].surface.as_ref().filter(|_| !out.contains(&o)).map(|s| Aabb::of(&s.vertices)))
            .collect();
        let gapped: BTreeSet<u32> = world.gapped().into_iter().collect();
        let mut state = Self { boxes, held: (0..n as u32).map(|o| gapped.contains(&o)).collect(), witness: vec![None; n], near_walls: vec![Vec::new(); n] };
        let surface = |o: u32| world.prepared()[o as usize].surface.as_deref();
        for x in 0..n as u32 {
            if state.held[x as usize] {
                let sx = surface(x).expect("a held object has a surface");
                state.witness[x as usize] = state.earlier(x).into_iter().find(|&w| surface(w).is_some_and(|sw| crosses(sx, sw)));
                let e = world.shell_envelope(x).expect("the envelope is on");
                state.near_walls[x as usize] = state.walls(x).into_iter().filter(|&w| surface(w).is_some_and(|sw| !enveloped(sx, &[sw], &e).cut.is_empty())).collect();
            }
        }
        state
    }

    fn meets(&self, a: u32, b: &Aabb) -> bool {
        self.boxes[a as usize].is_some_and(|x| x.meets(b))
    }

    /// The objects before o whose box meets its box: its held state is theirs to decide (`world::gap::holds`).
    /// A held object needs one of them that crosses it (its witness); one that is not held needs none: no absent
    /// object can cross it.
    fn earlier(&self, o: u32) -> Vec<u32> {
        let Some(b) = self.boxes[o as usize] else { return Vec::new() };
        (0..o).filter(|&p| self.meets(p, &b)).collect()
    }

    /// The objects whose box meets o's box: the walls of a held o among them (`World::walls_of`).
    fn walls(&self, o: u32) -> Vec<u32> {
        let Some(b) = self.boxes[o as usize] else { return Vec::new() };
        (0..self.boxes.len() as u32).filter(|&p| p != o && self.meets(p, &b)).collect()
    }

    /// The objects whose box meets o's grown by the component gap: its neighbours in the arrangement.
    fn near(&self, o: u32) -> Vec<u32> {
        let Some(b) = self.boxes[o as usize] else { return Vec::new() };
        let g = grown(&b, COMPONENT_GAP);
        (0..self.boxes.len() as u32).filter(|&p| p != o && self.meets(p, &g)).collect()
    }

    /// The sharing component of a non-held object in the arrangement: the non-held objects in the mesh linked by boxes
    /// within the component gap (`intersect::components`; held objects are out of the arrangement).
    fn arrangement(&self, o: u32) -> Vec<u32> {
        let mut seen = BTreeSet::from([o]);
        let mut todo = vec![o];
        while let Some(x) = todo.pop() {
            for p in self.near(x) {
                if !self.held[p as usize] && seen.insert(p) {
                    todo.push(p);
                }
            }
        }
        seen.into_iter().collect()
    }
}

/// A grid split along the first two axes: the membranes' grid coordinates (strictly inside the cube).
struct Grid {
    planes: [Vec<i64>; 2],
}

impl Grid {
    /// n[0] x n[1] equal slabs of the frame, mapped to the grid by the world's map.
    fn of(world: &World, objects: &[ObjectInput], n: [usize; 2]) -> Self {
        let (lo, hi) = frame(objects);
        let map = world.map().unwrap();
        let planes = [0, 1].map(|k| {
            (1..n[k])
                .map(|i| {
                    let mut p = lo;
                    p[k] = lo[k] + (hi[k] - lo[k]) * i as f64 / n[k] as f64;
                    map.to_grid(p).unwrap()[k]
                })
                .collect()
        });
        Self { planes }
    }

    fn cells(&self) -> usize {
        (self.planes[0].len() + 1) * (self.planes[1].len() + 1)
    }

    /// Whether cell c's closed sub-box meets box b on the two split axes.
    fn meets(&self, c: usize, b: &Aabb) -> bool {
        let nx = self.planes[0].len() + 1;
        let s = [c % nx, c / nx];
        (0..2).all(|k| {
            let lo = if s[k] == 0 { i64::MIN } else { self.planes[k][s[k] - 1] };
            let hi = self.planes[k].get(s[k]).copied().unwrap_or(i64::MAX);
            b.lo[k] <= hi && lo <= b.hi[k]
        })
    }
}

/// The objects cell c owns at a state: their box grown by the entry distance meets its sub-box.
fn owned(state: &State, grid: &Grid, c: usize, entry: i64) -> Vec<u32> {
    (0..state.boxes.len() as u32).filter(|&o| state.boxes[o as usize].is_some_and(|b| grid.meets(c, &grown(&b, entry)))).collect()
}

/// The closure of the objects cell c owns over the states: the owned objects; the near walls of each held one (whole
/// surfaces: their own results do not matter); the arrangement component of each one that is not held (a held
/// neighbour may be absent: it is out of the arrangement anyway); then, until nothing is added, the witness of every
/// held object held so (all its earlier objects if it has none): the held state of every object in the cell is the
/// single world's, as an object that is not held stays so whatever is absent.
fn closure(states: &[State], grid: &Grid, c: usize, entry: i64) -> BTreeSet<u32> {
    let mut s = BTreeSet::new();
    for state in states {
        for o in owned(state, grid, c, entry) {
            s.insert(o);
            if state.held[o as usize] {
                s.extend(&state.near_walls[o as usize]);
            } else {
                s.extend(state.arrangement(o));
            }
        }
    }
    loop {
        let needed = |state: &State, y: u32| -> Vec<u32> {
            match (state.held[y as usize], state.witness[y as usize]) {
                (false, _) => Vec::new(),
                (true, Some(w)) => vec![w],
                (true, None) => state.earlier(y),
            }
        };
        let more: Vec<u32> = s.iter().flat_map(|&y| states.iter().flat_map(move |state| needed(state, y))).filter(|p| !s.contains(p)).collect();
        if more.is_empty() {
            return s;
        }
        s.extend(more);
    }
}

/// The cells of a run: each cell's objects (global ids, ascending: local id i is held[i]) and its world.
struct Cells {
    held: Vec<Vec<u32>>,
    worlds: Vec<World>,
}

impl Cells {
    fn load(objects: &[ObjectInput], seed: u64, held: Vec<Vec<u32>>) -> Self {
        let worlds = held
            .iter()
            .map(|ids| {
                let mut w = World::new(seed);
                let (lo, hi) = frame(objects);
                w.set_frame(lo, hi).unwrap();
                w.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
                assert!(w.add_objects(ids.iter().map(|&o| objects[o as usize].clone()).collect()).iter().all(|r| r.is_ok()));
                w
            })
            .collect();
        Self { held, worlds }
    }

    /// One step: each cell takes the poses of the objects it holds, the cells on threads of their own.
    fn step(&mut self, poses: &[(u32, Pose)]) {
        std::thread::scope(|scope| {
            for (w, ids) in self.worlds.iter_mut().zip(&self.held) {
                let mine: Vec<(u32, Pose)> = poses.iter().filter_map(|&(o, p)| ids.binary_search(&o).ok().map(|l| (l as u32, p))).collect();
                if !mine.is_empty() {
                    scope.spawn(move || w.set_poses(&mine).unwrap());
                }
            }
        });
    }

    /// Every object a cell owns at the single world's state is the single world's: representation, gap, in the mesh.
    fn check(&self, single: &World, state: &State, grid: &Grid, entry: i64, what: &str) -> usize {
        let gapped: BTreeSet<u32> = single.gapped().into_iter().collect();
        let out: BTreeSet<u32> = single.unmeshed().iter().map(|u| u.object).collect();
        let mut checked = 0;
        for (c, (w, ids)) in self.worlds.iter().zip(&self.held).enumerate() {
            let local_gapped: BTreeSet<u32> = w.gapped().into_iter().collect();
            let local_out: BTreeSet<u32> = w.unmeshed().iter().map(|u| u.object).collect();
            for o in owned(state, grid, c, entry) {
                let l = ids.binary_search(&o).unwrap_or_else(|_| panic!("{what}: cell {c} holds its object {o}")) as u32;
                assert!(w.representation(l) == single.representation(o), "{what}: object {o} in cell {c} (local {l}): the representation");
                assert_eq!(local_gapped.contains(&l), gapped.contains(&o), "{what}: object {o} in cell {c}: the gap");
                assert_eq!(local_out.contains(&l), out.contains(&o), "{what}: object {o} in cell {c}: out of the mesh");
                checked += 1;
            }
        }
        checked
    }
}

/// Runs the single world through the steps, then the cells with the closure over every state; checks each state.
/// Returns the cells and the single world's and the cells' milliseconds of each step.
fn run(objects: &[ObjectInput], seed: u64, n: [usize; 2], steps: &[Vec<(u32, Pose)>], what: &str) -> (Cells, Vec<f64>, Vec<f64>) {
    run_with(objects, seed, n, steps, what, &mut |_, _, _| {})
}

/// `run`, telling `look` the states, the grid and the entry distance before the cells are loaded.
fn run_with(objects: &[ObjectInput], seed: u64, n: [usize; 2], steps: &[Vec<(u32, Pose)>], what: &str, look: &mut dyn FnMut(&[State], &Grid, i64)) -> (Cells, Vec<f64>, Vec<f64>) {
    let mut single = single_world(objects, seed);
    let grid = Grid::of(&single, objects, n);
    let entry = (ENTRY * single.map().unwrap().scale) as i64;
    let mut states = vec![State::of(&single)];
    let mut alone = Vec::new();
    for poses in steps {
        let t = Instant::now();
        single.set_poses(poses).unwrap();
        alone.push(t.elapsed().as_secs_f64() * 1e3);
        states.push(State::of(&single));
    }
    look(&states, &grid, entry);
    let held: Vec<Vec<u32>> = (0..grid.cells()).map(|c| closure(&states, &grid, c, entry).into_iter().collect()).collect();
    let mut cells = Cells::load(objects, seed, held);
    // The single world again, step by step beside the cells.
    let mut single = single_world(objects, seed);
    cells.check(&single, &states[0], &grid, entry, &format!("{what}, loaded"));
    let mut together = Vec::new();
    for (k, poses) in steps.iter().enumerate() {
        single.set_poses(poses).unwrap();
        let t = Instant::now();
        cells.step(poses);
        together.push(t.elapsed().as_secs_f64() * 1e3);
        cells.check(&single, &states[k + 1], &grid, entry, &format!("{what}, step {}", k + 1));
    }
    (cells, alone, together)
}

/// The travels of the sunk city of 49 boxes (z up; the floor is object 0, box (row, column) is 1 + 7 row + column):
/// a box slides through its row over the membranes and back; two boxes go through each other; a box rises out of the
/// floor (it loses its gap) and comes down again; a crowd of nine turns together.
fn city_travels() -> Vec<Vec<(u32, Pose)>> {
    let at = |row: u32, column: u32| 1 + row * 7 + column;
    let turned = |k: u32, t: [f64; 3]| Pose { q: [0.0, 0.0, (k % 9) as f64 / 400.0, 1.0], t };
    let mut steps = Vec::new();
    let a = at(1, 1);
    steps.extend((1..=8).chain((0..8).rev()).map(|k| vec![(a, turned(k, [4.0 * k as f64, 0.0, 0.0]))]));
    let (b, c) = (at(3, 2), at(3, 4));
    steps.extend((1..=8).chain((0..8).rev()).map(|k| vec![(b, turned(k, [2.5 * k as f64, 0.0, 0.0])), (c, turned(k + 1, [-2.5 * k as f64, 0.0, 0.0]))]));
    let d = at(3, 3);
    steps.extend([10.0, 30.0, 30.0, 10.0, 0.0].iter().enumerate().map(|(k, &z)| vec![(d, turned(k as u32, [0.0, 3.0 * k as f64, z]))]));
    let crowd: Vec<u32> = (2..5).flat_map(|r| (2..5).map(move |c| at(r, c))).collect();
    steps.extend((0..4).map(|k| crowd.iter().map(|&o| (o, turned(k + o, [0.0, 0.0, 0.04 * (k % 3) as f64]))).collect()));
    steps.push(crowd.iter().map(|&o| (o, Pose::REST)).collect());
    steps
}

#[test]
fn a_cell_with_the_envelope_needs_only_its_closure() {
    // T1.16: the standard scene's small size (the sunk city of 49 boxes) in 2 x 2 and 3 x 2 cells, and the general
    // overlap scene's small size (24 small and 2 large bodies, 4 walk) in 2 x 2. Every owned object of every cell is the
    // single world's at every step; a cell holds fewer objects than the scene.
    let city = City::boxes(CityLayout::Sunk, 49, 1);
    let objects = city_scene(&city);
    for n in [[2, 2], [3, 2]] {
        let (cells, _, _) = run(&objects, city.seed, n, &city_travels(), &format!("the city in {n:?}"));
        let sizes: Vec<usize> = cells.held.iter().map(Vec::len).collect();
        println!("the city in {n:?} cells: objects held {sizes:?} of {}", objects.len());
        assert!(sizes.iter().all(|&s| s < objects.len()), "{n:?}: a cell holds part of the city: {sizes:?}");
    }
    let c = Clutter { bodies: 24, large: 2, neighbours: 1.0, seed: 1 };
    let objects = clutter_scene(&c);
    let (cells, _, _) = run(&objects, c.seed, [2, 2], &clutter_walk(&c, 4, 12), "the clutter in [2, 2]");
    let sizes: Vec<usize> = cells.held.iter().map(Vec::len).collect();
    println!("the clutter in [2, 2] cells: objects held {sizes:?} of {}", objects.len());
}

/// The median of some milliseconds.
fn median(x: &[f64]) -> f64 {
    let mut x = x.to_vec();
    x.sort_by(f64::total_cmp);
    x[x.len() / 2]
}

#[test]
#[ignore]
fn the_closure_measured() {
    // T1.16 "5." (K36: one run, release): the standard scene (the sunk city of 200 boxes, z up) and the general scene
    // (200 small and 4 large bodies) in 2 x 2 cells: the objects and tets of each cell with the closure, and the step
    // of 50 bodies (spread boxes turning in place, the clutter's walk), 6 steps, the median; the cells on threads.
    let city = City::boxes(CityLayout::Sunk, 200, 1);
    let objects = city_scene(&city);
    let boxes: Vec<u32> = (0..50).map(|i| 1 + 4 * i).collect();
    let steps: Vec<Vec<(u32, Pose)>> = (1..=6).map(|k| boxes.iter().map(|&o| (o, Pose { q: [0.0, 0.0, (k + o) as f64 % 7.0 / 400.0, 1.0], t: [0.0, 0.0, 0.04 * (k % 3) as f64] })).collect()).collect();
    let c = Clutter::MEASURED;
    let clutter = clutter_scene(&c);
    for (name, objects, seed, steps) in [("sunk 200", &objects, city.seed, steps), ("clutter 200 + 4", &clutter, c.seed, clutter_walk(&c, 50, 6))] {
        let moved: BTreeSet<u32> = steps.iter().flatten().map(|p| p.0).collect();
        let mut owned_sizes = Vec::new();
        let mut held_large = Vec::new();
        let (cells, alone, together) = run_with(objects, seed, [2, 2], &steps, name, &mut |states, grid, entry| {
            owned_sizes = (0..grid.cells()).map(|c| states.iter().flat_map(|s| owned(s, grid, c, entry)).collect::<BTreeSet<u32>>().len()).collect();
            held_large = (0..4u32).filter(|&o| states.iter().any(|s| s.held[o as usize])).map(|o| (o, states[0].near_walls[o as usize].len())).collect();
        });
        let walkers: Vec<usize> = cells.held.iter().map(|ids| ids.iter().filter(|o| moved.contains(o)).count()).collect();
        println!("{name}: owned {owned_sizes:?}, moved bodies held {walkers:?}; the first four objects held, with their near walls at rest: {held_large:?}");
        let held: Vec<usize> = cells.held.iter().map(Vec::len).collect();
        let tets: Vec<usize> = cells.worlds.iter().map(|w| w.mesh().tet_count()).collect();
        println!(
            "{name} in 2 x 2: objects {held:?} of {}; tets {tets:?}; 50 bodies a step: single world {:.1} ms, cells {:.1} ms (median of {})",
            objects.len(),
            median(&alone),
            median(&together),
            steps.len()
        );
    }
}

#[test]
fn objects_go_into_their_ids() {
    // K38 (T1.21): a world that takes the objects into their ids, some later than others and one again after its
    // removal, is the world that takes them in order: the same representations and shells, the same objects with a
    // gap; the ids it skipped are empty. An id that holds an object is refused and changes nothing.
    let city = City::boxes(CityLayout::Sunk, 9, 1);
    let objects = city_scene(&city);
    let whole = single_world(&objects, city.seed);
    let mut slots = World::new(city.seed);
    let (lo, hi) = frame(&objects);
    slots.set_frame(lo, hi).unwrap();
    slots.set_gap_mode(Some(0), Some(GapEnvelope::new(0.1))).unwrap();
    let at = |ids: &[u32]| ids.iter().map(|&o| (o, objects[o as usize].clone())).collect::<Vec<_>>();
    assert!(slots.add_objects_at(at(&[0, 3, 7])).iter().all(|r| r.is_ok()));
    assert!((0..7).filter(|o| ![0, 3].contains(o)).all(|o| slots.is_removed(o)), "the ids skipped are empty");
    assert!(slots.add_objects_at(at(&[1, 2, 9])).iter().all(|r| r.is_ok()));
    assert!(slots.add_objects_at(at(&[4, 5, 6, 8])).iter().all(|r| r.is_ok()));
    slots.remove_object(5).unwrap();
    assert_eq!(slots.add_objects_at(at(&[5])), vec![Ok(5)]);
    let refused = slots.add_objects_at(at(&[4]));
    assert!(refused[0].as_ref().is_err_and(|e| e.rule == "nesne-yuvasi"), "{refused:?}");
    for o in 0..objects.len() as u32 {
        assert!(slots.representation(o) == whole.representation(o), "object {o}");
    }
    assert_eq!(slots.gapped(), whole.gapped());
    assert_eq!(slots.gapped().len(), 9, "every box crosses the floor");
}
