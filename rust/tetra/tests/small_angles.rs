//! Facets that rounding breaks (T5.5; docs/mimari/kirik-parcalar.md). Measurement only (`--ignored`, release): where
//! the Steiner points of a turned object go. A fold is a constraint segment between two facets of the pose that come
//! from one rest facet: rounding broke the rest facet's coplanarity there. A crease is a segment between two rest
//! facets. Since K30 a broken polygon of five or more corners is a star; T5.5a measured the glb triangulation (git
//! history) and a prototype of the star.

use std::collections::BTreeMap;

use tetra::grid::depth;
use tetra::mesh::{Mesh, VertexKind, reason};
use tetra::recover::Placement;
use tetra::rng::Rng;
use tetra::scenes::{ObjectKind, axis_angle, object_scene};
use tetra::surface::Surface;
use tetra::world::{Origin, Pose, UpdateMode, World};

fn angle(u: [f64; 3], v: [f64; 3]) -> f64 {
    let dot = u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let len = |w: [f64; 3]| (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    (dot / (len(u) * len(v))).clamp(-1.0, 1.0).acos().to_degrees()
}

/// What one placement tells about its segments and Steiner points.
#[derive(Default)]
struct Tally {
    placed: u32,
    rejected: BTreeMap<&'static str, u32>,
    folds: u32,
    creases: u32,
    /// Steiner points by (kind, reason, on a fold / crease / facet split by rounding / whole facet).
    points: BTreeMap<(&'static str, &'static str, &'static str), u32>,
    /// Edge Steiner points by depth.
    depths: BTreeMap<u32, u32>,
    /// Fold dihedral deviations (degrees from flat), smallest and largest.
    fold_min: f64,
    fold_max: f64,
    /// Segments by the smallest angle at their ends with another segment (bins of 10°), and of them the split ones.
    by_angle: BTreeMap<u32, (u32, u32)>,
}

fn measure(mesh: &Mesh, p: &Placement, s: &Surface, origins: &[Origin], t: &mut Tally) {
    let local = |f: u32| p.facets.iter().position(|&g| g == f).expect("a facet of the object");
    let rest_of = |f: u32| origins[s.input_triangle[s.facets[local(f)].triangles[0] as usize] as usize][1];
    let mut pieces: BTreeMap<u32, u32> = BTreeMap::new();
    for f in 0..s.facets.len() as u32 {
        *pieces.entry(rest_of(p.facets[f as usize])).or_default() += 1;
    }
    // Original segments: their ids are registered in surface order from the smallest root.
    let base = mesh.segments.values().map(|g| g.root()).min().unwrap_or(0);
    let mut split_roots: BTreeMap<u64, u32> = BTreeMap::new();
    for g in mesh.segments.values() {
        let k = (g.root() - base) as usize;
        assert_eq!(g.wings, s.segments[k].facets.map(|f| p.facets[f as usize]), "segment ids follow the surface order");
        if g.depth > 0 {
            split_roots.insert(g.root(), g.depth);
        }
    }
    let fold = |facets: [u32; 2]| rest_of(facets[0]) == rest_of(facets[1]);
    let at = |v: u32| s.vertices[v as usize].map(|c| c as f64);
    for (k, seg) in s.segments.iter().enumerate() {
        let facets = seg.facets.map(|f| p.facets[f as usize]);
        if fold(facets) {
            t.folds += 1;
            let n = facets.map(|f| mesh.facets[f as usize].normal.map(|c| c as f64));
            let d = angle(n[0], n[1]);
            t.fold_min = if t.fold_min == 0.0 { d } else { t.fold_min.min(d) };
            t.fold_max = t.fold_max.max(d);
        } else {
            t.creases += 1;
        }
        // The smallest angle at either end between this segment and another one there.
        let mut smallest = 180.0f64;
        for (end, other) in [(seg.vertices[0], seg.vertices[1]), (seg.vertices[1], seg.vertices[0])] {
            let dir = |b: u32| [0, 1, 2].map(|i| at(b)[i] - at(end)[i]);
            for o in &s.segments {
                if o == seg || !o.vertices.contains(&end) {
                    continue;
                }
                let far = if o.vertices[0] == end { o.vertices[1] } else { o.vertices[0] };
                smallest = smallest.min(angle(dir(other), dir(far)));
            }
        }
        let bin = t.by_angle.entry((smallest / 10.0) as u32 * 10).or_default();
        bin.0 += 1;
        bin.1 += split_roots.contains_key(&(base + k as u64)) as u32;
    }
    for v in 8..mesh.vertices.len() {
        let r = &mesh.vertices[v];
        let kind = r.flags() >> 1 & 3;
        let why = if r.source_index() == reason::EDGE_RECOVERY { "R3" } else { "F2" };
        if kind == VertexKind::EdgeSteiner as i32 {
            let root = r.source() as u64;
            let facets = s.segments[(root - base) as usize].facets.map(|f| p.facets[f as usize]);
            *t.points.entry(("edge", why, if fold(facets) { "fold" } else { "crease" })).or_default() += 1;
            *t.depths.entry(depth(&mesh.positions[v])).or_default() += 1;
        } else if kind == VertexKind::FacetSteiner as i32 {
            let split = pieces[&rest_of(r.source() as u32)] > 1;
            *t.points.entry(("facet", why, if split { "split rest facet" } else { "whole rest facet" })).or_default() += 1;
        }
    }
}

#[test]
#[ignore]
fn where_the_splits_of_turned_objects_go() {
    for (kind, param) in [
        (ObjectKind::CylinderFanCap, 16),
        (ObjectKind::CylinderFanCap, 8),
        (ObjectKind::CylinderCentredCap, 16),
        (ObjectKind::Box, 0),
        (ObjectKind::Schonhardt, 0),
    ] {
        let o = object_scene(kind, param, 1).remove(0);
        // The turns of `rotated_objects_in_an_empty_cube` (rust/tetra/tests/motion.rs).
        let mut rng = Rng::new(42);
        let mut t = Tally::default();
        for _ in 0..200 {
            let mut w = World::new(1);
            w.set_mode(UpdateMode::Rebuild);
            w.add_object(o.clone()).unwrap();
            let q = axis_angle([0; 3].map(|_| 2.0 * rng.unit_f64() - 1.0), std::f64::consts::TAU * rng.unit_f64());
            // Every turn is applied (T5.16); one that cannot be placed leaves the object out of the mesh by a rule.
            w.set_poses(&[(0, Pose { q, t: [0.0; 3] })]).unwrap();
            if let Some(u) = w.unmeshed().first() {
                *t.rejected.entry(u.error.rule).or_default() += 1;
                continue;
            }
            t.placed += 1;
            measure(w.mesh(), &w.placements()[0], w.prepared()[0].surface.as_ref().unwrap(), &w.origins()[0], &mut t);
        }
        println!(
            "{:>22} {param:>3}: {} placed, rejected {:?}; segments per turn {:.1} folds, {:.1} creases; fold deviation {:.2e}..{:.2e} deg",
            kind.name(),
            t.placed,
            t.rejected,
            t.folds as f64 / t.placed as f64,
            t.creases as f64 / t.placed as f64,
            t.fold_min,
            t.fold_max
        );
        println!("    Steiner points per turn: {:?}", t.points.iter().map(|(k, n)| (k, (*n as f64 / t.placed as f64 * 10.0).round() / 10.0)).collect::<Vec<_>>());
        println!("    edge Steiner points by depth: {:?}", t.depths);
        println!("    segments by smallest angle at their ends (bin: count, split): {:?}", t.by_angle);
    }
}
