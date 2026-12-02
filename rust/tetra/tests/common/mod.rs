//! Helpers shared by the placement, visibility and motion tests (`recovery.rs`, `facets.rs`, `visibility.rs`, `camera.rs`,
//! `motion.rs`).
#![allow(dead_code)]

pub mod big;
pub mod cdt;
pub mod compare;
pub mod crossing;
pub mod oracle;
pub mod placed;
pub mod sight;
pub mod stall;
pub mod wide;

use std::sync::Arc;
use std::time::Instant;

use tetra::grid::{Point, Q, S, SceneMap};
use tetra::mesh::{Mesh, VertexKind, reason};
use tetra::ops::{Inserter, brio_order};
use tetra::recover::{Placement, PlacementStats, place_object};
use tetra::rng::Rng;
use tetra::scenes::{SceneKind, scene_points};
use tetra::surface::{ObjectInput, Surface, prepare, prepare_scene};

pub const SEED: u64 = 11;

/// Prepares the objects as one scene and places them in order into the cube mesh (after `skeleton` random points,
/// which production never does, K11: they only make recovery harder).
pub fn place_all(objects: &[ObjectInput], skeleton: u32, seed: u64) -> (Mesh, Vec<Surface>, Vec<Placement>) {
    let (_, prepared) = prepare_scene(objects).unwrap();
    let surfaces: Vec<Surface> = prepared.into_iter().map(|p| Arc::unwrap_or_clone(p.surface.unwrap_or_else(|| panic!("{:?}", p.report.rejected)))).collect();
    place_surfaces(objects, surfaces, skeleton, seed)
}

/// Prepares the objects as one scene with their own mapping. Without the object shift (removed in T5.10c) this is the
/// scene's preparation; the tests of exact contacts and coincidences name their scenes by it.
pub fn prepare_unshifted(objects: &[ObjectInput]) -> Vec<Surface> {
    let all: Vec<[f64; 3]> = objects.iter().flat_map(|o| o.positions.iter().copied()).collect();
    let map = SceneMap::from_points(&all).unwrap();
    objects.iter().map(|o| Arc::unwrap_or_clone(prepare(&map, o).surface.unwrap_or_else(|| panic!("{}", o.name)))).collect()
}

/// `scene` with the objects prepared by `prepare_unshifted`.
pub fn scene_unshifted(objects: &[ObjectInput], points: &[Point], seed: u64) -> (Mesh, Vec<Surface>, Vec<Placement>) {
    let (mut mesh, surfaces, placements) = place_surfaces(objects, prepare_unshifted(objects), 0, seed);
    insert_scene_points(&mut mesh, points, seed);
    (mesh, surfaces, placements)
}

fn place_surfaces(objects: &[ObjectInput], surfaces: Vec<Surface>, skeleton: u32, seed: u64) -> (Mesh, Vec<Surface>, Vec<Placement>) {
    let mut mesh = Mesh::new_cube(seed);
    let mut ins = Inserter::new(seed);
    if skeleton > 0 {
        let points = brio_order(&scene_points(SceneKind::Random, skeleton, 0, seed).unwrap(), seed);
        ins.insert_points(&mut mesh, &points, VertexKind::VolumeSteiner.flags()).unwrap();
    }
    let placements = surfaces
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let start = Instant::now();
            let p = place_object(&mut mesh, &mut ins, k as u32, s).unwrap_or_else(|e| panic!("{}: {e}", objects[k].name));
            println!("{:>22}  {}  {:.1} ms", objects[k].name, line(&p.stats), start.elapsed().as_secs_f64() * 1e3);
            p
        })
        .collect();
    (mesh, surfaces, placements)
}

/// A scene: objects placed into the cube mesh, then the given points (K11; those on a constraint or a vertex are
/// skipped), inserted in the mesh seed's BRIO order.
pub fn scene(objects: &[ObjectInput], points: &[Point], seed: u64) -> (Mesh, Vec<Surface>, Vec<Placement>) {
    let (mut mesh, surfaces, placements) = place_all(objects, 0, seed);
    insert_scene_points(&mut mesh, points, seed);
    (mesh, surfaces, placements)
}

fn insert_scene_points(mesh: &mut Mesh, points: &[Point], seed: u64) {
    let mut ins = Inserter::new(seed);
    for p in brio_order(points, seed) {
        match ins.insert_point(mesh, p, None, VertexKind::VolumeSteiner.flags(), -1, reason::SKELETON) {
            Ok(_) | Err(tetra::error::MeshError { rule: "kisit-ustu" | "ayni-konum", .. }) => {}
            Err(e) => panic!("{e}"),
        }
    }
}

pub fn random_points(n: usize, seed: u64) -> Vec<Point> {
    let mut rng = Rng::new(seed);
    (0..n).map(|_| [0; 3].map(|_| Q * rng.range(1, S / Q - 1))).collect()
}

pub fn line(s: &PlacementStats) -> String {
    format!(
        "vertices {:>5} segments {:>5}: natural {:>5} later {:>3} R1 {:>4} R2 {:>3} split {:>3} | steps R1 {} R2 {} R3 {} flips {} edge Steiner {} depth {} | facets {} natural {} F1 {} F2 {} (flips {}, points {}, facet Steiner {}) inside {}{}",
        s.vertices,
        s.segments,
        s.natural,
        s.later,
        s.by_flip,
        s.by_flips,
        s.split,
        s.r1,
        s.r2,
        s.r3,
        s.flips,
        s.edge_steiner,
        s.max_depth,
        s.facets,
        s.facets_natural,
        s.facets_by_flips,
        s.facets_split,
        s.f1,
        s.f2,
        s.facet_steiner,
        s.inside_tets,
        if s.steiner_warning() { "  E_UYARI exceeded" } else { "" }
    )
}

/// Grid point of a world point of a scene whose objects' bounding box has the longest edge [-1, 1] and its centre at
/// the origin (it maps to [S/4, 3S/4]): world units of 1/8 given as integers.
pub fn grid(eighths: [i64; 3]) -> Point {
    eighths.map(|k| S / 2 + k * (S / 32))
}

/// A concave step in eighths of a world unit: a tall block [-8, 0] x [-8, 8] x [-6, 6] joined to a low block
/// [0, 8] x [-8, 0] x [-6, 2] along part of its side x = 0. The reflex edges are x = y = 0 (z in [-6, 2]) and x = 0,
/// z = 2 (y in [-8, 0]); the line of the low block's edge y = 0, z = 2 goes on into the tall block, as does the plane
/// of its side y = 0.
pub fn step() -> ObjectInput {
    let corners: [[i32; 3]; 14] = [
        [-8, -8, -6], // 0..6: the floor z = -6, an L counterclockwise from above
        [8, -8, -6],
        [8, 0, -6],
        [0, 0, -6],
        [0, 8, -6],
        [-8, 8, -6],
        [0, -8, 2], // 6..10: the top of the low block
        [8, -8, 2],
        [8, 0, 2],
        [0, 0, 2],
        [-8, -8, 6], // 10..14: the top of the tall block
        [0, -8, 6],
        [0, 8, 6],
        [-8, 8, 6],
    ];
    // Wound counterclockwise seen from outside, facet by facet.
    let triangles = vec![
        [0, 2, 1], // floor z = -6
        [0, 3, 2],
        [0, 4, 3],
        [0, 5, 4],
        [0, 1, 7], // front y = -8, an L
        [0, 7, 6],
        [0, 6, 11],
        [0, 11, 10],
        [3, 8, 2], // the low block's back y = 0
        [3, 9, 8],
        [1, 2, 8], // the low block's side x = 8
        [1, 8, 7],
        [6, 7, 8], // the low block's top z = 2
        [6, 8, 9],
        [9, 3, 4], // the tall block's side x = 0 above and beside the low block, an L
        [9, 4, 12],
        [9, 12, 11],
        [9, 11, 6],
        [10, 11, 12], // the tall block's top z = 6
        [10, 12, 13],
        [0, 13, 5], // the tall block's side x = -8
        [0, 10, 13],
        [5, 12, 4], // the tall block's back y = 8
        [5, 13, 12],
    ];
    ObjectInput { name: "step".into(), positions: corners.iter().map(|c| c.map(|k| k as f64 / 8.0)).collect(), triangles }
}
