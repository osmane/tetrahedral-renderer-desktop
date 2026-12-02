//! Scenes of crossing and touching objects (T5.2a, T5.2b): the scenes of arsiv/gorevler/T5.2.md built from the
//! object scenes, surfaces built straight on grid points, and box pairs that touch before the object shift. Shared by
//! `intersect.rs` and `overlap.rs`.

use std::sync::Arc;
use tetra::grid::{Point, Q, S, SceneMap};
use tetra::scenes::{MotionKind, ObjectKind, SceneKind, axis_angle, motion_scene, object_scene, scene_points};
use tetra::surface::{ObjectInput, Surface, prepare, prepare_scene};
use tetra::world::{Pose, UpdateMode, World, rotation_centre};

/// An object scene's first object scaled per axis, turned about the origin by an angle about an axis, then moved.
pub fn shaped(kind: ObjectKind, param: u32, name: &str, scale: [f64; 3], turn: ([f64; 3], f64), at: [f64; 3]) -> ObjectInput {
    let mut o = object_scene(kind, param, 1).remove(0);
    o.name = name.into();
    let scaled: Vec<[f64; 3]> = o.positions.iter().map(|p| [0, 1, 2].map(|k| p[k] * scale[k])).collect();
    o.positions = Pose { q: axis_angle(turn.0, turn.1), t: at }.apply(&scaled, [0.0; 3]);
    o
}

pub fn cube(name: &str, half: [f64; 3], turn: ([f64; 3], f64), at: [f64; 3]) -> ObjectInput {
    shaped(ObjectKind::Box, 0, name, [half[0] / 1.5, half[1] / 1.0, half[2] / 2.0], turn, at)
}

pub fn sphere(name: &str, r: f64, turn: ([f64; 3], f64), at: [f64; 3]) -> ObjectInput {
    shaped(ObjectKind::Icosphere, 2, name, [r; 3], turn, at)
}

pub const STILL: ([f64; 3], f64) = ([0.0, 0.0, 1.0], 0.0);

pub fn crossing_scenes() -> Vec<(String, Vec<ObjectInput>)> {
    let mut scenes = vec![
        ("face to face boxes".to_string(), vec![cube("a", [1.0; 3], STILL, [0.0; 3]), cube("b", [1.0, 0.6, 0.7], STILL, [1.6, 0.1, -0.15])]),
        (
            "corner into a box".into(),
            vec![cube("a", [1.0; 3], STILL, [0.0; 3]), cube("b", [0.5; 3], ([1.0, -1.0, 0.3], 0.95), [1.0 + 0.62, 0.11, -0.07])],
        ),
        (
            "edge into a box".into(),
            vec![cube("a", [1.0; 3], STILL, [0.0; 3]), cube("b", [0.5, 0.5, 0.6], ([0.0, 0.0, 1.0], 0.785), [1.0 + 0.55, 0.13, 0.05])],
        ),
        (
            "turned boxes".into(),
            vec![cube("a", [1.0, 0.8, 0.9], ([1.0, 2.0, 3.0], 0.4), [0.0; 3]), cube("b", [0.9, 0.7, 1.1], ([-2.0, 1.0, 0.5], 1.1), [0.8, 0.5, 0.3])],
        ),
    ];
    for (i, depth) in [0.1, 0.3, 0.5, 0.7, 0.9].into_iter().enumerate() {
        scenes.push((
            format!("icosphere through a box wall {i}"),
            vec![cube("box", [1.5, 1.0, 2.0], STILL, [0.0; 3]), sphere("ball", 0.5, ([0.3, 0.5, 1.0], 0.2), [1.5 + 0.5 - depth, 0.3, -0.5])],
        ));
    }
    for overlap in [0.2, 0.5, 0.9] {
        scenes.push((
            format!("icospheres overlapping by {overlap}"),
            vec![sphere("a", 1.0, STILL, [0.0; 3]), sphere("b", 1.0, ([1.0, 1.0, 0.0], 0.7), [2.0 - overlap, 0.05, 0.1])],
        ));
    }
    scenes.push((
        "cylinder through a box".into(),
        vec![
            cube("box", [1.0; 3], STILL, [0.0; 3]),
            shaped(ObjectKind::CylinderFanCap, 16, "cylinder", [0.4, 0.4, 1.5], ([1.0, 0.0, 0.0], 0.12), [0.2, -0.1, 0.05]),
        ],
    ));
    scenes.push((
        "three icospheres".into(),
        vec![
            sphere("a", 1.0, STILL, [0.0; 3]),
            sphere("b", 1.0, ([1.0, 0.0, 0.0], 0.5), [1.2, 0.0, 0.0]),
            sphere("c", 1.0, ([0.0, 1.0, 1.0], 0.9), [0.6, 1.0, 0.1]),
        ],
    ));
    scenes.push(("nested boxes".into(), vec![cube("outer", [1.5, 1.0, 2.0], STILL, [0.0; 3]), cube("inner", [0.5, 0.4, 0.6], STILL, [0.1, 0.0, -0.2])]));
    scenes.push((
        "box through Schönhardt".into(),
        vec![
            shaped(ObjectKind::Schonhardt, 0, "prism", [1.0; 3], STILL, [0.0; 3]),
            cube("post", [0.25, 0.3, 1.2], ([1.0, 2.0, 0.0], 0.15), [0.05, -0.02, 0.75]),
        ],
    ));
    scenes
}

/// A world with the objects at rest and `points` random scene points of the seed.
pub fn world_of(objects: &[ObjectInput], points: u32, seed: u64) -> World {
    let mut w = World::new(seed);
    w.set_mode(UpdateMode::Rebuild);
    for r in w.add_objects(objects.to_vec()) {
        r.unwrap_or_else(|e| panic!("{e}"));
    }
    w.set_scene(scene_points(SceneKind::Random, points, 0, seed).unwrap()).unwrap();
    w.build(None).unwrap();
    w
}

/// The overlapping states of T5.2c (arsiv/gorevler/T5.2.md), one world at a time: the crossing scenes with
/// `points` scene points of `seed`, then every tenth step of the four crossing sequences (100 steps, their own seeds and
/// scene points), each applied straight to the sequence's world at rest (every step gives the poses of all the objects
/// that move). A state with an object out of the mesh is left out; there is none (the cylinder's step 60, whose
/// placement stalls within the grid's depth, B-5, is placed with Steiner points below it: T6.16c).
pub fn overlap_worlds(points: u32, seed: u64) -> impl Iterator<Item = (String, World)> {
    let scenes = crossing_scenes().into_iter().map(move |(name, objects)| (name, world_of(&objects, points, seed)));
    let steps = MotionKind::CROSSING.into_iter().flat_map(|kind| {
        let scene = motion_scene(kind, 100);
        (9..100).step_by(10).filter_map(move |k| {
            let mut w = world_of(&scene.objects, scene.points, scene.seed);
            w.set_poses(&scene.steps[k]).unwrap();
            w.unmeshed().is_empty().then(|| (format!("{} step {}", kind.name(), k + 1), w))
        })
    });
    scenes.chain(steps)
}

pub fn surfaces_of(objects: &[ObjectInput]) -> Vec<Surface> {
    let (_, prepared) = prepare_scene(objects).unwrap();
    prepared.into_iter().map(|p| Arc::unwrap_or_clone(p.surface.unwrap_or_else(|| panic!("{:?}", p.report.rejected)))).collect()
}

/// A surface from grid points directly, translated by `shift` after rounding (an offset off the Q lattice builds a
/// near coincidence): the mapping with centre 0 and scale 1 gives the points back exactly (they are multiples of Q).
pub fn grid_surface(name: &str, points: &[Point], triangles: &[[u32; 3]], shift: Point) -> Surface {
    assert!(points.iter().all(|p| p.iter().all(|c| c % Q == 0)));
    let map = SceneMap { center: [0.0; 3], scale: 1.0 };
    let positions = points.iter().map(|p| p.map(|c| (c - S / 2) as f64)).collect();
    let p = prepare(&map, &ObjectInput { name: name.into(), positions, triangles: triangles.to_vec() });
    let mut s = Arc::unwrap_or_clone(p.surface.unwrap_or_else(|| panic!("{name}: {:?}", p.report.rejected)));
    for v in &mut s.vertices {
        (0..3).for_each(|k| v[k] += shift[k]);
    }
    for f in &mut s.facets {
        f.offset += (0..3).map(|k| f.normal[k] * shift[k] as i128).sum::<i128>();
    }
    s
}

/// The triangles of a hexahedron whose corner k is origin + bit0 u + bit1 v + bit2 w (the quads of `object_scene`'s
/// box); preparation turns them outward.
pub const HEX: [[u32; 3]; 12] = [[0, 4, 6], [0, 6, 2], [1, 3, 7], [1, 7, 5], [0, 1, 5], [0, 5, 4], [2, 6, 7], [2, 7, 3], [0, 2, 3], [0, 3, 1], [4, 5, 7], [4, 7, 6]];

pub fn hex(origin: Point, u: Point, v: Point, w: Point) -> Vec<Point> {
    (0..8).map(|k| [0, 1, 2].map(|i| origin[i] + (k & 1) as i64 * u[i] + (k >> 1 & 1) as i64 * v[i] + (k >> 2 & 1) as i64 * w[i])).collect()
}

pub fn grid_box(lo: Point, hi: Point) -> Vec<Point> {
    hex(lo, [hi[0] - lo[0], 0, 0], [0, hi[1] - lo[1], 0], [0, 0, hi[2] - lo[2]])
}

pub const C: i64 = S / 2;

/// The box [C - 8Q, C + 8Q]^3.
pub fn grid_a() -> Surface {
    grid_surface("a", &grid_box([C - 8 * Q; 3], [C + 8 * Q; 3]), &HEX, [0; 3])
}

/// A near coincidence (docs/mimari/ic-ice-gecme.md "5. İnceltme"): B's base plane x - z/4 = c crosses A's edge
/// (y, z) = (C - 8Q, C - 8Q) at 64 units from A's corner x = C + 8Q; on the grid 2^8 that point rounds onto the corner.
/// B is shifted by (0, 0, 256), so c = X1 - Z0/4 - 64.
pub fn near_coincidence() -> [Surface; 2] {
    let (x1, y0, z0) = (C + 8 * Q, C - 8 * Q, C - 8 * Q);
    let b = hex([x1 - 3 * Q, y0 - 4 * Q, z0 - 12 * Q], [6 * Q, 0, 24 * Q], [0, 24 * Q, 0], [8 * Q, 0, -8 * Q]);
    [grid_a(), grid_surface("b", &b, &HEX, [0, 0, 256])]
}

/// The turns of the touching pairs of B-6 (docs/bulgular/B-6.md): a name, the axis and the angle in radians.
pub const TURNS: [(&str, [f64; 3], f64); 3] = [("z 0.25", [0.0, 0.0, 1.0], 0.25), ("x 0.3", [1.0, 0.0, 0.0], 0.3), ("(1, 2, 3) 0.4", [1.0, 2.0, 3.0], 0.4)];

/// The step that turns the objects together about the centre of all their positions by an angle about an axis: each
/// object turns about its own centre and moves so that the scene turns as one body.
pub fn turned_together(objects: &[ObjectInput], axis: [f64; 3], angle: f64) -> Vec<(u32, Pose)> {
    let all: Vec<[f64; 3]> = objects.iter().flat_map(|o| o.positions.iter().copied()).collect();
    let c = rotation_centre(&all);
    let q = axis_angle(axis, angle);
    let r = Pose { q, t: [0.0; 3] }.rotation();
    objects
        .iter()
        .enumerate()
        .map(|(k, o)| {
            let ck = rotation_centre(&o.positions);
            let d = [0, 1, 2].map(|i| ck[i] - c[i]);
            (k as u32, Pose { q, t: [0, 1, 2].map(|i| (0..3).map(|j| r[i][j] * d[j]).sum::<f64>() + c[i] - ck[i]) })
        })
        .collect()
}

/// Box pairs whose sides, edges or corners coincide before the shift: face to face, stacked, edge to edge and corner
/// to corner, at whole positions, and the same with the second box turned by quarter turns.
pub fn touching_pairs() -> Vec<(String, Vec<ObjectInput>)> {
    let sizes = [[1.0, 1.0, 1.0], [0.5, 0.75, 1.25], [1.5, 0.5, 0.5], [0.25, 1.0, 0.75]];
    let mut out = Vec::new();
    let mut add = |what: String, half: [f64; 3], turn: ([f64; 3], f64), dir: [f64; 3], slide: [f64; 3]| {
        // The turned half sizes are a permutation of `half` (quarter turns only).
        let turned = shaped(ObjectKind::Box, 0, "b", [half[0] / 1.5, half[1], half[2] / 2.0], turn, [0.0; 3]);
        let ext = [0, 1, 2].map(|k| (turned.positions.iter().map(|p| p[k].abs()).fold(0.0, f64::max) * 1e4).round() / 1e4);
        let at = [0, 1, 2].map(|k| dir[k] * (1.0 + ext[k]) + slide[k]);
        let b = shaped(ObjectKind::Box, 0, "b", [half[0] / 1.5, half[1], half[2] / 2.0], turn, at);
        out.push((what, vec![cube("a", [1.0; 3], STILL, [0.0; 3]), b]));
    };
    let mut n = 0;
    for (i, half) in sizes.iter().enumerate() {
        for dir in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0]] {
            add(format!("face to face {i} {dir:?}"), *half, STILL, dir, [0.0, 0.0, 0.25 * i as f64]);
            n += 1;
        }
        for dir in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            add(format!("stacked {i} {dir:?}"), *half, STILL, dir, [0.5, -0.25, 0.0]);
            n += 1;
        }
        for dir in [[1.0, 1.0, 0.0], [-1.0, 1.0, 0.0], [1.0, 0.0, -1.0]] {
            add(format!("edge to edge {i} {dir:?}"), *half, STILL, dir, [0.0; 3]);
            n += 1;
        }
        for dir in [[1.0, 1.0, 1.0], [-1.0, 1.0, -1.0], [1.0, -1.0, 1.0]] {
            add(format!("corner to corner {i} {dir:?}"), *half, STILL, dir, [0.0; 3]);
            n += 1;
        }
    }
    // 4 sizes x 12 = 48; two more face to face along z with a slide.
    add("face to face z".into(), sizes[1], STILL, [0.0, 0.0, 1.0], [0.25, 0.5, 0.0]);
    add("face to face -z".into(), sizes[2], STILL, [0.0, 0.0, -1.0], [-0.5, 0.0, 0.0]);
    n += 2;
    assert_eq!(n, 50);
    let quarter = std::f64::consts::FRAC_PI_2;
    for (i, axis) in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].into_iter().enumerate() {
        for turns in 1..=3 {
            for dir in [[1.0, 0.0, 0.0], [0.0, 1.0, 1.0], [-1.0, -1.0, 1.0]] {
                add(format!("turned {i} x{turns} {dir:?}"), sizes[1], (axis, quarter * turns as f64), dir, [0.0; 3]);
            }
        }
    }
    out
}
