//! The base measurement of the envelope's speed-up (T6.23a; docs/mimari/yarik-zarfi-olcum.md, yarik-zarfi.md "14."; K70, K71): the
//! gap mode with the envelope boundary (K68) at widths edge / 2^d for d = 4, 6 and 8, edge the longest triangle edge
//! (L∞, world units) of the case's moving object at rest. The cases:
//! - the sunk tiled city of 200 boxes, and the same city with its floor in one piece: the first 40 boxes step three
//!   times each (as `gap.rs` `the_envelope_in_a_sunk_tiled_city`);
//! - the cylinder through two boxes (its 100 steps; it has the gap while it crosses them);
//! - a crowded city: boxes turned a quarter round sunk in a floor, each box's box meeting those of its diagonal
//!   neighbours while their surfaces stay apart ("14.4"); the first 16 step three times each;
//! - a wall of many triangles (a slab with its faces cut into a grid) at two sizes, four times as many triangles, with
//!   a box sunk in it that steps 20 times, among 1.000 random scene points; and the smaller scene with the box listed
//!   before the wall, so that the wall takes the gap ("14.3" Sıra). Without scene points the box's vertices fan out
//!   over the wall's top (B-15, `the_fan_over_a_fine_wall`): the smaller wall without them is measured too, the larger
//!   one (~5 min) and the box-first one only by name.
//!
//! A row per case and width: the load; the steps in the world, each also cut into its parts on a copy of the mesh
//! before it, as the world carries it out (`world/gap.rs`): the objects it looks at tested as `holds` tests them
//! (holds); the shells it takes out leaving the copy (removal); the new shells built, phase by phase
//! (`enveloped_until`; build) and placed (placement); the rest of the step is the world's. Then the build's phases and
//! counts, the Steiner points in the placements and the removals, the shells taken out that came back the same, the
//! vertices of the shells below the floor's top, and the crossing pairs whose order by size (the diagonal of the rest
//! box, `yarik.md` "2.") is not their order by id.
//!
//! Release, a measurement (~3 min): `cargo test --release --test envelope the_envelope_base_measurement -- --ignored
//! --nocapture`; TETRA_CASES (comma-separated names) and TETRA_WIDTHS (comma-separated d) measure a part,
//! TETRA_PER_FACET=0 triangulates each input triangle's kept part alone (the input triangle (a); the mode's default
//! is per facet since T6.23c, `GapEnvelope::per_facet`), TETRA_SOLID=1 marks every object no step moves solid after
//! the load (`World::set_solid`, T6.23c2),
//! TETRA_SEARCH=cells builds the shells by the cell search of T6.22b (the measurement before T6.23b) instead of the
//! rows, TETRA_DELAY=1 leaves the delayable vertices of the shells out in the copy (T6.23f). It asserts only what the
//! measurement stands on: every step stays on the first rung with nothing out of the mesh, it takes out the shells the
//! world's rule names, every shell built is the cell search's (`enveloped_by_cells`, untimed), and the mesh passes L2 at
//! the end.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::sync::Arc;
use std::time::Instant;

use tetra::audit;
use tetra::intersect::{Aabb, Envelope, EnvelopeCounts, EnvelopePhase, crosses, enveloped, enveloped_by_cells, enveloped_by_cells_until, enveloped_until, outside_solid};
use tetra::mesh::{Mesh, VertexKind};
use tetra::ops::{Inserter, Remover};
use tetra::recover::{Lifter, place_object, place_open};
use tetra::rng::Rng;
use tetra::scenes::{City, CityLayout, Clutter, MotionKind, ObjectKind, SceneKind, city_scene, clutter_scene, clutter_walk, motion_scene, object_scene, scene_points};
use tetra::surface::{ObjectInput, Surface};
use tetra::unplace::unplace;
use tetra::world::{DEEP_STEINER, GapEnvelope, Pose, World};

/// The phases of a build, in order.
const PHASES: [EnvelopePhase; 6] =
    [EnvelopePhase::Walls, EnvelopePhase::Search, EnvelopePhase::Boundary, EnvelopePhase::Chords, EnvelopePhase::Triangulation, EnvelopePhase::Assembly];

/// A case: its objects in order, the object whose edge sets the widths, the steps, and the object whose top is the
/// floor's.
struct Case {
    name: &'static str,
    seed: u64,
    objects: Vec<ObjectInput>,
    measured: u32,
    steps: Vec<Vec<(u32, Pose)>>,
    floor: Option<u32>,
    /// Random scene points (`SceneKind::Random`) given after the load, the mesh built again with them.
    points: u32,
}

/// The step of the city measurements (`gap.rs` `city_pose`): a small turn and a small slide.
fn city_pose(k: u32) -> Pose {
    Pose { q: [0.0, 0.0, k as f64 / 400.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] }
}

/// A box from `lo` to `hi` turned by `turn` radians about the vertical through its centre (the triangles of
/// `ObjectKind::Box`, outward).
fn cuboid(name: &str, lo: [f64; 3], hi: [f64; 3], turn: f64) -> ObjectInput {
    let mut o = object_scene(ObjectKind::Box, 0, 0).remove(0);
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let (cs, sn) = (turn.cos(), turn.sin());
    o.positions = (0..8)
        .map(|k| {
            let p: [f64; 3] = [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] });
            let (x, y) = (p[0] - c[0], p[1] - c[1]);
            if turn == 0.0 { p } else { [c[0] + x * cs - y * sn, c[1] + x * sn + y * cs, p[2]] }
        })
        .collect();
    o.name = name.into();
    o
}

/// An axis-aligned box from `lo` to `hi` with each face cut into a grid of n[k] cells along axis k, two triangles a
/// cell, outward: 4 (n0 n1 + n1 n2 + n2 n0) triangles.
fn grid_box(name: &str, lo: [f64; 3], hi: [f64; 3], n: [usize; 3]) -> ObjectInput {
    let mut index: BTreeMap<[usize; 3], u32> = BTreeMap::new();
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut vertex = |c: [usize; 3]| -> u32 {
        *index.entry(c).or_insert_with(|| {
            positions.push([0, 1, 2].map(|k| lo[k] + (hi[k] - lo[k]) * c[k] as f64 / n[k] as f64));
            (positions.len() - 1) as u32
        })
    };
    let mut triangles = Vec::new();
    for a in 0..3 {
        let (u, v) = ((a + 1) % 3, (a + 2) % 3);
        for side in [0, n[a]] {
            for i in 0..n[u] {
                for j in 0..n[v] {
                    let at = |di: usize, dj: usize| {
                        let mut c = [0; 3];
                        (c[a], c[u], c[v]) = (side, i + di, j + dj);
                        c
                    };
                    let q = [vertex(at(0, 0)), vertex(at(1, 0)), vertex(at(1, 1)), vertex(at(0, 1))];
                    // (u, v, a) is right-handed: counterclockwise in (u, v) faces +a.
                    if side == n[a] {
                        triangles.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
                    } else {
                        triangles.extend([[q[0], q[2], q[1]], [q[0], q[3], q[2]]]);
                    }
                }
            }
        }
    }
    ObjectInput { name: name.into(), positions, triangles }
}

fn city(layout: CityLayout, name: &'static str) -> Case {
    let city = City::boxes(layout, 200, 1);
    let steps = (0..40u32).flat_map(|p| (1..=3).map(move |k| vec![(city.object_on(p), city_pose(k))])).collect();
    Case { name, seed: city.seed, objects: city_scene(&city), measured: city.object_on(0), steps, floor: city.floor_under(0), points: 0 }
}

fn cylinder() -> Case {
    let scene = motion_scene(MotionKind::CylinderTwoBoxes, 100);
    Case { name: "cylinder", seed: scene.seed, objects: scene.objects, measured: 2, steps: scene.steps, floor: None, points: 0 }
}

/// 32 boxes on the black squares of an 8 x 8 board of side 3.2, turned a quarter round (half side 1.5: their boxes
/// reach 2.12 from their centres, their surfaces 1.5 along the diagonal), 3.5 to 7.5 high, sunk 0.5 into a floor slab
/// of thickness 1. Diagonal neighbours: boxes meet, surfaces 1.5 apart (1.06 in L∞).
fn crowded() -> Case {
    let (m, spacing, a) = (8usize, 3.2f64, 1.5f64);
    let side = m as f64 * spacing;
    let mut objects = vec![cuboid("floor", [-spacing, -spacing, -1.0], [side + spacing, side + spacing, 0.0], 0.0)];
    let mut rng = Rng::new(5);
    for i in 0..m {
        for j in 0..m {
            if (i + j) % 2 == 1 {
                continue;
            }
            let c = [(i as f64 + 0.5) * spacing, (j as f64 + 0.5) * spacing];
            let h = 3.5 + 4.0 * rng.unit_f64();
            objects.push(cuboid(&format!("box-{i}-{j}"), [c[0] - a, c[1] - a, -0.5], [c[0] + a, c[1] + a, h - 0.5], PI / 4.0));
        }
    }
    let steps = (1..=16u32).flat_map(|o| (1..=3).map(move |k| vec![(o, city_pose(k))])).collect();
    Case { name: "crowded", seed: 7, objects, measured: 1, steps, floor: Some(0), points: 0 }
}

/// A slab of 40 x 40 x 2 with its faces cut into an n x n x n/8 grid (5 n^2 triangles), its top at z = 0, and a box
/// of 4 x 4 x 8 sunk 1 into it that steps 20 times; the box first in the order or after the slab; with `points` random
/// scene points. Without them the space above the slab holds only the box's vertices, and the Delaunay mesh fans them
/// out over the slab's top (B-15).
fn wall(n: usize, box_first: bool, points: u32, name: &'static str) -> Case {
    let slab = grid_box("wall", [-20.0, -20.0, -2.0], [20.0, 20.0, 0.0], [n, n, n / 8]);
    let block = cuboid("box", [-2.0, -2.0, -1.0], [2.0, 2.0, 7.0], 0.0);
    let (objects, moving, floor) = if box_first { (vec![block, slab], 0, 1) } else { (vec![slab, block], 1, 0) };
    let steps = (1..=20).map(|k| vec![(moving, city_pose(k))]).collect();
    Case { name, seed: 3, objects, measured: moving, steps, floor: Some(floor), points }
}

/// The build of a shell up to a phase: by rows (`enveloped_until`), or by the cell search with TETRA_SEARCH=cells.
fn build(whole: &Surface, walls: &[&Surface], e: &Envelope, last: EnvelopePhase, counts: &mut EnvelopeCounts) -> Option<tetra::intersect::Gapped> {
    match std::env::var("TETRA_SEARCH").as_deref() {
        Ok("cells") => enveloped_by_cells_until(whole, walls, e, last, counts),
        _ => enveloped_until(whole, walls, e, last, counts),
    }
}

/// The longest triangle edge of an input in L∞ (world units).
fn input_edge(o: &ObjectInput) -> f64 {
    o.triangles.iter().flat_map(|t| (0..3).map(move |e| (t[e], t[(e + 1) % 3]))).map(|(a, b)| (0..3).map(|k| (o.positions[a as usize][k] - o.positions[b as usize][k]).abs()).fold(0.0, f64::max)).fold(0.0, f64::max)
}

/// The vertices, the edge and facet Steiner points among them, and the tets of a mesh.
fn sizes(mesh: &Mesh) -> [i64; 3] {
    let mut out = [0, 0, mesh.tet_count() as i64];
    for r in mesh.vertices.iter().filter(|r| !r.is_free()) {
        out[0] += 1;
        out[1] += steiner_kind(r.kind()) as i64;
    }
    out
}

fn steiner_kind(kind: i32) -> bool {
    kind == VertexKind::EdgeSteiner as i32 || kind == VertexKind::FacetSteiner as i32
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

/// Sums over the steps of a run: (ms, vertices, count) where three go together.
#[derive(Default)]
struct Tally {
    steps: u32,
    step: f64,
    worst: f64,
    holds: f64,
    holds_tests: u64,
    removal: (f64, u64, u32),
    placement: (f64, u64, u32),
    /// Removals of shells that held Steiner points and placements that added some: (ms, vertices, count), and the
    /// Steiner points.
    removal_steiner: (f64, u64, u32),
    placement_steiner: (f64, u64, u32),
    steiner_removed: u64,
    steiner_added: u64,
    residuals: u64,
    /// Shell placements that went below the grid.
    deep: u32,
    lifted: u64,
    same: u64,
    /// Shells left in place by T6.23d.
    kept: u64,
    /// T6.23f: the removed vertices of the shells out that lie outside the box of their object's posed surface (the
    /// removal could wait), and the upper bound of the gain: each shell's removal time times its share of them.
    delayable: u64,
    delayable_ms: f64,
    builds: u32,
    phases: [f64; 6],
    counts: EnvelopeCounts,
}

fn add(x: &mut (f64, u64, u32), ms: f64, n: u64) {
    (x.0, x.1, x.2) = (x.0 + ms, x.1 + n, x.2 + 1);
}

/// The vertices of a shell (its own and the new ones) below the floor's top.
fn below(s: &Surface, top: i64) -> [usize; 2] {
    let under: Vec<usize> = (0..s.vertices.len()).filter(|&v| s.vertices[v][2] < top).collect();
    [under.len(), under.iter().filter(|&&v| s.source[v] == u32::MAX).count()]
}

/// One case at width edge / 2^d: a row of the load, a row of the steps, a row of the build's profile; with `order`
/// first the count of the order by size. With `per_facet` each facet's kept part is triangulated as a whole; with
/// `solid` every object that no step moves is marked solid after the load (T6.23c2).
fn measure(case: &Case, d: u32, order: bool, per_facet: bool, solid: bool) {
    let name = format!("{}, d = {d}{}{}", case.name, if per_facet { ", per facet" } else { "" }, if solid { ", solid" } else { "" });
    let width = input_edge(&case.objects[case.measured as usize]) / (1u64 << d) as f64;
    let envelope = GapEnvelope { per_facet, ..GapEnvelope::new(width) };
    let mut w = World::new(case.seed);
    w.set_gap_mode(Some(2), Some(envelope)).unwrap();
    let t = Instant::now();
    let refused = w.add_objects(case.objects.clone()).into_iter().filter(|r| r.is_err()).count();
    if case.points > 0 {
        w.set_scene(scene_points(SceneKind::Random, case.points, 0, case.seed).unwrap()).unwrap();
        w.build(None).unwrap();
    }
    let load = ms(t);
    if solid {
        let moved: BTreeSet<u32> = case.steps.iter().flatten().map(|&(o, _)| o).collect();
        let still: Vec<u32> = (0..w.objects().len() as u32).filter(|o| !moved.contains(o)).collect();
        w.set_solid(&still, true).unwrap();
    }
    let env = envelope.in_grid(w.map().unwrap());
    let surface = |w: &World, o: u32| -> Arc<Surface> { w.prepared()[o as usize].surface.clone().unwrap_or_else(|| Arc::new(Surface::empty())) };
    if order {
        order_by_size(case.name, &(0..w.objects().len() as u32).map(|o| surface(&w, o)).collect::<Vec<_>>());
    }
    let top = case.floor.map(|f| surface(&w, f).vertices.iter().map(|p| p[2]).max().unwrap());
    let (mut added, mut open, mut under) = (0usize, 0usize, [0usize; 2]);
    for &o in &w.gapped() {
        let shell = w.representation(o);
        added += shell.source.iter().filter(|&&x| x == u32::MAX).count();
        open += shell.segments.iter().filter(|s| s.is_open()).count();
        if let Some(top) = top {
            let b = below(shell, top);
            under = [under[0] + b[0], under[1] + b[1]];
        }
    }
    let [vertices, steiner, tets] = sizes(w.mesh());
    println!(
        "{name} | w = {width:.4} (grid {}) | load {load:.0} ms, {refused} refused, {} out of the mesh, {} with a gap | shells: {added} new vertices, {open} open edges, below the floor {} vertices ({} new) | mesh: vertices {vertices} (Steiner {steiner}) tets {tets}",
        env.width,
        w.unmeshed().len(),
        w.gapped().len(),
        under[0],
        under[1]
    );
    assert!(w.unmeshed().is_empty(), "{name}: out of the mesh after the load: {:?}", w.unmeshed());

    let mut tally = Tally::default();
    // T6.23f: with TETRA_DELAY=1 the delayable vertices stay in the copy (kept as scene points are), and the new shells
    // are placed among them; the world's step is unchanged.
    let delay = std::env::var("TETRA_DELAY").is_ok_and(|v| v == "1");
    for poses in &case.steps {
        let moved: Vec<u32> = poses.iter().map(|p| p.0).collect();
        let n = w.objects().len() as u32;
        let after = w.posed_surfaces(poses).unwrap();
        let box_of = |s: &Surface| (!s.triangles.is_empty()).then(|| Aabb::of(&s.vertices));
        let boxes: Vec<Option<Aabb>> = after.iter().map(|s| box_of(s)).collect();
        let old: BTreeMap<u32, Aabb> = moved.iter().filter_map(|&m| box_of(&surface(&w, m)).map(|b| (m, b))).collect();
        let meeting = |b: &Aabb| -> Vec<u32> { (0..n).filter(|&y| boxes[y as usize].is_some_and(|c| c.meets(b))).collect() };
        // `holds` on the objects the step looks at: the moved ones and those whose boxes meet theirs, before or after.
        let mut look: BTreeSet<u32> = moved.iter().copied().collect();
        for &m in &moved {
            for b in [boxes[m as usize], old.get(&m).copied()].into_iter().flatten() {
                look.extend(meeting(&b));
            }
        }
        let pairs: Vec<(u32, Vec<u32>)> = look.iter().map(|&x| (x, boxes[x as usize].map_or(Vec::new(), |b| meeting(&b).into_iter().filter(|&o| o < x).collect()))).collect();
        let t = Instant::now();
        let held_now: Vec<(u32, bool)> = pairs.iter().map(|(x, earlier)| (*x, earlier.iter().any(|&o| crosses(&after[*x as usize], &after[o as usize])))).collect();
        tally.holds += ms(t);
        tally.holds_tests += pairs.iter().map(|p| p.1.len() as u64).sum::<u64>();
        // The shells the step takes out (`gap_before`): of the objects moved or turned, and of those whose boxes meet
        // theirs; of a moved object held before and after, only the later ones.
        let shells: BTreeSet<u32> = w.gapped().into_iter().collect();
        let mut held = shells.clone();
        for &(x, h) in &held_now {
            if h {
                held.insert(x);
            } else {
                held.remove(&x);
            }
        }
        let turned: Vec<u32> = look.iter().copied().filter(|x| shells.contains(x) != held.contains(x)).collect();
        let changed: BTreeSet<u32> = moved.iter().chain(&turned).copied().collect();
        let mut lift: BTreeSet<u32> = BTreeSet::new();
        for &c in &changed {
            lift.insert(c);
            let stays = moved.contains(&c) && held.contains(&c) && shells.contains(&c);
            for b in [boxes[c as usize], old.get(&c).copied()].into_iter().flatten() {
                lift.extend(meeting(&b).into_iter().filter(|&y| !stays || y > c));
            }
        }
        lift.retain(|x| shells.contains(x));
        // A shell lifted only for its box stays where its shell after the step is the one in the mesh (T6.23d):
        // built before the step, timed with the rule.
        let t = Instant::now();
        let beside: Vec<u32> = lift.iter().copied().filter(|x| !changed.contains(x) && held.contains(x)).collect();
        for x in beside {
            let walls: Vec<u32> = meeting(&boxes[x as usize].unwrap()).into_iter().filter(|&o| o != x && (!held.contains(&o) || o < x)).collect();
            let wall_surfaces: Vec<&Surface> = walls.iter().map(|&o| &*after[o as usize]).collect();
            let solid: Vec<&Surface> = walls.iter().filter(|&&o| w.is_solid(o) && !after[o as usize].is_open()).map(|&o| &*after[o as usize]).collect();
            let kept = outside_solid(&after[x as usize], enveloped(&after[x as usize], &wall_surfaces, &env), &solid).surface;
            let now = w.representation(x);
            if if kept.triangles.is_empty() { now.triangles.is_empty() } else { kept == *now } {
                lift.remove(&x);
                tally.kept += 1;
            }
        }
        tally.holds += ms(t);
        let todo: Vec<u32> = held.iter().copied().filter(|x| lift.contains(x) || !shells.contains(x)).collect();
        let before: BTreeMap<u32, Surface> = lift.iter().map(|&x| (x, w.representation(x).clone())).collect();

        // On a copy of the mesh: the shells out, the objects of the arrangement that changed moved (their surfaces are
        // their representations: they cross nothing in it), the new shells built and placed in the order.
        let mut copy = w.mesh().clone();
        let mut remover = Remover::new(w.seed());
        for &x in &lift {
            let p = &w.placements()[x as usize];
            let on: BTreeSet<u32> = p.facets.iter().flat_map(|&f| copy.facets[f as usize].triangles.iter().flatten().copied()).collect();
            let st = on.iter().filter(|&&v| steiner_kind(copy.vertices[v as usize].kind())).count() as u64;
            // The scene points the shell absorbed stay, as the world keeps them.
            let scene: BTreeSet<u32> = on.iter().copied().filter(|&v| copy.vertices[v as usize].kind() == VertexKind::Input as i32 && copy.vertices[v as usize].source() < 0).collect();
            // T6.23f: the vertices outside the posed surface's box (the new shell lies inside it).
            let outside = |q: [f64; 3]| boxes[x as usize].is_none_or(|b| (0..3).any(|k| q[k] < b.lo[k] as f64 || q[k] > b.hi[k] as f64));
            let later: BTreeSet<u32> = on.iter().copied().filter(|&v| !scene.contains(&v) && outside(copy.pos(v).to_f64())).collect();
            let t = Instant::now();
            let done = unplace(&mut copy, &mut remover, &[(x, &p.facets, &p.vertices)], &|v| scene.contains(&v) || (delay && later.contains(&v))).unwrap();
            let took = ms(t);
            copy.open_objects.remove(&x);
            let gone = (done.by_fill + done.by_flips + done.by_cone) as u64;
            tally.delayable += later.len() as u64;
            if !delay && gone > 0 {
                tally.delayable_ms += took * later.len().min(gone as usize) as f64 / gone as f64;
            }
            add(&mut tally.removal, took, gone);
            if st > 0 {
                add(&mut tally.removal_steiner, took, gone);
            }
            tally.steiner_removed += st;
            tally.residuals += done.residuals.len() as u64;
        }
        // Each placement with the deep fallback, as the world's placements have it (the deep rung is on).
        let mut ins = Inserter::new(w.seed());
        for &c in &changed {
            if !shells.contains(&c) {
                let p = &w.placements()[c as usize];
                unplace(&mut copy, &mut remover, &[(c, &p.facets, &p.vertices)], &|_| false).unwrap_or_else(|e| panic!("{name}: object {c} out of the copy: {e}"));
            }
            if !held.contains(&c) {
                ins.set_deep_fallback(Some(DEEP_STEINER));
                place_object(&mut copy, &mut ins, c, &after[c as usize]).unwrap_or_else(|e| panic!("{name}: object {c} in the copy: {e}"));
                ins.end_deep_fallback();
            }
        }
        for &x in &todo {
            let bx = boxes[x as usize].unwrap();
            let walls: Vec<u32> = meeting(&bx).into_iter().filter(|&o| o != x && (!held.contains(&o) || o < x)).collect();
            let wall_surfaces: Vec<&Surface> = walls.iter().map(|&o| &*after[o as usize]).collect();
            let mut shell = None;
            let mut last = 0.0;
            for (k, &phase) in PHASES.iter().enumerate() {
                let mut counts = EnvelopeCounts::default();
                let t = Instant::now();
                let g = build(&after[x as usize], &wall_surfaces, &env, phase, &mut counts);
                let took = ms(t);
                tally.phases[k] += (took - last).max(0.0);
                last = took;
                if phase == EnvelopePhase::Assembly {
                    shell = g;
                    let c = &mut tally.counts;
                    (c.walls, c.cut, c.near, c.cells, c.tests, c.corners) =
                        (c.walls + counts.walls, c.cut + counts.cut, c.near + counts.near, c.cells + counts.cells, c.tests + counts.tests, c.corners + counts.corners);
                }
            }
            tally.builds += 1;
            let shell = shell.unwrap();
            assert!(shell == enveloped_by_cells(&after[x as usize], &wall_surfaces, &env), "{name}: {poses:?}: the shell of {x} is not the cell search's");
            // The solid walls (T6.23c2): their inner components go, timed with the assembly.
            let solid: Vec<&Surface> = walls.iter().filter(|&&o| w.is_solid(o) && !after[o as usize].is_open()).map(|&o| &*after[o as usize]).collect();
            let t = Instant::now();
            let shell = outside_solid(&after[x as usize], shell, &solid).surface;
            tally.phases[PHASES.len() - 1] += ms(t);
            if shell.triangles.is_empty() {
                continue;
            }
            let near = walls.iter().find_map(|&o| w.placements()[o as usize].vertices.first().copied()).and_then(|v| u32::try_from(copy.vertices[v as usize].raw_tet()).ok());
            let mut ins = Inserter::new(w.seed());
            ins.set_near(near);
            ins.set_deep_fallback(Some(DEEP_STEINER));
            let (mut lifter, mut stall) = (Lifter::new(w.seed()), None);
            let st = sizes(&copy)[1];
            copy.open_objects.insert(x);
            let t = Instant::now();
            place_open(&mut copy, &mut ins, x, &shell, &mut lifter, &mut stall).unwrap_or_else(|e| panic!("{name}: the shell of {x} in the copy: {e}"));
            let took = ms(t);
            tally.deep += ins.end_deep_fallback() as u32;
            let st = (sizes(&copy)[1] - st) as u64;
            let placed = shell.vertices.len() as u64;
            add(&mut tally.placement, took, placed);
            if st > 0 {
                add(&mut tally.placement_steiner, took, placed);
            }
            tally.steiner_added += st;
        }

        // The step in the world.
        let t = Instant::now();
        w.set_poses(poses).unwrap();
        let step = ms(t);
        assert!(w.report().unwrap().path() == "local" && w.unmeshed().is_empty(), "{name}: {poses:?}: {} {:?}", w.report().unwrap().path(), w.unmeshed());
        let lifted: Vec<u32> = w.gap_lifted().to_vec();
        assert_eq!(lifted.iter().copied().collect::<BTreeSet<u32>>(), lift, "{name}: {poses:?}: the shells the step took out");
        assert_eq!(w.gapped(), held.iter().copied().collect::<Vec<u32>>(), "{name}: {poses:?}: the objects with a gap");
        tally.lifted += lifted.len() as u64;
        tally.same += lifted.iter().filter(|&&x| before.get(&x).is_some_and(|s| s == w.representation(x))).count() as u64;
        tally.steps += 1;
        tally.step += step;
        tally.worst = tally.worst.max(step);
    }
    let errors: Vec<String> = audit::errors(&audit::audit(w.mesh(), 2)).iter().map(|v| v.text()).collect();
    assert!(errors.is_empty(), "{name}: {errors:#?}");

    let s = tally.steps.max(1) as f64;
    let each = |x: f64| x / s;
    let build = tally.phases.iter().sum::<f64>();
    let rest = tally.step - tally.holds - tally.removal.0 - build - tally.placement.0;
    let per = |x: (f64, u64, u32)| if x.1 > 0 { format!("{:.1} µs/vertex ({} shells, {:.1} vertices each)", 1e3 * x.0 / x.1 as f64, x.2, x.1 as f64 / x.2.max(1) as f64) } else { "-".into() };
    let [vertices, steiner, tets] = sizes(w.mesh());
    println!(
        "{name} | {} steps | step {:.2} ms (worst {:.1}): holds {:.3} ({:.1} tests), removal {:.2}, build {:.2}, placement {:.2}, rest {:.2} | per step: {:.2} shells out ({:.2} the same again, {:.2} kept), {:.1} vertices removed ({:.2} Steiner), {:.1} placed, {:.2} Steiner added, {:.2} residuals, {} placements below the grid | removal {}; with Steiner {} | placement {}; with Steiner {} | after: vertices {vertices} (Steiner {steiner}) tets {tets}",
        tally.steps,
        each(tally.step),
        tally.worst,
        each(tally.holds),
        tally.holds_tests as f64 / s,
        each(tally.removal.0),
        each(build),
        each(tally.placement.0),
        each(rest),
        tally.lifted as f64 / s,
        tally.same as f64 / s,
        tally.kept as f64 / s,
        tally.removal.1 as f64 / s,
        tally.steiner_removed as f64 / s,
        tally.placement.1 as f64 / s,
        tally.steiner_added as f64 / s,
        tally.residuals as f64 / s,
        tally.deep,
        per(tally.removal),
        per(tally.removal_steiner),
        per(tally.placement),
        per(tally.placement_steiner),
    );
    println!(
        "{name} | delayed removal (T6.23f{}): {:.1} delayable vertices a step of {:.1} removed, gain at most {:.3} ms a step ({:.1}% of the step)",
        if delay { ", the delayable kept" } else { "" },
        tally.delayable as f64 / s,
        tally.removal.1 as f64 / s,
        each(tally.delayable_ms),
        100.0 * tally.delayable_ms / tally.step.max(1e-9)
    );
    let b = tally.builds.max(1) as f64;
    let c = tally.counts;
    let phases: Vec<String> = PHASES.iter().zip(&tally.phases).map(|(p, t)| format!("{p:?} {:.3}", t / b)).collect();
    println!(
        "{name} | build profile, ms a build ({} builds): {} | a build: {:.0} wall triangles, {:.1} cut, {:.1} near walls a cut triangle, {:.0} cells, {:.0} tests, {:.1} corners",
        tally.builds,
        phases.join(", "),
        c.walls as f64 / b,
        c.cut as f64 / b,
        c.near as f64 / c.cut.max(1) as f64,
        c.cells as f64 / b,
        c.tests as f64 / b,
        c.corners as f64 / b
    );
}

/// The crossing pairs of a case's surfaces at rest (the earlier object crosses the later one, their boxes meet) and
/// those whose later object is the larger by the diagonal of its rest box: the order by size would give the earlier
/// one the gap.
fn order_by_size(name: &str, surfaces: &[Arc<Surface>]) {
    let boxes: Vec<Aabb> = surfaces.iter().map(|s| Aabb::of(&s.vertices)).collect();
    let diagonal = |b: &Aabb| (0..3).map(|k| ((b.hi[k] - b.lo[k]) as f64).powi(2)).sum::<f64>();
    let (mut pairs, mut other) = (0, 0);
    for x in 0..surfaces.len() {
        for o in 0..x {
            if boxes[o].meets(&boxes[x]) && crosses(&surfaces[x], &surfaces[o]) {
                pairs += 1;
                other += (diagonal(&boxes[x]) > diagonal(&boxes[o])) as u32;
            }
        }
    }
    println!("{name} | crossing pairs {pairs}, of which the order by size differs from the order by id: {other}");
}

fn wanted<T: std::str::FromStr>(var: &str) -> Option<Vec<T>> {
    std::env::var(var).ok().map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
}

#[test]
#[ignore]
fn the_envelope_base_measurement() {
    // The cases, and whether a run without TETRA_CASES measures them.
    let cases = [
        (city(CityLayout::SunkTiles, "sunk-tiles"), true),
        (city(CityLayout::Sunk, "sunk"), true),
        (cylinder(), true),
        (crowded(), true),
        (wall(32, false, 1000, "wall-32-points"), true),
        (wall(64, false, 1000, "wall-64-points"), true),
        (wall(32, true, 1000, "wall-32-box-first-points"), true),
        (wall(32, false, 0, "wall-32"), true),
        (wall(64, false, 0, "wall-64"), false),
        (wall(32, true, 0, "wall-32-box-first"), false),
    ];
    let names: Option<Vec<String>> = wanted("TETRA_CASES");
    let widths: Vec<u32> = wanted("TETRA_WIDTHS").unwrap_or(vec![4, 6, 8]);
    let per_facet = std::env::var("TETRA_PER_FACET").map_or(true, |v| v != "0");
    let solid = std::env::var("TETRA_SOLID").is_ok_and(|v| v == "1");
    let started = Instant::now();
    for (case, _) in cases.iter().filter(|(c, default)| names.as_ref().map_or(*default, |n| n.iter().any(|x| x == c.name))) {
        println!("{}: {} objects, {} steps; the measured object's longest edge {:.3}", case.name, case.objects.len(), case.steps.len(), input_edge(&case.objects[case.measured as usize]));
        for (i, &d) in widths.iter().enumerate() {
            measure(case, d, i == 0, per_facet, solid);
        }
        println!("({:.0} s so far)", started.elapsed().as_secs_f64());
    }
}

/// The builds of a scene's shells on threads (docs/mimari/zarf-compute.md "6."): a shell is a pure function of the posed
/// surfaces and of the width, so the shells of a frame can be built side by side. A posed surface is shared by `Arc`
/// and keeps its box tree in a cell: it crosses no thread (docs/mimari/paralellik.md "4."). Each thread loads the scene
/// for itself and builds its share of the shells (every k-th), each against its walls as the world names them
/// (`World::walls_of`); a frame ends when the last thread does. The threads belong to the test: the core starts
/// none. Release, alone (~40 s): `cargo test --release --test envelope the_builds_on_threads -- --ignored --nocapture`;
/// TETRA_WIDTHS as above.
#[test]
#[ignore]
fn the_builds_on_threads() {
    const ROUNDS: usize = 5;
    const THREADS: [usize; 5] = [1, 2, 4, 6, 12];
    let widths: Vec<u32> = wanted("TETRA_WIDTHS").unwrap_or(vec![4, 6, 8]);
    println!("case, d | shells | ms a frame on 1, 2, 4, 6, 12 threads | speed-up");
    for case in [city(CityLayout::SunkTiles, "sunk-tiles"), crowded()] {
        for &d in &widths {
            let envelope = GapEnvelope::new(input_edge(&case.objects[case.measured as usize]) / (1u64 << d) as f64);
            let mut shells = 0;
            let mut frame = |threads: usize| -> f64 {
                let start = std::sync::Barrier::new(threads);
                let done: Vec<(f64, usize, usize)> = std::thread::scope(|scope| {
                    let handles: Vec<_> = (0..threads)
                        .map(|k| {
                            let (case, start) = (&case, &start);
                            scope.spawn(move || {
                                let mut w = World::new(case.seed);
                                w.set_gap_mode(Some(2), Some(envelope)).unwrap();
                                assert!(w.add_objects(case.objects.clone()).iter().all(|r| r.is_ok()), "{}: an object is refused", case.name);
                                let env = envelope.in_grid(w.map().unwrap());
                                let n = w.objects().len() as u32;
                                let surfaces: Vec<Arc<Surface>> = (0..n).map(|o| w.prepared()[o as usize].surface.clone().unwrap_or_else(|| Arc::new(Surface::empty()))).collect();
                                let boxes: Vec<Option<Aabb>> = surfaces.iter().map(|s| (!s.triangles.is_empty()).then(|| Aabb::of(&s.vertices))).collect();
                                let held: BTreeSet<u32> = w.gapped().into_iter().collect();
                                let jobs: Vec<(u32, Vec<&Surface>)> = held
                                    .iter()
                                    .map(|&x| {
                                        let bx = boxes[x as usize].unwrap();
                                        let walls = (0..n).filter(|&o| o != x && boxes[o as usize].is_some_and(|c| c.meets(&bx)) && (!held.contains(&o) || o < x));
                                        (x, walls.map(|o| &*surfaces[o as usize]).collect())
                                    })
                                    .collect();
                                let build = |(x, walls): &(u32, Vec<&Surface>)| enveloped(&surfaces[*x as usize], walls, &env).surface.triangles.len();
                                // Once before the clock: the walls build their box trees at their first use.
                                let all: usize = jobs.iter().map(build).sum();
                                start.wait();
                                let t = Instant::now();
                                for _ in 0..ROUNDS {
                                    std::hint::black_box(jobs.iter().skip(k).step_by(threads).map(build).sum::<usize>());
                                }
                                (ms(t) / ROUNDS as f64, jobs.len(), all)
                            })
                        })
                        .collect();
                    handles.into_iter().map(|h| h.join().unwrap()).collect()
                });
                assert!(done.iter().all(|x| (x.1, x.2) == (done[0].1, done[0].2)), "{}: the threads built different shells", case.name);
                shells = done[0].1;
                done.iter().map(|x| x.0).fold(0.0, f64::max)
            };
            let times = THREADS.map(&mut frame);
            let list = |xs: [f64; 5], digits: usize| xs.map(|x| format!("{x:.digits$}")).join(", ");
            println!("{}, d = {d} | {shells} | {} | {}", case.name, list(times, 2), list(times.map(|x| times[0] / x), 2));
        }
    }
}

/// The boundary phase of the envelope's builds and a body's step at a narrow envelope (T1.18 of this repository;
/// docs/mimari/zarf-compute.md "3."): the standard scene (the sunk city of 200 boxes, y up) and the general overlap
/// scene (`Clutter::MEASURED`) loaded with the envelope at w = 0.03 world units (TETRA_W gives another), the gap
/// before the objects. Every shell of the loaded scene is built against its walls (as the world's rule names them)
/// up to each phase from the search on, the best of three rounds: a phase is the difference. Then
/// the middle box's steps (as the measurements of the viewer step it) or one body's walk, six steps: the median.
/// Release, ~30 s: `cargo test --release -p tetra --test envelope the_boundary_of_the_standard_scenes -- --ignored
/// --nocapture`.
#[test]
#[ignore]
fn the_boundary_of_the_standard_scenes() {
    let width: f64 = wanted("TETRA_W").and_then(|w| w.first().copied()).unwrap_or(0.03);
    let city = City::boxes(CityLayout::Sunk, 200, 1);
    let mut city_objects = city_scene(&city);
    for p in city_objects.iter_mut().flat_map(|o| &mut o.positions) {
        *p = [p[0], p[2], -p[1]];
    }
    let suffix = format!("-{}", city.middle());
    let middle = (0..city_objects.len() as u32).rev().find(|&o| city_objects[o as usize].name.starts_with("box-") && city_objects[o as usize].name.ends_with(&suffix)).unwrap();
    let city_steps: Vec<Vec<(u32, Pose)>> = (1..=6).map(|k| vec![(middle, Pose { q: [0.0, k as f64 / 400.0, 0.0, 1.0], t: [0.02 * k as f64, 0.0, 0.0] })]).collect();
    let clutter = Clutter::MEASURED;
    let scenes = [("sunk 200", city_objects, city_steps), ("clutter 200 + 4 large", clutter_scene(&clutter), clutter_walk(&clutter, 1, 6))];
    println!("scene | w | shells | cut triangles | rows looked at | corners after the chords | ms, all shells: search | boundary | chords | the rest | a body's step ms (median of 6) | the shells' hash   (best of 3 rounds)");
    for (name, objects, steps) in scenes {
        let mut w = World::new(1);
        w.set_gap_mode(Some(0), Some(GapEnvelope::new(width))).unwrap();
        assert!(w.add_objects(objects).iter().all(|r| r.is_ok()), "{name}: an object is refused");
        assert!(w.unmeshed().is_empty(), "{name}: {:?}", w.unmeshed());
        let n = w.objects().len() as u32;
        let surfaces: Vec<Arc<Surface>> = (0..n).map(|o| w.prepared()[o as usize].surface.clone().unwrap_or_else(|| Arc::new(Surface::empty()))).collect();
        let boxes: Vec<Option<Aabb>> = surfaces.iter().map(|s| (!s.triangles.is_empty()).then(|| Aabb::of(&s.vertices))).collect();
        let held: BTreeSet<u32> = w.gapped().into_iter().collect();
        let jobs: Vec<(u32, Vec<&Surface>, Envelope)> = held
            .iter()
            .map(|&x| {
                let bx = boxes[x as usize].unwrap();
                let walls = (0..n).filter(|&o| o != x && boxes[o as usize].is_some_and(|c| c.meets(&bx)) && (!held.contains(&o) || o < x));
                (x, walls.map(|o| &*surfaces[o as usize]).collect(), w.shell_envelope(x).unwrap())
            })
            .collect();
        let mut counts = EnvelopeCounts::default();
        let phase = |last: EnvelopePhase, counts: &mut EnvelopeCounts| {
            (0..3)
                .map(|_| {
                    *counts = EnvelopeCounts::default();
                    let t = Instant::now();
                    for (x, walls, e) in &jobs {
                        std::hint::black_box(enveloped_until(&surfaces[*x as usize], walls, e, last, counts));
                    }
                    ms(t)
                })
                .fold(f64::MAX, f64::min)
        };
        // The shells built, hashed (FNV-1a over their vertices and triangles): the same before and after a change that
        // keeps them (T1.18a).
        let mut hash: u64 = 0xcbf29ce484222325;
        for (x, walls, e) in &jobs {
            let g = enveloped(&surfaces[*x as usize], walls, e);
            for word in g.surface.vertices.iter().flatten().map(|&c| c as u64).chain(g.surface.triangles.iter().flatten().map(|&v| v as u64)) {
                hash = (hash ^ word).wrapping_mul(0x100000001b3);
            }
        }
        let search = phase(EnvelopePhase::Search, &mut counts);
        let to_boundary = phase(EnvelopePhase::Boundary, &mut counts);
        let to_chords = phase(EnvelopePhase::Chords, &mut counts);
        let corners = counts.corners;
        let whole = phase(EnvelopePhase::Assembly, &mut counts);
        let (boundary, chords) = (to_boundary - search, to_chords - to_boundary);
        let mut times: Vec<f64> = steps
            .iter()
            .map(|poses| {
                let t = Instant::now();
                w.set_poses(poses).unwrap();
                ms(t)
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "{name} | {width} | {} | {} | {} | {corners} | {search:.1} | {boundary:.1} | {chords:.1} | {:.1} | {:.2} | {hash:016x}",
            jobs.len(),
            counts.cut,
            counts.cells,
            whole - to_chords,
            times[times.len() / 2]
        );
    }
}

/// B-15: a box sunk in a wall of many triangles (`wall`, the box after the wall) at three sizes, and the two larger
/// among random scene points; with the gap mode on (the envelope at w = edge / 16) and, once, off (the box then holds
/// the curve it crosses the wall along). The vertices of the box's surface in the mesh and their stars (tets), the time
/// to take it out of a copy of the mesh with its vertices kept (its marks, inside and records only) and as the world
/// does. Release, ~10 s.
#[test]
#[ignore]
fn the_fan_over_a_fine_wall() {
    for (n, points, gap) in [(16usize, 0u32, true), (32, 0, true), (64, 0, true), (32, 0, false), (32, 1000, true), (64, 1000, true), (64, 4000, true)] {
        let case = wall(n, false, 0, "wall");
        let width = input_edge(&case.objects[1]) / 16.0;
        let mut w = World::new(case.seed);
        if gap {
            w.set_gap_mode(Some(2), Some(GapEnvelope::new(width))).unwrap();
        }
        for r in w.add_objects(case.objects.clone()) {
            r.unwrap();
        }
        if points > 0 {
            w.set_scene(scene_points(SceneKind::Random, points, 0, case.seed).unwrap()).unwrap();
            w.build(None).unwrap();
        }
        let p = w.placements()[1].clone();
        let mut walker = tetra::walk::Walker::new(1);
        let on: BTreeSet<u32> = p.facets.iter().flat_map(|&f| w.mesh().facets[f as usize].triangles.iter().flatten().copied()).collect();
        let stars: Vec<usize> = on.iter().map(|&v| walker.vertex_star(w.mesh(), v).len()).collect();
        let mut copy = w.mesh().clone();
        let t = Instant::now();
        unplace(&mut copy, &mut Remover::new(1), &[(1, &p.facets, &p.vertices)], &|_| true).unwrap();
        let kept = ms(t);
        let mut copy = w.mesh().clone();
        let t = Instant::now();
        let done = unplace(&mut copy, &mut Remover::new(1), &[(1, &p.facets, &p.vertices)], &|_| false).unwrap();
        let all = ms(t);
        println!(
            "wall {n} ({} triangles), {points} scene points, the gap mode {} | the box's {} vertices: stars at most {} tets, {:.0} on average | out with its vertices kept {kept:.2} ms, as the world takes it out {all:.2} ms ({} by the fill, {} by flips, {} by the cone, {} residuals)",
            5 * n * n,
            if gap { "on" } else { "off" },
            stars.len(),
            stars.iter().max().unwrap(),
            stars.iter().sum::<usize>() as f64 / stars.len() as f64,
            done.by_fill,
            done.by_flips,
            done.by_cone,
            done.residuals.len()
        );
    }
}

/// The wall of `wall` with the vertices of its top (z = 0) moved up or down by up to `amplitude` / 2 (world units): no
/// two of its top triangles are coplanar, few points cospherical (T6.24a: does the fan follow the flatness or the
/// density?).
fn bumpy(mut case: Case, amplitude: f64) -> Case {
    let mut rng = Rng::new(31);
    let slab = &mut case.objects[0];
    for p in slab.positions.iter_mut().filter(|p| p[2] == 0.0) {
        p[2] += amplitude * (rng.unit_f64() - 0.5);
    }
    case
}

/// Scene points in world units turned into grid points of a world's mapping.
fn to_grid(w: &World, points: &[[f64; 3]]) -> Vec<tetra::grid::Point> {
    let map = w.map().expect("a world with objects has a mapping");
    points.iter().map(|&p| map.to_grid(p).expect("a scene point in the cube")).collect()
}

/// How the scene points of a fan profile lie (T6.24b, the points that break the fan).
#[derive(Clone, Copy, Debug)]
enum Points {
    None,
    /// n random points in the cube (`SceneKind::Random`).
    Cube(u32),
    /// n random points in the layer of thickness 2 over the wall's top, but not in the box.
    Layer(u32),
    /// n random points within 2 of the box (its rest box grown by 2), but not in the wall.
    Around(u32),
}

/// One removed vertex of a fan profile: its kind (0 the object's, 1 a cut vertex of the shell, 2 an intersection
/// point, 3 a Steiner point), its star and link vertices, the time and the path (0 fill, 1 flips, 2 cone, 3 left in).
struct Removed {
    kind: usize,
    star: usize,
    link: usize,
    us: f64,
    path: usize,
    attempts: u32,
}

/// The slope of ln y over ln x (least squares; the points with x and y above 0).
fn slope(points: impl Iterator<Item = (f64, f64)>) -> f64 {
    let p: Vec<(f64, f64)> = points.filter(|&(x, y)| x > 0.0 && y > 0.0).map(|(x, y)| (x.ln(), y.ln())).collect();
    let n = p.len() as f64;
    let (mx, my) = (p.iter().map(|q| q.0).sum::<f64>() / n, p.iter().map(|q| q.1).sum::<f64>() / n);
    let sxy: f64 = p.iter().map(|q| (q.0 - mx) * (q.1 - my)).sum();
    let sxx: f64 = p.iter().map(|q| (q.0 - mx) * (q.0 - mx)).sum();
    sxy / sxx
}

/// The fan profile of one case (T6.24a; B-15): the box (object 1) sunk in a wall of 5 n^2 triangles taken out of a copy
/// of the mesh vertex by vertex, as `unplace` takes them (its marks and records first, then each vertex in ascending
/// order, the stuck ones again), each removal timed with its star, link and path; with the gap mode, then its shell
/// placed again: each vertex alone (the tets its insertion removes) and the whole placement (`place_open`). Returns the
/// removed vertices and prints a row.
fn fan_profile(n: usize, points: Points, gap: bool, amplitude: f64) -> Vec<Removed> {
    let mut case = wall(n, false, 0, "wall");
    if amplitude > 0.0 {
        case = bumpy(case, amplitude);
    }
    let width = input_edge(&case.objects[1]) / 16.0;
    let mut w = World::new(case.seed);
    if gap {
        w.set_gap_mode(Some(2), Some(GapEnvelope::new(width))).unwrap();
    }
    for r in w.add_objects(case.objects.clone()) {
        r.unwrap();
    }
    let mut rng = Rng::new(17);
    // The box's rest box: no scene point inside it.
    let in_box = |p: [f64; 3]| p[0].abs() <= 2.0 && p[1].abs() <= 2.0 && p[2] >= -1.0 && p[2] <= 7.0;
    let mut random = |count: u32, lo: [f64; 3], hi: [f64; 3], skip: &dyn Fn([f64; 3]) -> bool| {
        let mut out = Vec::new();
        while out.len() < count as usize {
            let p: [f64; 3] = [0, 1, 2].map(|k| lo[k] + (hi[k] - lo[k]) * rng.unit_f64());
            if !skip(p) {
                out.push(p);
            }
        }
        out
    };
    let scene = match points {
        Points::None => Vec::new(),
        Points::Cube(k) => scene_points(SceneKind::Random, k, 0, case.seed).unwrap(),
        Points::Layer(k) => to_grid(&w, &random(k, [-20.0, -20.0, 0.05], [20.0, 20.0, 2.0], &in_box)),
        Points::Around(k) => to_grid(&w, &random(k, [-4.0, -4.0, 0.05], [4.0, 4.0, 9.0], &in_box)),
    };
    if !scene.is_empty() {
        w.set_scene(scene).unwrap();
        w.build(None).unwrap();
    }
    assert!(w.unmeshed().is_empty(), "{:?}", w.unmeshed());
    let (p, repr) = (w.placements()[1].clone(), w.representation(1).clone());
    let mut copy = w.mesh().clone();
    let tets = copy.tet_count();
    let mut on: BTreeSet<u32> = p.vertices.iter().copied().collect();
    on.extend(p.facets.iter().flat_map(|&f| copy.facets[f as usize].triangles.iter().flatten().copied()));
    let kind_of = |v: u32| match p.vertices.iter().position(|&x| x == v) {
        Some(_) if copy.vertices[v as usize].kind() == VertexKind::Intersection as i32 => 2,
        Some(i) if repr.source.get(i).is_some_and(|&s| s == u32::MAX) => 1,
        Some(_) => 0,
        None => 3,
    };
    let kinds: BTreeMap<u32, usize> = on.iter().map(|&v| (v, kind_of(v))).collect();
    let t = Instant::now();
    unplace(&mut copy, &mut Remover::new(w.seed()), &[(1, &p.facets, &p.vertices)], &|_| true).unwrap();
    let unmark = ms(t);
    let (mut remover, mut walker) = (Remover::new(w.seed()), tetra::walk::Walker::new(w.seed()));
    let mut removed: Vec<Removed> = Vec::new();
    let mut todo: Vec<u32> = on.iter().copied().collect();
    let mut kept = 0;
    // The link of a stalled vertex: as in `unplace`, it is tried again only once its star changed (T6.25b).
    let mut stalled: BTreeMap<u32, Vec<[u32; 3]>> = BTreeMap::new();
    let mut skipped = 0;
    let started = Instant::now();
    loop {
        let mut stuck = Vec::new();
        for &v in &todo {
            if copy.vertices[v as usize].is_free() {
                continue;
            }
            if stalled.get(&v).is_some_and(|l| *l == remover.link_key(&copy, v)) {
                skipped += 1;
                stuck.push(v);
                continue;
            }
            let star: Vec<u32> = walker.vertex_star(&copy, v).to_vec();
            let link: BTreeSet<u32> = star.iter().flat_map(|&s| copy.tet(s).vertices()).filter(|&x| x != v).collect();
            let t = Instant::now();
            let done = remover.remove(&mut copy, v);
            let us = 1e3 * ms(t);
            let (path, attempts) = match done {
                Ok(tetra::ops::Removal::Fill) => (0, 1),
                Ok(tetra::ops::Removal::Flips(k)) => (1, 1 + k),
                Ok(tetra::ops::Removal::Cone(k)) => (2, 1 + k),
                Err(e) if e.rule == "kose-kisitli" => {
                    kept += 1;
                    continue;
                }
                Err(e) if e.rule == "silme-basarisiz" => {
                    stuck.push(v);
                    stalled.remove(&v);
                    if remover.stalled() {
                        stalled.insert(v, remover.link_key(&copy, v));
                    }
                    let flips = e.message.rsplit("after ").next().and_then(|s| s.split(' ').next()).and_then(|k| k.parse::<u32>().ok()).expect("the flips in the message");
                    (3, 1 + flips)
                }
                Err(e) => panic!("{e}"),
            };
            removed.push(Removed { kind: kinds[&v], star: star.len(), link: link.len(), us, path, attempts });
        }
        let done = stuck.is_empty() || stuck.len() == todo.len();
        todo = stuck;
        if done {
            break;
        }
    }
    let removal = ms(started);
    // The placement of the shell again (gap mode): each vertex alone, then the whole placement.
    let mut placed = String::from("-");
    if gap {
        let near = w.placements()[0].vertices.first().and_then(|&v| u32::try_from(copy.vertices[v as usize].raw_tet()).ok());
        let mut alone = copy.clone();
        let mut ins = Inserter::new(w.seed());
        let (mut cavity, mut most, mut count) = (0usize, 0usize, 0usize);
        let t = Instant::now();
        for &q in &repr.vertices {
            if let Ok((_, s)) = ins.insert_point(&mut alone, q, None, VertexKind::Input.flags(), -1, -1) {
                (cavity, most, count) = (cavity + s.removed.len(), most.max(s.removed.len()), count + 1);
            }
        }
        let vertex_step = ms(t);
        let mut whole = copy.clone();
        let mut ins = Inserter::new(w.seed());
        ins.set_near(near);
        ins.set_deep_fallback(Some(DEEP_STEINER));
        let (mut lifter, mut stall) = (Lifter::new(w.seed()), None);
        let st = sizes(&whole)[1];
        whole.open_objects.insert(1);
        let t = Instant::now();
        place_open(&mut whole, &mut ins, 1, &repr, &mut lifter, &mut stall).unwrap();
        let placement = ms(t);
        ins.end_deep_fallback();
        placed = format!(
            "{} vertices: each alone {vertex_step:.1} ms, cavity {:.0} tets on average, {most} at most; placed {placement:.1} ms, {} Steiner",
            count,
            cavity as f64 / count.max(1) as f64,
            sizes(&whole)[1] - st
        );
    }
    let total: f64 = removed.iter().map(|r| r.us).sum();
    let paths: Vec<String> = (0..4)
        .map(|k| {
            let of: Vec<&Removed> = removed.iter().filter(|r| r.path == k).collect();
            format!("{} {:.0}%", of.len(), 100.0 * of.iter().map(|r| r.us).sum::<f64>() / total.max(1e-9))
        })
        .collect();
    let kinds: Vec<String> = (0..4)
        .map(|k| {
            let of: Vec<&Removed> = removed.iter().filter(|r| r.kind == k).collect();
            let m = of.len().max(1) as f64;
            format!("{} (star {:.0}, {:.0} µs)", of.len(), of.iter().map(|r| r.star).sum::<usize>() as f64 / m, of.iter().map(|r| r.us).sum::<f64>() / m)
        })
        .collect();
    let star_max = removed.iter().map(|r| r.star).max().unwrap_or(0);
    let link_max = removed.iter().map(|r| r.link).max().unwrap_or(0);
    let m = removed.len().max(1) as f64;
    let left: Vec<&Removed> = removed.iter().filter(|r| r.path == 3).collect();
    let distinct = removed.iter().filter(|r| r.path < 3).count() + todo.len();
    println!(
        "wall {n} ({} triangles), {points:?}, gap {}{} | mesh {tets} tets | marks {unmark:.2} ms | removal {removal:.1} ms: {} vertices, star {star_max} / {:.0}, link {link_max} / {:.0}, attempts {} ({:.1} per vertex) | stuck {:.1} ms in {} removals, residuals {}, stalled retries skipped {skipped} | paths fill, flips, cone, left: {} | kinds own, cut, intersection, Steiner: {} | slope of the time on the star {:.2}, on star x link x attempts {:.2} | {placed}",
        5 * n * n,
        if gap { "on" } else { "off" },
        if amplitude > 0.0 { format!(", bumpy {amplitude}") } else { String::new() },
        removed.len(),
        removed.iter().map(|r| r.star).sum::<usize>() as f64 / m,
        removed.iter().map(|r| r.link).sum::<usize>() as f64 / m,
        removed.iter().map(|r| r.attempts).sum::<u32>(),
        removed.iter().map(|r| r.attempts).sum::<u32>() as f64 / distinct.max(1) as f64,
        left.iter().map(|r| r.us).sum::<f64>() / 1e3,
        left.len(),
        todo.len(),
        paths.join(", "),
        kinds.join(", "),
        slope(removed.iter().map(|r| (r.star as f64, r.us))),
        slope(removed.iter().map(|r| ((r.star * r.link) as f64 * r.attempts as f64, r.us))),
    );
    assert!(kept == 0 || !gap, "the shell's vertices are its own");
    removed
}

/// T6.24a (B-15; docs/mimari/yelpaze.md): the fan profile (`fan_profile`) of the walls of T6.23a (1.280, 5.120 and
/// 20.480 triangles) without scene points and among 1.000, with the gap mode (the envelope at w = edge / 16) and
/// without it, of a coarse wall (320 triangles) and of bumpy walls; then the slope of the removal's time on the star over the three walls. Release,
/// ~1 min: `cargo test --release --test envelope the_fan_profile -- --ignored --nocapture`.
#[test]
#[ignore]
fn the_fan_profile() {
    let mut all: Vec<Removed> = Vec::new();
    for (n, points, gap, amplitude) in [
        (8, Points::None, true, 0.0),
        (16, Points::None, true, 0.0),
        (32, Points::None, true, 0.0),
        (64, Points::None, true, 0.0),
        (16, Points::Cube(1000), true, 0.0),
        (32, Points::Cube(1000), true, 0.0),
        (64, Points::Cube(1000), true, 0.0),
        (16, Points::None, false, 0.0),
        (32, Points::None, false, 0.0),
        (64, Points::None, false, 0.0),
        (32, Points::None, true, 0.02),
        (64, Points::None, true, 0.02),
        (32, Points::None, true, 0.4),
    ] {
        let removed = fan_profile(n, points, gap, amplitude);
        if gap && amplitude == 0.0 && n >= 16 && matches!(points, Points::None) {
            all.extend(removed);
        }
    }
    println!(
        "the three walls without scene points, gap on: {} vertices, slope of the time on the star {:.2}, on star x link x attempts {:.2}",
        all.len(),
        slope(all.iter().map(|r| (r.star as f64, r.us))),
        slope(all.iter().map(|r| ((r.star * r.link) as f64 * r.attempts as f64, r.us)))
    );
}

/// T6.24b (docs/mimari/yelpaze.md): the points that break the fan, on the wall of 20.480 triangles with the gap mode:
/// as many random points in the cube, in a layer of thickness 2 over the wall, and around the box (`fan_profile`).
/// Release, ~30 s: `cargo test --release --test envelope the_fan_breakers -- --ignored --nocapture`.
#[test]
#[ignore]
fn the_fan_breakers() {
    for points in [Points::Cube(250), Points::Cube(1000), Points::Cube(4000), Points::Layer(250), Points::Layer(1000), Points::Layer(4000), Points::Around(50), Points::Around(250), Points::Around(1000)] {
        fan_profile(64, points, true, 0.0);
    }
}
