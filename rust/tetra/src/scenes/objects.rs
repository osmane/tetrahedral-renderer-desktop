//! Object scenes (T3.1): closed, outward surfaces in world units, as a glb would give them, open surfaces (K66,
//! T6.21c) and the broken surfaces that preparation must reject. docs/test-ve-dogrulama.md "Yüzey", "Ret"; docs/mimari/glb-ice-aktarma.md.
//!
//! They are generated only here; `tools/fixtures.js` takes them through Wasm and writes glb files, so the same
//! geometry is not written twice (K12). Angles use `cis`, a fixed series of basic IEEE operations, so native and Wasm
//! builds give bit-identical positions (library sin and cos may differ in the last bit).

use std::collections::BTreeMap;

use crate::grid::{Point, cis};
use crate::mesh::FACE_VERTICES;
use crate::predicates::orient3d;
use crate::rng::Rng;
use crate::surface::ObjectInput;
use crate::world::Pose;

use super::motion::axis_angle;

/// Object scenes; `param` of `object_scene` is given in brackets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    /// Subdivided icosahedron on the unit sphere [subdivisions; 2 gives 320 triangles].
    Icosphere = 0,
    /// Convex hull of random points with radius 0.85..1 (long thin triangles) [points].
    RandomConvex = 1,
    /// Box with half sizes 1.5, 1, 2.
    Box = 2,
    /// Cylinder whose caps are fans around a centre vertex [sides].
    CylinderCentredCap = 3,
    /// Cylinder whose caps are fans from their first rim vertex, as many exporters write an n-gon [sides].
    CylinderFanCap = 4,
    /// Triangular prism with its top turned by 30 degrees and its sides split along the reflex diagonals.
    Schonhardt = 5,
    /// Box with half sizes 1, 1, 0.01.
    Slab = 6,
    /// Hexagonal bipyramid, 3 long and 0.04 wide.
    Needle = 7,
    /// Two icospheres (2 subdivisions) at least the gap apart [gap in thousandths of the radius].
    NearPair = 8,
    /// Box without its last triangle: an open surface (K66; until T6.21c rejected with `acik-yuzey`).
    OpenBox = 9,
    /// Two boxes sharing an edge (rejected: `manifold-olmayan-kenar`).
    EdgeSharingBoxes = 10,
    /// Two boxes sharing a corner (rejected: `sikismis-kose`).
    CornerSharingBoxes = 11,
    /// Box with one triangle turned (rejected: `karisik-yon`).
    MixedBox = 12,
    /// Box with every triangle turned (accepted, turned with a warning).
    InwardBox = 13,
    /// The box and an icosphere of radius 0.5 (2 subdivisions, slightly turned) half through its +x wall: two crossing
    /// objects (T5.2c2; the overlapping scene of the viewer, the Wasm fixtures and the smoke test).
    BallThroughWall = 14,
    /// A square of side 4 in z = 0, its front up, as four triangles about its centre: an open surface (K66).
    Plane = 15,
    /// The square with a square hole of side 1.5 in its middle: an open surface with two boundary loops (K66).
    HoledPlane = 16,
    /// A square ground of side 6 in z = 0 listed first, a box standing on it, a box sunk through it and a box above
    /// it (T6.21c; docs/mimari/acik-yuzeyler.md "6."): the boxes that meet the ground take a gap, the ground stays
    /// whole.
    BoxesOnPlane = 17,
}

impl ObjectKind {
    pub const ALL: [ObjectKind; 18] = [
        Self::Icosphere,
        Self::RandomConvex,
        Self::Box,
        Self::CylinderCentredCap,
        Self::CylinderFanCap,
        Self::Schonhardt,
        Self::Slab,
        Self::Needle,
        Self::NearPair,
        Self::OpenBox,
        Self::EdgeSharingBoxes,
        Self::CornerSharingBoxes,
        Self::MixedBox,
        Self::InwardBox,
        Self::BallThroughWall,
        Self::Plane,
        Self::HoledPlane,
        Self::BoxesOnPlane,
    ];

    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.get(code as usize).copied()
    }

    /// Name of the scene; also the object name (with a suffix when there are two) and the fixture file name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Icosphere => "icosphere",
            Self::RandomConvex => "random-convex",
            Self::Box => "box",
            Self::CylinderCentredCap => "cylinder-centred-cap",
            Self::CylinderFanCap => "cylinder-fan-cap",
            Self::Schonhardt => "schonhardt",
            Self::Slab => "slab",
            Self::Needle => "needle",
            Self::NearPair => "near-pair",
            Self::OpenBox => "open-box",
            Self::EdgeSharingBoxes => "edge-sharing-boxes",
            Self::CornerSharingBoxes => "corner-sharing-boxes",
            Self::MixedBox => "mixed-box",
            Self::InwardBox => "inward-box",
            Self::BallThroughWall => "ball-through-wall",
            Self::Plane => "plane",
            Self::HoledPlane => "holed-plane",
            Self::BoxesOnPlane => "boxes-on-a-plane",
        }
    }

    /// The parameter used when none is given (0).
    pub fn default_param(self) -> u32 {
        match self {
            Self::Icosphere => 2,
            Self::RandomConvex => 200,
            Self::CylinderCentredCap | Self::CylinderFanCap => 16,
            Self::NearPair => 200,
            _ => 0,
        }
    }
}

/// The objects of a scene. `param` 0 takes the kind's default; sizes are clamped to what the scene can build
/// (icosphere 0..=5 subdivisions, convex hull 4..=5,000 points, cylinder 3..=1,000 sides).
pub fn object_scene(kind: ObjectKind, param: u32, seed: u64) -> Vec<ObjectInput> {
    let param = if param == 0 { kind.default_param() } else { param };
    let one = |name: &str, (positions, triangles): Shape| vec![ObjectInput { name: name.into(), positions, triangles }];
    match kind {
        ObjectKind::Icosphere => one(kind.name(), icosphere(param.min(5))),
        ObjectKind::RandomConvex => one(kind.name(), random_convex(param.clamp(4, 5000), seed)),
        ObjectKind::Box => one(kind.name(), cuboid([1.5, 1.0, 2.0])),
        ObjectKind::CylinderCentredCap => one(kind.name(), cylinder(param.clamp(3, 1000), 0.75, 2.0, true)),
        ObjectKind::CylinderFanCap => one(kind.name(), cylinder(param.clamp(3, 1000), 0.75, 2.0, false)),
        ObjectKind::Schonhardt => one(kind.name(), schonhardt()),
        ObjectKind::Slab => one(kind.name(), cuboid([1.0, 1.0, 0.01])),
        ObjectKind::Needle => one(kind.name(), needle()),
        ObjectKind::NearPair => {
            let gap = param as f64 / 1000.0;
            let shift = 1.0 + gap / 2.0;
            ["near-a", "near-b"]
                .iter()
                .zip([-shift, shift])
                .map(|(name, dx)| {
                    let (positions, triangles) = icosphere(2);
                    ObjectInput { name: (*name).into(), positions: moved(&positions, [dx, 0.0, 0.0]), triangles }
                })
                .collect()
        }
        ObjectKind::OpenBox => {
            let (positions, mut triangles) = cuboid([1.5, 1.0, 2.0]);
            triangles.pop();
            one(kind.name(), (positions, triangles))
        }
        ObjectKind::EdgeSharingBoxes => one(kind.name(), joined(cuboid([0.5; 3]), [1.0, 1.0, 0.0])),
        ObjectKind::CornerSharingBoxes => one(kind.name(), joined(cuboid([0.5; 3]), [1.0, 1.0, 1.0])),
        ObjectKind::MixedBox => {
            let (positions, mut triangles) = cuboid([1.5, 1.0, 2.0]);
            triangles[3].swap(1, 2);
            one(kind.name(), (positions, triangles))
        }
        ObjectKind::InwardBox => {
            let (positions, mut triangles) = cuboid([1.5, 1.0, 2.0]);
            triangles.iter_mut().for_each(|t| t.swap(1, 2));
            one(kind.name(), (positions, triangles))
        }
        ObjectKind::BallThroughWall => {
            // The scene "icosphere through a box wall 2" of the crossing tests: turned, the ball has no vertex on the
            // wall's plane, so the surfaces cross without an exact contact.
            let (wall, wall_triangles) = cuboid([1.5, 1.0, 2.0]);
            let (unit, triangles) = icosphere(2);
            let small: Vec<[f64; 3]> = unit.iter().map(|p| p.map(|c| 0.5 * c)).collect();
            let ball = Pose { q: axis_angle([0.3, 0.5, 1.0], 0.2), t: [1.5, 0.3, -0.5] }.apply(&small, [0.0; 3]);
            vec![
                ObjectInput { name: "wall".into(), positions: wall, triangles: wall_triangles },
                ObjectInput { name: "ball".into(), positions: ball, triangles },
            ]
        }
        ObjectKind::Plane => one(kind.name(), square(2.0)),
        ObjectKind::HoledPlane => one(kind.name(), holed_square(2.0, 0.75)),
        ObjectKind::BoxesOnPlane => {
            // Corners off the ground's diagonals, so that no box edge meets one of its edges at a point.
            let at = |name: &str, lo: [f64; 3], hi: [f64; 3]| {
                let (positions, triangles) = cuboid([0, 1, 2].map(|k| (hi[k] - lo[k]) / 2.0));
                ObjectInput { name: name.into(), positions: moved(&positions, [0, 1, 2].map(|k| (hi[k] + lo[k]) / 2.0)), triangles }
            };
            let (positions, triangles) = square(3.0);
            vec![
                ObjectInput { name: "ground".into(), positions, triangles },
                at("standing", [-2.2, -0.5, 0.0], [-0.8, 0.7, 1.0]),
                at("sunk", [0.3, -1.6, -0.6], [1.5, -0.4, 0.8]),
                at("above", [0.4, 0.9, 0.5], [1.6, 2.1, 1.3]),
            ]
        }
    }
}

/// A square from -`half` to `half` in z = 0, counterclockwise seen from +z, as four triangles about its centre.
fn square(half: f64) -> Shape {
    let positions = vec![[-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0], [0.0; 3]];
    (positions, vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]])
}

/// The square from -`half` to `half` in z = 0 without the square from -`hole` to `hole`: eight triangles between the
/// outer corners 0-3 and the inner corners 4-7, counterclockwise seen from +z.
fn holed_square(half: f64, hole: f64) -> Shape {
    let corner = |r: f64, i: u32| [if i == 1 || i == 2 { r } else { -r }, if i >= 2 { r } else { -r }, 0.0];
    let positions = (0..4).map(|i| corner(half, i)).chain((0..4).map(|i| corner(hole, i))).collect();
    let triangles = (0..4u32).flat_map(|i| [[i, (i + 1) % 4, 4 + (i + 1) % 4], [i, 4 + (i + 1) % 4, 4 + i]]).collect();
    (positions, triangles)
}

type Shape = (Vec<[f64; 3]>, Vec<[u32; 3]>);

fn moved(positions: &[[f64; 3]], by: [f64; 3]) -> Vec<[f64; 3]> {
    positions.iter().map(|p| [p[0] + by[0], p[1] + by[1], p[2] + by[2]]).collect()
}

/// A shape and its copy moved by `by`, as one object (their vertices weld where they meet).
fn joined((mut positions, mut triangles): Shape, by: [f64; 3]) -> Shape {
    let base = positions.len() as u32;
    let copy = moved(&positions, by);
    let more: Vec<[u32; 3]> = triangles.iter().map(|t| t.map(|i| i + base)).collect();
    positions.extend(copy);
    triangles.extend(more);
    (positions, triangles)
}

/// Box centred at the origin; corner k has the signs of bits (x, y, z) of k. Sides as outward quads.
fn cuboid(half: [f64; 3]) -> Shape {
    let positions = (0..8)
        .map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { half[i] } else { -half[i] }))
        .collect();
    let quads = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
    (positions, quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect())
}

/// Icosahedron on the unit sphere, each triangle split into four `level` times (midpoints pushed to the sphere).
pub(super) fn icosphere(level: u32) -> Shape {
    let t = (1.0 + 5f64.sqrt()) / 2.0;
    let unit = |v: [f64; 3]| {
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|c| c / len)
    };
    let mut positions: Vec<[f64; 3]> = [
        [-1.0, t, 0.0], [1.0, t, 0.0], [-1.0, -t, 0.0], [1.0, -t, 0.0], [0.0, -1.0, t], [0.0, 1.0, t],
        [0.0, -1.0, -t], [0.0, 1.0, -t], [t, 0.0, -1.0], [t, 0.0, 1.0], [-t, 0.0, -1.0], [-t, 0.0, 1.0],
    ]
    .into_iter()
    .map(unit)
    .collect();
    let mut triangles: Vec<[u32; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6],
        [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10],
        [8, 6, 7], [9, 8, 1],
    ];
    for _ in 0..level {
        let mut mid: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let mut split = Vec::with_capacity(4 * triangles.len());
        for [a, b, c] in triangles {
            let mut m = |x: u32, y: u32| {
                *mid.entry((x.min(y), x.max(y))).or_insert_with(|| {
                    let (p, q) = (positions[x as usize], positions[y as usize]);
                    positions.push(unit([p[0] + q[0], p[1] + q[1], p[2] + q[2]]));
                    (positions.len() - 1) as u32
                })
            };
            let (ab, bc, ca) = (m(a, b), m(b, c), m(c, a));
            split.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        triangles = split;
    }
    (positions, triangles)
}

/// Cylinder of radius r and height h around the z axis with n sides; each side is a quad split along (b_i, t_j).
fn cylinder(n: u32, r: f64, h: f64, centred_caps: bool) -> Shape {
    let ring: Vec<[f64; 2]> = (0..n).map(|i| cis(std::f64::consts::TAU * i as f64 / n as f64)).collect();
    let mut positions: Vec<[f64; 3]> = ring.iter().map(|c| [r * c[0], r * c[1], -h / 2.0]).collect();
    positions.extend(ring.iter().map(|c| [r * c[0], r * c[1], h / 2.0]));
    let (bottom, top) = (|i: u32| i % n, |i: u32| n + i % n);
    let mut triangles = Vec::new();
    for i in 0..n {
        triangles.push([bottom(i), bottom(i + 1), top(i + 1)]);
        triangles.push([bottom(i), top(i + 1), top(i)]);
    }
    if centred_caps {
        positions.push([0.0, 0.0, -h / 2.0]);
        positions.push([0.0, 0.0, h / 2.0]);
        let (cb, ct) = (2 * n, 2 * n + 1);
        for i in 0..n {
            triangles.push([cb, bottom(i + 1), bottom(i)]);
            triangles.push([ct, top(i), top(i + 1)]);
        }
    } else {
        for i in 1..n - 1 {
            triangles.push([bottom(0), bottom(i + 1), bottom(i)]);
            triangles.push([top(0), top(i), top(i + 1)]);
        }
    }
    (positions, triangles)
}

/// Schönhardt's polyhedron: a triangular prism whose top is turned by 30 degrees; each side is split along its long
/// diagonal (a_k, b_k+1), which makes that edge reflex, so the polyhedron has no tetrahedralization without Steiner
/// points.
fn schonhardt() -> Shape {
    use std::f64::consts::TAU;
    let mut positions: Vec<[f64; 3]> = (0..3).map(|k| cis(TAU * k as f64 / 3.0)).map(|c| [c[0], c[1], 0.0]).collect();
    positions.extend((0..3).map(|k| cis(TAU * k as f64 / 3.0 + TAU / 12.0)).map(|c| [c[0], c[1], 1.5]));
    let (a, b) = (|k: u32| k % 3, |k: u32| 3 + k % 3);
    let mut triangles = vec![[a(0), a(2), a(1)], [b(0), b(1), b(2)]];
    for k in 0..3 {
        triangles.push([a(k), a(k + 1), b(k + 1)]);
        triangles.push([a(k), b(k + 1), b(k)]);
    }
    (positions, triangles)
}

/// Hexagonal bipyramid along z: a ring of radius 0.02 and apexes at z = -1.5 and 1.5.
fn needle() -> Shape {
    let mut positions: Vec<[f64; 3]> =
        (0..6).map(|i| cis(std::f64::consts::TAU * i as f64 / 6.0)).map(|c| [0.02 * c[0], 0.02 * c[1], 0.0]).collect();
    positions.extend([[0.0, 0.0, -1.5], [0.0, 0.0, 1.5]]);
    let mut triangles = Vec::new();
    for i in 0..6u32 {
        let j = (i + 1) % 6;
        triangles.push([i, j, 7]);
        triangles.push([j, i, 6]);
    }
    (positions, triangles)
}

/// Convex hull of `n` random points with radius 0.85..1, computed exactly on a 10^6 lattice (orient3d on integer
/// points, incremental with strictly visible faces). Points inside the hull or coplanar with it are left out.
fn random_convex(n: u32, seed: u64) -> Shape {
    const UNIT: f64 = 1e6;
    const SHIFT: i64 = 1 << 21;
    let mut rng = Rng::new(seed ^ 0xc0_4e_e0);
    let mut points: Vec<Point> = Vec::with_capacity(n as usize);
    while points.len() < n as usize {
        let v = [0; 3].map(|_| 2.0 * rng.unit_f64() - 1.0);
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if !(1e-3..=1.0).contains(&len) {
            continue;
        }
        let r = 0.85 + 0.15 * rng.unit_f64();
        let p = v.map(|c| (c / len * r * UNIT).round() as i64 + SHIFT);
        if !points.contains(&p) {
            points.push(p);
        }
    }
    let hull = convex_hull(&points);
    // Keep the used points in order of first use.
    let mut index: BTreeMap<usize, u32> = BTreeMap::new();
    let mut positions = Vec::new();
    let triangles = hull
        .iter()
        .map(|f| {
            f.map(|i| {
                *index.entry(i).or_insert_with(|| {
                    positions.push(points[i].map(|c| (c - SHIFT) as f64 / UNIT));
                    (positions.len() - 1) as u32
                })
            })
        })
        .collect();
    (positions, triangles)
}

/// Incremental convex hull with exact orient3d: outward triangles (orient3d(face, inner point) < 0).
fn convex_hull(p: &[Point]) -> Vec<[usize; 3]> {
    // The first four points not on one plane start the hull.
    let i1 = (1..p.len()).find(|&i| p[i] != p[0]).expect("two distinct points");
    let i2 = (i1 + 1..p.len())
        .find(|&i| crate::predicates::triangle_normal(&p[0], &p[i1], &p[i]) != [0; 3])
        .expect("three points off a line");
    let i3 = (i2 + 1..p.len()).find(|&i| orient3d(&p[0], &p[i1], &p[i2], &p[i]) != 0).expect("four points off a plane");
    let mut tet = [0, i1, i2, i3];
    if orient3d(&p[0], &p[i1], &p[i2], &p[i3]) < 0 {
        tet.swap(2, 3);
    }
    let mut faces: Vec<[usize; 3]> = FACE_VERTICES.iter().map(|f| f.map(|k| tet[k])).collect();
    let mut alive = vec![true; 4];
    // Directed edge (a, b) -> the face holding it in its counterclockwise order.
    let mut edge: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (f, v) in faces.iter().enumerate() {
        for k in 0..3 {
            edge.insert((v[k], v[(k + 1) % 3]), f);
        }
    }
    for q in 0..p.len() {
        if tet.contains(&q) {
            continue;
        }
        let visible: Vec<usize> = (0..faces.len())
            .filter(|&f| alive[f] && orient3d(&p[faces[f][0]], &p[faces[f][1]], &p[faces[f][2]], &p[q]) > 0)
            .collect();
        if visible.is_empty() {
            continue;
        }
        let mut horizon = Vec::new();
        for &f in &visible {
            let v = faces[f];
            for k in 0..3 {
                let (a, b) = (v[k], v[(k + 1) % 3]);
                if !visible.contains(&edge[&(b, a)]) {
                    horizon.push((a, b));
                }
            }
        }
        for &f in &visible {
            alive[f] = false;
            let v = faces[f];
            for k in 0..3 {
                edge.remove(&(v[k], v[(k + 1) % 3]));
            }
        }
        for (a, b) in horizon {
            let f = faces.len();
            faces.push([a, b, q]);
            alive.push(true);
            for e in [(a, b), (b, q), (q, a)] {
                edge.insert(e, f);
            }
        }
    }
    faces.into_iter().zip(alive).filter(|(_, a)| *a).map(|(f, _)| f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scene_is_reproducible_and_indexes_its_positions() {
        for kind in ObjectKind::ALL {
            let objects = object_scene(kind, 0, 3);
            assert_eq!(objects, object_scene(kind, 0, 3), "{kind:?}");
            for o in &objects {
                o.validate().unwrap();
                assert!(!o.triangles.is_empty());
            }
        }
    }
}
