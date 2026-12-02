//! The measurement of scale (T6.1, T6.2; docs/mimari/olcek.md "2.", docs/test-kumeleri.md "Ölçek"): cities of
//! `tetra::scenes::city_scene` built object by object in the local mode, without scene points, stepped, and with the
//! middle object removed and added again; and loaded in bulk. Every run checks the small cities of
//! tools/test/fixtures/olcek.txt (L2 clean, the pinned mesh digests) and the rebuild counter; the measurement
//! (`--ignored`, release, alone: a counting allocator measures this test binary's memory) prints a row per city and
//! checks every row of the fixture. tools/olcek.js measures the same cities in Wasm.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use tetra::audit;
use tetra::inspect::array_bytes;
use tetra::intersect::Prepared as Arranged;
use tetra::rng::Rng;
use tetra::walk::{LocKind, locate};
use tetra::scenes::{City, CityLayout, MotionKind, city_scene, motion_scene};
use tetra::surface::Surface;
use tetra::visibility::{Camera, CameraView, Eye, Frustum, PartView, ViewPhase, WedgeFlood};
use tetra::world::{AbsentRetry, Pose, UpdateMode, World};

/// The allocator of this test binary: the system's, counting the bytes live and their peak.
struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grew(by: usize) {
    let live = LIVE.fetch_add(by, Ordering::Relaxed) + by;
    PEAK.fetch_max(live, Ordering::Relaxed);
}

// SAFETY: every call goes to the system allocator with the caller's arguments; only the counters are added.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as the caller guarantees for `GlobalAlloc::alloc`.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            grew(layout.size());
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
            grew(size);
        }
        q
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn live() -> usize {
    LIVE.load(Ordering::Relaxed)
}

/// Starts a new peak at the bytes live now.
fn reset_peak() {
    PEAK.store(live(), Ordering::Relaxed);
}

fn peak() -> usize {
    PEAK.load(Ordering::Relaxed)
}

/// The bytes a clone of `x` allocates: the deep size of what it holds (with the clone's capacities).
fn deep_bytes<T: Clone>(x: &T) -> usize {
    let before = live();
    let copy = x.clone();
    let bytes = live() - before;
    drop(copy);
    bytes
}

const FIXTURE: &str = include_str!("../../../tools/test/fixtures/olcek.txt");

/// The fixture's rows: the city, and the digests after building it, after the ten steps of its middle object and after
/// that object is removed and added again.
fn fixture() -> Vec<(City, [String; 3])> {
    FIXTURE
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let [layout, objects, spheres, subdivisions, seed] = [0, 1, 2, 3, 4].map(|i| f[i].parse::<u32>().unwrap());
            let layout = CityLayout::from_code(layout).unwrap();
            (City { layout, objects, spheres, subdivisions, seed: seed as u64 }, [5, 6, 7].map(|i| f[i].to_string()))
        })
        .collect()
}

/// The fixture's small rows, which every run builds.
const SMALL: u32 = 16;

/// A city built object by object (or in bulk), with the time of every addition and the refused objects.
struct Built {
    world: World,
    total_ms: f64,
    last_ms: f64,
    refused: Vec<String>,
    /// Bytes live in the world and their peak while it was built; the bytes live before it.
    live: usize,
    peak: usize,
    base: usize,
}

/// The box of a scene's rest positions: the frame its one-by-one loading fixes the mapping by (T6.2b).
fn frame(objects: &[tetra::surface::ObjectInput]) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in objects.iter().flat_map(|o| &o.positions) {
        for k in 0..3 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    (lo, hi)
}

/// What tools/olcek.js does: the city's frame given (its whole box, so the mapping is K14's of all its objects) and
/// its objects added in order to a world of the city's seed (the local mode).
fn build(city: &City) -> Built {
    let objects = city_scene(city);
    let base = live();
    reset_peak();
    let mut world = World::new(city.seed);
    let (lo, hi) = frame(&objects);
    world.set_frame(lo, hi).unwrap();
    let mut refused = Vec::new();
    let (start, mut last_ms) = (Instant::now(), 0.0);
    for o in &objects {
        let t = Instant::now();
        if let Err(e) = world.add_object(o.clone()) {
            refused.push(e.to_string());
        }
        last_ms = ms(t);
    }
    let total_ms = ms(start);
    let (live, peak) = (live().saturating_sub(base), peak().saturating_sub(base));
    Built { world, total_ms, last_ms, refused, live, peak, base }
}

/// The city loaded in one call (`add_objects`, T6.2c) into a world of its seed (the local mode): the mapping is K14's
/// of all its objects, as the frame of `build` gives it.
fn bulk(city: &City) -> Built {
    let objects = city_scene(city);
    let base = live();
    reset_peak();
    let mut world = World::new(city.seed);
    let start = Instant::now();
    let refused: Vec<String> = world.add_objects(objects).into_iter().filter_map(|r| r.err().map(|e| e.to_string())).collect();
    let total_ms = ms(start);
    let (live, peak) = (live().saturating_sub(base), peak().saturating_sub(base));
    Built { world, total_ms, last_ms: total_ms, refused, live, peak, base }
}

/// The middle object removed and added again (found by its name): the milliseconds of each and their paths.
fn readd(w: &mut World, city: &City) -> (f64, f64, String) {
    let object = middle(w, city);
    let input = city_scene(city).into_iter().find(|o| o.name == w.objects()[object as usize].name).expect("the middle object of the scene");
    let t = Instant::now();
    w.remove_object(object).unwrap();
    let remove_ms = ms(t);
    let removed = w.change().unwrap().path();
    let t = Instant::now();
    w.add_object(input).unwrap();
    let add_ms = ms(t);
    (remove_ms, add_ms, format!("{removed},{}", w.change().unwrap().path()))
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn digest(w: &World) -> String {
    format!("{:016x}", w.mesh().digest())
}

fn l2_errors(w: &World) -> Vec<String> {
    audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect()
}

/// The camera of the measurement (docs/mimari/olcek.md "2."): the eye at cube corner 0, looking at the cube's centre,
/// a vertical angle of 45 degrees and an aspect of 16:9. It sees the whole city.
fn camera() -> Camera {
    Camera { eye: Eye::Vertex(0), frustum: Frustum::from_view([1.0, 1.0, 1.0], [0.0, 0.0, 1.0], PI / 4.0, 16.0 / 9.0).unwrap() }
}

/// Step k (1..=10) of the moved object: the quaternion (0, 0, k/400, 1), which the pose normalises (a turn of about
/// 0.005 rad per step about the vertical; tools/olcek.js gives the same numbers), and a translation of 0.02 per step
/// along x. It stays inside its parcel's margin, and a box on the floor keeps its bottom on the floor's plane.
fn step(object: u32, k: u32) -> Vec<(u32, Pose)> {
    vec![(object, Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] })]
}

fn median(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(f64::total_cmp);
    xs[xs.len() / 2]
}

/// The id of the middle object, found by its name (a refused object shifts the ids after it); the last one with it.
fn middle(w: &World, city: &City) -> u32 {
    let suffix = format!("-{}", city.middle());
    let found = (0..w.objects().len()).rev().find(|&o| !w.is_removed(o as u32) && w.objects()[o].name != "floor" && w.objects()[o].name.ends_with(&suffix));
    found.expect("the middle object is in the world") as u32
}

/// The ten steps of the middle object: the median milliseconds, the paths, the affected objects (most of a step) and
/// the rebuilds they made.
fn steps(w: &mut World, city: &City) -> (f64, String, usize, u64) {
    let object = middle(w, city);
    let rebuilds = w.rebuilds();
    let (mut times, mut paths, mut affected) = (Vec::new(), Vec::new(), 0);
    for k in 1..=10 {
        let t = Instant::now();
        let path = match w.set_poses(&step(object, k)) {
            Ok(_) => w.report().unwrap().path(),
            Err(_) => "refused",
        };
        times.push(ms(t));
        paths.push(path);
        affected = affected.max(w.report().unwrap().affected.len());
    }
    paths.dedup();
    (median(times), paths.join(","), affected, w.rebuilds() - rebuilds)
}

#[test]
fn small_cities_match_the_fixture() {
    let rows: Vec<(City, [String; 3])> = fixture().into_iter().filter(|(c, _)| c.objects <= SMALL).collect();
    assert!(rows.len() >= 3, "the fixture has small rows of every layout");
    let mut mismatches = Vec::new();
    for (city, want) in rows {
        let built = build(&city);
        let w = &built.world;
        assert!(built.refused.is_empty(), "{city:?}: {:?}", built.refused);
        assert!(w.unmeshed().is_empty(), "{city:?}: {:?}", w.unmeshed());
        assert_eq!(l2_errors(w), Vec::<String>::new(), "{city:?}");
        assert_eq!(w.rebuilds(), 0, "{city:?}: local additions do not rebuild");
        let got = digest(w);
        assert_eq!(digest(&build(&city).world), got, "{city:?}: the same seed gives the same mesh");
        let mut w = built.world;
        let (_, paths, _, rebuilds) = steps(&mut w, &city);
        assert_eq!((paths.as_str(), rebuilds), ("local", 0), "{city:?}: local steps do not rebuild");
        assert_eq!(l2_errors(&w), Vec::<String>::new(), "{city:?} after the steps");
        let stepped = digest(&w);
        let (_, _, paths) = readd(&mut w, &city);
        assert_eq!((paths.as_str(), w.rebuilds()), ("local,local", 0), "{city:?}: the removal and the addition are local");
        assert_eq!(l2_errors(&w), Vec::<String>::new(), "{city:?} after the removal and the addition");
        let mut loaded = bulk(&city);
        assert!(loaded.refused.is_empty() && loaded.world.rebuilds() == 0, "{city:?}: a local bulk load does not rebuild");
        // A journal that has ended holds no entries, only the marks of the records it noted (T6.6e): a small part
        // of the mesh's arrays. (Before the folds every component of an apart city left its notes: more than the
        // arrays.)
        let (journal, arrays) = (loaded.world.mesh().journal_bytes(), array_bytes(loaded.world.mesh()).iter().sum::<usize>());
        println!("{city:?}: after the bulk load the journal holds {journal} bytes, the mesh's arrays {arrays}");
        assert!(journal * 8 <= arrays, "{city:?}: the journal holds {journal} bytes, the mesh's arrays {arrays}");
        assert_eq!(l2_errors(&loaded.world), Vec::<String>::new(), "{city:?} loaded in bulk");
        // One surface an object at rest that nothing cuts: its preparation at rest, the one at its pose and its
        // representation are the same surface in memory (T6.6c). A posed object holds its rest surface and one more.
        let objects = loaded.world.objects().len();
        let distinct = surfaces(&loaded.world).len();
        assert!(distinct <= 3 * objects && (city.layout != CityLayout::Apart || distinct == objects), "{city:?}: {distinct} surfaces of {objects} objects");
        assert_eq!(unused_capacity(loaded.world.mesh()), None, "{city:?} loaded in bulk");
        let (_, paths, _, _) = steps(&mut loaded.world, &city);
        assert_eq!(paths, "local", "{city:?}: the bulk-loaded city steps locally");
        assert_eq!(unused_capacity(loaded.world.mesh()), None, "{city:?} after the steps");
        let stepped_surfaces = surfaces(&loaded.world).len();
        assert!(city.layout != CityLayout::Apart || stepped_surfaces == objects + 1, "{city:?}: {stepped_surfaces} surfaces of {objects} objects after the steps");
        let got = [got, stepped, digest(&w)];
        println!("{} {} {} {} {} {} {} {}", city.layout as u32, city.objects, city.spheres, city.subdivisions, city.seed, got[0], got[1], got[2]);
        if got != want {
            mismatches.push(format!("{city:?}: {want:?} -> {got:?}"));
        }
    }
    assert!(mismatches.is_empty(), "digests differ: {mismatches:#?}");
}

#[test]
fn the_rebuild_counter_counts_placements_on_the_cube() {
    // In the rebuild mode the bulk load and every step rebuild once; in the local mode none does (T6.4): a step whose
    // local placement fails goes down the rungs of its component (the random walk's first such step,
    // tools/test/fixtures/yerel.txt).
    let scene = motion_scene(MotionKind::RandomWalk, 60);
    for mode in [UpdateMode::Rebuild, UpdateMode::Local] {
        let mut w = World::new(scene.seed);
        w.set_mode(mode);
        assert!(w.add_objects(scene.objects.clone()).iter().all(Result::is_ok));
        assert_eq!(w.rebuilds(), u64::from(mode == UpdateMode::Rebuild), "{mode:?}: the bulk load rebuilds only in the rebuild mode");
        let steps = if mode == UpdateMode::Rebuild { 5 } else { 60 };
        let mut down = 0;
        for (k, poses) in scene.steps[..steps].iter().enumerate() {
            let before = w.rebuilds();
            w.set_poses(poses).unwrap();
            let report = w.report().unwrap();
            let want = u64::from(mode == UpdateMode::Rebuild);
            assert_eq!(w.rebuilds() - before, want, "{mode:?}, step {} ({})", k + 1, report.path());
            down += (report.path() != "local" && report.path() != "rebuild") as u32;
        }
        if mode == UpdateMode::Local {
            assert!(down >= 1, "a step of the walk goes down the rungs");
        }
    }
}

#[test]
fn a_placement_starts_its_walks_at_one_of_the_nearest_objects() {
    // T6.8b (docs/mimari/yerel-guncelleme.md "6."): the tet a local placement starts its walks at holds a vertex of
    // another object, one of the nearest: its box meets the placed object's box grown by the first reach that finds
    // any (nothing, a quarter of its size, a half, its size, twice ...), and of the objects that reach finds it has
    // the smallest box (in the grounded city the floor's walks start at a box; a box that only the floor touches
    // starts at the floor). A world of one object has no such tet.
    let gap = |a: &[[i64; 3]; 2], b: &[[i64; 3]; 2]| (0..3).map(|k| (a[0][k] - b[1][k]).max(b[0][k] - a[1][k]).max(0)).max().unwrap();
    for layout in [CityLayout::Apart, CityLayout::Grounded] {
        let city = City::boxes(layout, 9, 1);
        let w = bulk(&city).world;
        let mesh = w.mesh();
        let boxes: Vec<[[i64; 3]; 2]> = w
            .placements()
            .iter()
            .map(|p| {
                let at = |k: usize, f: fn(i64, i64) -> i64, start: i64| p.vertices.iter().map(|&v| mesh.position(v)[k]).fold(start, f);
                [[0, 1, 2].map(|k| at(k, i64::min, i64::MAX)), [0, 1, 2].map(|k| at(k, i64::max, i64::MIN))]
            })
            .collect();
        let extent = |b: &[[i64; 3]; 2]| (0..3).map(|k| b[1][k] - b[0][k]).max().unwrap();
        for (o, own) in boxes.iter().enumerate() {
            let tet = w.near_tet(o as u32).unwrap_or_else(|| panic!("{layout:?}: object {o} has neighbours"));
            let record = mesh.tet(tet);
            assert!(record.is_active(), "{layout:?}: object {o}");
            let holds = |x: usize| (0..4).any(|i| record.vertex(i) == w.placements()[x].vertices[0]);
            let x = (0..boxes.len()).find(|&x| x != o && holds(x)).unwrap_or_else(|| panic!("{layout:?}: the tet of object {o} holds the first vertex of another"));
            let nearest = (0..boxes.len()).filter(|&y| y != o).map(|y| gap(own, &boxes[y])).min().unwrap();
            let mut reach = 0;
            while reach < nearest {
                reach = if reach == 0 { (extent(own) / 4).max(1) } else { reach * 2 };
            }
            assert!(gap(own, &boxes[x]) <= reach, "{layout:?}: object {o} starts at object {x}, {} away; the nearest is {nearest} away", gap(own, &boxes[x]));
            let smallest = (0..boxes.len()).filter(|&y| y != o && gap(own, &boxes[y]) <= reach).map(|y| extent(&boxes[y])).min().unwrap();
            assert_eq!(extent(&boxes[x]), smallest, "{layout:?}: object {o} starts at the smallest of the nearest");
        }
    }
    let alone = bulk(&City::boxes(CityLayout::Apart, 1, 1)).world;
    assert_eq!(alone.near_tet(0), None);
}

#[test]
#[ignore]
fn scale_measurement() {
    // Release, alone (docs/test-ve-dogrulama.md "Komutlar"). Apart cities of 50 to 400 boxes and of 40 icospheres
    // (320 triangles): the additions one by one and the bulk load with their memory and its spread, the camera view
    // and the flood alone, the steps of the middle object, the memory after them, and its removal and addition again.
    // Grounded and sunk cities of 50 and 200 boxes, with the floor in one piece and cut into a tile per parcel (T6.5c,
    // K51): what is placed, the path and the grid of the intersections, Steiner points, the steps of the middle box
    // sliding on the floor, its removal and addition again, the bulk load, and the tets and the memory, which the
    // tiles raise.
    let pinned = fixture();
    let mut checked = 0;
    let mut mismatches = Vec::new();
    let mut check = |city: &City, got: [String; 3]| {
        if let Some((_, want)) = pinned.iter().find(|(c, _)| c == city) {
            checked += 1;
            if *want != got {
                mismatches.push(format!("{city:?}: {want:?} -> {got:?}"));
            }
        } else {
            let [a, b, c] = got;
            println!("  not in the fixture: {} {} {} {} {} {a} {b} {c}", city.layout as u32, city.objects, city.spheres, city.subdivisions, city.seed);
        }
    };
    let start = Instant::now();
    let apart = [50, 100, 200, 400].map(|n| City::boxes(CityLayout::Apart, n, 1));
    let balls = City { layout: CityLayout::Apart, objects: 40, spheres: 1000, subdivisions: 2, seed: 1 };
    println!("city | triangles | tets | add all ms | last add ms | live MB | peak MB | bulk ms | bulk live MB | bulk peak MB | tets+vertices, facets, segments, log, rest MB | view ms | flood ms | parts, silhouettes, wedges, reached, candidates | step ms (paths) | live after steps MB | rebuilds in steps | remove ms, add ms (paths)");
    for city in apart.iter().chain([&balls]) {
        let mut built = build(city);
        let w = &built.world;
        assert!(built.refused.is_empty(), "{city:?}: {:?}", built.refused);
        assert_eq!(l2_errors(w), Vec::<String>::new(), "{city:?}");
        let got = digest(w);
        let mesh = w.mesh();
        let arrays: usize = array_bytes(mesh).iter().sum();
        let (facets, segments, log) = (deep_bytes(&mesh.facets), deep_bytes(&mesh.segments), deep_bytes(&mesh.log));
        let rest = built.live as f64 - (arrays + facets + segments + log) as f64;
        let triangles: usize = w.objects().iter().map(|o| o.triangles.len()).sum();
        let camera = camera();
        let t = Instant::now();
        let mut view = PartView::new(city.seed);
        let stats = view.view(mesh, &camera).unwrap();
        let view_ms = ms(t);
        let mut flood = CameraView::new(city.seed);
        let flood_ms = median((0..5).map(|_| {
            let t = Instant::now();
            flood.flood(mesh, &camera).unwrap();
            ms(t)
        }).collect());
        let tets = mesh.tet_count();
        let (step_ms, paths, _, rebuilds) = steps(&mut built.world, city);
        let live_after = (live() - built.base) as f64;
        let stepped = digest(&built.world);
        let (remove_ms, add_ms, readd_paths) = readd(&mut built.world, city);
        check(city, [got.clone(), stepped, digest(&built.world)]);
        drop(built.world);
        let loaded = bulk(city);
        assert!(loaded.refused.is_empty() && loaded.world.rebuilds() == 0, "{city:?}: {:?}", loaded.refused);
        drop(loaded.world);
        let mb = |b: f64| b / 1e6;
        println!(
            "{} {} | {triangles} | {tets} | {:.0} | {:.1} | {:.2} | {:.2} | {:.0} | {:.2} | {:.2} | {:.2}, {:.2}, {:.2}, {:.2}, {:.2} | {view_ms:.0} | {flood_ms:.1} | {}, {}, {}, {}, {} | {step_ms:.1} ({paths}) | {:.2} | {rebuilds} | {remove_ms:.1}, {add_ms:.1} ({readd_paths}) | {got}",
            city.layout.name(),
            if city.spheres > 0 { format!("{} icospheres", city.objects) } else { format!("{} boxes", city.objects) },
            built.total_ms,
            built.last_ms,
            mb(built.live as f64),
            mb(built.peak as f64),
            loaded.total_ms,
            mb(loaded.live as f64),
            mb(loaded.peak as f64),
            mb(arrays as f64),
            mb(facets as f64),
            mb(segments as f64),
            mb(log as f64),
            mb(rest),
            view.parts().len(),
            stats.flood.silhouettes,
            stats.wedges,
            stats.flood.reached,
            stats.flood.candidates,
            mb(live_after),
        );
    }
    println!("city | placed, refused, out of the mesh | path | k | points, curves, contacts | Steiner points | add all ms | last add ms | step ms (paths) | affected (most) | rebuilds in steps | remove ms, add ms (paths) | bulk ms, refused, rebuilds | digest | triangles | tets | live MB | bulk live MB, bulk peak MB");
    for layout in [CityLayout::Grounded, CityLayout::Sunk, CityLayout::GroundedTiles, CityLayout::SunkTiles] {
        for n in [50, 200] {
            let city = City::boxes(layout, n, 1);
            let mut built = build(&city);
            let w = &built.world;
            assert_eq!(l2_errors(w), Vec::<String>::new(), "{city:?}");
            let got = digest(w);
            let arrangement = w.arrangement();
            let surfaces: Vec<_> = w.prepared().iter().filter_map(|p| p.surface.as_deref()).collect();
            let path = if Arranged::new(&surfaces).unwrap().has_contact() { "contact" } else { "crossing" };
            let kinds = steiner(w);
            let placed = w.objects().len() - w.unmeshed().len();
            let (refused, out) = (built.refused.len(), w.unmeshed().len());
            let (k, points, curves, contacts) = (arrangement.k, w.components().points(arrangement), arrangement.curves.len(), w.contacts().len());
            let (triangles, tets) = (w.objects().iter().map(|o| o.triangles.len()).sum::<usize>(), w.mesh().tet_count());
            let (step_ms, paths, affected, rebuilds) = steps(&mut built.world, &city);
            let stepped = digest(&built.world);
            let (remove_ms, add_ms, readd_paths) = readd(&mut built.world, &city);
            check(&city, [got.clone(), stepped, digest(&built.world)]);
            drop(built.world);
            let loaded = bulk(&city);
            println!(
                "{} {n} boxes | {placed}, {refused}, {out} | {path} | {k} | {points}, {curves}, {contacts} | {kinds} | {:.0} | {:.1} | {step_ms:.1} ({paths}) | {affected} | {rebuilds} | {remove_ms:.1}, {add_ms:.1} ({readd_paths}) | {:.0}, {}, {} | {got} | {triangles} | {tets} | {:.2} | {:.2}, {:.2}",
                layout.name(),
                built.total_ms,
                built.last_ms,
                loaded.total_ms,
                loaded.refused.len(),
                loaded.world.rebuilds(),
                built.live as f64 / 1e6,
                loaded.live as f64 / 1e6,
                loaded.peak as f64 / 1e6,
            );
            for r in &built.refused {
                println!("  refused: {r}");
            }
            for r in &loaded.refused {
                println!("  refused in bulk: {r}");
            }
        }
    }
    println!("{:.0} s in all", start.elapsed().as_secs_f64());
    assert!(mismatches.is_empty(), "digests differ: {mismatches:#?}");
    assert!(checked >= 5, "the measured cities are in the fixture");
}

/// The Steiner points of a world's mesh: edge, facet and volume (`vertex_kinds` 1 to 3).
fn steiner(w: &World) -> usize {
    use tetra::mesh::VertexKind;
    let kinds = [VertexKind::EdgeSteiner, VertexKind::FacetSteiner, VertexKind::VolumeSteiner].map(|k| k as i32);
    w.mesh().vertices.iter().filter(|v| !v.is_free() && !v.is_cube_corner() && kinds.contains(&v.kind())).count()
}

/// The bytes a copy of a slice allocates: the deep size of its elements and of the array itself.
fn deep_slice<T: Clone>(x: &[T]) -> usize {
    let before = live();
    let copy = x.to_vec();
    let bytes = live() - before;
    drop(copy);
    bytes
}

/// The mesh arrays that hold more room than their growth allows (T6.6d, docs/mimari/bellek.md "1."): the tet and the
/// facet arrays grow by blocks, so less than a block of each is unused; the vertex and the position arrays grow by an
/// eighth. None if all are within that.
fn unused_capacity(mesh: &tetra::mesh::Mesh) -> Option<String> {
    let eighth = |len: usize, capacity: usize| capacity <= len + (len / 8).max(16);
    let blocks = [("tets", mesh.tets.len(), mesh.tets.capacity()), ("facets", mesh.facets.len(), mesh.facets.capacity())];
    let plain = [("vertices", mesh.vertices.len(), mesh.vertices.capacity()), ("positions", mesh.positions.len(), mesh.positions.capacity())];
    let over = blocks.iter().filter(|x| x.2 - x.1 >= tetra::mesh::BLOCK).chain(plain.iter().filter(|x| !eighth(x.1, x.2)));
    let over: Vec<String> = over.map(|(name, len, capacity)| format!("{name}: {len} of {capacity}")).collect();
    (!over.is_empty()).then(|| over.join(", "))
}

/// The prepared surfaces a world holds, each once however many hold it: an object's preparation at rest, the one at
/// its pose and its representation share a surface where they are the same (T6.6c).
fn surfaces(w: &World) -> Vec<&Arc<Surface>> {
    let prepared = w.rest().iter().chain(w.prepared()).filter_map(|p| p.surface.as_ref());
    let mut seen = BTreeSet::new();
    prepared.chain(w.arrangement().representations.iter().map(|r| &r.surface)).filter(|s| seen.insert(Arc::as_ptr(s))).collect()
}

/// The bytes of the prepared surfaces a world holds (`surfaces`): what each surface's arrays hold, its own record and
/// its two counts. Read from the allocator's counters: for a measurement that runs alone.
fn surface_bytes(w: &World) -> usize {
    surfaces(w).iter().map(|s| deep_bytes(&***s) + std::mem::size_of::<Surface>() + 2 * std::mem::size_of::<usize>()).sum()
}

/// The bytes a world holds by part (docs/mimari/bellek.md "2."): the objects at rest, the prepared surfaces (each
/// once, `surface_bytes`), the rest of the preparations (their reports), the origins, the arrangement's lists, the
/// components, the placements, the base mesh if one is kept, and the mesh: its tet, vertex and position arrays (their
/// capacities), its facets, segments, owner sets and log, and what the undo journal holds.
fn parts(w: &World) -> Vec<(&'static str, usize)> {
    let mesh = w.mesh();
    let [tets, vertices, positions] = array_bytes(mesh);
    vec![
        ("objects at rest", deep_slice(w.objects())),
        ("surfaces", surface_bytes(w)),
        ("preparation reports", deep_slice(w.rest()) + deep_slice(w.prepared())),
        ("origins", deep_slice(w.origins())),
        ("arrangement lists", deep_bytes(w.arrangement())),
        ("components", deep_bytes(w.components())),
        ("placements", deep_slice(w.placements())),
        ("base mesh", w.base().map_or(0, deep_bytes)),
        ("tets", tets),
        ("vertices and positions", vertices + positions),
        ("facets", deep_bytes(&mesh.facets)),
        ("segments", deep_bytes(&mesh.segments)),
        ("owner sets", deep_bytes(&mesh.owner_sets) + deep_bytes(&mesh.owner_counts)),
        ("log", deep_bytes(&mesh.log)),
        ("journal", mesh.journal_bytes()),
    ]
}

/// A corner of the middle object as an eye: its top corner (`top`) or its lowest corner that is not below the ground
/// (the floor's top where there is a floor: a sunk box meets it at intersection points), the one farthest along x + y.
fn corner_eye(w: &World, city: &City, top: bool) -> u32 {
    let mesh = w.mesh();
    let z = |v: u32| mesh.position(v)[2];
    let floor = w.objects().iter().position(|o| o.name == "floor");
    let ground = floor.map_or(i64::MIN, |f| w.placements()[f].vertices.iter().map(|&v| z(v)).max().unwrap());
    let corners = w.placements()[middle(w, city) as usize].vertices.iter().copied().filter(|&v| z(v) >= ground);
    corners.max_by_key(|&v| (if top { z(v) } else { -z(v) }, mesh.position(v)[0] + mesh.position(v)[1])).expect("the middle object has corners")
}

/// The three eyes of the view measurements (T6.7, docs/mimari/gorus-hizi.md "1."): the cube's corner seeing the whole
/// city, a roof corner of the middle building looking over the city, and its corner at street level looking along
/// the street, where most of the city is hidden.
fn eyes(w: &World, city: &City) -> [(&'static str, Camera); 3] {
    let frustum = |look: [f64; 3]| Frustum::from_view(look, [0.0, 0.0, 1.0], PI / 4.0, 16.0 / 9.0).unwrap();
    [
        ("corner", camera()),
        ("roof", Camera { eye: Eye::Vertex(corner_eye(w, city, true)), frustum: frustum([1.0, 1.0, -0.25]) }),
        ("street", Camera { eye: Eye::Vertex(corner_eye(w, city, false)), frustum: frustum([1.0, 0.3, 0.05]) }),
    ]
}

#[test]
#[ignore]
fn view_profile() {
    // Release, alone, T6.7 (docs/mimari/gorus-hizi.md "2."): the phases of a camera view in the three layouts of the
    // city (50 and 200 boxes) from the three eyes. A phase's time is the difference of the views cut after it and
    // before it (`PartView::view_until`; the best of three runs each), so the phases add up to the last cut, which is
    // the whole view; the whole view is timed on its own too. With `--features counters` the calls of the direction
    // predicate and its exact evaluations are counted.
    const RUNS: usize = 3;
    println!(
        "city | eye | tets reached | candidates | visible | hidden per visible | silhouettes | blind wedges | beams | beyond s | pruned | of blind wedges |          examined | sections | pieces | traces | cells | witnesses | plane_det | in the wedges | exact | exact zero | ms: flood | sections | trace | arrangements | links | labels | rings | sum | whole"
    );
    for layout in [CityLayout::Apart, CityLayout::Grounded, CityLayout::Sunk] {
        for objects in [50, 200] {
            let city = City::boxes(layout, objects, 1);
            let loaded = bulk(&city);
            assert!(loaded.refused.is_empty(), "{city:?}: {:?}", loaded.refused);
            let (w, mesh) = (&loaded.world, loaded.world.mesh());
            for (eye, camera) in eyes(w, &city) {
                let mut view = PartView::new(city.seed);
                let best = |view: &mut PartView, phase: ViewPhase| {
                    (0..RUNS)
                        .map(|_| {
                            let t = Instant::now();
                            view.view_until(mesh, &camera, phase).map(|_| ms(t))
                        })
                        .try_fold(f64::MAX, |least, x| x.map(|x| least.min(x)))
                };
                let cuts: Result<Vec<f64>, _> = ViewPhase::ALL.iter().map(|&phase| best(&mut view, phase)).collect();
                let cuts = match cuts {
                    Ok(cuts) => cuts,
                    Err(e) => {
                        println!("{} {objects} | {eye} | {e}", layout.name());
                        continue;
                    }
                };
                let whole = best(&mut view, ViewPhase::Rings).unwrap();
                #[cfg(feature = "counters")]
                let in_wedges = {
                    tetra::predicates::plane_det_counts_reset();
                    view.view_until(mesh, &camera, ViewPhase::Wedges).unwrap();
                    tetra::predicates::plane_det_counts()[0]
                };
                #[cfg(not(feature = "counters"))]
                let in_wedges = 0u64;
                #[cfg(feature = "counters")]
                tetra::predicates::plane_det_counts_reset();
                let s = view.view(mesh, &camera).unwrap();
                #[cfg(feature = "counters")]
                let [calls, exact, zero] = tetra::predicates::plane_det_counts();
                #[cfg(not(feature = "counters"))]
                let [calls, exact, zero] = [0u64; 3];
                let phases: Vec<String> = (0..cuts.len()).map(|k| format!("{:.2}", cuts[k] - if k == 0 { 0.0 } else { cuts[k - 1] })).collect();
                let hidden = s.flood.candidates - s.visible_facets;
                println!(
                    "{} {objects} | {eye} | {} | {} | {} | {:.2} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {calls} | {in_wedges} | {exact} | {zero} | {} | {:.2} | {whole:.2}",
                    layout.name(),
                    s.flood.reached,
                    s.flood.candidates,
                    s.visible_facets,
                    hidden as f64 / s.visible_facets.max(1) as f64,
                    s.flood.silhouettes,
                    s.blind_wedges,
                    s.beams,
                    s.beyond,
                    s.pruned,
                    s.blind_beams,
                    s.examined,
                    s.sections,
                    s.pieces,
                    s.traces,
                    s.cells,
                    s.witnesses,
                    phases.join(" | "),
                    cuts[cuts.len() - 1]
                );
            }
        }
    }
}

#[test]
#[ignore]
fn view_predicate_cost() {
    // Release, T6.7 (docs/mimari/gorus-hizi.md "4."): what one direction predicate costs when the filter decides and
    // when it is evaluated exactly, on normals of planes through random grid points (components up to 2^81).
    let mut rng = tetra::rng::Rng::new(5);
    let mut point = || -> [i128; 3] { [0; 3].map(|_| tetra::grid::Q as i128 * rng.range(1, tetra::grid::S / tetra::grid::Q - 1) as i128) };
    let cross = |a: [i128; 3], b: [i128; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let sub = |a: [i128; 3], b: [i128; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let normals: Vec<[i128; 3]> = (0..3000)
        .map(|_| {
            let (e, a, b) = (point(), point(), point());
            cross(sub(a, e), sub(b, e))
        })
        .collect();
    let triples = || normals.as_chunks::<3>().0.iter().cycle().take(1_000_000);
    let (mut decided, mut signs) = (0u64, 0i64);
    let t = Instant::now();
    for n in triples() {
        decided += tetra::predicates::plane_det_filter(&n[0], &n[1], &n[2]).is_some() as u64;
    }
    let filter = ms(t);
    let t = Instant::now();
    for n in triples() {
        signs += tetra::predicates::plane_det_exact(&n[0], &n[1], &n[2]) as i64;
    }
    let exact = ms(t);
    println!("a million direction predicates: the filter {filter:.1} ms ({decided} decided), the exact evaluation {exact:.1} ms (signs {signs})");
}

#[test]
#[ignore]
fn view_threads() {
    // Release, alone, T6.7 (docs/mimari/gorus-hizi.md "5."): the wedges of the corner view traced on 1, 2, 4 and 6
    // threads, each thread with its own workspace; the mesh and the flood are only read. The threads belong to the
    // test: the core starts none.
    println!("city | wedges | ms on 1, 2, 4, 6 threads | speed-up");
    for layout in [CityLayout::Apart, CityLayout::Grounded] {
        let city = City::boxes(layout, 200, 1);
        let loaded = bulk(&city);
        let (mesh, camera) = (loaded.world.mesh(), camera());
        let mut view = PartView::new(city.seed);
        view.view_until(mesh, &camera, ViewPhase::Flood).unwrap();
        let flood = view.flood();
        let silhouettes = flood.silhouettes();
        let time = |threads: usize| {
            (0..3)
                .map(|_| {
                    let t = Instant::now();
                    std::thread::scope(|scope| {
                        for k in 0..threads {
                            let camera = &camera;
                            scope.spawn(move || {
                                let mut wedge = WedgeFlood::new(city.seed);
                                for s in silhouettes.iter().skip(k).step_by(threads) {
                                    wedge.trace(mesh, camera, flood, s).unwrap();
                                }
                            });
                        }
                    });
                    ms(t)
                })
                .fold(f64::MAX, f64::min)
        };
        let times = [1, 2, 4, 6].map(time);
        let list = |xs: [f64; 4], digits: usize| xs.map(|x| format!("{x:.digits$}")).join(", ");
        println!("{} {} | {} | {} | {}", layout.name(), city.objects, silhouettes.len(), list(times, 1), list(times.map(|x| times[0] / x), 2));
    }
}

/// The wedges of a view by their silhouettes (ends and front facet), each with its runs, and the visible parts by
/// their facets, as text.
fn view_results(mesh: &tetra::mesh::Mesh, camera: &Camera, seed: u64) -> (std::collections::BTreeMap<String, String>, std::collections::BTreeMap<u32, String>) {
    let mut view = PartView::new(seed);
    view.view(mesh, camera).unwrap();
    let mut wedge = WedgeFlood::new(seed);
    let mut wedges = std::collections::BTreeMap::new();
    for s in view.flood().silhouettes() {
        wedge.trace(mesh, camera, view.flood(), s).unwrap();
        let ends = s.ends.map(|v| *mesh.position(v));
        wedges.insert(format!("{ends:?} {}", s.front), format!("{:?}", wedge.runs()));
    }
    let parts = view.parts().iter().map(|p| (p.facet, format!("{p:?}"))).collect();
    (wedges, parts)
}

#[test]
#[ignore]
fn view_coherence() {
    // Release, alone, T6.7 (docs/mimari/gorus-hizi.md "6."): what a view could keep after a local change of the scene.
    // The corner eye and its frustum stay; the middle box takes one step. A wedge is the same if its silhouette (by its
    // ends and its front facet) has the same runs, a visible part if its facet has the same rings.
    println!("city | wedges before, after | the same | visible parts before, after | the same");
    for layout in [CityLayout::Apart, CityLayout::Grounded, CityLayout::Sunk] {
        let city = City::boxes(layout, 200, 1);
        let mut loaded = bulk(&city);
        let camera = camera();
        let before = view_results(loaded.world.mesh(), &camera, city.seed);
        let object = middle(&loaded.world, &city);
        loaded.world.set_poses(&step(object, 1)).unwrap();
        let after = view_results(loaded.world.mesh(), &camera, city.seed);
        let same_wedges = before.0.iter().filter(|(k, v)| after.0.get(*k) == Some(v)).count();
        let same_parts = before.1.iter().filter(|(k, v)| after.1.get(*k) == Some(v)).count();
        println!(
            "{} {} | {}, {} | {} | {}, {} | {}",
            layout.name(),
            city.objects,
            before.0.len(),
            after.0.len(),
            same_wedges,
            before.1.len(),
            after.1.len(),
            same_parts
        );
    }
}

#[test]
#[ignore]
fn absent_points_measurement() {
    // Release, alone, T6.8a (docs/mimari/olcek.md "5."): the step of the middle box of the apart city of 400 boxes
    // without scene points, with 1,000 scene points that have no vertex (ten in the upper face of each of the first
    // hundred boxes, far from the middle one), and with the same points tried every step (the scan the index
    // replaced). The medians of 40 steps.
    let city = City::boxes(CityLayout::Apart, 400, 1);
    let objects = city_scene(&city);
    let tops: Vec<[f64; 3]> = objects[..100]
        .iter()
        .flat_map(|o| {
            let bound = |k: usize, f: fn(f64, f64) -> f64, start: f64| o.positions.iter().map(|p| p[k]).fold(start, f);
            let (lo, hi) = ([0, 1].map(|k| bound(k, f64::min, f64::MAX)), [0, 1].map(|k| bound(k, f64::max, f64::MIN)));
            let top = bound(2, f64::max, f64::MIN);
            (1..=10).map(move |i| [lo[0] + (hi[0] - lo[0]) * i as f64 / 11.0, lo[1] + (hi[1] - lo[1]) * (11 - i) as f64 / 11.0, top])
        })
        .collect();
    println!("scene points | retry | absent | tried a step | step ms | over the city without scene points");
    let mut plain = None;
    for (points, retry) in [(false, AbsentRetry::Freed), (true, AbsentRetry::Freed), (true, AbsentRetry::Every)] {
        let mut w = bulk(&city).world;
        if points {
            let map = *w.map().unwrap();
            w.set_scene(tops.iter().map(|&p| map.to_grid(p).unwrap()).collect()).unwrap();
            w.build(None).unwrap();
            w.set_absent_retry(retry);
        }
        let object = middle(&w, &city);
        let (mut times, mut tried) = (Vec::new(), 0);
        for k in 0..40 {
            let pose = step(object, 1 + if (k / 10) % 2 == 0 { k % 10 } else { 9 - k % 10 });
            let t = Instant::now();
            w.set_poses(&pose).unwrap();
            times.push(ms(t));
            let report = w.report().unwrap();
            assert_eq!(report.path(), "local", "step {}", k + 1);
            tried = tried.max(report.local.as_ref().unwrap().scene_tried);
        }
        let ms = median(times);
        let base = *plain.get_or_insert(ms);
        println!("{} | {retry:?} | {} | {tried} | {ms:.3} | {:.2}", if points { 1000 } else { 0 }, w.skipped(), ms / base);
    }
}

#[test]
#[ignore]
fn locate_measurement() {
    // Release, alone, T6.8b (docs/mimari/yerel-guncelleme.md "6."): the walk that finds a vertex of an object in the
    // apart city, by where it starts: the tet of the mesh's newest vertex (where the walks of a local placement
    // started before), the tet a placement starts at now (`World::near_tet`: a vertex of one of the nearest objects)
    // and a tet of the vertex itself (the object's later vertices start at the one before). The first vertices of up
    // to 200 boxes spread over the city; the medians over the boxes of the mean of 2,000 walks.
    println!("boxes | tets | from the newest vertex µs | from the near tet µs | from its own tet µs | near tet over 400 boxes");
    let mut at_400 = None;
    for objects in [50u32, 400, 1600, 6400] {
        let city = City::boxes(CityLayout::Apart, objects, 1);
        let w = bulk(&city).world;
        let mesh = w.mesh();
        let newest = mesh.vertices.iter().rev().map(|v| v.raw_tet()).find(|&t| t >= 0).unwrap() as u32;
        let mut rng = Rng::new(7);
        let mut times = [Vec::new(), Vec::new(), Vec::new()];
        for placement in w.placements().iter().step_by((objects as usize / 200).max(1)) {
            let v = placement.vertices[0];
            let p = *mesh.position(v);
            let near = w.near_tet(placement.object).expect("another object in the mesh");
            for (k, start) in [newest, near, mesh.vertices[v as usize].raw_tet() as u32].into_iter().enumerate() {
                let t = Instant::now();
                for _ in 0..2000 {
                    let at = locate(mesh, &p, start, &mut rng).unwrap();
                    assert!(matches!(std::hint::black_box(at.kind), LocKind::Vertex(_)));
                }
                times[k].push(t.elapsed().as_secs_f64() * 1e6 / 2000.0);
            }
        }
        let [newest_us, near_us, own_us] = times.map(median);
        if objects == 400 {
            at_400 = Some(near_us);
        }
        let over = at_400.map_or("-".to_string(), |base| format!("{:.2}", near_us / base));
        println!("{objects} | {} | {newest_us:.2} | {near_us:.2} | {own_us:.2} | {over}", mesh.tet_count());
    }
}

#[test]
#[ignore]
fn memory_distribution() {
    // Release, alone, T6.6a (docs/mimari/bellek.md "2."): the apart city of 400 boxes and the 40 icospheres loaded in
    // bulk; the bytes live by part after the load, after 10 local steps of the middle object and after 100, with the
    // peak of each stage. A part is weighed by the bytes its copy allocates (the arrays of the mesh by their
    // capacities); the rest is what no part names: the box index, the workspaces, the slack of the other arrays.
    let balls = City { layout: CityLayout::Apart, objects: 40, spheres: 1000, subdivisions: 2, seed: 1 };
    for city in [City::boxes(CityLayout::Apart, 400, 1), balls] {
        let mut loaded = bulk(&city);
        assert!(loaded.refused.is_empty(), "{city:?}: {:?}", loaded.refused);
        let triangles: usize = loaded.world.objects().iter().map(|o| o.triangles.len()).sum();
        let kb = |bytes: usize| bytes as f64 / 1e3 / triangles as f64;
        println!("{} {} objects, {triangles} triangles, {} tets", city.layout.name(), city.objects, loaded.world.mesh().tet_count());
        let object = middle(&loaded.world, &city);
        let mut done = 0;
        for (stage, steps) in [("loaded", 0), ("10 steps", 10), ("100 steps", 90)] {
            reset_peak();
            for _ in 0..steps {
                // 1..=10, then back to 1, and so on: the object stays in its parcel.
                let k = 1 + if (done / 10) % 2 == 0 { done % 10 } else { 9 - done % 10 };
                loaded.world.set_poses(&step(object, k)).unwrap();
                done += 1;
            }
            let (live, peak) = (live() - loaded.base, if steps == 0 { loaded.peak } else { peak() - loaded.base });
            let parts = parts(&loaded.world);
            let named: usize = parts.iter().map(|p| p.1).sum();
            let list: Vec<String> = parts.iter().map(|(name, bytes)| format!("{name} {:.3}", kb(*bytes))).collect();
            println!(
                "  {stage}: live {:.2} MB ({:.2} KB per triangle), peak {:.2} MB, {} surfaces; KB per triangle: {}; rest {:.3}",
                live as f64 / 1e6,
                kb(live),
                peak as f64 / 1e6,
                surfaces(&loaded.world).len(),
                list.join(", "),
                kb(live.saturating_sub(named))
            );
        }
    }
}

/// What a surface holds, free of its indices: the triangles by their corners' positions (sorted), the facets by their
/// triangles, the constraint segments by their ends and the vertices.
struct Shape {
    triangles: BTreeSet<[[i64; 3]; 3]>,
    facets: BTreeSet<Vec<[[i64; 3]; 3]>>,
    segments: BTreeSet<[[i64; 3]; 2]>,
    vertices: BTreeSet<[i64; 3]>,
}

impl Shape {
    fn of(s: &Surface) -> Self {
        let corners = |t: u32| {
            let mut c = s.triangles[t as usize].map(|v| s.vertices[v as usize]);
            c.sort_unstable();
            c
        };
        let facets = s.facets.iter().map(|f| {
            let mut list: Vec<_> = f.triangles.iter().map(|&t| corners(t)).collect();
            list.sort_unstable();
            list
        });
        let segments = s.segments.iter().map(|e| {
            let mut ends = e.vertices.map(|v| s.vertices[v as usize]);
            ends.sort_unstable();
            ends
        });
        Self {
            triangles: (0..s.triangles.len() as u32).map(corners).collect(),
            facets: facets.collect(),
            segments: segments.collect(),
            vertices: s.vertices.iter().copied().collect(),
        }
    }
}

/// The numbers of one object over the steps of a measurement: what its representation held before the steps (the sum
/// over the steps), and what of it the step changed (gone from the old one, new in the new one).
#[derive(Default)]
struct Changed {
    steps: u32,
    triangles: [usize; 3],
    facets: [usize; 3],
    segments: [usize; 3],
    vertices: [usize; 3],
}

impl Changed {
    fn add(&mut self, old: &Shape, new: &Shape) {
        fn count<T: Ord>(sum: &mut [usize; 3], a: &BTreeSet<T>, b: &BTreeSet<T>) {
            let common = a.intersection(b).count();
            *sum = [sum[0] + a.len(), sum[1] + a.len() - common, sum[2] + b.len() - common];
        }
        self.steps += 1;
        count(&mut self.triangles, &old.triangles, &new.triangles);
        count(&mut self.facets, &old.facets, &new.facets);
        count(&mut self.segments, &old.segments, &new.segments);
        count(&mut self.vertices, &old.vertices, &new.vertices);
    }

    /// "held (gone, new)" per step.
    fn text(&self, sum: [usize; 3]) -> String {
        let n = self.steps.max(1) as f64;
        format!("{:.0} ({:.1}, {:.1})", sum[0] as f64 / n, sum[1] as f64 / n, sum[2] as f64 / n)
    }
}

/// A grounded or sunk city's objects with the floor cut into a tile per parcel (`CityLayout::GroundedTiles`,
/// `SunkTiles`): the tiles come first, then the boxes of the city.
fn tiled(city: &City) -> Vec<tetra::surface::ObjectInput> {
    let layout = if city.layout == CityLayout::Sunk { CityLayout::SunkTiles } else { CityLayout::GroundedTiles };
    city_scene(&City { layout, ..*city })
}

#[test]
#[ignore]
fn floor_step_measurement() {
    // Release, T6.5a (docs/mimari/parca-guncelleme.md "2. Ölçüm"): in grounded and sunk cities loaded in bulk, the
    // middle box takes the ten steps of the scale measurement. A step affects the box and the floor, and both leave
    // the mesh and are placed again whole (docs/mimari/yerel-guncelleme.md "2."). The rows say how much of the two
    // representations a step really changes: the triangles, facets, constraint segments and vertices the old
    // representation held per step, and of them those gone from it and those new in the new one; how far from the box
    // the changed triangles of the floor lie (world units, in the floor's plane); what the local update did to the
    // mesh's vertices; the tets inside the floor, which its filling walks; and the time of the step with, of it, the
    // time the intersections of the city's one sharing component take alone (`intersect_parts` at the step's poses)
    // and the phases of these: the exact stage, the draft on the grid, the audit of the triangle pairs, and the rest
    // (the representations with their facets and segments).
    println!("city | objects | tets | bulk load ms | step ms | of it the intersections ms (exact, draft, pairs, rest) | affected | floor: triangles held (gone, new) | facets | segments | vertices | changed floor triangles farther than 10 from the box, farthest | box: triangles held (gone, new) | facets | mesh vertices removed, added per step | tets inside the floor | other objects changed");
    let cities = [(CityLayout::Grounded, 50), (CityLayout::Grounded, 200), (CityLayout::Sunk, 50), (CityLayout::Sunk, 200)];
    for (tiles, (layout, n)) in [false, true].into_iter().flat_map(|tiles| cities.map(|c| (tiles, c))) {
        let city = City::boxes(layout, n, 1);
        // The floor in one piece (the city of the scale measurement), or cut into a tile per parcel.
        let loading = Instant::now();
        let mut world = if tiles {
            let mut w = World::new(city.seed);
            let refused: Vec<String> = w.add_objects(tiled(&city)).into_iter().filter_map(|r| r.err().map(|e| e.to_string())).collect();
            assert!(refused.is_empty(), "{city:?}, tiled: {refused:?}");
            w
        } else {
            let loaded = bulk(&city);
            assert!(loaded.refused.is_empty(), "{city:?}: {:?}", loaded.refused);
            loaded.world
        };
        let load_ms = ms(loading);
        let w = &mut world;
        let (objects, tets) = (w.objects().len(), w.mesh().tet_count());
        let object = middle(w, &city);
        // The floor under the box: the floor itself, or the box's tile.
        let under = if tiles { (0..w.objects().len() as u32).find(|&o| w.objects()[o as usize].name == format!("tile-{}", city.middle())).unwrap() } else { 0 };
        let scale = w.map().unwrap().scale;
        let (mut floor, mut moved) = (Changed::default(), Changed::default());
        let (mut times, mut arranging, mut affected, mut others) = (Vec::new(), Vec::new(), 0, 0);
        let mut phases: [Vec<f64>; 3] = Default::default();
        let (mut far, mut farthest) = (0usize, 0.0f64);
        let (mut removed, mut added) = (0u32, 0u32);
        for k in 1..=10 {
            let before: Vec<Shape> = (0..w.objects().len() as u32).map(|o| Shape::of(w.representation(o))).collect();
            let t = Instant::now();
            w.set_poses(&step(object, k)).unwrap();
            times.push(ms(t));
            let report = w.report().unwrap();
            assert_eq!((report.path(), report.affected.as_slice(), w.unmeshed().len()), ("local", &[under, object][..], 0), "{city:?}, step {k}");
            affected = affected.max(report.affected.len());
            let local = report.local.as_ref().unwrap();
            removed += local.removed.iter().sum::<u32>();
            added += local.added;
            let surfaces: Vec<&Surface> = w.prepared().iter().map(|p| p.surface.as_deref().unwrap()).collect();
            let t = Instant::now();
            let arrangement = tetra::intersect::intersect_parts(&surfaces).unwrap();
            arranging.push(ms(t));
            assert!(arrangement.canonical() == w.arrangement().canonical(), "{city:?}, step {k}: the arrangement is the component's");
            let t = Instant::now();
            let exact = Arranged::new(&surfaces).unwrap();
            phases[0].push(ms(t));
            let t = Instant::now();
            let draft = exact.draft(arrangement.k).unwrap();
            phases[1].push(ms(t));
            let t = Instant::now();
            assert!(draft.improper_pairs(false).is_empty(), "{city:?}, step {k}");
            phases[2].push(ms(t));
            let after: Vec<Shape> = (0..w.objects().len() as u32).map(|o| Shape::of(w.representation(o))).collect();
            others += (0..after.len() as u32).filter(|&o| o != under && o != object && before[o as usize].triangles != after[o as usize].triangles).count();
            floor.add(&before[under as usize], &after[under as usize]);
            moved.add(&before[object as usize], &after[object as usize]);
            // The box's footprint before and after, and the distance of each changed triangle of the floor from it.
            let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
            for p in before[object as usize].vertices.iter().chain(&after[object as usize].vertices) {
                for a in 0..2 {
                    (lo[a], hi[a]) = (lo[a].min(p[a]), hi[a].max(p[a]));
                }
            }
            let away = |p: &[i64; 3]| (0..2).map(|a| (lo[a] - p[a]).max(p[a] - hi[a]).max(0) as f64 / scale).fold(0.0, f64::max);
            for t in before[under as usize].triangles.symmetric_difference(&after[under as usize].triangles) {
                let d = t.iter().map(away).fold(0.0, f64::max);
                far += (d > 10.0) as usize;
                farthest = farthest.max(d);
            }
        }
        println!(
            "{} {n}{} | {objects} | {tets} | {load_ms:.0} | {:.1} | {:.1} ({:.1}, {:.1}, {:.1}, {:.1}) | {affected} | {} | {} | {} | {} | {:.1}, {farthest:.0} | {} | {} | {:.0}, {:.0} | {} | {others}",
            layout.name(),
            if tiles { ", tiled floor" } else { "" },
            median(times),
            median(arranging.clone()),
            median(phases[0].clone()),
            median(phases[1].clone()),
            median(phases[2].clone()),
            median(arranging) - phases.iter().map(|p| median(p.clone())).sum::<f64>(),
            floor.text(floor.triangles),
            floor.text(floor.facets),
            floor.text(floor.segments),
            floor.text(floor.vertices),
            far as f64 / 10.0,
            moved.text(moved.triangles),
            moved.text(moved.facets),
            removed as f64 / 10.0,
            added as f64 / 10.0,
            w.placements()[under as usize].stats.inside_tets,
        );
    }
}

#[test]
#[ignore]
fn tiled_step_measurement() {
    // Release, T6.5b (docs/mimari/parca-guncelleme.md "10.", docs/mimari/olcek.md "7."): grounded and sunk cities whose
    // floor is a tile per parcel, loaded in bulk. A step of a box affects the box and its tile and intersects only
    // them and the tiles around again (a patch); the rest of the city's one sharing component keeps its records.
    //
    // The sample is wide, since the time of a step depends on the box (as in tools/olcek-adim.js): the ten parcels that
    // lie inside the grid in all three cities, then up to 40 boxes spread over the city, each taking the first three
    // steps of the scale measurement. A box on parcel p is the same box in every city of a layout, so the growth with
    // the city is read from the same steps of the common boxes: the median of their ratios. A row also has the time the
    // intersection of the whole component takes alone at the last poses, which every step paid before; that
    // arrangement is the world's but for the ids of its points. The acceptance of T6.5b: the step grows at most 1.5
    // times from 50 to 800 tiles, and takes at most 10 ms with 200 boxes.
    //
    // A step that leaves the first rung places the box's sub-scene again, not the city (T6.14, K53; the whole
    // component before, B-12). It is counted apart, with the objects placed in the end and those left out of the mesh,
    // which are removed; the box's other steps are skipped. Then the failure is forced for each common box still in
    // the city (`fail_next_step` at both rungs, the dearest failure: the sub-scene is placed and taken back, the box
    // stays out for the step and comes back at the next). The acceptance of T6.14: the forced steps of the same boxes
    // grow at most 1.5 times from 50 to 800 tiles, and no step off the first rung leaves an object out that is
    // farther than two parcels from the box.
    const COMMON: [u32; 10] = [33, 34, 35, 36, 37, 38, 41, 42, 43, 46];
    println!("city | objects | refused by the load | tets | bulk load ms | steps | step ms: median, slowest | steps off the first rung: count, slowest ms | forced failure ms: median, slowest | the component's intersection alone ms | points, curves, contacts");
    for layout in CityLayout::TILED {
        let mut medians: Vec<f64> = Vec::new();
        let mut common: Vec<BTreeMap<(u32, u32), f64>> = Vec::new();
        let mut forced: Vec<BTreeMap<u32, f64>> = Vec::new();
        for n in [50u32, 200, 800] {
            let city = City::boxes(layout, n, 1);
            // A box the load refuses (`ek-nokta-butcesi`, B-10) is not in the city; the rows count them.
            let loaded = bulk(&city);
            loaded.refused.iter().for_each(|e| println!("  refused: {e}"));
            let mut world = loaded.world;
            let w = &mut world;
            let (objects, tets, patches) = (w.objects().len(), w.mesh().tet_count(), w.patches());
            let (columns, rows) = (city.columns(), city.parcels() / city.columns());
            assert!(COMMON.iter().all(|p| (1..columns - 1).contains(&(p % columns)) && (1..rows - 1).contains(&(p / columns))), "{city:?}: the common parcels are inside");
            let mut parcels: Vec<u32> = COMMON.to_vec();
            parcels.extend((0..40).map(|i| i * n / 40).filter(|p| !COMMON.contains(p)));
            parcels.dedup();
            let (mut times, mut fell, mut paired) = (Vec::new(), Vec::new(), BTreeMap::new());
            let (mut fallen, mut failed): (Vec<f64>, BTreeMap<u32, f64>) = (Vec::new(), BTreeMap::new());
            let box_of = |w: &World, p: u32| (0..w.objects().len()).find(|&o| !w.is_removed(o as u32) && w.objects()[o].name == format!("box-{p}")).map(|o| o as u32);
            // How many parcels (on the farther axis) the parcel of an object's name is from parcel p.
            let parcels_from = |name: &str, p: u32| {
                let q: u32 = name.rsplit('-').next().unwrap().parse().unwrap();
                (q % columns).abs_diff(p % columns).max((q / columns).abs_diff(p / columns))
            };
            // What a step off the first rung did: the objects placed in the end by the components that left it, and
            // the objects out of the mesh, which are removed. None of these is far from the box.
            let off = |w: &mut World, p: u32, took: f64| {
                let report = w.report().unwrap();
                let placed: Vec<usize> = report.components.iter().filter(|c| c.rung.name() != "local").map(|c| c.objects.len()).collect();
                let left: Vec<String> = w.unmeshed().iter().map(|u| w.objects()[u.object as usize].name.clone()).collect();
                let far = left.iter().map(|name| parcels_from(name, p)).max().unwrap_or(0);
                let text = format!("{} in {took:.1} ms, placed {placed:?}, out of the mesh {left:?} (at most {far} parcels away)", report.path());
                assert!(far <= 2, "{city:?}, box-{p}: {text}");
                for o in w.unmeshed().iter().map(|u| u.object).collect::<Vec<_>>() {
                    w.remove_object(o).unwrap();
                }
                text
            };
            'city: for &p in &parcels {
                let Some(object) = box_of(w, p) else { continue };
                for k in 1..=3 {
                    let t = Instant::now();
                    w.set_poses(&step(object, k)).unwrap();
                    let took = ms(t);
                    if w.report().unwrap().path() != "local" {
                        fell.push(format!("box-{p} step {k}: {}", off(w, p, took)));
                        fallen.push(took);
                        continue 'city;
                    }
                    assert_eq!(w.report().unwrap().affected.len(), 2, "{city:?}: the box and its tile");
                    times.push(took);
                    if COMMON.contains(&p) {
                        paired.insert((p, k), took);
                    }
                }
            }
            assert_eq!((w.rebuilds(), (w.patches() - patches) as usize >= times.len(), w.components().len()), (0, true, 1), "{city:?}: every step is a patch");
            // The forced failure of each common box, and the step that brings the box back.
            for &p in &COMMON {
                let Some(object) = box_of(w, p) else { continue };
                w.fail_next_step(object, true, true);
                let t = Instant::now();
                w.set_poses(&step(object, 4)).unwrap();
                let took = ms(t);
                assert_eq!((w.report().unwrap().path(), w.unmeshed().iter().map(|u| u.object).collect::<Vec<_>>()), ("unmeshed", vec![object]), "{city:?}, box-{p}: the forced failure");
                failed.insert(p, took);
                w.set_poses(&step(object, 5)).unwrap();
                if !w.unmeshed().is_empty() {
                    fell.push(format!("box-{p} after its forced failure: {}", off(w, p, 0.0)));
                }
            }
            assert_eq!((w.rebuilds(), w.components().len()), (0, 1), "{city:?}: no failure rebuilds");
            fell.iter().for_each(|e| println!("  off the first rung: {e}"));
            let empty = Surface::empty();
            let out: BTreeSet<u32> = w.unmeshed().iter().map(|u| u.object).collect();
            let surfaces: Vec<&Surface> = w.prepared().iter().enumerate().map(|(o, p)| p.surface.as_deref().filter(|_| !out.contains(&(o as u32))).unwrap_or(&empty)).collect();
            let t = Instant::now();
            let arrangement = tetra::intersect::intersect_parts(&surfaces).unwrap();
            let whole_ms = ms(t);
            assert!(arrangement.canonical() == w.arrangement().canonical(), "{city:?}: the arrangement is the component's");
            assert!(l2_errors(w).is_empty(), "{city:?}");
            let slowest = times.iter().copied().fold(0.0, f64::max);
            let failures: Vec<f64> = failed.values().copied().collect();
            println!(
                "{} {n} | {objects} | {} | {tets} | {:.0} | {} | {:.2}, {slowest:.2} | {}, {:.1} | {:.2}, {:.2} | {whole_ms:.1} | {}, {}, {}",
                layout.name(),
                loaded.refused.len(),
                loaded.total_ms,
                times.len(),
                median(times.clone()),
                fallen.len(),
                fallen.iter().copied().fold(0.0, f64::max),
                median(failures.clone()),
                failures.iter().copied().fold(0.0, f64::max),
                w.components().points(w.arrangement()),
                w.arrangement().curves.len(),
                w.contacts().len()
            );
            medians.push(median(times));
            common.push(paired);
            forced.push(failed);
        }
        // The same steps of the same boxes in the smallest and the largest city.
        let ratios: Vec<f64> = common[0].iter().filter_map(|(key, small)| common[2].get(key).map(|large| large / small)).collect();
        let sum = |i: usize| common[i].iter().filter(|(key, _)| common[0].contains_key(key) && common[2].contains_key(key)).map(|(_, t)| t).sum::<f64>();
        println!(
            "{}: {} common steps, 800 tiles over 50: the median of the ratios {:.2}, the ratio of the sums {:.2}; the medians of all steps {:.2} / {:.2} / {:.2} ms",
            layout.name(),
            ratios.len(),
            median(ratios.clone()),
            sum(2) / sum(0),
            medians[0],
            medians[1],
            medians[2]
        );
        assert!(medians[1] <= 10.0, "{layout:?}: a step with 200 boxes takes {:.2} ms", medians[1]);
        assert!(ratios.len() >= 9 && median(ratios.clone()) <= 1.5, "{layout:?}: the steps of the common boxes grow {:.2} times from 50 to 800 tiles", median(ratios));
        // The forced failures of the same boxes in the smallest and the largest city (T6.14).
        let growth: Vec<f64> = forced[0].iter().filter_map(|(p, small)| forced[2].get(p).map(|large| large / small)).collect();
        println!("{}: {} common forced failures, 800 tiles over 50: the median of the ratios {:.2}", layout.name(), growth.len(), median(growth.clone()));
        assert!(growth.len() >= 5 && median(growth.clone()) <= 1.5, "{layout:?}: the forced failures of the common boxes grow {:.2} times from 50 to 800 tiles", median(growth));
    }
}
