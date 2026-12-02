//! The general overlap scene (T1.13b; docs/mimari/zarf-hizi.md "3."): bodies of mixed shapes at random places in a
//! cube, a few large bodies listed first that cross many of the small ones, and the random walk of some of the small
//! ones through the others. It is not a city: it has no floor, parcel, street or up axis (K32). The large bodies are
//! what the city's floor is there: listed first, they keep whole in the gap mode and the small bodies they cross take
//! the gap.
//!
//! Sizes, places and turns come from the seed with basic IEEE operations only (`cis`, square roots, a cube root by a
//! fixed Newton iteration), as the other scenes' do, so the same seed gives bit-identical objects and poses.

use crate::rng::Rng;
use crate::surface::ObjectInput;
use crate::world::{Pose, rotation_centre};

use super::concave::{NAMES, concave_shape};
use super::motion::{axis_angle, product, unit};
use super::{ObjectKind, object_scene};

/// The radius of a small body's ball at scale 1 (world units); the scales are uniform in [0.6, 1.2).
const RADIUS: f64 = 1.0;
const SCALES: [f64; 2] = [0.6, 1.2];

/// The general overlap scene: `bodies` small bodies of four shapes by turns (a box, an icosphere, a cylinder, a random
/// convex body) and `large` large bodies listed before them (a slab and a long cylinder by turns), at random places
/// and turns in a cube whose side gives the small bodies' balls `neighbours` other balls each on the mean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clutter {
    pub bodies: u32,
    pub large: u32,
    pub neighbours: f64,
    pub seed: u64,
}

impl Clutter {
    /// The scene of the measurements (docs/mimari/zarf-hizi.md "3."): 200 small bodies, 4 large ones, a neighbour on the
    /// mean; ~10,000 triangles (K7).
    pub const MEASURED: Clutter = Clutter { bodies: 200, large: 4, neighbours: 1.0, seed: 1 };

    /// The side of the cube the small bodies' centres are in: the mean scale's balls of n bodies, each meeting
    /// another within twice its radius, meet `neighbours` others on the mean: (n - 1) (4/3) pi (2 r)^3 / side^3.
    pub fn side(&self) -> f64 {
        let r = RADIUS * (SCALES[0] + SCALES[1]) / 2.0;
        let ball = 4.0 / 3.0 * std::f64::consts::PI * (2.0 * r) * (2.0 * r) * (2.0 * r);
        cube_root(self.bodies.saturating_sub(1).max(1) as f64 * ball / self.neighbours.max(1e-3))
    }

    /// The ids of the `movers` small bodies that walk (`clutter_walk`): spread evenly over the small bodies' order.
    pub fn movers(&self, movers: u32) -> Vec<u32> {
        let (n, m) = (self.bodies as u64, movers.min(self.bodies) as u64);
        (0..m).map(|j| self.large + ((2 * j + 1) * n / (2 * m)) as u32).collect()
    }
}

/// The cube root of v > 0 by a fixed Newton iteration (basic operations only).
fn cube_root(v: f64) -> f64 {
    let mut x = v.max(1.0);
    for _ in 0..200 {
        x = (2.0 * x + v / (x * x)) / 3.0;
    }
    x
}

/// A random turn: a uniform axis (rejection in the unit ball) and an angle uniform in [0, max).
fn random_turn(rng: &mut Rng, max: f64) -> [f64; 4] {
    let axis = loop {
        let v = [0; 3].map(|_| 2.0 * rng.unit_f64() - 1.0);
        let len2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
        if len2 > 1e-6 && len2 <= 1.0 {
            break v;
        }
    };
    axis_angle(axis, max * rng.unit_f64())
}

/// An object's positions turned about their box's centre and moved so that the centre is at `at`.
fn placed(mut o: ObjectInput, name: String, q: [f64; 4], at: [f64; 3]) -> ObjectInput {
    let c = rotation_centre(&o.positions);
    o.positions = Pose { q, t: [0, 1, 2].map(|k| at[k] - c[k]) }.apply(&o.positions, c);
    o.name = name;
    o
}

/// An object scaled about the origin, per axis.
fn scaled(kind: ObjectKind, param: u32, seed: u64, by: [f64; 3]) -> ObjectInput {
    let mut o = object_scene(kind, param, seed).remove(0);
    o.positions.iter_mut().for_each(|p| (0..3).for_each(|k| p[k] *= by[k]));
    o
}

/// The objects of the scene: the large bodies `slab-<k>` and `rod-<k>` first, then the small ones `box-<k>`,
/// `ball-<k>`, `can-<k>` and `rock-<k>` by turns (k counts each list). A small body at scale s: a box with half sizes
/// 0.35 s to 0.8 s, an icosphere of one subdivision and radius s (80 triangles), a cylinder of 12 sides, radius 0.6 s
/// and height 1.6 s (48 triangles), a convex hull of 20 random points of radius 0.85 s to s. A slab is 1.1 times the
/// cube's side across and 0.5 thick; a rod is a cylinder of 24 sides, radius 1.2 and 1.1 times the side long. The
/// small bodies' centres are uniform in the cube, the large bodies' in its middle half; every body is turned at
/// random.
pub fn clutter_scene(clutter: &Clutter) -> Vec<ObjectInput> {
    clutter_scene_with(clutter, 0)
}

/// The small bodies of a scene of `bodies` that are concave when `concave` of them are (`clutter_scene_with`): spread
/// evenly over their order and over the four shapes they stand in for (body j at j * bodies / concave, moved on by
/// j mod 4; the next free one if that is taken).
pub fn concave_bodies(bodies: u32, concave: u32) -> Vec<u32> {
    let concave = concave.min(bodies);
    let mut taken = vec![false; bodies as usize];
    (0..concave)
        .map(|j| {
            let mut k = ((j as u64 * bodies as u64 / concave as u64) as u32 + j % 4) % bodies;
            while taken[k as usize] {
                k = (k + 1) % bodies;
            }
            taken[k as usize] = true;
            k
        })
        .collect()
}

/// The scene with `concave` of its small bodies (`concave_bodies`) concave (T3.4j, K96): an L, a U, stairs, a frame
/// and a ring by turns, named `ell-<k>`, `gutter-<k>`, `stairs-<k>`, `frame-<k>` and `ring-<k>` (`concave_shape`),
/// each at a scale, a place and a turn drawn as the other small bodies'. A convex body cannot hide a face of its own;
/// these do. With none it is `clutter_scene`, bit for bit; with some it is another scene of the same seed.
pub fn clutter_scene_with(clutter: &Clutter, concave: u32) -> Vec<ObjectInput> {
    let mut rng = Rng::new(clutter.seed ^ 0xc1_077e_0000);
    let side = clutter.side();
    let mut objects = Vec::with_capacity((clutter.large + clutter.bodies) as usize);
    let point = |rng: &mut Rng, lo: f64, hi: f64| [0; 3].map(|_| side * (lo + (hi - lo) * rng.unit_f64()));
    for k in 0..clutter.large {
        let (shape, name) = if k % 2 == 0 {
            (scaled(ObjectKind::Box, 0, 0, [0.55 * side / 1.5, 0.55 * side, 0.25 / 2.0]), format!("slab-{}", k / 2))
        } else {
            (scaled(ObjectKind::CylinderCentredCap, 24, 0, [1.2 / 0.75, 1.2 / 0.75, 0.55 * side]), format!("rod-{}", k / 2))
        };
        let at = point(&mut rng, 0.25, 0.75);
        let q = random_turn(&mut rng, std::f64::consts::PI);
        objects.push(placed(shape, name, q, at));
    }
    let hollow = concave_bodies(clutter.bodies, concave);
    for k in 0..clutter.bodies {
        let s = RADIUS * (SCALES[0] + (SCALES[1] - SCALES[0]) * rng.unit_f64());
        let turn = hollow.iter().position(|&h| h == k);
        let (shape, name) = match (turn, k % 4) {
            (Some(j), _) => {
                let (positions, triangles) = concave_shape(j as u32, s, &mut rng);
                (ObjectInput { name: String::new(), positions, triangles }, format!("{}-{}", NAMES[j % NAMES.len()], j / NAMES.len()))
            }
            (None, 0) => {
                let half = [0; 3].map(|_| s * (0.35 + 0.45 * rng.unit_f64()));
                (scaled(ObjectKind::Box, 0, 0, [half[0] / 1.5, half[1], half[2] / 2.0]), format!("box-{}", k / 4))
            }
            (None, 1) => (scaled(ObjectKind::Icosphere, 1, 0, [s; 3]), format!("ball-{}", k / 4)),
            (None, 2) => (scaled(ObjectKind::CylinderCentredCap, 12, 0, [0.8 * s; 3]), format!("can-{}", k / 4)),
            (None, _) => (scaled(ObjectKind::RandomConvex, 20, clutter.seed ^ (k as u64) << 20, [s; 3]), format!("rock-{}", k / 4)),
        };
        let at = point(&mut rng, 0.0, 1.0);
        let q = random_turn(&mut rng, std::f64::consts::PI);
        objects.push(placed(shape, name, q, at));
    }
    objects
}

/// The random walk of `movers` small bodies (`Clutter::movers`) for `steps` steps, the generalisation of
/// `MotionKind::RandomWalk`: at every step each mover takes a translation uniform in [-0.25, 0.25) per axis, its centre
/// reflected into the cube, and a turn of at most 0.2 radians about a random axis. The bodies go through one another
/// and through the large ones. Every step gives the poses of all the movers; a walk of n steps is the first n steps of
/// a longer one.
pub fn clutter_walk(clutter: &Clutter, movers: u32, steps: u32) -> Vec<Vec<(u32, Pose)>> {
    let objects = clutter_scene(clutter);
    let ids = clutter.movers(movers);
    let rest: Vec<[f64; 3]> = ids.iter().map(|&o| rotation_centre(&objects[o as usize].positions)).collect();
    let side = clutter.side();
    let mut rng = Rng::new(clutter.seed ^ 0x3a1_c0de ^ (movers as u64) << 32);
    let mut poses = vec![Pose::REST; ids.len()];
    (0..steps)
        .map(|_| {
            for (j, pose) in poses.iter_mut().enumerate() {
                pose.t = [0, 1, 2].map(|k| {
                    let c = rest[j][k] + pose.t[k] + 0.5 * (rng.unit_f64() - 0.5);
                    let c = if c > side { 2.0 * side - c } else if c < 0.0 { -c } else { c };
                    c - rest[j][k]
                });
                pose.q = unit(product(random_turn(&mut rng, 0.2), pose.q));
            }
            ids.iter().zip(&poses).map(|(&o, &p)| (o, p)).collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boxes of two objects meet.
    fn meet(a: &ObjectInput, b: &ObjectInput) -> bool {
        let bounds = |o: &ObjectInput| {
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for p in &o.positions {
                for k in 0..3 {
                    (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
                }
            }
            (lo, hi)
        };
        let ((la, ha), (lb, hb)) = (bounds(a), bounds(b));
        (0..3).all(|k| la[k] <= hb[k] && lb[k] <= ha[k])
    }

    #[test]
    fn a_clutter_is_reproducible_mixed_and_below_the_size_of_the_first_phases() {
        let c = Clutter::MEASURED;
        let objects = clutter_scene(&c);
        assert_eq!(objects, clutter_scene(&c));
        assert_ne!(objects, clutter_scene(&Clutter { seed: 2, ..c }));
        assert_eq!(objects.len(), 204);
        for o in &objects {
            o.validate().unwrap();
        }
        let triangles: usize = objects.iter().map(|o| o.triangles.len()).sum();
        assert!((8_000..20_000).contains(&triangles), "{triangles} triangles");
        let names = ["slab-0", "rod-0", "slab-1", "rod-1", "box-0", "ball-0", "can-0", "rock-0", "box-1"];
        assert_eq!(objects[..9].iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), names);
        // The density: the small bodies' boxes meet about as many others as their balls would (the boxes are larger).
        let small = &objects[4..];
        let pairs = (0..small.len()).flat_map(|a| (0..a).map(move |b| (a, b))).filter(|&(a, b)| meet(&small[a], &small[b])).count();
        let mean = 2.0 * pairs as f64 / small.len() as f64;
        assert!((0.5..3.0).contains(&mean), "{mean} neighbours");
        // Every large body crosses many small ones' boxes.
        for o in &objects[..4] {
            let met = small.iter().filter(|s| meet(o, s)).count();
            assert!(met >= 10, "{}: {met}", o.name);
        }
    }

    #[test]
    fn concave_bodies_stand_in_for_small_ones_and_none_leaves_the_scene_as_it_was() {
        // T3.4j: without a concave body the scene is the one it was, bit for bit (K4, K10); with 8 of 32, two of each
        // of the four shapes give way, the other bodies keep their names, and the scene is the same for the same seed.
        let c = Clutter { bodies: 32, large: 2, neighbours: 1.0, seed: 9 };
        assert_eq!(clutter_scene_with(&c, 0), clutter_scene(&c));
        assert_eq!(concave_bodies(32, 8), [0, 5, 10, 15, 16, 21, 26, 31]);
        assert_eq!(concave_bodies(8, 8).len(), 8);
        assert_eq!(concave_bodies(4, 9), [0, 2, 1, 3], "no more than the bodies, each once");
        let objects = clutter_scene_with(&c, 8);
        assert_eq!(objects, clutter_scene_with(&c, 8));
        assert_eq!(objects.len(), 34);
        let names: Vec<&str> = objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names[2..10], ["ell-0", "ball-0", "can-0", "rock-0", "box-1", "gutter-0", "can-1", "rock-1"]);
        for shape in ["ell-1", "gutter-1", "stairs-1", "frame-0", "ring-0"] {
            assert!(names.contains(&shape), "{shape} in {names:?}");
        }
        for kind in ["box", "ball", "can", "rock"] {
            assert_eq!(names.iter().filter(|n| n.starts_with(kind)).count(), 6, "{kind}");
        }
        // Every body's centre is in the cube, a concave one's too.
        let side = c.side();
        for o in &objects[2..] {
            o.validate().unwrap();
            let centre = rotation_centre(&o.positions);
            assert!((0..3).all(|k| (-1e-9..=side + 1e-9).contains(&centre[k])), "{}: {centre:?}", o.name);
        }
    }

    #[test]
    fn a_clutter_walk_is_the_start_of_a_longer_one_and_stays_in_its_cube() {
        let c = Clutter { bodies: 40, large: 2, neighbours: 1.0, seed: 3 };
        let (short, long) = (clutter_walk(&c, 5, 20), clutter_walk(&c, 5, 200));
        assert_eq!(short[..], long[..20]);
        assert_eq!(c.movers(5), [6, 14, 22, 30, 38]);
        let objects = clutter_scene(&c);
        let side = c.side();
        for step in &long {
            assert_eq!(step.iter().map(|&(o, _)| o).collect::<Vec<_>>(), c.movers(5));
            for &(o, pose) in step {
                let r = rotation_centre(&objects[o as usize].positions);
                assert!((0..3).all(|k| (0.0..=side).contains(&(r[k] + pose.t[k]))), "{o}: {pose:?}");
                assert!((pose.q.iter().map(|x| x * x).sum::<f64>() - 1.0).abs() < 1e-12);
            }
        }
        assert_ne!(long[0], long[1]);
    }
}
