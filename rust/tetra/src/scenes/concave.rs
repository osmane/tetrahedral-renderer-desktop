//! Concave bodies of the general overlap scene (T3.4j, K96): closed, outward surfaces without self-intersection that
//! hide faces of their own, which no convex body does. Three prisms over a rectilinear profile (an L, a U and three
//! stairs) and two bodies with a hole through them (a rectangular frame and a ring of ten sides). Their sizes come from
//! the scene's generator with basic IEEE operations only (the ring's corners by `cis`), as the other bodies' do.
//!
//! The caps of a prism are fans written out for each profile, over the profile's corners alone: no corner lies on
//! another triangle's edge, whatever the sizes drawn.

use crate::grid::cis;
use crate::rng::Rng;

/// The positions and the triangles (outward) of a body.
pub(super) type Shape = (Vec<[f64; 3]>, Vec<[u32; 3]>);

/// The names of the concave bodies, in the order of their turns.
pub(super) const NAMES: [&str; 5] = ["ell", "gutter", "stairs", "frame", "ring"];

/// Uniform in [lo, hi) times the scale.
fn sized(rng: &mut Rng, s: f64, lo: f64, hi: f64) -> f64 {
    s * (lo + (hi - lo) * rng.unit_f64())
}

/// The concave body of a turn (`NAMES`) at scale s, about as large as the ball of radius s; its sizes from `rng`.
///
/// - ell: arms 1.2 s to 1.7 s long and 0.35 s to 0.6 s thick, 0.5 s to 1.1 s deep (20 triangles).
/// - gutter: a U 1.2 s to 1.7 s wide and 0.9 s to 1.4 s high with walls of 0.25 s to 0.4 s, 0.8 s to 1.6 s deep (28).
/// - stairs: three steps, each 0.4 s to 0.6 s long and 0.3 s to 0.5 s high, 0.8 s to 1.5 s deep (28).
/// - frame: a plate with half sizes 0.8 s to 1.1 s and a border of 0.2 s to 0.35 s around its hole, 0.2 s to 0.4 s
///   thick (32).
/// - ring: ten sides, the hole's radius 0.45 s to 0.6 s, the outer one 0.9 s to 1.1 s, 0.25 s to 0.45 s thick (80).
pub(super) fn concave_shape(turn: u32, s: f64, rng: &mut Rng) -> Shape {
    match turn % NAMES.len() as u32 {
        0 => {
            let (a, b) = (sized(rng, s, 1.2, 1.7), sized(rng, s, 1.2, 1.7));
            let (t, h) = (sized(rng, s, 0.35, 0.6), sized(rng, s, 0.5, 1.1));
            let profile = [[0.0, 0.0], [a, 0.0], [a, t], [t, t], [t, b], [0.0, b]];
            prism(&profile, &[[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 5]], h)
        }
        1 => {
            let (w, g) = (sized(rng, s, 1.2, 1.7), sized(rng, s, 0.9, 1.4));
            let (t, h) = (sized(rng, s, 0.25, 0.4), sized(rng, s, 0.8, 1.6));
            let profile = [[0.0, 0.0], [w, 0.0], [w, g], [w - t, g], [w - t, t], [t, t], [t, g], [0.0, g]];
            // The bar below and the two walls, each a trapezoid cut along a diagonal.
            prism(&profile, &[[0, 1, 4], [0, 4, 5], [1, 2, 3], [1, 3, 4], [0, 5, 6], [0, 6, 7]], h)
        }
        2 => {
            let (d, r, h) = (sized(rng, s, 0.4, 0.6), sized(rng, s, 0.3, 0.5), sized(rng, s, 0.8, 1.5));
            let profile = [[0.0, 0.0], [3.0 * d, 0.0], [3.0 * d, r], [2.0 * d, r], [2.0 * d, 2.0 * r], [d, 2.0 * r], [d, 3.0 * r], [0.0, 3.0 * r]];
            // The corner under the stairs sees every other corner, in the order of the profile.
            prism(&profile, &[[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 5], [0, 5, 6], [0, 6, 7]], h)
        }
        3 => {
            let (a, b) = (sized(rng, s, 0.8, 1.1), sized(rng, s, 0.8, 1.1));
            let (c, t) = (sized(rng, s, 0.2, 0.35), sized(rng, s, 0.2, 0.4));
            let corners = |x: f64, y: f64| vec![[-x, -y], [x, -y], [x, y], [-x, y]];
            holed(&corners(a, b), &corners(a - c, b - c), t)
        }
        _ => {
            let (inner, outer, t) = (sized(rng, s, 0.45, 0.6), sized(rng, s, 0.9, 1.1), sized(rng, s, 0.25, 0.45));
            let around = |r: f64| (0..10).map(|i| cis(std::f64::consts::TAU * i as f64 / 10.0).map(|c| r * c)).collect::<Vec<_>>();
            holed(&around(outer), &around(inner), t)
        }
    }
}

/// The prism over a profile (counterclockwise seen from +z) from z = -h / 2 to h / 2: the profile's corners below, then
/// above; each side a quad split along (below i, above i + 1); the caps by `fan`, triangles of the profile's corners
/// that cover it, counterclockwise.
fn prism(profile: &[[f64; 2]], fan: &[[u32; 3]], h: f64) -> Shape {
    let n = profile.len() as u32;
    let mut positions: Vec<[f64; 3]> = profile.iter().map(|p| [p[0], p[1], -h / 2.0]).collect();
    positions.extend(profile.iter().map(|p| [p[0], p[1], h / 2.0]));
    let mut triangles = Vec::with_capacity(2 * (fan.len() + profile.len()));
    for i in 0..n {
        let j = (i + 1) % n;
        triangles.push([i, j, n + j]);
        triangles.push([i, n + j, n + i]);
    }
    for &[a, b, c] in fan {
        triangles.push([n + a, n + b, n + c]);
        triangles.push([a, c, b]);
    }
    (positions, triangles)
}

/// The plate between an outer and an inner loop of as many corners (both counterclockwise seen from +z, corner i of
/// the inner one towards corner i of the outer one), from z = -t / 2 to t / 2: a body with a hole through it. The
/// corners are the outer loop below, the inner one below, then both above; the top and the bottom are bands of quads
/// between the loops, the walls quads outside and in the hole, each split along a diagonal.
fn holed(outer: &[[f64; 2]], inner: &[[f64; 2]], t: f64) -> Shape {
    let n = outer.len() as u32;
    let mut positions = Vec::with_capacity(4 * outer.len());
    for z in [-t / 2.0, t / 2.0] {
        positions.extend(outer.iter().chain(inner).map(|p| [p[0], p[1], z]));
    }
    // Corner i of the outer and of the inner loop, below (0) or above (1).
    let (o, h) = (|i: u32, up: u32| 2 * n * up + i % n, |i: u32, up: u32| 2 * n * up + n + i % n);
    let mut triangles = Vec::with_capacity(8 * outer.len());
    for i in 0..n {
        let j = i + 1;
        triangles.extend([[o(i, 1), o(j, 1), h(j, 1)], [o(i, 1), h(j, 1), h(i, 1)]]);
        triangles.extend([[o(i, 0), h(j, 0), o(j, 0)], [o(i, 0), h(i, 0), h(j, 0)]]);
        triangles.extend([[o(i, 0), o(j, 0), o(j, 1)], [o(i, 0), o(j, 1), o(i, 1)]]);
        triangles.extend([[h(i, 0), h(j, 1), h(j, 0)], [h(i, 0), h(i, 1), h(j, 1)]]);
    }
    (positions, triangles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Six times the volume a closed surface encloses: positive if its triangles face outward.
    fn volume6(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> f64 {
        triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| positions[i as usize]);
                a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])
            })
            .sum()
    }

    #[test]
    fn every_concave_body_is_closed_outward_and_of_its_size() {
        // Each directed edge has its reverse exactly once: a closed surface of one orientation. Euler's count tells
        // the hole: 2 for the prisms, 0 for the frame and the ring.
        let counts = [(12, 20, 2), (16, 28, 2), (16, 28, 2), (16, 32, 0), (40, 80, 0)];
        for (turn, name) in NAMES.iter().enumerate() {
            for seed in 1..=20 {
                let mut rng = Rng::new(seed);
                let s = 0.6 + 0.6 * rng.unit_f64();
                let (positions, triangles) = concave_shape(turn as u32, s, &mut rng);
                let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
                for t in &triangles {
                    assert!(t[0] != t[1] && t[1] != t[2] && t[2] != t[0], "{name}: {t:?}");
                    for k in 0..3 {
                        *edges.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
                    }
                }
                assert!(edges.iter().all(|(&(a, b), &n)| n == 1 && edges.get(&(b, a)) == Some(&1)), "{name}, seed {seed}: an edge is not shared by two triangles, one each way");
                let (v, f, euler) = counts[turn];
                assert_eq!((positions.len(), triangles.len()), (v, f), "{name}");
                assert_eq!(v as i64 - (edges.len() / 2) as i64 + f as i64, euler, "{name}: Euler's count");
                assert!(volume6(&positions, &triangles) > 0.0, "{name}, seed {seed}: the triangles face outward");
                // No triangle is a sliver without area, and the body is about as large as its ball.
                for t in &triangles {
                    let [a, b, c] = t.map(|i| positions[i as usize]);
                    let (u, w) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                    let cr = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
                    assert!((cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt() > 1e-3 * s * s, "{name}, seed {seed}: {t:?} has no area");
                }
                let reach = positions.iter().flatten().fold(0.0f64, |m, c| m.max(c.abs()));
                assert!((0.4 * s..2.0 * s).contains(&reach), "{name}, seed {seed}: reaches {reach} at scale {s}");
            }
        }
    }

    #[test]
    fn the_fans_cover_their_profiles() {
        // The caps' area is the profile's (the shoelace formula): the fans neither overlap nor leave a part out, and
        // every triangle of a fan runs counterclockwise.
        for turn in 0..3 {
            let mut rng = Rng::new(7);
            let (positions, triangles) = concave_shape(turn, 1.0, &mut rng);
            let n = positions.len() / 2;
            let profile: Vec<[f64; 2]> = positions[..n].iter().map(|p| [p[0], p[1]]).collect();
            let shoelace: f64 = (0..n).map(|i| profile[i][0] * profile[(i + 1) % n][1] - profile[(i + 1) % n][0] * profile[i][1]).sum::<f64>() / 2.0;
            let top: Vec<&[u32; 3]> = triangles.iter().filter(|t| t.iter().all(|&i| i as usize >= n)).collect();
            assert_eq!(top.len(), n - 2);
            let mut area = 0.0;
            for t in top {
                let [a, b, c] = t.map(|i| profile[i as usize - n]);
                let twice = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                assert!(twice > 0.0, "turn {turn}: {t:?} runs clockwise");
                area += twice / 2.0;
            }
            assert!((area - shoelace).abs() < 1e-12 && shoelace > 0.0, "turn {turn}: the fan covers {area} of {shoelace}");
        }
    }
}
