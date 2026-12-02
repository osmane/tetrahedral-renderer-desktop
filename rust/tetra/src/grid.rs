//! Integer grid: the cube [0, S]^3, scene mapping, rounding, exact midpoints and the bit budget, display transform, and
//! a platform-independent (cos, sin).
//! docs/mimari/sayisal-model.md "Izgara", "Ek noktaların koordinatları", "Görüntüleme dönüşümü"; K7, K14.
//!
//! The mapping and the rounding use f64 only to turn input into grid points; no topology decision is taken here.

use crate::error::MeshError;
pub use crate::predicates::Point;
use crate::predicates::MAX_COORD;

/// Bits of the cube edge: the cube is [0, S]^3.
pub const S_BITS: u32 = 40;
/// Cube edge.
pub const S: i64 = 1 << S_BITS;
/// Bits reserved for midpoints: input coordinates are multiples of Q.
pub const Q_BITS: u32 = 16;
/// Input lattice step.
pub const Q: i64 = 1 << Q_BITS;
/// Deepest midpoint level: a level-d point is a multiple of 2^(16 - d).
pub const MAX_DEPTH: u32 = Q_BITS;

const _: () = assert!(S <= MAX_COORD, "the cube must lie in the exact domain of the predicates");

const HALF_S: f64 = (S / 2) as f64;
const Q_F64: f64 = Q as f64;
/// Number of Q steps along a cube edge.
const STEPS: f64 = (S / Q) as f64;

/// True if every coordinate is in [0, S].
pub fn in_cube(p: &Point) -> bool {
    p.iter().all(|&c| (0..=S).contains(&c))
}

/// True if every coordinate is in (0, S): the point is strictly inside the cube.
pub fn strictly_inside(p: &Point) -> bool {
    p.iter().all(|&c| 0 < c && c < S)
}

/// Midpoint level of a grid point: 0 for multiples of Q, d if the point is a multiple of 2^(16 - d) but not of
/// 2^(17 - d).
pub fn depth(p: &Point) -> u32 {
    let zeros = p.iter().map(|&c| c.trailing_zeros()).min().unwrap_or(64);
    Q_BITS - zeros.min(Q_BITS)
}

/// Exact midpoint of a and b and its level. Fails with `ek-nokta-butcesi` when the midpoint is not a grid point:
/// the 16 levels reserved for Steiner points are used up (docs/mimari/ek-noktalar.md "Kurallar").
pub fn midpoint_exact(a: &Point, b: &Point) -> Result<(Point, u32), MeshError> {
    debug_assert!(in_cube(a) && in_cube(b));
    let mut m = [0i64; 3];
    for i in 0..3 {
        let sum = a[i] + b[i];
        if sum % 2 != 0 {
            return Err(MeshError::new(
                "ek-nokta-butcesi",
                format!("the midpoint of {a:?} and {b:?} is not on the grid (depth budget {MAX_DEPTH} used up)"),
            ));
        }
        m[i] = sum / 2;
    }
    Ok((m, depth(&m)))
}

/// (cos, sin) of an angle in [-2 pi, 2 pi] by a fixed Taylor series of 40 terms after reduction to [-pi, pi]: only
/// additions, multiplications and divisions, so every IEEE platform gives the same bits (library sin and cos may differ
/// in the last bit between the native and the Wasm build). Used where an angle becomes coordinates: object scenes and
/// the camera's frustum.
pub fn cis(angle: f64) -> [f64; 2] {
    use std::f64::consts::{PI, TAU};
    let x = if angle > PI {
        angle - TAU
    } else if angle < -PI {
        angle + TAU
    } else {
        angle
    };
    let (mut c, mut s) = (0.0, 0.0);
    let mut term = 1.0; // x^k / k!
    for k in 0..40 {
        match k % 4 {
            0 => c += term,
            1 => s += term,
            2 => c -= term,
            _ => s -= term,
        }
        term = term * x / (k + 1) as f64;
    }
    [c, s]
}

/// Display transform: the cube [0, S]^3 becomes [-0.5, 0.5]^3 in f32. For drawing only.
pub fn to_display(p: &Point) -> [f32; 3] {
    p.map(|c| (c as f64 / S as f64 - 0.5) as f32)
}

/// The grid point nearest a display position (`to_display`'s inverse, rounded to the nearest integer, halves away from
/// zero), clamped into the closed cube; a coordinate that is not finite goes to the cube's middle. Where a viewer's
/// input names a place: the free eye of the tet mesh camera (docs/mimari/gezer-kamera.md "4."; K57). Only basic IEEE
/// operations: every platform gives the same point.
pub fn from_display(p: [f64; 3]) -> Point {
    p.map(|c| if c.is_finite() { ((c + 0.5) * S as f64).round().clamp(0.0, S as f64) as i64 } else { S / 2 })
}

/// `to_display` of a point with real grid coordinates (a crossing in a shell's drawing). For drawing only.
pub fn to_display_f64(p: [f64; 3]) -> [f32; 3] {
    p.map(|c| (c / S as f64 - 0.5) as f32)
}

/// Mapping of world coordinates onto the grid (K14): the longest edge of the scene's bounding box becomes S/2 and the
/// box centre the cube centre, leaving S/4 on every side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneMap {
    /// World-space centre of the bounding box.
    pub center: [f64; 3],
    /// Grid units per world unit.
    pub scale: f64,
}

impl SceneMap {
    /// Builds the mapping from all points of the scene. Fails with `girdi-koordinat` on a non-finite coordinate and
    /// with `sahne-olcegi` when the bounding box has no extent.
    pub fn from_points(points: &[[f64; 3]]) -> Result<Self, MeshError> {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for p in points {
            for i in 0..3 {
                check_finite(p[i])?;
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let extent = (0..3).map(|i| max[i] - min[i]).fold(f64::NEG_INFINITY, f64::max);
        let scale = HALF_S / extent;
        if points.is_empty() || !(extent > 0.0 && extent.is_finite() && scale.is_finite()) {
            return Err(MeshError::new("sahne-olcegi", format!("the scene has no usable extent ({} points)", points.len())));
        }
        let center = [0, 1, 2].map(|i| min[i] + (max[i] - min[i]) / 2.0);
        Ok(Self { center, scale })
    }

    /// Maps a world point and rounds each coordinate to the nearest multiple of Q (halves away from zero). Fails with
    /// `girdi-koordinat` on a non-finite coordinate and with `cerceve-disi` if the point does not land strictly
    /// inside the cube (it was outside the box the mapping was built from).
    pub fn to_grid(&self, p: [f64; 3]) -> Result<Point, MeshError> {
        let mut g = [0i64; 3];
        for i in 0..3 {
            check_finite(p[i])?;
            let steps = (((p[i] - self.center[i]) * self.scale + HALF_S) / Q_F64).round();
            if !(steps > 0.0 && steps < STEPS) {
                return Err(MeshError::new("cerceve-disi", format!("{p:?} maps outside the cube")));
            }
            g[i] = steps as i64 * Q;
        }
        Ok(g)
    }

    /// World coordinates of a grid point (inverse mapping, without the rounding).
    pub fn to_world(&self, g: &Point) -> [f64; 3] {
        [0, 1, 2].map(|i| (g[i] as f64 - HALF_S) / self.scale + self.center[i])
    }
}

fn check_finite(x: f64) -> Result<(), MeshError> {
    if x.is_finite() { Ok(()) } else { Err(MeshError::new("girdi-koordinat", format!("coordinate {x} is not finite"))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cis_matches_the_library_closely() {
        for k in 0..64 {
            let a = std::f64::consts::TAU * k as f64 / 64.0;
            let [c, s] = cis(a);
            assert!((c - a.cos()).abs() < 1e-14 && (s - a.sin()).abs() < 1e-14, "{k}");
        }
        assert_eq!(cis(0.0), [1.0, 0.0]);
    }

    #[test]
    fn a_display_position_is_the_nearest_grid_point_in_the_cube() {
        assert_eq!(from_display([-0.5, 0.0, 0.5]), [0, S / 2, S]);
        assert_eq!(from_display([-0.75, 0.6, f64::NAN]), [0, S, S / 2]);
        // A grid point comes back from its display position in f64 (53 bits hold the grid's 41).
        for p in [[1, 2, 3], [S / 3, S / 7, S - 1], [123_456_789, 987_654_321, 55]] {
            assert_eq!(from_display(p.map(|c| c as f64 / S as f64 - 0.5)), p);
        }
    }

    #[test]
    fn bounding_box_maps_to_the_middle_half_of_the_cube() {
        let map = SceneMap::from_points(&[[-1.0, 0.0, 2.0], [1.0, 4.0, 3.0]]).unwrap();
        assert_eq!(map.center, [0.0, 2.0, 2.5]);
        assert_eq!(map.scale, (S / 8) as f64); // longest edge 4 -> S/2
        assert_eq!(map.to_grid([-1.0, 0.0, 2.0]).unwrap(), [S / 2 - S / 8, S / 4, S / 2 - S / 16]);
        assert_eq!(map.to_grid([1.0, 4.0, 3.0]).unwrap(), [S / 2 + S / 8, 3 * S / 4, S / 2 + S / 16]);
        assert_eq!(map.to_grid([0.0, 2.0, 2.5]).unwrap(), [S / 2; 3]);
    }

    #[test]
    fn rounding_goes_to_the_nearest_multiple_of_q() {
        let map = SceneMap::from_points(&[[0.0; 3], [1.0; 3]]).unwrap();
        // One world unit is S/2 grid units; Q grid units are 2 / 2^24 world units.
        let q_world = Q as f64 / map.scale;
        for (offset, steps) in [(0.49, 0), (0.51, 1), (1.5, 2), (-0.51, -1), (-1.49, -1)] {
            let g = map.to_grid([0.5 + offset * q_world, 0.5, 0.5]).unwrap();
            assert_eq!(g[0], S / 2 + steps * Q, "offset {offset}");
            assert_eq!(depth(&g), 0);
        }
    }

    #[test]
    fn world_round_trip_is_within_half_a_step() {
        let map = SceneMap::from_points(&[[-3.0, -1.0, 0.0], [5.0, 2.0, 0.5]]).unwrap();
        let p = [1.234_567, -0.75, 0.3];
        let back = map.to_world(&map.to_grid(p).unwrap());
        for i in 0..3 {
            assert!((back[i] - p[i]).abs() <= 0.5 * Q as f64 / map.scale);
        }
    }

    #[test]
    fn mapping_errors_name_their_rule() {
        assert_eq!(SceneMap::from_points(&[]).unwrap_err().rule, "sahne-olcegi");
        assert_eq!(SceneMap::from_points(&[[1.0, 2.0, 3.0]; 4]).unwrap_err().rule, "sahne-olcegi");
        assert_eq!(SceneMap::from_points(&[[0.0; 3], [f64::NAN, 0.0, 0.0]]).unwrap_err().rule, "girdi-koordinat");
        assert_eq!(SceneMap::from_points(&[[0.0; 3], [f64::MAX, 0.0, 0.0], [-f64::MAX, 0.0, 0.0]]).unwrap_err().rule, "sahne-olcegi");
        let map = SceneMap::from_points(&[[0.0; 3], [1.0; 3]]).unwrap();
        assert_eq!(map.to_grid([0.0, f64::INFINITY, 0.0]).unwrap_err().rule, "girdi-koordinat");
        assert_eq!(map.to_grid([3.0, 0.0, 0.0]).unwrap_err().rule, "cerceve-disi");
        assert!(map.to_grid([1.4, 0.0, 0.0]).is_ok());
    }

    #[test]
    fn a_flat_scene_is_mapped_by_its_longest_edge() {
        let map = SceneMap::from_points(&[[0.0, 0.0, 7.0], [2.0, 1.0, 7.0]]).unwrap();
        assert_eq!(map.to_grid([0.0, 0.0, 7.0]).unwrap(), [S / 4, 3 * S / 8, S / 2]);
    }

    #[test]
    fn midpoints_descend_sixteen_levels_then_the_budget_ends() {
        let a = [S / 2; 3];
        let mut b = [S / 2 + Q, S / 2 - Q, S / 2 + 3 * Q];
        assert_eq!(depth(&a), 0);
        assert_eq!(depth(&b), 0);
        for level in 1..=MAX_DEPTH {
            let (m, d) = midpoint_exact(&a, &b).unwrap();
            assert_eq!(d, level);
            assert_eq!(depth(&m), level);
            b = m;
        }
        assert_eq!(midpoint_exact(&a, &b).unwrap_err().rule, "ek-nokta-butcesi");
    }

    #[test]
    fn depth_of_cube_corners_and_odd_points() {
        assert_eq!(depth(&[0, 0, 0]), 0);
        assert_eq!(depth(&[S, 0, S]), 0);
        assert_eq!(depth(&[Q, 2 * Q, 0]), 0);
        assert_eq!(depth(&[Q / 2, Q, 0]), 1);
        assert_eq!(depth(&[1, Q, S]), MAX_DEPTH);
    }

    #[test]
    fn display_transform_centres_the_cube() {
        assert_eq!(to_display(&[0, S / 2, S]), [-0.5, 0.0, 0.5]);
        assert!(strictly_inside(&[1, S / 2, S - 1]));
        assert!(!strictly_inside(&[0, S / 2, S / 2]));
        assert!(in_cube(&[0, S, S / 2]) && !in_cube(&[0, S + 1, 0]));
    }
}
