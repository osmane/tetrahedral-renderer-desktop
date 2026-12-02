//! Motion scenes (T5.1a, T5.6b): objects at rest, a point count and a sequence of steps, each step new poses for some
//! of the objects. docs/mimari/hareket.md "8. Doğrulama", docs/gorevler/T5.1.md "Kabul", arsiv/gorevler/T5.2.md
//! (T5.2b2). In the sequences of T5.1 the objects never touch or cross; in those of T5.2b2 they cross. Every posed
//! vertex stays strictly inside the cube.
//!
//! Angles become quaternions through `cis`, a fixed series of basic IEEE operations, so the native and the Wasm builds
//! give bit-identical poses; tools/test/hareket.test.js takes the steps from Wasm (`tetra_motion_scene`).

use std::f64::consts::{FRAC_PI_2, TAU};

use crate::grid::cis;
use crate::rng::Rng;
use crate::surface::ObjectInput;
use crate::world::Pose;

use super::{ObjectKind, object_scene};

/// Motion scenes; the sequences of docs/gorevler/T5.1.md "Kabul" (T5.1a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionKind {
    /// (i) A small convex body moves along z between a box and an icosphere, touching neither (translation only).
    PassBetween = 0,
    /// (ii) A box and a Schönhardt prism turn in place about tilted axes; every tenth step both stand at a whole number
    /// of quarter turns about a coordinate axis (coplanar sides stay coplanar), the other angles break the coplanarity.
    Spin = 1,
    /// (iii) A box, an icosphere and a fan-cap cylinder each turn and move on a small loop at once, with 500 scene
    /// points. Turned, the cylinder's caps break and are represented as stars (K30).
    Swarm = 2,
    /// (iv) A turning icosphere enters a box through its wall, goes wholly inside and comes back out (T5.2b2).
    WallCrossing = 3,
    /// (v) Two turning icospheres move through each other and change places (T5.2b2).
    BallsThrough = 4,
    /// (vi) A turning, slightly tilted cylinder crosses two stacked boxes at once, goes through both and comes back
    /// (T5.2b2).
    CylinderTwoBoxes = 5,
    /// (vii) A turned small box goes wholly into a box and comes back out (T5.2b2).
    BoxInBox = 6,
    /// (viii) A small box slides on the top of a larger one by steps of 1/32, touching it exactly (T5.10c2,
    /// docs/mimari/kesin-temas.md "9."): from flush with its left side across the top, flush with its right side, then
    /// on its edge (step 97) and past it, touching nothing.
    SlidingBox = 7,
    /// (ix) A box, an icosphere and a small box wander through one another at random for as many steps as asked, with
    /// 500 scene points (T5.3b3): at every step a non-empty set of the objects moves (each of the seven sets equally
    /// likely), each by a random translation of at most 0.15 per axis, its centre reflected into a common region, and a random turn of at most
    /// 0.1 radians about a random axis. Every step gives the poses of all three, so any step is reached at once; a
    /// sequence of n steps is the first n steps of a longer one.
    RandomWalk = 8,
}

impl MotionKind {
    pub const ALL: [MotionKind; 9] = [
        Self::PassBetween,
        Self::Spin,
        Self::Swarm,
        Self::WallCrossing,
        Self::BallsThrough,
        Self::CylinderTwoBoxes,
        Self::BoxInBox,
        Self::SlidingBox,
        Self::RandomWalk,
    ];
    /// The sequences of T5.1, whose objects never touch.
    pub const DISJOINT: [MotionKind; 3] = [Self::PassBetween, Self::Spin, Self::Swarm];
    /// The sequences of T5.2b2, whose objects cross (some steps are refused today, docs/bulgular/B-5.md).
    pub const CROSSING: [MotionKind; 4] = [Self::WallCrossing, Self::BallsThrough, Self::CylinderTwoBoxes, Self::BoxInBox];
    /// The sequence of T5.10c2, whose objects touch exactly.
    pub const TOUCHING: [MotionKind; 1] = [Self::SlidingBox];

    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.get(code as usize).copied()
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::PassBetween => "pass-between",
            Self::Spin => "spin",
            Self::Swarm => "swarm",
            Self::WallCrossing => "wall-crossing",
            Self::BallsThrough => "balls-through",
            Self::CylinderTwoBoxes => "cylinder-two-boxes",
            Self::BoxInBox => "box-in-box",
            Self::SlidingBox => "sliding-box",
            Self::RandomWalk => "random-walk",
        }
    }
}

/// A motion scene: the world's seed, its random scene points (`SceneKind::Random` with that seed), the objects at rest
/// and the steps.
#[derive(Clone, Debug, PartialEq)]
pub struct MotionScene {
    pub kind: MotionKind,
    pub seed: u64,
    pub points: u32,
    pub objects: Vec<ObjectInput>,
    pub steps: Vec<Vec<(u32, Pose)>>,
}

/// The quaternion (x, y, z, w) of a turn by `angle` radians about `axis` (any length but zero).
pub fn axis_angle(axis: [f64; 3], angle: f64) -> [f64; 4] {
    let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    let [c, s] = cis((angle % (2.0 * TAU)) / 2.0);
    [axis[0] / len * s, axis[1] / len * s, axis[2] / len * s, c]
}

/// The product a b of two quaternions (x, y, z, w): the turn b, then a.
pub(super) fn product(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// A quaternion scaled to length 1.
pub(super) fn unit(q: [f64; 4]) -> [f64; 4] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    q.map(|c| c / n)
}

/// The scene of a kind with `steps` steps.
pub fn motion_scene(kind: MotionKind, steps: u32) -> MotionScene {
    let n = steps.max(1);
    let shaped = |kind: ObjectKind, param: u32, scale: [f64; 3], by: [f64; 3]| {
        let mut o = object_scene(kind, param, 1).remove(0);
        o.positions.iter_mut().for_each(|p| (0..3).for_each(|k| p[k] = p[k] * scale[k] + by[k]));
        o
    };
    let shifted = |kind: ObjectKind, param: u32, scale: f64, by: [f64; 3]| shaped(kind, param, [scale; 3], by);
    // The fraction of the sequence at step k, and the turn of a back-and-forth path (0 at both ends, 1 midway).
    let fraction = |k: u32| k as f64 / (n - 1).max(1) as f64;
    let there_and_back = |k: u32| cis(TAU * fraction(k) / 2.0)[1];
    // The box of object_scene has half sizes (1.5, 1, 2).
    let cuboid = |half: [f64; 3], by: [f64; 3]| shaped(ObjectKind::Box, 0, [half[0] / 1.5, half[1], half[2] / 2.0], by);
    let (seed, points, objects, steps) = match kind {
        MotionKind::PassBetween => {
            let objects = vec![
                shifted(ObjectKind::Box, 0, 1.0, [-3.5, 0.0, 0.0]),
                shifted(ObjectKind::Icosphere, 2, 1.0, [3.0, 0.0, 0.0]),
                shifted(ObjectKind::RandomConvex, 24, 0.6, [0.0; 3]),
            ];
            let steps = (0..n)
                .map(|k| {
                    let f = k as f64 / (n - 1).max(1) as f64;
                    let [_, wobble] = cis(TAU * f);
                    vec![(2, Pose { q: Pose::REST.q, t: [0.0, 0.4 * wobble, -6.0 + 12.0 * f] })]
                })
                .collect();
            (5, 200, objects, steps)
        }
        MotionKind::Spin => {
            let objects = vec![shifted(ObjectKind::Box, 0, 1.0, [-3.0, 0.0, 0.0]), shifted(ObjectKind::Schonhardt, 0, 1.0, [2.5, 0.0, 0.0])];
            let steps = (0..n)
                .map(|k| {
                    let (box_q, prism_q) = if k % 10 == 0 {
                        let quarters = (k / 10 % 4) as f64 * FRAC_PI_2;
                        (axis_angle([1.0, 0.0, 0.0], quarters), axis_angle([0.0, 1.0, 0.0], quarters))
                    } else {
                        (axis_angle([1.0, 2.0, 3.0], 0.1274 * k as f64), axis_angle([-2.0, 1.0, 1.0], 0.089 * k as f64))
                    };
                    vec![(0, Pose { q: box_q, t: [0.0; 3] }), (1, Pose { q: prism_q, t: [0.0; 3] })]
                })
                .collect();
            (6, 200, objects, steps)
        }
        MotionKind::Swarm => {
            let objects = vec![
                shifted(ObjectKind::Box, 0, 1.0, [-3.0, -2.0, 0.0]),
                shifted(ObjectKind::Icosphere, 1, 1.0, [3.0, -2.0, 0.0]),
                shifted(ObjectKind::CylinderFanCap, 0, 1.0, [0.0, 3.0, 0.0]),
            ];
            let axes = [[0.3, 0.2, 1.0], [1.0, -1.0, 0.5], [1.0, 0.0, 0.2]];
            let steps = (0..n)
                .map(|k| {
                    (0..3u32)
                        .map(|o| {
                            let phase = TAU * o as f64 / 3.0;
                            let turn = TAU * k as f64 / n as f64;
                            let [c, s] = cis((turn + phase) % TAU);
                            let [_, s2] = cis((2.0 * turn) % TAU);
                            let q = axis_angle(axes[o as usize], (0.07 + 0.02 * o as f64) * k as f64);
                            (o, Pose { q, t: [0.5 * c, 0.5 * s, 0.3 * s2] })
                        })
                        .collect()
                })
                .collect();
            (7, 500, objects, steps)
        }
        MotionKind::WallCrossing => {
            let objects = vec![cuboid([1.5, 1.0, 2.0], [0.0; 3]), shifted(ObjectKind::Icosphere, 2, 0.5, [2.7, 0.3, -0.5])];
            let steps = (0..n)
                .map(|k| vec![(1, Pose { q: axis_angle([0.3, 0.5, 1.0], 0.035 * k as f64), t: [-2.2 * there_and_back(k), 0.0, 0.0] })])
                .collect();
            (8, 200, objects, steps)
        }
        MotionKind::BallsThrough => {
            let objects = vec![shifted(ObjectKind::Icosphere, 2, 1.0, [-2.3, 0.0, 0.0]), shifted(ObjectKind::Icosphere, 2, 1.0, [2.3, 0.15, 0.1])];
            let steps = (0..n)
                .map(|k| {
                    let x = 4.6 * fraction(k);
                    vec![
                        (0, Pose { q: axis_angle([1.0, 1.0, 0.0], 0.04 * k as f64), t: [x, 0.0, 0.0] }),
                        (1, Pose { q: axis_angle([0.0, 1.0, 1.0], -0.05 * k as f64), t: [-x, 0.0, 0.0] }),
                    ]
                })
                .collect();
            (9, 200, objects, steps)
        }
        MotionKind::CylinderTwoBoxes => {
            let objects = vec![
                cuboid([1.0; 3], [0.0, 0.0, -1.6]),
                cuboid([1.0; 3], [0.0, 0.0, 1.6]),
                shaped(ObjectKind::CylinderFanCap, 16, [0.4, 0.4, 1.75], [-1.6, 0.0, 0.0]),
            ];
            let steps = (0..n)
                .map(|k| vec![(2, Pose { q: axis_angle([0.15, 0.1, 1.0], 0.1 + 0.02 * k as f64), t: [3.2 * there_and_back(k), 0.0, 0.0] })])
                .collect();
            (10, 200, objects, steps)
        }
        MotionKind::BoxInBox => {
            let objects = vec![cuboid([1.5, 1.0, 2.0], [0.0; 3]), cuboid([0.4, 0.3, 0.5], [2.3, 0.1, -0.2])];
            let steps = (0..n)
                .map(|k| vec![(1, Pose { q: axis_angle([0.4, 1.0, 0.7], 0.3 + 0.01 * k as f64), t: [-2.3 * there_and_back(k), 0.0, 0.0] })])
                .collect();
            (11, 200, objects, steps)
        }
        MotionKind::SlidingBox => {
            // The base spans x in [-1.5, 1.5] and z in [-1, 1]; the small box stands on it (z from 1 to 2), x from
            // -1.5 to -0.5 at rest. Steps of 1/32 are exact, so its sides meet the base's at steps 1, 65 and 97.
            let objects = vec![cuboid([1.5, 1.0, 1.0], [0.0; 3]), cuboid([0.5, 0.5, 0.5], [-1.0, 0.0, 1.5])];
            let steps = (0..n).map(|k| vec![(1, Pose { q: Pose::REST.q, t: [k as f64 / 32.0, 0.0, 0.0] })]).collect();
            (12, 200, objects, steps)
        }
        MotionKind::RandomWalk => {
            // The centres of the rotation (the bounding boxes' centres) at rest; each wanders in |x| <= 2.4,
            // |y|, |z| <= 1.2, where the objects meet often and the small box fits inside the box.
            let rest = [[0.0; 3], [2.4, 0.0, 0.0], [-2.4, 0.0, 0.0]];
            let objects = vec![
                cuboid([1.2, 0.9, 1.0], rest[0]),
                shifted(ObjectKind::Icosphere, 1, 0.9, rest[1]),
                cuboid([0.45, 0.4, 0.35], rest[2]),
            ];
            let region = [2.4, 1.2, 1.2];
            let mut rng = Rng::new(0x3b3);
            let mut poses = [Pose::REST; 3];
            let steps = (0..n)
                .map(|_| {
                    let movers = 1 + rng.below(7);
                    for (o, pose) in poses.iter_mut().enumerate() {
                        if movers >> o & 1 == 0 {
                            continue;
                        }
                        pose.t = [0, 1, 2].map(|k| {
                            let c = rest[o][k] + pose.t[k] + 0.3 * (rng.unit_f64() - 0.5);
                            let c = if c > region[k] { 2.0 * region[k] - c } else if c < -region[k] { -2.0 * region[k] - c } else { c };
                            c - rest[o][k]
                        });
                        let axis = [0, 1, 2].map(|_| rng.unit_f64() - 0.5);
                        let angle = 0.2 * (rng.unit_f64() - 0.5);
                        if axis.iter().any(|&a| a != 0.0) {
                            pose.q = unit(product(axis_angle(axis, angle), pose.q));
                        }
                    }
                    (0..3).map(|o| (o as u32, poses[o])).collect()
                })
                .collect();
            (13, 500, objects, steps)
        }
    };
    MotionScene { kind, seed, points, objects, steps }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quaternions_are_unit_and_quarter_turns_are_close() {
        let q = axis_angle([0.0, 0.0, 2.0], FRAC_PI_2);
        assert!((q[2] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-15 && (q[3] - q[2]).abs() < 1e-15, "{q:?}");
        for k in 0..40 {
            let q = axis_angle([1.0, 2.0, 3.0], 0.37 * k as f64);
            assert!((q.iter().map(|c| c * c).sum::<f64>() - 1.0).abs() < 1e-14);
        }
        let scene = motion_scene(MotionKind::Swarm, 100);
        assert_eq!((scene.objects.len(), scene.steps.len(), scene.steps[99].len()), (3, 100, 3));
        assert_eq!(motion_scene(MotionKind::Spin, 30), motion_scene(MotionKind::Spin, 30));
    }

    #[test]
    fn a_random_walk_is_the_start_of_a_longer_one_and_stays_in_its_region() {
        let short = motion_scene(MotionKind::RandomWalk, 50);
        let long = motion_scene(MotionKind::RandomWalk, 1000);
        assert_eq!(short.steps[..], long.steps[..50]);
        let rest = [[0.0; 3], [2.4, 0.0, 0.0], [-2.4, 0.0, 0.0]];
        let mut moves = [0; 3];
        for (k, step) in long.steps.iter().enumerate() {
            assert_eq!(step.iter().map(|&(o, _)| o).collect::<Vec<_>>(), [0, 1, 2]);
            for &(o, pose) in step {
                let o = o as usize;
                let c = [0, 1, 2].map(|j| rest[o][j] + pose.t[j]);
                assert!(c[0].abs() <= 2.4 && c[1].abs() <= 1.2 && c[2].abs() <= 1.2, "step {k}: {c:?}");
                assert!((pose.q.iter().map(|x| x * x).sum::<f64>() - 1.0).abs() < 1e-12);
                moves[o] += (k == 0 && pose != Pose::REST || k > 0 && pose != long.steps[k - 1][o].1) as u32;
            }
        }
        assert!(moves.iter().all(|&m| (450..=700).contains(&m)), "{moves:?}");
    }
}
