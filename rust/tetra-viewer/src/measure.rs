//! The measurement of the core without a window (T0.2a; docs/mimari/kabuk.md "9.", docs/mimari/olcum-tabani.md): the
//! viewer's crate calls `tetra` directly through a session, loads a city in bulk, steps boxes spread over it and takes
//! the camera views of the measurement's eyes, on 1 to 12 view threads (T1.1). The steps and the eyes are those of the
//! source project's native measurements (rust/tetra/tests/scale.rs, tools/olcek-adim.js). A city loaded into cells
//! (T1.7d; docs/mimari/hucreli-oturum.md) is measured as the window loads it: the load, a box's step, the step of boxes
//! spread over the city in one frame, and the draw data.
//!
//! The scene is the standard one by default (K32; docs/mimari/zarf-hizi.md "2."): the sunk city with the envelope at
//! w = 0.1, the gap given before the objects (`Setup`). The apart city without the gap gives the rows of the
//! measurements before it. The base measurement of the envelope (T1.13; `envelope_report`) measures the standard scene
//! and the general overlap scene (`tetra::scenes::Clutter`): the load, a body's step by its stages (the core's probe,
//! `tetra::world::Stage`), the steps of k bodies together, the draw data, and the cells.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tetra::error::MeshError;
use tetra::scenes::{City, CityLayout, Clutter, clutter_scene, clutter_walk};
use tetra::grid::{Point, S, from_display};
use tetra::visibility::{ViewPart, ViewPhase, ViewStats, set_view_probe};
use tetra::ops::{OpPart, set_op_probe};
use tetra::world::{Pose, Probe, ShellPartCounts, Stage, UnitPart, UnitProbe};

use crate::draw::{Fill, KeptPieces, mesh_draw, sectors_draw_on};
use crate::motion::{Circle, Gap, REST, pose_of};
use tetra::surface::{ObjectInput, Surface};

use crate::camera::{angles_of, display_of, look_of};
use crate::session::{CELL_ENTRY, CELL_EXIT, Cells, Done, Eye, Request, Session, Up, ViewSpec, city_objects, city_requests_in, eye_view, frame_of, measured_step, middle_among, middle_object};
use tetra::sectors::Balance;

/// The boxes a city's steps are sampled from, and the steps each takes (tools/olcek-adim.js).
const SAMPLE: usize = 200;
const STEPS: u32 = 6;

pub fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

pub fn median(xs: &[f64]) -> f64 {
    let mut xs = xs.to_vec();
    xs.sort_by(f64::total_cmp);
    if xs.is_empty() { f64::NAN } else { xs[xs.len() / 2] }
}

pub fn mean(xs: &[f64]) -> f64 {
    xs.iter().sum::<f64>() / xs.len() as f64
}

/// The scene the measurements load (K32; docs/mimari/zarf-hizi.md "2."): a city's layout and the gap mode, which the
/// world is given after it is made and before the objects come (the window too, since T1.29; B-11). The standard
/// scene is the sunk city with the envelope at w = 0.1; the apart city without the gap gives the rows of the
/// measurements before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub layout: CityLayout,
    pub gap: Gap,
}

impl Setup {
    pub const STANDARD: Setup = Setup { layout: CityLayout::Sunk, gap: Gap::Envelope(0.1) };
}

/// A gap mode in a row: nothing while it is off.
pub fn gap_name(gap: Gap) -> String {
    match gap {
        Gap::Off => String::new(),
        Gap::Level(d) => format!(", gap level {d}"),
        Gap::Envelope(w) => format!(", envelope w {w}"),
    }
}

/// A city and its gap in a row: the layout, the boxes and the gap.
pub fn city_name(city: &City, gap: Gap) -> String {
    format!("{} {}{}", city.layout.name(), city.objects, gap_name(gap))
}

/// The gap mode as a request; none while it is off.
fn gap_request(gap: Gap) -> Option<Request> {
    let (level, width) = gap.mode();
    (gap != Gap::Off).then_some(Request::SetGap { level, width })
}

/// The requests that load objects in bulk into a new world with the gap mode given before them: the measurements' and
/// the training data's general overlap scene (`load_objects_with`), and the Scene panel's (T3.4e3).
pub fn objects_requests(seed: u64, objects: Vec<ObjectInput>, gap: Gap) -> Vec<Request> {
    [Some(Request::NewWorld { seed }), gap_request(gap), Some(Request::AddObjects(objects))].into_iter().flatten().collect()
}

/// The requests that load a city as the measurements and the window load it (B-11, T1.29): those of the City panel's
/// cells (`city_requests_in`), the gap mode given after the new world or the new scene of cells and before the objects.
/// A scene of cells takes the envelope (T1.14) and refuses a level of the gap (`hucre-kapsam`): its cells run without
/// it.
pub fn setup_requests(city: &City, up: Up, cells: Cells, gap: Gap) -> Vec<Request> {
    let mut requests = city_requests_in(city, up, cells);
    if let Some(request) = gap_request(gap) {
        requests.insert(1, request);
    }
    requests
}

/// A city loaded in bulk into a new session without the gap, with the milliseconds of the load.
pub fn load(city: &City, up: Up) -> (Session, f64, usize) {
    load_with(city, up, Gap::Off)
}

/// A city loaded in bulk into a new session with the gap mode given before the objects (`setup_requests`), with the
/// milliseconds of the load and the objects refused.
pub fn load_with(city: &City, up: Up, gap: Gap) -> (Session, f64, usize) {
    let mut session = Session::new(city.seed);
    let t = Instant::now();
    let mut refused = 0;
    for request in setup_requests(city, up, Cells::SINGLE, gap) {
        if let Ok(Done::Objects { refused: r, .. }) = session.handle(request) {
            refused = r.len();
        }
    }
    (session, ms(t), refused)
}

/// Objects loaded in bulk into a new world with the gap mode given before them, as the measurements of the general
/// overlap scene load it (`Base::clutter`), with the milliseconds of the load and the objects refused.
pub fn load_objects_with(seed: u64, objects: Vec<ObjectInput>, gap: Gap) -> (Session, f64, usize) {
    let mut session = Session::new(seed);
    let t = Instant::now();
    let mut refused = 0;
    for request in objects_requests(seed, objects, gap) {
        if let Ok(Done::Objects { refused: r, .. }) = session.handle(request) {
            refused = r.len();
        }
    }
    (session, ms(t), refused)
}

/// The row of a city's load and steps: up to `SAMPLE` boxes spread over the city take `STEPS` steps each.
pub fn step_row(city: &City, gap: Gap) -> String {
    // The load is timed three times (the first one pays for the allocator's first pages); the last world is stepped.
    let mut loads = Vec::new();
    let (mut session, mut refused) = (Session::new(city.seed), 0);
    for _ in 0..3 {
        let (loaded, load_ms, r) = load_with(city, Up::Z, gap);
        loads.push(load_ms);
        (session, refused) = (loaded, r);
    }
    let load_ms = loads.iter().copied().fold(f64::MAX, f64::min);
    let world = session.world();
    let triangles: usize = world.objects().iter().map(|o| o.triangles.len()).sum();
    let tets = world.mesh().tet_count();
    let present: Vec<u32> = (0..world.objects().len() as u32).filter(|&o| !world.is_removed(o) && world.objects()[o as usize].name.starts_with("box-")).collect();
    let (mut times, mut paths) = (Vec::new(), Vec::new());
    for object in spread(&present, SAMPLE) {
        for k in 1..=STEPS {
            let t = Instant::now();
            let done = session.handle(Request::SetPoses(measured_step(object, k, Up::Z)));
            times.push(ms(t));
            let path = if done.is_ok() { session.world().report().map_or("?", |r| r.path()) } else { "refused" };
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    format!(
        "{} | {triangles} | {tets} | {load_ms:.0} | {refused} | {:.3} ({:.3}) | {} | {}",
        city_name(city, gap),
        median(&times),
        mean(&times),
        times.len(),
        paths.join(",")
    )
}

/// At most `count` of `objects`, spread evenly over their order (tools/olcek-adim.js): the boxes of a city whose steps
/// are measured.
pub fn spread(objects: &[u32], count: usize) -> Vec<u32> {
    let n = count.min(objects.len());
    (0..n).map(|b| objects[((b as f64 + 0.5) * objects.len() as f64 / n as f64) as usize]).collect()
}

/// The boxes of a city among its objects' names: the objects the steps of the measurements move.
pub fn boxes_of<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<u32> {
    names.into_iter().enumerate().filter(|(_, n)| n.starts_with("box-")).map(|(o, _)| o as u32).collect()
}

/// The `count` boxes of a city nearest the middle of the first quarter of its horizontal box (y up), ascending: the
/// crowd of the unbalanced frame, all in the first of 2 x 2 cells for a city of 1,600 boxes (T1.8c; K31). The boxes are
/// found by the names and the rest positions of the objects, so the single world steps the same ones.
pub fn crowded(objects: &[ObjectInput], count: usize) -> Vec<u32> {
    let (lo, hi) = frame_of(objects);
    let quarter = [lo[0] + (hi[0] - lo[0]) / 4.0, lo[2] + (hi[2] - lo[2]) / 4.0];
    let mut boxes: Vec<(f64, u32)> = objects
        .iter()
        .enumerate()
        .filter(|(_, o)| o.name.starts_with("box-"))
        .map(|(k, o)| {
            let (a, b) = frame_of(std::slice::from_ref(o));
            let (x, z) = ((a[0] + b[0]) / 2.0 - quarter[0], (a[2] + b[2]) / 2.0 - quarter[1]);
            (x * x + z * z, k as u32)
        })
        .collect();
    boxes.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut ids: Vec<u32> = boxes.into_iter().take(count).map(|b| b.1).collect();
    ids.sort_unstable();
    ids
}

/// Step k of many objects in one frame: each the measurements' step k (`measured_step`).
pub fn spread_step(objects: &[u32], k: u32, up: Up) -> Vec<(u32, Pose)> {
    objects.iter().flat_map(|&o| measured_step(o, k, up)).collect()
}

/// The boxes of a city that pass through their neighbours (docs/mimari/zarf-hizi.md "2."; found by their names
/// `box-<parcel>`), each with the way it goes along the generator's x: toward the next box of its row if its column is
/// even and that box is there, else toward the box before it. Two neighbours that both pass go through each other.
pub fn passing(city: &City, names: &[String], boxes: &[u32]) -> Vec<(u32, f64)> {
    let columns = city.columns();
    boxes
        .iter()
        .filter_map(|&o| {
            let parcel: u32 = names.get(o as usize)?.strip_prefix("box-")?.parse().ok()?;
            let column = parcel % columns;
            let next = column + 1 < columns && parcel + 1 < city.objects;
            Some((o, if column.is_multiple_of(2) && next || column == 0 { 1.0 } else { -1.0 }))
        })
        .collect()
}

/// Step k of the passing boxes (`passing`): each goes 1.25 a step along its way for 8 steps (10 in all, a parcel:
/// where its neighbour stands), then back for 8, and so on, with the small turn about the vertical of
/// `measured_step`. A box stays sunk in the floor; it enters its neighbour within 1 to 6 steps (the boxes keep at least
/// 1 apart and at most 7) and comes out of it.
pub fn passing_step(boxes: &[(u32, f64)], k: u32, up: Up) -> Vec<(u32, Pose)> {
    let phase = k % 16;
    let along = 1.25 * (if phase <= 8 { phase } else { 16 - phase }) as f64;
    boxes
        .iter()
        .map(|&(o, way)| {
            let turned = measured_step(o, k, up)[0].1;
            (o, Pose { q: turned.q, t: [way * along, 0.0, 0.0] })
        })
        .collect()
}

/// The view threads the view measurement takes every view on (T1.1; docs/mimari/kabuk.md "10.7").
pub const VIEW_THREADS: [usize; 6] = [1, 2, 4, 6, 10, 12];

/// The phases of a view in milliseconds: the flood, the wedges, the arrangements, the links, labels and rings, and the
/// whole view.
#[derive(Clone, Copy, Debug)]
pub struct Phases {
    pub flood: f64,
    pub wedges: f64,
    pub arrangements: f64,
    pub rest: f64,
    pub whole: f64,
}

/// A whole view, timed by its phases (`ViewThreads::times`): the whole call, the flood (until the wedges began), the
/// wedges and the arrangements.
fn timed(session: &mut Session, spec: ViewSpec) -> Result<(ViewStats, [f64; 4]), MeshError> {
    let t = Instant::now();
    let stats = session.view_until(spec, ViewPhase::Rings)?;
    let end = Instant::now();
    let times = session.view_threads().times;
    let (a, b) = times.wedges.filter(|(a, _)| *a >= t).expect("the view traced its wedges");
    let (c, d) = times.arrangements.filter(|(c, _)| *c >= b).expect("the view cut its arrangements");
    let between = |x: Instant, y: Instant| (y - x).as_secs_f64() * 1e3;
    Ok((stats, [between(t, end), between(t, a), between(a, b), between(c, d)]))
}

/// A view on the session's threads by its phases: each phase the best of `runs` views (of one if a view takes over a
/// second), the links, labels and rings what the best whole view leaves. Also the sizes of the view.
pub fn view_phases(session: &mut Session, spec: ViewSpec, runs: usize) -> Result<(ViewStats, Phases), MeshError> {
    let (stats, mut least) = timed(session, spec)?;
    for _ in 1..if least[0] > 1000.0 { 1 } else { runs } {
        let (_, times) = timed(session, spec)?;
        least = [0, 1, 2, 3].map(|k| least[k].min(times[k]));
    }
    let [whole, flood, wedges, arrangements] = least;
    Ok((stats, Phases { flood, wedges, arrangements, rest: (whole - flood - wedges - arrangements).max(0.0), whole }))
}

/// The rows of a city's camera views, one per eye and thread count (`view_phases`); the speed-ups are against the
/// first count.
pub fn view_rows(city: &City, gap: Gap, eyes: &[Eye], runs: usize, counts: &[usize]) -> Vec<String> {
    let (mut session, _, _) = load_with(city, Up::Z, gap);
    let mut rows = Vec::new();
    let name = city_name(city, gap);
    for &eye in eyes {
        let Some(spec) = eye_view(session.world(), city, eye, Up::Z) else {
            rows.push(format!("{name} | {} | the middle object is not in the mesh", eye.name()));
            continue;
        };
        let mut one: Option<Phases> = None;
        for &threads in counts {
            session.set_view_threads(threads);
            let (s, p) = match view_phases(&mut session, spec, runs) {
                Ok(x) => x,
                Err(e) => {
                    rows.push(format!("{name} | {} | {e}", eye.name()));
                    break;
                }
            };
            let first = *one.get_or_insert(p);
            rows.push(format!(
                "{name} | {} | {threads} | {:.1} | {:.2} | {:.1} | {:.1} | {:.1} | {:.2} | {:.2} | {:.0}% | {} | {} | {} | {}",
                eye.name(),
                p.whole,
                p.flood,
                p.wedges,
                p.arrangements,
                p.rest,
                first.wedges / p.wedges,
                first.whole / p.whole,
                100.0 * p.arrangements / p.whole,
                s.visible_facets,
                s.cells,
                s.flood.candidates,
                s.flood.silhouettes
            ));
        }
    }
    rows
}

/// The row of a city's draw data (docs/mimari/kabuk.md "6."): the milliseconds it takes to fill each array alone and
/// all of them (the best of 5), and the megabytes all of them take.
pub fn fill_row(city: &City, gap: Gap) -> String {
    let (session, _, _) = load_with(city, Up::Y, gap);
    let world = session.world();
    let none = Fill::NONE;
    let fills = [
        Fill { edges: true, ..none },
        Fill { marked: true, ..none },
        Fill { segments: true, ..none },
        Fill { vertices: true, ..none },
        Fill { surfaces: true, ..none },
        Fill::ALL,
    ];
    let times = fills.map(|fill| {
        let best = (0..5)
            .map(|_| {
                let t = Instant::now();
                std::hint::black_box(mesh_draw(world, fill));
                ms(t)
            })
            .fold(f64::MAX, f64::min);
        format!("{best:.2}")
    });
    let megabytes = mesh_draw(world, Fill::ALL).buffer_bytes() as f64 / 1e6;
    format!("{} | {} | {} | {megabytes:.2}", city_name(city, gap), world.mesh().tet_count(), times.join(" | "))
}

/// Prints the measurement of a setup's cities of `sizes` boxes: the steps, the views (from the four eyes; at 200 boxes,
/// the size of the source project's view measurements, each the best of 3, at the other sizes the corner and the
/// above eye of one view, T1.25), the filling of the draw
/// data, and the cells (`cells_report`) while the gap is off: a scene of cells refuses it (B-10).
pub fn core_report(setup: Setup, sizes: &[u32], counts: &[usize]) {
    println!("city | triangles | tets | bulk load ms (best of 3) | refused | step ms, median (mean) | steps | paths   ({STEPS} steps each of up to {SAMPLE} boxes spread over the city)");
    for &n in sizes {
        println!("{}", step_row(&City::boxes(setup.layout, n, 1), setup.gap));
    }
    println!(
        "city | eye | view threads | view ms | flood | wedges | arrangements | links, labels, rings | wedges speed-up | view speed-up | arrangements of the view | visible parts | cells | candidates | silhouettes   (each the best of 3 views; of 1 for a view over a second)"
    );
    for &n in sizes {
        let city = City::boxes(setup.layout, n, 1);
        let rows = if n == 200 {
            view_rows(&city, setup.gap, &Eye::ALL, 3, counts)
        } else {
            view_rows(&city, setup.gap, &[Eye::Street, Eye::Roof], 3, counts).into_iter().chain(view_rows(&city, setup.gap, &[Eye::Corner, Eye::Above], 1, counts)).collect()
        };
        for row in rows {
            println!("{row}");
        }
    }
    draw_report(setup, sizes);
    if setup.gap == Gap::Off {
        cells_report(setup, sizes);
    } else {
        println!("the cells: a scene of cells refuses the gap (B-10); --measure-envelope measures them, --measure-cells loads them without it");
    }
}

/// The milliseconds a phase of steps of the measurement of the cells may take: a phase stops at the step that passes
/// it (the cells of a sunk city run without the gap and step slowly, B-10).
const BUDGET: f64 = 20_000.0;

/// The steps `step(1)`, `step(2)` ... of a session, `steps` of them or as many as `BUDGET` allows (at least one): the
/// milliseconds of each.
fn timed_steps(session: &mut Session, steps: u32, mut step: impl FnMut(u32) -> Vec<(u32, Pose)>) -> Vec<f64> {
    let mut times = Vec::new();
    for k in 1..=steps {
        let t = Instant::now();
        let _ = session.handle(Request::SetPoses(step(k)));
        times.push(ms(t));
        if times.iter().sum::<f64>() > BUDGET {
            break;
        }
    }
    times
}

/// A median with the number of values after it when there are fewer than `STEPS`.
fn median_of(xs: &[f64], digits: usize) -> String {
    let short = if xs.len() < STEPS as usize { format!(" ({} steps)", xs.len()) } else { String::new() };
    format!("{:.digits$}{short}", median(xs))
}

/// A city loaded into cells with the gap of the setup (`setup_requests`) in a new session on the window's threads: the
/// session, the milliseconds of the load, and whether the cells refused the gap.
fn load_cells(city: &City, cells: Cells, gap: Gap) -> (Session, f64, bool) {
    // The cells carry out their orders on the window's threads (T1.8a).
    let mut session = Session::with_view_threads(city.seed, crate::pool::default_threads());
    let mut refused = false;
    let t = Instant::now();
    for request in setup_requests(city, Up::Y, cells, gap) {
        let gap = matches!(request, Request::SetGap { .. });
        refused |= session.handle(request).is_err() && gap;
    }
    (session, ms(t), refused)
}

/// The rows of a city loaded into each of the City panel's cells (T1.7d; y up, as the window loads it): the bulk load
/// (the best of 3, of 1 over 3 s); the step of the middle object and the step of `SAMPLE` boxes spread over the city in
/// one frame (`STEPS` steps each, or what `BUDGET` allows; the median), with the cells after them (T1.8b); in the city
/// loaded again, the steps of the `SAMPLE` boxes of one quarter (`crowded`; T1.8c): the first, which splits their
/// cell, and the median of `STEPS` more, with the cells after; filling every array of the draw data (the best of 3);
/// the tets of all the cells and the objects held by more than one cell. The speed-ups are against the single world's
/// row. A gap that is on is given to the single world; the cells refuse it (B-10) and the row says so.
pub fn cells_rows(city: &City, gap: Gap) -> Vec<String> {
    let mut rows = Vec::new();
    let mut single: Option<(f64, f64, f64)> = None;
    for cells in Cells::CHOICES {
        let (mut session, first, refused) = load_cells(city, cells, gap);
        let mut loads = vec![first];
        while loads.len() < 3 && first < 3000.0 {
            let (again, load, _) = load_cells(city, cells, gap);
            session = again;
            loads.push(load);
        }
        let load = loads.iter().copied().fold(f64::MAX, f64::min);
        let (names, middle): (Vec<String>, Option<u32>) = match session.sectors() {
            Some(c) => (c.ledger().objects().iter().map(|o| o.name.clone()).collect(), middle_among(c.ledger().objects(), |_| false, city)),
            None => (session.world().objects().iter().map(|o| o.name.clone()).collect(), middle_among(session.world().objects(), |o| session.world().is_removed(o), city)),
        };
        let boxes = spread(&boxes_of(names.iter().map(String::as_str)), SAMPLE);
        let one = match middle {
            Some(middle) => timed_steps(&mut session, STEPS, |k| measured_step(middle, k, Up::Y)),
            None => Vec::new(),
        };
        let many = timed_steps(&mut session, STEPS, |k| spread_step(&boxes, k, Up::Y));
        // Every array of every cell, filled on the pool with nothing kept (T1.15b).
        let draw = || match session.sectors() {
            Some(c) => sectors_draw_on(c, Fill::ALL, Some(session.view_threads().pool()), &mut KeptPieces::default()),
            None => mesh_draw(session.world(), Fill::ALL),
        };
        let fill = (0..3)
            .map(|_| {
                let t = Instant::now();
                std::hint::black_box(draw());
                ms(t)
            })
            .fold(f64::MAX, f64::min);
        let (tets, twice) = match session.sectors() {
            Some(c) => (c.tets(), c.held_twice()),
            None => (session.world().mesh().tet_count(), 0),
        };
        let spread_cells = session.sectors().map_or(1, |c| c.cells());
        // The crowd in a city loaded again: its first step splits the cell it is in (T1.8b), the rest are timed.
        let (mut session, _, _) = load_cells(city, cells, gap);
        let crowd = crowded(&city_objects(city, Up::Y), SAMPLE);
        let t = Instant::now();
        let _ = session.handle(Request::SetPoses(spread_step(&crowd, 1, Up::Y)));
        let crowd_first = ms(t);
        let first_plan = session.sectors().map_or(0.0, |c| c.carried().plan);
        let crowd_ms = timed_steps(&mut session, STEPS, |k| spread_step(&crowd, k + 1, Up::Y));
        let crowd_cells = session.sectors().map_or(1, |c| c.cells());
        let crowd_steps = median(&crowd_ms);
        // Then the crowd rests and only the middle object steps: the membranes the splits added go, one at a time.
        let _ = session.handle(Request::SetPoses(crowd.iter().map(|&o| (o, Pose::REST)).collect()));
        let (mut merges, mut quiet) = (Vec::new(), 0);
        let quiet_start = Instant::now();
        if let Some(middle) = middle {
            while quiet < 400 && ms(quiet_start) < BUDGET && session.sectors().is_some_and(|c| c.cells() > cells.count()) {
                quiet += 1;
                let t = Instant::now();
                let _ = session.handle(Request::SetPoses(measured_step(middle, quiet, Up::Y)));
                if session.sectors().is_some_and(|c| c.carried().split.is_some()) {
                    merges.push(ms(t));
                }
            }
        }
        let merged = format!("{} in {quiet} steps, {:.1}", merges.len(), merges.iter().copied().fold(0.0, f64::max));
        let (load_one, many_one, crowd_one) = *single.get_or_insert((load, median(&many), crowd_steps));
        let refused = if refused { " (the cells refused the gap)" } else { "" };
        rows.push(format!(
            "{}{refused} | {} | {load:.0} | {:.2} | {} | {} ({} boxes) | {:.2} | {spread_cells} | {:.1} ({first_plan:.2}) | {} | {:.2} | {crowd_cells} | {merged} | {fill:.1} | {tets} | {twice}",
            city_name(city, gap),
            cells.name(),
            load_one / load,
            median_of(&one, 2),
            median_of(&many, 1),
            boxes.len(),
            many_one / median(&many),
            crowd_first,
            median_of(&crowd_ms, 1),
            crowd_one / crowd_steps,
        ));
    }
    rows
}

/// Prints the measurement of the cells (`cells_rows`) in a setup's cities of `sizes` boxes.
pub fn cells_report(setup: Setup, sizes: &[u32]) {
    println!(
        "city | cells | bulk load ms (best of 3) | load speed-up | a box's step ms (median) | {SAMPLE} boxes spread over the city in one frame: step ms (median) | step speed-up | cells after | {SAMPLE} boxes in one quarter, loaded again: first step ms (the ledger's plan ms) | the next steps ms (median) | step speed-up | cells after | then the middle object steps alone: merges in steps, the longest ms | draw data ms, all (best of 3) | tets | objects in more than one cell   ({STEPS} steps each, or what {:.0} s allow)",
        BUDGET / 1e3
    );
    for &n in sizes {
        for row in cells_rows(&City::boxes(setup.layout, n, 1), setup.gap) {
            println!("{row}");
        }
    }
}

/// Prints what filling the draw data takes in a setup's cities of `sizes` boxes (y up, as the window loads them): each
/// array with the positions it names, then all of them.
pub fn draw_report(setup: Setup, sizes: &[u32]) {
    println!("city | tets | draw data ms: edges | marked faces | constraint segments | vertices | surfaces | all | all MB   (the best of 5)");
    for &n in sizes {
        println!("{}", fill_row(&City::boxes(setup.layout, n, 1), setup.gap));
    }
}

/// A load longer than this ends the measurement of the limits: a larger city would take longer still.
const LIMIT_LOAD_MS: f64 = 300_000.0;

/// The measurement of the limits of a large city (T1.31; docs/mimari/buyuk-sehir.md): each city loaded once as the
/// window loads it (y up, the gap before the objects), the size of its mesh, the steps of a few boxes spread over it,
/// the draw data the window fills at each change (every layer's: the View panel's first choices) and its largest
/// array (the GPU buffer it needs). The process's memory is measured from outside (the row says why).
pub fn limits_report(setup: Setup, sizes: &[u32]) {
    println!(
        "city | triangles | tets | vertices | load s | refused | step ms, median (of) | the window's draw data ms | MB | its largest array: which, MB   (a change in the window takes the step and the draw data)"
    );
    for &n in sizes {
        let city = City::boxes(setup.layout, n, 1);
        let (mut session, load_ms, refused) = load_with(&city, Up::Y, setup.gap);
        let world = session.world();
        let triangles: usize = world.objects().iter().map(|o| o.triangles.len()).sum();
        let (tets, vertices) = (world.mesh().tet_count(), world.mesh().vertices.len());
        let boxes = boxes_of(world.objects().iter().map(|o| o.name.as_str()));
        let t = Instant::now();
        let draw = mesh_draw(world, Fill::ALL);
        let fill_ms = ms(t);
        let arrays = [
            ("mesh positions", draw.positions.len()),
            ("edges", draw.edges.len()),
            ("marked faces", draw.marked.len()),
            ("segments", draw.segments.len()),
            ("vertex flags", draw.flags.len()),
            ("surface positions", draw.surface_positions.len()),
            ("triangles", draw.triangles.len()),
            ("surface edges", draw.surface_segments.len()),
        ];
        let (largest, words) = arrays.into_iter().max_by_key(|a| a.1).unwrap_or(("-", 0));
        let mb = |words: usize| 4.0 * words as f64 / 1e6;
        let draw_mb = draw.buffer_bytes() as f64 / 1e6;
        drop(draw);
        let mut steps = Vec::new();
        for object in spread(&boxes, 3) {
            for k in 1..=3 {
                let t = Instant::now();
                let _ = session.handle(Request::SetPoses(measured_step(object, k, Up::Y)));
                steps.push(ms(t));
            }
        }
        println!(
            "{} | {triangles} | {tets} | {vertices} | {:.1} | {refused} | {:.2} ({}) | {fill_ms:.0} | {draw_mb:.1} | {largest}, {:.1}",
            city_name(&city, setup.gap),
            load_ms / 1e3,
            median(&steps),
            steps.len(),
            mb(words)
        );
        if load_ms > LIMIT_LOAD_MS {
            println!("the load took over {:.0} s: the larger cities are left out", LIMIT_LOAD_MS / 1e3);
            break;
        }
    }
}

/// The widths of the envelope the base measurement takes by default, in world units (docs/mimari/zarf-hizi.md "2.").
pub const WIDTHS: [f64; 3] = [0.03, 0.1, 0.3];

/// The numbers of bodies the base measurement steps together.
pub const TOGETHER: [usize; 3] = [10, 50, 200];

/// The cells of the base measurement: the single world, 2 x 2 and 4 x 3.
pub const BASE_CELLS: [Cells; 3] = [Cells([1, 1]), Cells([2, 2]), Cells([4, 3])];

/// The stages of a change (`tetra::world::Stage`), `End` the last.
const STAGES: usize = Stage::End as usize + 1;

/// The stage told last and when, and the milliseconds of each stage so far.
#[derive(Default)]
struct Clock {
    last: Option<(Stage, Instant)>,
    sums: [f64; STAGES],
}

/// The milliseconds of the stages of the changes a probe was told of, summed by stage.
#[derive(Clone, Default)]
pub struct StageTimes(Arc<Mutex<Clock>>);

impl StageTimes {
    /// A probe that adds to these times: a stage lasts until the next one is told.
    pub fn probe(&self) -> Probe {
        let clock = self.0.clone();
        Box::new(move |stage| {
            let now = Instant::now();
            let mut c = clock.lock().expect("the stage times");
            if let Some((last, at)) = c.last {
                c.sums[last as usize] += (now - at).as_secs_f64() * 1e3;
            }
            c.last = (stage != Stage::End).then_some((stage, now));
        })
    }

    /// The times so far; they start again from zero.
    pub fn take(&self) -> [f64; STAGES] {
        let mut c = self.0.lock().expect("the stage times");
        c.last = None;
        std::mem::take(&mut c.sums)
    }
}

/// The steps of k bodies together in a scene of the base measurement: the motion's name, k and the steps.
type Together = (&'static str, usize, Vec<Vec<(u32, Pose)>>);

/// A scene of the base measurement: its name, its seed, its objects as the window loads them (y up for a city), the
/// steps of one body, and the steps of k bodies together by motion.
pub struct Base {
    name: String,
    seed: u64,
    objects: Vec<ObjectInput>,
    one: Vec<Vec<(u32, Pose)>>,
    together: Vec<Together>,
}

impl Base {
    /// A city (docs/mimari/zarf-hizi.md "2."): the middle box's steps (`measured_step`), and k boxes spread over the
    /// city, the k boxes nearest the middle of its first quarter (`crowded`) and the k spread boxes passing through
    /// their neighbours (`passing`), `STEPS` steps each.
    pub fn city(city: &City) -> Base {
        let objects = city_objects(city, Up::Y);
        let names: Vec<String> = objects.iter().map(|o| o.name.clone()).collect();
        let middle = middle_among(&objects, |_| false, city).expect("a city has a middle object");
        let boxes = boxes_of(names.iter().map(String::as_str));
        let steps = |step: &dyn Fn(u32) -> Vec<(u32, Pose)>| (1..=STEPS).map(step).collect::<Vec<_>>();
        let mut together = Vec::new();
        for k in TOGETHER {
            let ids = spread(&boxes, k);
            together.push(("spread", k, steps(&|s| spread_step(&ids, s, Up::Y))));
        }
        for k in TOGETHER {
            let crowd = crowded(&objects, k);
            together.push(("crowded", k, steps(&|s| spread_step(&crowd, s, Up::Y))));
        }
        for k in TOGETHER {
            let pass = passing(city, &names, &spread(&boxes, k));
            together.push(("passing", k, steps(&|s| passing_step(&pass, s, Up::Y))));
        }
        let one = steps(&|s| measured_step(middle, s, Up::Y));
        Base { name: format!("{} {}", city.layout.name(), city.objects), seed: city.seed, objects, one, together }
    }

    /// The general overlap scene (docs/mimari/zarf-hizi.md "3."): the walk of one body and of k bodies.
    pub fn clutter(c: &Clutter) -> Base {
        let together = TOGETHER.iter().map(|&k| ("walk", k, clutter_walk(c, k as u32, STEPS))).collect();
        let name = format!("clutter {} + {} large", c.bodies, c.large);
        Base { name, seed: c.seed, objects: clutter_scene(c), one: clutter_walk(c, 1, STEPS), together }
    }

    /// The scene loaded into a new single world with the gap given before the objects: the session and the
    /// milliseconds of the load.
    fn load(&self, gap: Gap) -> (Session, f64) {
        let mut session = Session::new(self.seed);
        let requests: Vec<Request> =
            [Some(Request::NewWorld { seed: self.seed }), gap_request(gap), Some(Request::AddObjects(self.objects.clone()))].into_iter().flatten().collect();
        let t = Instant::now();
        for request in requests {
            if let Ok(Done::Objects { refused, .. }) = session.handle(request) {
                assert!(refused.is_empty(), "{}: objects refused: {refused:?}", self.name);
            }
        }
        (session, ms(t))
    }
}

/// Steps a session with its probe: the milliseconds of each step, the stages of all of them, and the shells they took
/// out of the mesh.
fn probed_steps(session: &mut Session, stages: &StageTimes, steps: &[Vec<(u32, Pose)>]) -> (Vec<f64>, [f64; STAGES], usize) {
    let (mut times, mut sum, mut lifted) = (Vec::new(), [0.0; STAGES], 0);
    for step in steps {
        stages.take();
        let t = Instant::now();
        let _ = session.handle(Request::SetPoses(step.clone()));
        times.push(ms(t));
        for (s, x) in sum.iter_mut().zip(stages.take()) {
            *s += x;
        }
        lifted += session.world().gap_lifted().len();
    }
    (times, sum, lifted)
}

/// The stages of a step in a row: each the mean of the steps, without `End`.
fn stages_text(sum: &[f64; STAGES], steps: usize) -> String {
    sum[..STAGES - 1].iter().map(|x| format!("{:.3}", x / steps.max(1) as f64)).collect::<Vec<_>>().join(" | ")
}

/// The rows of a scene of the base measurement at a width of the envelope (single world; docs/mimari/zarf-hizi.md
/// "4."): the load (the best of 3, of 1 over 3 s); one body's steps by their stages; filling the draw data (the best of
/// 3) and its megabytes; then a row per motion and k with the steps of k bodies together, the moved bodies put back at
/// rest between the motions (not timed).
pub fn base_rows(base: &Base, w: f64) -> (String, Vec<String>) {
    let gap = Gap::Envelope(w);
    let (mut session, first) = base.load(gap);
    let mut loads = vec![first];
    while loads.len() < 3 && first < 3000.0 {
        let (again, load) = base.load(gap);
        session = again;
        loads.push(load);
    }
    let load = loads.iter().copied().fold(f64::MAX, f64::min);
    let world = session.world();
    let triangles: usize = base.objects.iter().map(|o| o.triangles.len()).sum();
    let (tets, gapped, out) = (world.mesh().tet_count(), world.gapped().len(), world.unmeshed().len());
    let stages = StageTimes::default();
    session.set_probe(Some(stages.probe()));
    let (one, sum, lifted) = probed_steps(&mut session, &stages, &base.one);
    let fill = (0..3)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(mesh_draw(session.world(), Fill::ALL));
            ms(t)
        })
        .fold(f64::MAX, f64::min);
    let megabytes = mesh_draw(session.world(), Fill::ALL).buffer_bytes() as f64 / 1e6;
    let row = format!(
        "{} | {w} | {triangles} | {tets} | {gapped} | {out} | {load:.0} | {:.2} ({:.2}) | {:.1} | {} | {fill:.1} | {megabytes:.1}",
        base.name,
        median(&one),
        mean(&one),
        lifted as f64 / one.len() as f64,
        stages_text(&sum, one.len())
    );
    let mut rows = Vec::new();
    for (motion, k, steps) in &base.together {
        let (times, sum, lifted) = probed_steps(&mut session, &stages, steps);
        rows.push(format!(
            "{} | {w} | {motion} | {k} | {:.1} ({:.1}) | {:.1} | {}",
            base.name,
            median(&times),
            mean(&times),
            lifted as f64 / times.len() as f64,
            stages_text(&sum, times.len())
        ));
        let mut moved: Vec<u32> = steps.iter().flatten().map(|&(o, _)| o).collect();
        moved.sort_unstable();
        moved.dedup();
        let _ = session.handle(Request::SetPoses(moved.into_iter().map(|o| (o, Pose::REST)).collect()));
    }
    (row, rows)
}

/// A scene of the base measurement loaded into cells (`Cells::split` of the box of its objects, with the viewer's
/// distances and balance) with the gap given before the objects; the single world for one cell: the session, the
/// milliseconds of the load, and whether the cells refused the gap.
fn base_in_cells(base: &Base, cells: Cells, gap: Gap) -> (Session, f64, bool) {
    base_in_cells_on(base, cells, gap, crate::pool::default_threads())
}

/// `base_in_cells` on a session of `threads` threads.
fn base_in_cells_on(base: &Base, cells: Cells, gap: Gap, threads: usize) -> (Session, f64, bool) {
    let mut requests = if cells.count() == 1 {
        vec![Request::NewWorld { seed: base.seed }]
    } else {
        let frame = frame_of(&base.objects);
        let split = cells.split(frame, Up::Y);
        vec![Request::NewSectors { seed: base.seed, frame, split, entry: CELL_ENTRY, exit: CELL_EXIT, balance: Balance::STEPS }]
    };
    requests.extend(gap_request(gap));
    requests.push(Request::AddObjects(base.objects.clone()));
    let mut session = Session::with_view_threads(base.seed, threads);
    let mut refused = false;
    let t = Instant::now();
    for request in requests {
        let gap = matches!(request, Request::SetGap { .. });
        refused |= session.handle(request).is_err() && gap;
    }
    (session, ms(t), refused)
}

/// The rows of a scene of the base measurement in the cells (`BASE_CELLS`; T1.14), the gap given before the objects.
/// Each row: the load; one body's steps; the steps of k bodies together by the scene's first motion (spread over the
/// city, the clutter's walk), in the scene loaded again for each k; the tets of all the cells and the objects in more
/// than one cell. A phase of steps stops at `BUDGET`.
pub fn base_cells_rows(base: &Base, gap: Gap) -> Vec<String> {
    let mut rows = Vec::new();
    let first = base.together.first().map(|t| t.0);
    for cells in BASE_CELLS {
        let (mut session, load, refused) = base_in_cells(base, cells, gap);
        let (tets, twice) = match session.sectors() {
            Some(c) => (c.tets(), c.held_twice()),
            None => (session.world().mesh().tet_count(), 0),
        };
        let one = timed_steps(&mut session, base.one.len() as u32, |k| base.one[k as usize - 1].clone());
        let mut together = Vec::new();
        for (_, _, steps) in base.together.iter().filter(|t| Some(t.0) == first) {
            let (mut session, _, _) = base_in_cells(base, cells, gap);
            together.push(median_of(&timed_steps(&mut session, steps.len() as u32, |k| steps[k as usize - 1].clone()), 1));
        }
        rows.push(format!(
            "{}{} | {} | {} | {load:.0} | {} | {} | {tets} | {twice}",
            base.name,
            gap_name(gap),
            cells.name(),
            if gap == Gap::Off {
                "off"
            } else if refused {
                "refused"
            } else {
                "on"
            },
            median_of(&one, 2),
            together.join(" | ")
        ));
    }
    rows
}

/// Prints the base measurement of the envelope (T1.13; docs/mimari/zarf-hizi.md "4."): cities of the layout of `sizes`
/// boxes and the general overlap scene (`Clutter::MEASURED`, if `clutter`) at each width of `widths` in a single world
/// (`base_rows`); for the cities of at most 200 boxes, the gap given after the load (without the gap, then the gap: the
/// Motion panel's choice after a city loaded without it, and the window's order before T1.29; B-11); and the cities of `cells_at` boxes, and the general overlap scene with them, in the cells (`base_cells_rows`,
/// w = 0.1).
pub fn envelope_report(layout: CityLayout, sizes: &[u32], widths: &[f64], cells_at: &[u32], clutter: bool) {
    let stage_names = "prepare | holds and comparison | removal | change | build | placement | points";
    println!(
        "scene | w | triangles | tets | objects with a gap | out of the mesh | load ms (best of 3) | a body's step ms, median (mean) | shells out a step | stages ms a step: {stage_names} | draw data ms (best of 3) | draw MB   ({STEPS} steps; y up)"
    );
    let mut scenes: Vec<Base> = sizes.iter().map(|&n| Base::city(&City::boxes(layout, n, 1))).collect();
    if clutter {
        scenes.push(Base::clutter(&Clutter::MEASURED));
    }
    let mut together = Vec::new();
    for base in &scenes {
        for &w in widths {
            let (row, rows) = base_rows(base, w);
            println!("{row}");
            together.extend(rows);
        }
    }
    println!("scene | w | motion | bodies | step ms, median (mean) | shells out a step | stages ms a step: {stage_names}   ({STEPS} steps)");
    for row in together {
        println!("{row}");
    }
    for &n in sizes.iter().filter(|&&n| n <= 200) {
        let city = City::boxes(layout, n, 1);
        let (mut session, load, _) = load_with(&city, Up::Y, Gap::Off);
        let t = Instant::now();
        let _ = session.handle(gap_request(Setup::STANDARD.gap).expect("the standard gap is on"));
        println!("{}: the gap after the load: the load without the gap {load:.0} ms, then the gap{} {:.0} ms", city_name(&city, Gap::Off), gap_name(Setup::STANDARD.gap), ms(t));
    }
    if !cells_at.is_empty() {
        let k = TOGETHER.map(|k| format!("{k} bodies")).join(" | ");
        println!("scene | cells | gap | load ms | a body's step ms (median) | step ms (median) of {k} together (spread, or the walk) | tets | objects in more than one cell   ({STEPS} steps, or what {:.0} s allow)", BUDGET / 1e3);
        let mut bases: Vec<Base> = cells_at.iter().map(|&n| Base::city(&City::boxes(layout, n, 1))).collect();
        if clutter {
            bases.push(Base::clutter(&Clutter::MEASURED));
        }
        for base in &bases {
            for row in base_cells_rows(base, Setup::STANDARD.gap) {
                println!("{row}");
            }
        }
    }
}

/// The measurement of T1.17 (K36; docs/mimari/zarf-compute.md "6."): the standard scene (200 boxes, w = 0.1) and the
/// general overlap scene, the gap given before the objects, in a single world and in 2 x 2 cells on `threads` threads.
/// Each row: one body's step, and the frame of k bodies together (200 spread boxes; 50 bodies of the walk), each in the
/// scene loaded anew, the medians of their steps; in the single world the stages of that frame that build shells, a
/// step's mean: the shells after the change, and the holds with the shells built beside it to compare.
pub fn shells_report(threads: usize) {
    println!("scene | cells | threads | a body's step ms (median) | k | the frame of k bodies ms (median) | build ms a step | holds and comparison ms a step   ({STEPS} steps)");
    let city = Base::city(&City::boxes(CityLayout::Sunk, 200, 1));
    let clutter = Base::clutter(&Clutter::MEASURED);
    for (base, motion, k) in [(&city, "spread", 200), (&clutter, "walk", 50)] {
        let steps = &base.together.iter().find(|t| t.0 == motion && t.1 == k).expect("a motion of the base measurement").2;
        for cells in [Cells([1, 1]), Cells([2, 2])] {
            let load = || {
                let (session, _, refused) = base_in_cells_on(base, cells, Setup::STANDARD.gap, threads);
                assert!(!refused, "{}: the cells refused the envelope", base.name);
                session
            };
            let mut session = load();
            let one = timed_steps(&mut session, base.one.len() as u32, |s| base.one[s as usize - 1].clone());
            let mut session = load();
            let stages = StageTimes::default();
            session.set_probe(Some(stages.probe()));
            let frame = timed_steps(&mut session, steps.len() as u32, |s| steps[s as usize - 1].clone());
            let sums = stages.take();
            let stage = |s: Stage| if cells.count() == 1 { format!("{:.2}", sums[s as usize] / frame.len() as f64) } else { "-".to_string() };
            println!(
                "{}{} | {} | {threads} | {} | {k} | {} | {} | {}",
                base.name,
                gap_name(Setup::STANDARD.gap),
                cells.name(),
                median_of(&one, 2),
                median_of(&frame, 1),
                stage(Stage::Build),
                stage(Stage::Holds)
            );
        }
    }
}

/// The mesh operations of this thread so far (`tetra::ops::set_op_probe`): the milliseconds of their plans and of their
/// writes, their number, and the part told last with its time.
#[derive(Default)]
struct OpClock {
    last: Option<(OpPart, Instant)>,
    plan: f64,
    write: f64,
    ops: u64,
}

thread_local! {
    static OP_CLOCK: RefCell<OpClock> = RefCell::default();
}

/// The probe of the mesh operations: a part lasts until the next one is told.
fn op_tick(part: OpPart) {
    let now = Instant::now();
    OP_CLOCK.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((last, at)) = c.last {
            let ms = (now - at).as_secs_f64() * 1e3;
            match last {
                OpPart::Plan => c.plan += ms,
                OpPart::Write => c.write += ms,
                OpPart::Done => {}
            }
        }
        if part == OpPart::Done {
            c.ops += 1;
            c.last = None;
        } else {
            c.last = Some((part, now));
        }
    });
}

/// The measurement of T1.19 (K36; docs/mimari/ag-yazimi.md "2."): the standard scene (200 boxes, w = 0.1) in a single
/// world on one thread, its 200 boxes spread over the city stepping together, `STEPS` steps. A step's mean
/// milliseconds: the step, the stages of the core's probe (`tetra::world::Stage`) and, within the steps, the mesh
/// operations' plans (they read the mesh) and writes, and their number. The rest of the removal, the change and the
/// placement (walks, searches and decisions between the operations) reads the mesh too. The probe's clock costs a
/// little of each operation.
pub fn plans_report() {
    let base = Base::city(&City::boxes(CityLayout::Sunk, 200, 1));
    let steps = &base.together.iter().find(|t| t.0 == "spread" && t.1 == 200).expect("200 spread boxes").2;
    let (mut session, _, refused) = base_in_cells_on(&base, Cells([1, 1]), Setup::STANDARD.gap, 1);
    assert!(!refused);
    let stages = StageTimes::default();
    session.set_probe(Some(stages.probe()));
    set_op_probe(Some(op_tick));
    OP_CLOCK.with(|c| *c.borrow_mut() = OpClock::default());
    stages.take();
    let times = timed_steps(&mut session, steps.len() as u32, |s| steps[s as usize - 1].clone());
    set_op_probe(None);
    let sums = stages.take();
    let n = times.len() as f64;
    let (plan, write, ops) = OP_CLOCK.with(|c| {
        let c = c.borrow();
        (c.plan / n, c.write / n, c.ops as f64 / n)
    });
    let stage = |s: Stage| sums[s as usize] / n;
    let writing = stage(Stage::Removal) + stage(Stage::Change) + stage(Stage::Placement);
    println!("scene | step ms | prepare | holds | removal | change | build | placement | points | mesh operations a step | their plans ms | their writes ms | the rest of removal, change and placement ms   (a step's mean of {} steps)", times.len());
    println!(
        "{}{} 200 spread | {:.1} | {:.2} | {:.2} | {:.1} | {:.1} | {:.1} | {:.1} | {:.2} | {ops:.0} | {plan:.1} | {write:.1} | {:.1}",
        base.name,
        gap_name(Setup::STANDARD.gap),
        mean(&times),
        stage(Stage::Prepare),
        stage(Stage::Holds),
        stage(Stage::Removal),
        stage(Stage::Change),
        stage(Stage::Build),
        stage(Stage::Placement),
        stage(Stage::Points),
        writing - plan - write
    );
}

/// The measurement of T1.22c (K36; docs/mimari/ag-yazimi.md "3.6", "3.7"): the standard scene's 200 spread boxes
/// stepping together in a single world, the gap given before the objects; each row in the scene loaded anew. The units
/// of the mesh's writing run on the mesh on one thread, on the mesh on `threads` threads (the shells built on them,
/// T1.17), and on layers on `threads` threads: the step (median), and of the units a step ran on layers those that ran
/// again because a unit before them wrote what they read, and those that took what the units before them left.
pub fn writes_report(threads: usize) {
    let base = Base::city(&City::boxes(CityLayout::Sunk, 200, 1));
    let steps = &base.together.iter().find(|t| t.0 == "spread" && t.1 == 200).expect("200 spread boxes").2;
    println!("scene | threads | units on layers | step ms (median) | units a step on layers | ran again | late   ({} steps)", steps.len());
    for (n, layers) in [(1, false), (threads, false), (threads, true)] {
        let (mut session, _, refused) = base_in_cells_on(&base, Cells([1, 1]), Setup::STANDARD.gap, n);
        assert!(!refused);
        session.set_write_work(layers);
        let before = session.world().write_counts();
        let times = timed_steps(&mut session, steps.len() as u32, |s| steps[s as usize - 1].clone());
        let after = session.world().write_counts();
        let per = |x: u64| format!("{:.1}", x as f64 / times.len() as f64);
        println!(
            "{}{} 200 spread | {n} | {} | {} | {} | {} | {}",
            base.name,
            gap_name(Setup::STANDARD.gap),
            if layers { "yes" } else { "no" },
            median_of(&times, 1),
            per(after.units - before.units),
            per(after.again - before.again),
            per(after.late - before.late)
        );
    }
}

/// The milliseconds of the units of the gap mode's writing a unit probe was told of (`tetra::world::UnitPart`), by
/// object: of its shells' removals and of their placements; and the unit told last with its time.
#[derive(Default)]
struct ShellClock {
    last: Option<(UnitPart, Instant)>,
    lift: BTreeMap<u32, f64>,
    place: BTreeMap<u32, f64>,
}

/// The milliseconds of the shells' removals and placements a unit probe was told of, by object (`ShellClock`).
#[derive(Clone, Default)]
struct ShellTimes(Arc<Mutex<ShellClock>>);

impl ShellTimes {
    /// A probe that adds to these times: a unit lasts until its end is told.
    fn probe(&self) -> UnitProbe {
        let clock = self.0.clone();
        Box::new(move |part| {
            let now = Instant::now();
            let mut c = clock.lock().expect("the shell times");
            if let Some((last, at)) = c.last.take() {
                let ms = (now - at).as_secs_f64() * 1e3;
                match last {
                    UnitPart::Lift(x) => *c.lift.entry(x).or_default() += ms,
                    UnitPart::Place(x) | UnitPart::Move(x) => *c.place.entry(x).or_default() += ms,
                    UnitPart::Done => {}
                }
            }
            c.last = (part != UnitPart::Done).then_some((part, now));
        })
    }

    /// The times so far, the removals' and the placements' by object; they start again from none.
    fn take(&self) -> (BTreeMap<u32, f64>, BTreeMap<u32, f64>) {
        let mut c = self.0.lock().expect("the shell times");
        c.last = None;
        (std::mem::take(&mut c.lift), std::mem::take(&mut c.place))
    }
}

/// The triangles of a shell by the facet of the object's posed surface `whole` each lies in (the facet of its input
/// triangle; docs/mimari/yerinde-tasima.md "5.4"), each as its points from the least on, keeping its turn; sorted.
fn shell_by_facet(whole: &Surface, shell: &Surface) -> Vec<Vec<[Point; 3]>> {
    let facet_of: BTreeMap<u32, u32> = whole.input_triangle.iter().copied().zip(whole.facet_of.iter().copied()).collect();
    let mut by = vec![Vec::new(); whole.facets.len()];
    for (t, triangle) in shell.triangles.iter().enumerate() {
        let p = triangle.map(|v| shell.vertices[v as usize]);
        let k = (0..3).min_by_key(|&i| p[i]).expect("a triangle has corners");
        by[facet_of[&shell.input_triangle[t]] as usize].push([p[k], p[(k + 1) % 3], p[(k + 2) % 3]]);
    }
    for b in &mut by {
        b.sort_unstable();
    }
    by
}

/// What the steps of a motion did with the shells (`beside_run`), summed over the steps.
#[derive(Default)]
struct Beside {
    steps: usize,
    step: f64,
    /// The moved objects' shells: their units and the milliseconds of their removals and placements.
    own: (usize, f64, f64),
    /// The shells beside the step (of objects not moved, out of the mesh before it and placed again after it): their
    /// units and the milliseconds of their removals and placements, and the most one took with its object.
    beside: (usize, f64, f64),
    most: (f64, u32),
    /// The other units (of an object whose state changed): their number and milliseconds.
    other: (usize, f64),
    /// Of the shells beside: their facets and those changed; the triangles of their shells after the step and those in
    /// the changed facets; the same of their shells before it.
    facets: (usize, usize),
    after: (usize, usize),
    before: (usize, usize),
    /// The bound of the saving shell by shell: each shell's removal times the share of its triangles before the step in
    /// the facets that did not change, its placement times that of its triangles after it.
    own_bound: f64,
    /// The shells by their parts (T1.26b; `World::shell_part_counts`): partly taken out, placed by their parts, placed
    /// whole after all.
    parts: ShellPartCounts,
}

/// One run of a motion in a scene of the base measurement loaded anew with the standard gap (single world; T1.26a):
/// each step timed with the core's two probes, the stages and the shells' units, and the shells beside it compared
/// facet by facet with those they replaced (not timed). Returns the sums and the stages' milliseconds.
fn beside_run(base: &Base, steps: &[Vec<(u32, Pose)>]) -> (Beside, [f64; STAGES]) {
    let (mut session, _) = base.load(Setup::STANDARD.gap);
    let stages = StageTimes::default();
    let shells = ShellTimes::default();
    session.set_probe(Some(stages.probe()));
    session.set_unit_probe(Some(shells.probe()));
    let (mut b, mut sums) = (Beside::default(), [0.0; STAGES]);
    for step in steps {
        let world = session.world();
        let before: BTreeMap<u32, Surface> = world.gapped().into_iter().map(|x| (x, world.representation(x).clone())).collect();
        stages.take();
        shells.take();
        let t = Instant::now();
        let _ = session.handle(Request::SetPoses(step.clone()));
        b.step += ms(t);
        b.steps += 1;
        for (s, x) in sums.iter_mut().zip(stages.take()) {
            *s += x;
        }
        let (lift, place) = shells.take();
        let world = session.world();
        b.parts = world.shell_part_counts();
        let after: BTreeSet<u32> = world.gapped().into_iter().collect();
        let moved: BTreeSet<u32> = step.iter().map(|&(o, _)| o).collect();
        for x in lift.keys().chain(place.keys()).copied().collect::<BTreeSet<u32>>() {
            let (l, p) = (lift.get(&x).copied(), place.get(&x).copied());
            if moved.contains(&x) {
                b.own.0 += 1;
                b.own.1 += l.unwrap_or(0.0);
                b.own.2 += p.unwrap_or(0.0);
                continue;
            }
            let (Some(l), Some(p), Some(old), true) = (l, p, before.get(&x), after.contains(&x)) else {
                b.other.0 += 1;
                b.other.1 += l.unwrap_or(0.0) + p.unwrap_or(0.0);
                continue;
            };
            b.beside.0 += 1;
            b.beside.1 += l;
            b.beside.2 += p;
            if l + p > b.most.0 {
                b.most = (l + p, x);
            }
            let whole = world.prepared()[x as usize].surface.as_deref().expect("a held object has a surface");
            let (was, now) = (shell_by_facet(whole, old), shell_by_facet(whole, world.representation(x)));
            // A facet without a triangle of either shell is no part of either (the count of "5.4").
            let (mut changed_after, mut changed_before) = (0, 0);
            for (f, g) in was.iter().zip(&now).filter(|(f, g)| !f.is_empty() || !g.is_empty()) {
                b.facets.0 += 1;
                if f != g {
                    b.facets.1 += 1;
                    changed_after += g.len();
                    changed_before += f.len();
                }
            }
            let (all_after, all_before) = (now.iter().map(Vec::len).sum::<usize>(), was.iter().map(Vec::len).sum::<usize>());
            b.after.0 += all_after;
            b.after.1 += changed_after;
            b.before.0 += all_before;
            b.before.1 += changed_before;
            // The shell's own bound: its removal by the triangles kept of the shell before, its placement by those of
            // the shell after.
            let kept = |all: usize, changed: usize| if all == 0 { 0.0 } else { 1.0 - changed as f64 / all as f64 };
            b.own_bound += l * kept(all_before, changed_before) + p * kept(all_after, changed_after);
        }
    }
    (b, sums)
}

/// A motion of the measurement of T1.26a: its scene, its name and its steps in the scene loaded.
type BesideMotion<'a> = (&'a Base, String, Box<dyn Fn(&Session) -> Vec<Vec<(u32, Pose)>> + 'a>);

/// One run of a motion in a scene of the base measurement loaded anew into 2 x 2 cells with the standard gap (T1.26b):
/// the steps, their mean milliseconds, and the shells the cell worlds took out of their meshes and placed again, a
/// step's mean over all the cells (`World::gap_lifted`), and the cells' counts of the shells by their parts.
fn beside_cells_run(base: &Base, steps: &[Vec<(u32, Pose)>]) -> (usize, f64, f64, ShellPartCounts) {
    let (mut session, _, refused) = base_in_cells(base, Cells([2, 2]), Setup::STANDARD.gap);
    assert!(!refused, "{}: the cells refused the envelope", base.name);
    let (mut step, mut lifted) = (0.0, 0);
    for poses in steps {
        let t = Instant::now();
        let _ = session.handle(Request::SetPoses(poses.clone()));
        step += ms(t);
        lifted += session.sectors().expect("a session of cells").worlds().iter().map(|w| w.gap_lifted().len()).sum::<usize>();
    }
    let n = steps.len().max(1) as f64;
    let parts = session.sectors().expect("a session of cells").worlds().iter().map(|w| w.shell_part_counts()).fold(ShellPartCounts::default(), |a, c| ShellPartCounts {
        lifted: a.lifted + c.lifted,
        placed: a.placed + c.placed,
        whole: a.whole + c.whole,
    });
    (steps.len(), step / n, lifted as f64 / n, parts)
}

/// The measurement of T1.26a (K36, K48; docs/mimari/yerinde-tasima.md "5.5"): in a single world, the gap given before
/// the objects (the standard w = 0.1), one run of each motion of "5.1" that rewrites the shells beside it: the
/// standard scene's middle box along the circle of "Oynat" (40 frames) and its 10 passing boxes (16 steps), the
/// general overlap scene's walk of 10 and of 50 bodies (8 steps). A step's mean milliseconds: the step, the stages of
/// the core's probe, and by the units of the gap mode's writing (`World::set_unit_probe`) the shells of the moved
/// objects and the shells beside the step (out of the mesh before it, placed again after it), their removals and
/// placements, a shell's mean and the most one took; the other units. Of the shells beside, the facets that changed
/// (the triangles of a facet of the object's posed surface not the same before and after the step; a facet without a
/// triangle of either shell is not counted) and the triangles of the shells in them, after the step and before it;
/// the bound of what a shell placed by facet would save, a calculation, and its share of the step: the shells
/// beside's milliseconds times the share of the triangles after the step in the facets that did not change, and the
/// same shell by shell (its removal by its triangles before the step, its placement by those after it). Then the same
/// motions in 2 x 2 cells (T1.26b; K36, K50): a step's mean milliseconds and the shells the cells rewrote.
pub fn neighbours_report() {
    let city = City::boxes(CityLayout::Sunk, 200, 1);
    let standard = Base::city(&city);
    let names: Vec<String> = standard.objects.iter().map(|o| o.name.clone()).collect();
    let middle = middle_among(&standard.objects, |_| false, &city).expect("a city has a middle object");
    let pass = passing(&city, &names, &spread(&boxes_of(names.iter().map(String::as_str)), 10));
    let clutter = Base::clutter(&Clutter::MEASURED);
    let motions: Vec<BesideMotion> = vec![
        (
            &standard,
            format!("\"Oynat\" of {} ({middle})", names[middle as usize]),
            Box::new(|session: &Session| {
                let circle = Circle::new(session.world(), middle, REST).expect("a loaded world has a mapping");
                (1..=40).map(|k| vec![(middle, pose_of(&circle.at(k)))]).collect()
            }),
        ),
        (&standard, "10 passing".into(), Box::new(|_: &Session| (1..=16).map(|k| passing_step(&pass, k, Up::Y)).collect())),
        (&clutter, "walk of 10".into(), Box::new(|_: &Session| clutter_walk(&Clutter::MEASURED, 10, 8))),
        (&clutter, "walk of 50".into(), Box::new(|_: &Session| clutter_walk(&Clutter::MEASURED, 50, 8))),
    ];
    println!(
        "scene | motion | steps | step ms | stages ms: removal | change | build | placement | moved shells | their removal ms | placement ms | shells beside | their removal ms | placement ms | a shell beside ms (mean, most, its object) | other units, ms | shells beside: facets changed | triangles in them after the step | before it | bound of the saving ms, of the step | shell by shell | by parts: out, placed, whole   (a step's mean; by parts: in all)"
    );
    let mut runs = Vec::new();
    for (base, name, steps) in &motions {
        // The steps of a motion come from the scene loaded in a single world; the cells take the same ones.
        let steps = steps(&base.load(Setup::STANDARD.gap).0);
        let (b, sums) = beside_run(base, &steps);
        runs.push((*base, name, steps));
        let n = b.steps.max(1) as f64;
        let per = |x: f64| format!("{:.2}", x / n);
        let share = |(all, part): (usize, usize)| format!("{part} / {all} ({:.0}%)", 100.0 * part as f64 / all.max(1) as f64);
        let beside_ms = (b.beside.1 + b.beside.2) / n;
        let kept = 1.0 - b.after.1 as f64 / b.after.0.max(1) as f64;
        println!(
            "{}{} | {name} | {} | {:.2} | {} | {} | {} | {} | {:.1} | {} | {} | {:.2} | {} | {} | {:.2}, {:.2}, {} | {:.1}, {} | {} | {} | {} | {:.2}, {:.0}% | {:.2}, {:.0}% | {}, {}, {}",
            base.name,
            gap_name(Setup::STANDARD.gap),
            b.steps,
            b.step / n,
            per(sums[Stage::Removal as usize]),
            per(sums[Stage::Change as usize]),
            per(sums[Stage::Build as usize]),
            per(sums[Stage::Placement as usize]),
            b.own.0 as f64 / n,
            per(b.own.1),
            per(b.own.2),
            b.beside.0 as f64 / n,
            per(b.beside.1),
            per(b.beside.2),
            (b.beside.1 + b.beside.2) / b.beside.0.max(1) as f64,
            b.most.0,
            base.objects[b.most.1 as usize].name,
            b.other.0 as f64 / n,
            per(b.other.1),
            share(b.facets),
            share(b.after),
            share(b.before),
            beside_ms * kept,
            100.0 * beside_ms * kept / (b.step / n),
            b.own_bound / n,
            100.0 * b.own_bound / b.step,
            b.parts.lifted,
            b.parts.placed,
            b.parts.whole
        );
    }
    println!("scene | motion | cells | steps | step ms | shells rewritten in all the cells | by parts: out, placed, whole   (a step's mean; by parts: in all)");
    for (base, name, steps) in runs {
        let (n, step, lifted, parts) = beside_cells_run(base, &steps);
        println!("{}{} | {name} | 2x2 | {n} | {step:.2} | {lifted:.1} | {}, {}, {}", base.name, gap_name(Setup::STANDARD.gap), parts.lifted, parts.placed, parts.whole);
    }
}

/// The parts of a view the measurement of T1.25 sums (`tetra::visibility::ViewPart`), by index (`part_index`).
const VIEW_PARTS: [&str; 21] = [
    "spread",
    "cover setup",
    "cover units",
    "silhouettes",
    "index",
    "wedges",
    "traces",
    "arrangements",
    "setup",
    "frustum",
    "touch",
    "regions",
    "cut",
    "conform",
    "sources",
    "cells",
    "gather",
    "links",
    "labels",
    "witnesses",
    "rings",
];

/// The index of a part among `VIEW_PARTS`: a wedge counts to the wedges, an arrangement's ends to the arrangements;
/// None for the end of the view.
fn part_index(part: ViewPart) -> Option<usize> {
    Some(match part {
        ViewPart::Spread => 0,
        ViewPart::CoverSetup => 1,
        ViewPart::CoverUnits | ViewPart::Cover => 2,
        ViewPart::Silhouettes => 3,
        ViewPart::Index => 4,
        ViewPart::Wedges | ViewPart::Wedge => 5,
        ViewPart::Traces => 6,
        ViewPart::Arrangements | ViewPart::Arrangement { .. } | ViewPart::Arranged { .. } => 7,
        ViewPart::Setup => 8,
        ViewPart::Frustum => 9,
        ViewPart::Touch => 10,
        ViewPart::Regions => 11,
        ViewPart::Cut => 12,
        ViewPart::Conform => 13,
        ViewPart::Sources => 14,
        ViewPart::Cells => 15,
        ViewPart::Gather => 16,
        ViewPart::Link { .. } => 17,
        ViewPart::Labels => 18,
        ViewPart::Witnesses => 19,
        ViewPart::Ring { .. } => 20,
        ViewPart::Done => return None,
    })
}

/// An arrangement of a view as the probe saw it: its facet, triangles and groups (traces and runs), its pieces, points,
/// lines and split lines, and the milliseconds of its parts.
#[derive(Clone, Debug, Default)]
struct UnitClock {
    facet: u32,
    triangles: u32,
    groups: u32,
    pieces: u32,
    points: u32,
    lines: u32,
    splits: u32,
    parts: [f64; VIEW_PARTS.len()],
}

impl UnitClock {
    fn total(&self) -> f64 {
        self.parts.iter().sum()
    }
}

/// The parts of the views of this thread so far (`tetra::visibility::set_view_probe`): the part told last with its time,
/// the milliseconds by part, the arrangements, the wedges, and the joins and rings by facet.
#[derive(Default)]
struct ViewClock {
    last: Option<(ViewPart, Instant)>,
    sums: [f64; VIEW_PARTS.len()],
    open: Option<UnitClock>,
    units: Vec<UnitClock>,
    wedges: Vec<f64>,
    covers: Vec<f64>,
    links: BTreeMap<u32, f64>,
    rings: BTreeMap<u32, f64>,
}

thread_local! {
    static VIEW_CLOCK: RefCell<ViewClock> = RefCell::default();
}

/// The probe of the views: a part lasts until the next one is told.
fn view_tick(part: ViewPart) {
    let now = Instant::now();
    VIEW_CLOCK.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((last, at)) = c.last {
            let ms = (now - at).as_secs_f64() * 1e3;
            let k = part_index(last).expect("the end is never the last part");
            c.sums[k] += ms;
            if let Some(unit) = &mut c.open {
                unit.parts[k] += ms;
            }
            match last {
                ViewPart::Wedge => c.wedges.push(ms),
                ViewPart::Cover => c.covers.push(ms),
                ViewPart::Link { facet } => *c.links.entry(facet).or_default() += ms,
                ViewPart::Ring { facet } => *c.rings.entry(facet).or_default() += ms,
                _ => {}
            }
        }
        match part {
            ViewPart::Arrangement { facet, triangles, groups } => c.open = Some(UnitClock { facet, triangles, groups, ..UnitClock::default() }),
            ViewPart::Arranged { pieces, points, lines, splits } => {
                if let Some(unit) = c.open.take() {
                    c.units.push(UnitClock { pieces, points, lines, splits, ..unit });
                }
            }
            _ => {}
        }
        c.last = (part != ViewPart::Done).then_some((part, now));
    });
}

/// One view of the session with the probe on the calling thread: its milliseconds, its sizes and the probe's clock.
fn probed_view(session: &mut Session, spec: ViewSpec) -> Result<(f64, ViewStats, ViewClock), MeshError> {
    VIEW_CLOCK.with(|c| *c.borrow_mut() = ViewClock::default());
    set_view_probe(Some(view_tick));
    let t = Instant::now();
    let stats = session.view_until(spec, ViewPhase::Rings);
    let whole = ms(t);
    set_view_probe(None);
    Ok((whole, stats?, VIEW_CLOCK.with(|c| std::mem::take(&mut *c.borrow_mut()))))
}

/// The camera of a cube corner looking at the cube's centre (a vertical angle of 45 degrees, an aspect of 16:9): the
/// eyes of the general scene (K32; docs/mimari/gorus-evreleri.md).
fn corner_view(session: &Session, corner: u32) -> ViewSpec {
    let at = session.world().mesh().pos(corner).to_f64();
    let look = [0, 1, 2].map(|k| S as f64 / 2.0 - at[k]);
    let m = look.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    let up = if look[2].abs() >= 0.9 * m { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    ViewSpec { eye: tetra::visibility::Eye::Vertex(corner), look, up, angle: std::f64::consts::PI / 4.0, aspect: 16.0 / 9.0 }
}

/// The rows of a view of the measurement of T1.25: on `threads` threads its phases (`view_phases`) and the cover's
/// units; on one thread with the probe its parts, each the best of `runs` views (of one for a view over a second); the
/// largest arrangement with its sizes and parts, the longest wedge, and the facets whose joins and rings took longest.
fn view_parts_rows(session: &mut Session, name: &str, spec: ViewSpec, runs: usize, threads: usize) -> Result<[String; 3], MeshError> {
    session.set_view_threads(threads);
    let (stats, phases) = view_phases(session, spec, runs)?;
    let covers = session.view_threads().times.covers.map_or(0.0, |(a, b)| (b - a).as_secs_f64() * 1e3);
    session.set_view_threads(1);
    let (mut whole, one, mut clock) = probed_view(session, spec)?;
    assert_eq!(one, stats, "{name}: the view on one thread with the probe is the view on {threads}");
    for _ in 1..if whole > 1000.0 { 1 } else { runs } {
        let (w, _, again) = probed_view(session, spec)?;
        whole = whole.min(w);
        for k in 0..VIEW_PARTS.len() {
            clock.sums[k] = clock.sums[k].min(again.sums[k]);
        }
    }
    let sums = clock.sums.iter().map(|x| format!("{x:.1}")).collect::<Vec<_>>().join(" | ");
    let parts = format!("{name} | 1 | {whole:.1} | {sums}");
    let largest = clock.units.iter().max_by(|a, b| a.total().total_cmp(&b.total())).cloned().unwrap_or_default();
    let arranged: f64 = clock.units.iter().map(UnitClock::total).sum();
    let inner = (8..16).map(|k| format!("{:.1}", largest.parts[k])).collect::<Vec<_>>().join(" | ");
    let wedge = clock.wedges.iter().copied().fold(0.0, f64::max);
    let cover = clock.covers.iter().copied().fold(0.0, f64::max);
    let top = |m: &BTreeMap<u32, f64>| m.iter().max_by(|a, b| a.1.total_cmp(b.1)).map_or((0, 0.0), |(&f, &x)| (f, x));
    let ((link_facet, link), (ring_facet, ring)) = (top(&clock.links), top(&clock.rings));
    let mark = |f: u32| if f == largest.facet { "the largest's" } else { "another's" };
    let unit = format!(
        "{name} | {:.1} ({:.0}% of {} arrangements) | {} | {} | {} | {} | {} | {} ({} split) | {inner} | {wedge:.2} | {} | {cover:.2} | {link:.1} ({}) | {ring:.1} ({})",
        largest.total(),
        100.0 * largest.total() / arranged.max(1e-9),
        clock.units.len(),
        largest.facet,
        largest.triangles,
        largest.groups,
        largest.pieces,
        largest.points,
        largest.lines,
        largest.splits,
        clock.wedges.len(),
        mark(link_facet),
        mark(ring_facet),
    );
    let row = format!(
        "{name} | {threads} | {:.1} | {:.1} | {covers:.1} | {:.1} | {:.1} | {:.1} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}",
        phases.whole,
        phases.flood,
        phases.wedges,
        phases.arrangements,
        phases.rest,
        stats.flood.reached,
        stats.flood.candidates,
        stats.flood.silhouettes,
        stats.traces,
        stats.cells,
        stats.components,
        stats.witnesses,
        stats.links,
        stats.visible_facets,
        stats.beams,
        stats.pruned,
        stats.examined,
        stats.sections,
        stats.blind_wedges,
        stats.blind_beams,
    );
    Ok([row, parts, unit])
}

/// The measurement of T1.25a (docs/mimari/gorus-evreleri.md): the camera views of the setup's cities of `sizes` boxes
/// from the measurement's four eyes, and of the general overlap scene (`Clutter::MEASURED`, w = 0.1, if `clutter`) from
/// the cube's eight corners looking at its centre. Per view three rows: its phases on `threads` threads; its parts on
/// one thread (the core's probe, `tetra::visibility::set_view_probe`); its largest arrangement with its parts, its
/// longest wedge, and its joins and rings that took longest.
pub fn view_parts_report(setup: Setup, sizes: &[u32], threads: usize, clutter: bool) {
    let mut views: Vec<[String; 3]> = Vec::new();
    for &n in sizes {
        let city = City::boxes(setup.layout, n, 1);
        let (mut session, _, _) = load_with(&city, Up::Z, setup.gap);
        for eye in Eye::ALL {
            let name = format!("{} | {}", city_name(&city, setup.gap), eye.name());
            let Some(spec) = eye_view(session.world(), &city, eye, Up::Z) else { continue };
            match view_parts_rows(&mut session, &name, spec, 3, threads) {
                Ok(rows) => views.push(rows),
                Err(e) => println!("{name} | {e}"),
            }
        }
    }
    if clutter {
        let base = Base::clutter(&Clutter::MEASURED);
        let (mut session, _) = base.load(Gap::Envelope(0.1));
        for corner in 0..8 {
            let name = format!("{}{} | corner {corner}", base.name, gap_name(Gap::Envelope(0.1)));
            let spec = corner_view(&session, corner);
            match view_parts_rows(&mut session, &name, spec, 3, threads) {
                Ok(rows) => views.push(rows),
                Err(e) => println!("{name} | {e}"),
            }
        }
    }
    println!(
        "scene | eye | view threads | view ms | flood | its cover units | wedges | arrangements | links, labels, rings | tets reached | candidates | silhouettes | traces | cells | components | witnesses | links | visible parts | beams | pruned | triangles examined | sections | blind wedges | their beams   (each the best of 3 views; of 1 over a second)"
    );
    views.iter().for_each(|v| println!("{}", v[0]));
    println!("scene | eye | view threads | view ms (with the probe) | {}   (one thread, the core's probe; each part the best of 3 views)", VIEW_PARTS.join(" | "));
    views.iter().for_each(|v| println!("{}", v[1]));
    println!(
        "scene | eye | largest arrangement ms | its facet | triangles | traces and runs | pieces | points | lines | {} | longest wedge ms | wedges | longest cover unit ms | longest joins of a facet ms | longest rings of a facet ms   (one thread, the last view)",
        VIEW_PARTS[8..16].join(" | ")
    );
    views.iter().for_each(|v| println!("{}", v[2]));
}

/// Poses of the recorded walk, a quarter of them a segment.
pub const WALK_POSES: usize = 300;

/// A pose of the recorded walk: its segment, the free eye's display position and the two angles of its look.
pub type WalkPose = (&'static str, [f64; 3], f64, f64);

/// The recorded walk through a city loaded as the window loads it (T1.32b; docs/mimari/gezer-kamera.md "6."): free
/// eyes at display positions, `per` a segment, each looking along its segment's heading. In the generator's frame
/// (z up, a parcel 10 wide, the floor's top at z = 0; objects keep 0.5 inside their parcels, so a parcel border is a
/// street): along the middle street at a height of 1.5, looking ahead; across the city diagonally at a height of 30
/// (above every box) looking 35° down; down from there into the middle object's centre looking 60° down; out of it
/// along -x for a parcel's width, looking ahead. None without a middle object or a mapping.
pub fn walk_poses(session: &Session, city: &City, per: usize) -> Option<Vec<WalkPose>> {
    use tetra::scenes::PARCEL;
    let world = session.world();
    let map = world.map()?;
    let at = |g: [f64; 3]| map.to_grid(Up::Y.turn(g)).ok().map(|p| display_of(&p));
    let (columns, rows) = (city.columns(), city.objects.div_ceil(city.columns()).max(1));
    let (street, width, length, over) = ((columns / 2) as f64 * PARCEL, columns as f64 * PARCEL, rows as f64 * PARCEL, 30.0);
    // The middle object's centre in the generator's frame: its positions turned back ((x, y, z) -> (x, z, -y)).
    let middle = &world.objects()[middle_object(world, city)? as usize].positions;
    let c = [0, 1, 2].map(|k| middle.iter().map(|q| [q[0], -q[2], q[1]][k]).sum::<f64>() / middle.len() as f64);
    let segments = [
        ("along a street", [street, 0.5 * PARCEL, 1.5], [street, length - 0.5 * PARCEL, 1.5], 0.0),
        ("over the roofs", [0.5 * PARCEL, length - 0.5 * PARCEL, over], [width - 0.5 * PARCEL, 0.5 * PARCEL, over], -35.0),
        ("down into a box", [c[0], c[1], over], c, -60.0),
        ("out of the box", c, [c[0] - PARCEL, c[1], c[2]], 0.0),
    ];
    let mut poses = Vec::new();
    let mut yaw = 0.0;
    for (name, from, to, pitch) in segments {
        let (a, b) = (at(from)?, at(to)?);
        let d = [0, 1, 2].map(|k| b[k] - a[k]);
        // A segment straight down keeps the heading of the one before.
        if d[0].hypot(d[2]) > 1e-9 {
            yaw = angles_of([d[0], 0.0, d[2]])?.0;
        }
        for i in 0..per {
            let t = i as f64 / per as f64;
            poses.push((name, [0, 1, 2].map(|k| a[k] + t * d[k]), yaw, pitch));
        }
    }
    Some(poses)
}

/// The eye's speed on the streaming path in the generator's units a frame: 15 a second at 60 Hz.
pub const STREAM_SPEED: f64 = 0.25;

/// The streaming path through a city loaded as the window loads it (T3.6; docs/mimari/akis-ve-pop-in.md "3."): one
/// route along the streets at a height of 1.5, the eye at `STREAM_SPEED` a frame, in four segments, each starting where
/// the one before ended. In the generator's frame, from the middle street (x = s) and the parcel border in the middle
/// (y = m): `street`, along the street from m - 3 parcels to m + 3 parcels looking ahead (240 frames); `corner`, on to
/// the crossing at m + 4 parcels (40 frames), a quarter turn there towards +x in 30 frames and along the cross street
/// for a parcel (40 frames); `past-buildings`, along it for four parcels more looking to the side (+y), so that the
/// buildings hide the view and each street between them opens it (160 frames); `fast-turn`, a full turn in place in
/// 60 frames (360° a second). A segment's poses run from its start up to its end, which is the next one's start.
/// None for a city under 10 x 10 parcels or without a mapping.
pub fn stream_poses(session: &Session, city: &City) -> Option<Vec<WalkPose>> {
    use tetra::scenes::PARCEL;
    let map = session.world().map()?;
    let at = |g: [f64; 2]| map.to_grid(Up::Y.turn([g[0], g[1], 1.5])).ok().map(|p| display_of(&p));
    let (columns, rows) = (city.columns(), city.objects.div_ceil(city.columns()).max(1));
    if columns < 10 || rows < 10 {
        return None;
    }
    let (s, m) = ((columns / 2) as f64 * PARCEL, (rows / 2) as f64 * PARCEL);
    let yaw_along = |a: [f64; 3], b: [f64; 3]| angles_of([b[0] - a[0], 0.0, b[2] - a[2]]).map(|(yaw, _)| yaw);
    let mut poses = Vec::new();
    // A straight line from a to b (generator positions), looking at `yaw`, a frame each STREAM_SPEED.
    let line = |poses: &mut Vec<WalkPose>, name: &'static str, a: [f64; 2], b: [f64; 2], yaw: f64| -> Option<()> {
        let (from, to) = (at(a)?, at(b)?);
        let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / STREAM_SPEED).round() as usize;
        for i in 0..n {
            let t = i as f64 / n as f64;
            poses.push((name, [0, 1, 2].map(|k| from[k] + t * (to[k] - from[k])), yaw, 0.0));
        }
        Some(())
    };
    let turn = |poses: &mut Vec<WalkPose>, name: &'static str, g: [f64; 2], from: f64, by: f64, n: usize| -> Option<()> {
        let p = at(g)?;
        poses.extend((0..n).map(|i| (name, p, from + by * i as f64 / n as f64, 0.0)));
        Some(())
    };
    let ahead = yaw_along(at([s, m])?, at([s, m + PARCEL])?)?;
    let across = yaw_along(at([s, m])?, at([s + PARCEL, m])?)?;
    let quarter = (across - ahead + 540.0).rem_euclid(360.0) - 180.0;
    let crossing = m + 4.0 * PARCEL;
    line(&mut poses, "street", [s, m - 3.0 * PARCEL], [s, m + 3.0 * PARCEL], ahead)?;
    line(&mut poses, "corner", [s, m + 3.0 * PARCEL], [s, crossing], ahead)?;
    turn(&mut poses, "corner", [s, crossing], ahead, quarter, 30)?;
    line(&mut poses, "corner", [s, crossing], [s + PARCEL, crossing], across)?;
    line(&mut poses, "past-buildings", [s + PARCEL, crossing], [s + 5.0 * PARCEL, crossing], ahead)?;
    turn(&mut poses, "fast-turn", [s + 5.0 * PARCEL, crossing], ahead, 360.0, 60)?;
    Some(poses)
}

/// A row of the walk's report: its segment, the views' times in ms, their sizes (candidates, silhouettes, visible
/// parts), the steps' times in ms, the steps that met a wall and the poses refused.
struct WalkRow {
    segment: &'static str,
    views: Vec<f64>,
    sizes: Vec<[f64; 3]>,
    steps: Vec<f64>,
    walled: u32,
    refused: u32,
}

/// The view of every pose of the recorded walk on `threads` view threads (T1.32b, T1.32c; docs/mimari/gezer-kamera.md
/// "6."): a vertical angle of 60° and an aspect of 16 / 9, the panel's. The walk is taken twice: through the walls
/// (every pose where the walk puts it), and with the walls (each pose's eye stepped from the last towards it,
/// `Visibility::step_eye`, from the first pose on). By segment and for the whole walk: the views' times (median, 95th
/// percentile, longest, over the core's budget of 50 ms, K7), the medians of their sizes, and with the walls the
/// steps' times and the steps that met a wall.
pub fn walk_report(setup: Setup, sizes: &[u32], threads: usize) {
    println!(
        "scene | walls | segment | poses | view ms: median | 95% | longest | over 50 ms | candidates | silhouettes | visible parts | step ms: median | longest | met a wall | refused   ({threads} view threads; sizes the medians)"
    );
    for &n in sizes {
        let city = City::boxes(setup.layout, n, 1);
        let (mut session, _, _) = load_with(&city, Up::Y, setup.gap);
        session.set_view_threads(threads);
        let name = city_name(&city, setup.gap);
        let Some(poses) = walk_poses(&session, &city, WALK_POSES / 4) else {
            println!("{name} | no middle box");
            continue;
        };
        for walls in [false, true] {
            // By segment in the walk's order, then the whole.
            let mut rows: Vec<WalkRow> = Vec::new();
            let mut sight = tetra::visibility::Visibility::new(city.seed);
            let mut eye = from_display(poses[0].1);
            for &(segment, at, yaw, pitch) in &poses {
                if rows.last().is_none_or(|r| r.segment != segment) {
                    rows.push(WalkRow { segment, views: Vec::new(), sizes: Vec::new(), steps: Vec::new(), walled: 0, refused: 0 });
                }
                let row = rows.last_mut().expect("a row");
                let target = from_display(at);
                if walls {
                    let t = Instant::now();
                    let step = sight.step_eye(session.world().mesh(), eye, target);
                    row.steps.push(ms(t));
                    match step {
                        Ok(step) => {
                            eye = step.at;
                            row.walled += step.stopped as u32;
                        }
                        Err(_) => row.refused += 1,
                    }
                } else {
                    eye = target;
                }
                let (look, up) = look_of(yaw, pitch);
                let spec = ViewSpec { eye: tetra::visibility::Eye::Point(eye), look, up, angle: 60f64.to_radians(), aspect: 16.0 / 9.0 };
                let t = Instant::now();
                let view = session.handle(Request::View(spec));
                let took = ms(t);
                match view {
                    Ok(Done::View(s)) => {
                        row.views.push(took);
                        row.sizes.push([s.flood.candidates as f64, s.flood.silhouettes as f64, s.visible_facets as f64]);
                    }
                    _ => row.refused += 1,
                }
            }
            let whole = WalkRow {
                segment: "the whole walk",
                views: rows.iter().flat_map(|r| r.views.clone()).collect(),
                sizes: rows.iter().flat_map(|r| r.sizes.clone()).collect(),
                steps: rows.iter().flat_map(|r| r.steps.clone()).collect(),
                walled: rows.iter().map(|r| r.walled).sum(),
                refused: rows.iter().map(|r| r.refused).sum(),
            };
            rows.push(whole);
            for r in &rows {
                let mut sorted = r.views.clone();
                sorted.sort_by(f64::total_cmp);
                let at = |q: f64| sorted.get(((q * sorted.len() as f64).ceil() as usize).saturating_sub(1)).copied().unwrap_or(f64::NAN);
                let size = |k: usize| median(&r.sizes.iter().map(|s| s[k]).collect::<Vec<_>>());
                let over = r.views.iter().filter(|&&t| t > 50.0).count();
                let steps = if walls {
                    format!("{:.3} | {:.3} | {}", median(&r.steps), r.steps.iter().copied().fold(0.0, f64::max), r.walled)
                } else {
                    "- | - | -".into()
                };
                println!(
                    "{name} | {} | {} | {} | {:.1} | {:.1} | {:.1} | {over} | {:.0} | {:.0} | {:.0} | {steps} | {}",
                    if walls { "stop" } else { "pass" },
                    r.segment,
                    r.views.len(),
                    median(&r.views),
                    at(0.95),
                    sorted.last().copied().unwrap_or(f64::NAN),
                    size(0),
                    size(1),
                    size(2),
                    r.refused
                );
            }
        }
    }
}
