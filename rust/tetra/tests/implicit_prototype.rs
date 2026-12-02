//! T5.8's micro measurement (prototype, not on the production path; docs/mimari/ortuk-ek-noktalar.md "5."): orient3d
//! and insphere on dyadic points, the grid's points with F more fractional bits. A Steiner point of any depth is such
//! a point (a midpoint of midpoints; the linear-combination points of Diazzi et al. 2023 with a floating-point
//! parameter are too). Coordinates are i128 in units of 2^-F grid steps (|x| <= 2^(40+F)); the predicates are in
//! `common::wide` (T5.15's oracle uses them too). The measurements are release, `--ignored`.

mod common;

use std::hint::black_box;
use std::time::Instant;

use tetra::grid::{Point, S};
use tetra::predicates::{insphere, insphere_exact, insphere_filter, orient3d, orient3d_exact, orient3d_filter};
use tetra::rng::Rng;

use common::wide::{
    P, insphere as wide_insphere, insphere_exact as wide_insphere_exact, insphere_filter as wide_insphere_filter, orient3d as wide_orient3d,
    orient3d_exact as wide_orient3d_exact, orient3d_filter as wide_orient3d_filter,
};

/// A random dyadic point: a grid point inside the cube with f random fractional bits.
fn random_point(rng: &mut Rng, f: u32) -> P {
    [0; 3].map(|_| ((rng.range(1, S - 1) as i128) << f) + if f == 0 { 0 } else { rng.range(0, (1i64 << f.min(62)) - 1) as i128 })
}

fn grid(p: &P) -> Point {
    p.map(|x| x as i64)
}

/// The point a + t (b - a) with t = k / 2^levels: a Steiner point of depth `levels` on the segment ab (b - a is a
/// multiple of 2^levels, so it is exact).
fn on_segment(a: &P, b: &P, k: i128, levels: u32) -> P {
    [0, 1, 2].map(|i| {
        debug_assert_eq!((b[i] - a[i]) % (1i128 << levels), 0);
        a[i] + ((b[i] - a[i]) >> levels) * k
    })
}

/// Five points on a sphere with dyadic coordinates: centre c, corners c +- s on three axes chosen by the low bits of
/// `pick` (the corners of a cube lie on its circumsphere).
fn cospherical(rng: &mut Rng, f: u32) -> [P; 5] {
    let c = random_point(rng, f).map(|x| x / 2 + ((S as i128) << f) / 4);
    let s = (rng.range(1, S / 8) as i128) << f;
    let corner = |k: u32| [0, 1, 2].map(|i| c[i] + if k >> i & 1 == 1 { s } else { -s });
    let mut ks: Vec<u32> = (0..8).collect();
    for i in (1..8).rev() {
        ks.swap(i, rng.range(0, i as i64) as usize);
    }
    let pts = [corner(ks[0]), corner(ks[1]), corner(ks[2]), corner(ks[3]), corner(ks[4])];
    // A positively oriented tet first.
    if wide_orient3d_exact(&pts[0], &pts[1], &pts[2], &pts[3]) < 0 { [pts[1], pts[0], pts[2], pts[3], pts[4]] } else { pts }
}

/// Nanoseconds per call of `f` over `inputs`, repeated `reps` times.
fn time<T>(inputs: &[T], reps: usize, mut f: impl FnMut(&T) -> i32) -> f64 {
    let start = Instant::now();
    let mut acc = 0i64;
    for _ in 0..reps {
        for x in inputs {
            acc += f(black_box(x)) as i64;
        }
    }
    black_box(acc);
    start.elapsed().as_nanos() as f64 / (inputs.len() * reps) as f64
}

#[test]
fn dyadic_predicates_agree_with_the_grid_predicates_at_zero_fraction() {
    // F = 0: the prototype gives today's signs, on random points and on exact degeneracies.
    let mut rng = Rng::new(5);
    for k in 0..20_000 {
        let p: Vec<P> = (0..5).map(|_| random_point(&mut rng, 0)).collect();
        let g: Vec<Point> = p.iter().map(grid).collect();
        assert_eq!(wide_orient3d(&p[0], &p[1], &p[2], &p[3]), orient3d(&g[0], &g[1], &g[2], &g[3]), "{k}");
        assert_eq!(wide_insphere(&p[0], &p[1], &p[2], &p[3], &p[4]), insphere(&g[0], &g[1], &g[2], &g[3], &g[4]), "{k}");
        // A point of the segment p0 p1 at depth 8 lies on every plane through the segment.
        let a = p[0].map(|x| x << 8);
        let b = p[1].map(|x| x << 8);
        let m = on_segment(&a, &b, rng.range(1, 255) as i128, 8);
        assert_eq!(wide_orient3d(&a, &b, &m, &p[2].map(|x| x << 8)), 0);
        let s = cospherical(&mut rng, 0);
        assert_eq!(wide_insphere(&s[0], &s[1], &s[2], &s[3], &s[4]), 0);
        let gs: Vec<Point> = s.iter().map(grid).collect();
        assert_eq!(insphere(&gs[0], &gs[1], &gs[2], &gs[3], &gs[4]), 0);
    }
    // F = 48: the filters never contradict the exact paths.
    for _ in 0..20_000 {
        let p: Vec<P> = (0..5).map(|_| random_point(&mut rng, 48)).collect();
        if let Some(s) = wide_orient3d_filter(&p[0], &p[1], &p[2], &p[3]) {
            assert_eq!(s, wide_orient3d_exact(&p[0], &p[1], &p[2], &p[3]));
        }
        if let Some(s) = wide_insphere_filter(&p[0], &p[1], &p[2], &p[3], &p[4]) {
            assert_eq!(s, wide_insphere_exact(&p[0], &p[1], &p[2], &p[3], &p[4]));
        }
    }
}

/// Decision rates and times (release, `--ignored`): today's predicates on grid points against the prototype at F = 0,
/// 24 and 48 (Steiner depth 16, 40 and 64), on random points (the filter decides) and on exact degeneracies (the
/// exact path runs): a point of a segment and the plane through the segment, five points on a sphere.
#[test]
#[ignore]
fn measure_dyadic_predicates() {
    let n = 4096;
    let reps = 100;
    let mut rng = Rng::new(9);
    let grid_random: Vec<[Point; 5]> = (0..n).map(|_| [0; 5].map(|_| grid(&random_point(&mut rng, 0)))).collect();
    let today_o = time(&grid_random, reps, |p| orient3d(&p[0], &p[1], &p[2], &p[3]));
    let today_o_exact = time(&grid_random, reps, |p| orient3d_exact(&p[0], &p[1], &p[2], &p[3]));
    let today_i = time(&grid_random, reps, |p| insphere(&p[0], &p[1], &p[2], &p[3], &p[4]));
    let today_i_exact = time(&grid_random, reps, |p| insphere_exact(&p[0], &p[1], &p[2], &p[3], &p[4]));
    let decided = grid_random.iter().filter(|p| orient3d_filter(&p[0], &p[1], &p[2], &p[3]).is_some()).count();
    let decided_i = grid_random.iter().filter(|p| insphere_filter(&p[0], &p[1], &p[2], &p[3], &p[4]).is_some()).count();
    println!("today (grid points): orient3d {today_o:.1} ns (exact {today_o_exact:.1} ns), insphere {today_i:.1} ns (exact {today_i_exact:.1} ns); filter decides {decided} / {n} and {decided_i} / {n} random");
    let mut rows = Vec::new();
    for f in [0u32, 24, 48] {
        let random: Vec<[P; 5]> = (0..n).map(|_| [0; 5].map(|_| random_point(&mut rng, f))).collect();
        // Degenerate: a Steiner point of depth 16 + f on a segment between input points (multiples of Q = 2^16), and
        // the plane through the segment and a third input point.
        let coplanar: Vec<[P; 4]> = (0..n)
            .map(|_| {
                let levels = 16 + f;
                let [a, b, c] = [0; 3].map(|_| random_point(&mut rng, 0).map(|x| (x >> 16 << 16) << f));
                let m = on_segment(&a, &b, rng.range(1, (1i64 << levels.min(62)) - 1) as i128, levels);
                [a, b, c, m]
            })
            .collect();
        let sphere: Vec<[P; 5]> = (0..n).map(|_| cospherical(&mut rng, f)).collect();
        let o = time(&random, reps, |p| wide_orient3d(&p[0], &p[1], &p[2], &p[3]));
        let o_exact = time(&random, reps, |p| wide_orient3d_exact(&p[0], &p[1], &p[2], &p[3]));
        let o_degenerate = time(&coplanar, reps, |p| wide_orient3d(&p[0], &p[1], &p[3], &p[2]));
        let i = time(&random, reps, |p| wide_insphere(&p[0], &p[1], &p[2], &p[3], &p[4]));
        let i_exact = time(&random, reps, |p| wide_insphere_exact(&p[0], &p[1], &p[2], &p[3], &p[4]));
        let i_degenerate = time(&sphere, reps, |p| wide_insphere(&p[0], &p[1], &p[2], &p[3], &p[4]));
        let d_o = random.iter().filter(|p| wide_orient3d_filter(&p[0], &p[1], &p[2], &p[3]).is_some()).count();
        let d_i = random.iter().filter(|p| wide_insphere_filter(&p[0], &p[1], &p[2], &p[3], &p[4]).is_some()).count();
        assert!(coplanar.iter().all(|p| wide_orient3d(&p[0], &p[1], &p[3], &p[2]) == 0));
        assert!(sphere.iter().all(|p| wide_insphere(&p[0], &p[1], &p[2], &p[3], &p[4]) == 0));
        println!(
            "F = {f:2}: orient3d {o:.1} ns, exact {o_exact:.1} ns, degenerate {o_degenerate:.1} ns; insphere {i:.1} ns, exact {i_exact:.1} ns, degenerate {i_degenerate:.1} ns; filter decides {d_o} / {n} and {d_i} / {n} random"
        );
        rows.push((f, o_exact / today_o_exact, i_exact / today_i_exact));
    }
    for (f, ro, ri) in &rows {
        println!("F = {f:2}: exact path / today's exact path: orient3d {ro:.1}x, insphere {ri:.1}x");
    }
    // T5.8's stop condition: the exact insphere more than 100 times slower than today's.
    assert!(rows.iter().all(|r| r.2 < 100.0), "{rows:?}");
}
