//! Experiment and test scenes: point sets (T1.3), objects (T3.1, `objects`), motion sequences (T5.1a, `motion`),
//! cities (T6.1, `city`) and the general overlap scene (this repository's T1.13b, `clutter`).
//! docs/mimari/katmanlar.md "Katmanlar", docs/test-ve-dogrulama.md "Test kümeleri". Points lie in the middle half of the cube on the input lattice (multiples
//! of Q), like mapped scene input (K14), are distinct and sorted; `ops::brio_order` gives the insertion order.

mod city;
mod clutter;
mod concave;
mod motion;
mod objects;
pub use city::{City, CityLayout, FLOOR, FLOOR_GAP, MARGIN, PARCEL, city_scene};
pub use clutter::{Clutter, clutter_scene, clutter_scene_with, clutter_walk, concave_bodies};
pub use motion::{MotionKind, MotionScene, axis_angle, motion_scene};
pub use objects::{ObjectKind, object_scene};

use crate::error::MeshError;
use crate::grid::{Point, Q, S};
use crate::mesh::{Mesh, TetId};
use crate::ops;
use crate::rng::Rng;

/// Point scenes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneKind {
    /// n uniform random points.
    Random = 0,
    /// A k x k x k lattice (n = k): dense cospherical and coplanar subsets.
    Grid = 1,
    /// n random points on a sphere, rounded to the lattice (nearly cospherical).
    Sphere = 2,
    /// Every integer point of the sphere of radius n, scaled: exactly cospherical.
    ExactSphere = 3,
    /// n points exactly on a tilted plane and `extra` random points off it.
    Plane = 4,
    /// n points exactly on a line.
    Line = 5,
}

impl SceneKind {
    pub fn from_code(code: u32) -> Option<Self> {
        [Self::Random, Self::Grid, Self::Sphere, Self::ExactSphere, Self::Plane, Self::Line].get(code as usize).copied()
    }
}

const LO: i64 = S / 4;
const HI: i64 = 3 * S / 4;
const CENTER: i64 = S / 2;

/// The points of a scene. `n` is the size parameter of the kind, `extra` the number of off-plane points (Plane).
pub fn scene_points(kind: SceneKind, n: u32, extra: u32, seed: u64) -> Result<Vec<Point>, MeshError> {
    let mut rng = Rng::new(seed ^ 0x5ce4_e000 ^ (kind as u64) << 40);
    let n = n as i64;
    let lattice = |rng: &mut Rng| [0; 3].map(|_| Q * rng.range(LO / Q, HI / Q));
    let mut points: Vec<Point> = match kind {
        SceneKind::Random => (0..n).map(|_| lattice(&mut rng)).collect(),
        SceneKind::Grid => {
            if n < 2 {
                return Err(size_error(kind, n, "at least 2 points per axis"));
            }
            let step = (HI - LO) / (n - 1) / Q * Q;
            (0..n * n * n).map(|m| [m % n, m / n % n, m / (n * n)].map(|i| LO + i * step)).collect()
        }
        SceneKind::Sphere => (0..n)
            .map(|_| {
                let d = random_direction(&mut rng);
                d.map(|c| CENTER + ((c * (S / 4) as f64) / Q as f64).round() as i64 * Q)
            })
            .collect(),
        SceneKind::ExactSphere => {
            if !(1..=1000).contains(&n) {
                return Err(size_error(kind, n, "radius 1..1000"));
            }
            let k = (S / 4) / n / Q * Q;
            integer_sphere(n).into_iter().map(|p| p.map(|c| CENTER + k * c)).collect()
        }
        SceneKind::Plane => {
            // c + s u + t v with u = w (5, 1, -2), v = w (1, -4, 3): |offset| <= 6 L w <= S/4.
            let reach = 1000;
            let w = (S / 4) / (6 * reach) / Q * Q;
            let (u, v) = ([5 * w, w, -2 * w], [w, -4 * w, 3 * w]);
            let mut points: Vec<Point> = (0..n)
                .map(|_| {
                    let (s, t) = (rng.range(-reach, reach), rng.range(-reach, reach));
                    [0, 1, 2].map(|i| CENTER + s * u[i] + t * v[i])
                })
                .collect();
            points.extend((0..extra).map(|_| lattice(&mut rng)));
            points
        }
        SceneKind::Line => {
            let reach = 100_000;
            let w = (S / 4) / (3 * reach) / Q * Q;
            let d = [3 * w, w, -2 * w];
            (0..n)
                .map(|_| {
                    let t = rng.range(-reach, reach);
                    [0, 1, 2].map(|i| CENTER + t * d[i])
                })
                .collect()
        }
    };
    points.sort_unstable();
    points.dedup();
    Ok(points)
}

/// Flip storm (docs/test-ve-dogrulama.md "Çevirmeler"): tries random 2-3 flips and edge removals on random tets until
/// `count` succeed or 50 * count attempts are used. Rejected flips (invalid, protected, ring too large) leave the mesh
/// untouched and are skipped. Returns the number of flips done.
pub fn random_flips(mesh: &mut Mesh, rng: &mut Rng, count: u32) -> Result<u32, MeshError> {
    let mut done = 0;
    let mut attempts = 0u64;
    while done < count && attempts < 50 * count as u64 {
        attempts += 1;
        let mut t = rng.below(mesh.tets.len() as u64) as TetId;
        while !mesh.tet(t).is_active() {
            t = (t + 1) % mesh.tets.len() as TetId;
        }
        let result = if rng.below(2) == 0 {
            ops::flip23(mesh, t, rng.below(4) as usize)
        } else {
            let v = mesh.tet(t).vertices();
            let (i, j) = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)][rng.below(6) as usize];
            ops::remove_edge(mesh, t, v[i], v[j])
        };
        match result {
            Ok(_) => done += 1,
            Err(e) if ["cevirme-gecersiz", "cerceve", "halka-boyu", "korunan-yuz", "korunan-kenar"].contains(&e.rule) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(done)
}

fn size_error(kind: SceneKind, n: i64, expected: &str) -> MeshError {
    MeshError::new("sahne-boyu", format!("{kind:?} with size {n}: {expected}"))
}

/// A uniform random unit vector (rejection sampling in the unit ball).
fn random_direction(rng: &mut Rng) -> [f64; 3] {
    loop {
        let v = [0; 3].map(|_| 2.0 * rng.unit_f64() - 1.0);
        let len2 = v.iter().map(|c| c * c).sum::<f64>();
        if len2 > 1e-6 && len2 <= 1.0 {
            let len = len2.sqrt();
            return v.map(|c| c / len);
        }
    }
}

/// Integer points (x, y, z) with x^2 + y^2 + z^2 = r^2.
pub fn integer_sphere(r: i64) -> Vec<Point> {
    let mut points = Vec::new();
    for x in -r..=r {
        for y in -r..=r {
            let z2 = r * r - x * x - y * y;
            if z2 < 0 {
                continue;
            }
            let z = z2.isqrt();
            if z * z == z2 {
                points.push([x, y, z]);
                if z != 0 {
                    points.push([x, y, -z]);
                }
            }
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::strictly_inside;
    use crate::predicates::orient3d;

    #[test]
    fn scenes_are_distinct_lattice_points_in_the_middle_half() {
        for kind in (0..6).filter_map(SceneKind::from_code) {
            let n = if kind == SceneKind::Grid { 5 } else if kind == SceneKind::ExactSphere { 25 } else { 300 };
            let points = scene_points(kind, n, 10, 7).unwrap();
            assert!(points.len() > 20, "{kind:?}: {}", points.len());
            assert!(points.windows(2).all(|w| w[0] < w[1]), "{kind:?} sorted and distinct");
            for p in &points {
                assert!(strictly_inside(p) && p.iter().all(|&c| (LO..=HI).contains(&c) && c % Q == 0), "{kind:?} {p:?}");
            }
            assert_eq!(points, scene_points(kind, n, 10, 7).unwrap(), "{kind:?} reproducible");
        }
    }

    #[test]
    fn exact_scenes_are_exactly_degenerate() {
        let plane = scene_points(SceneKind::Plane, 200, 0, 1).unwrap();
        assert!(plane.iter().all(|p| orient3d(&plane[0], &plane[1], &plane[7], p) == 0));
        let line = scene_points(SceneKind::Line, 50, 0, 1).unwrap();
        let (a, b) = (line[0], line[1]);
        assert!(line.iter().all(|p| (0..3).all(|i| (b[i] - a[i]) as i128 * (p[(i + 1) % 3] - a[(i + 1) % 3]) as i128
            == (b[(i + 1) % 3] - a[(i + 1) % 3]) as i128 * (p[i] - a[i]) as i128)));
        let sphere = scene_points(SceneKind::ExactSphere, 25, 0, 1).unwrap();
        let r2 = |p: &Point| p.iter().map(|&c| ((c - CENTER) as i128).pow(2)).sum::<i128>();
        assert!(sphere.iter().all(|p| r2(p) == r2(&sphere[0])));
        assert_eq!(integer_sphere(25).len(), sphere.len());
    }
}
