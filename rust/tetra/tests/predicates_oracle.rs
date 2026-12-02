//! Exact predicates against an independent oracle (T1.1; docs/test-ve-dogrulama.md "Yüklemler").
//!
//! The oracle uses a plain sign-magnitude big integer written here. orient3d is the Leibniz determinant of
//! (b - a, c - a, d - a). insphere does not reuse the lifted determinant: the circumcentre is solved with Cramer's
//! rule and squared distances are compared, so the sign convention is checked independently as well.
//!
//! `cargo test` runs a short random batch; `cargo test --release -- --ignored` runs the 10^6-case acceptance batch,
//! the exhaustive 27-point extremes and reports the filter hit rate.

mod common;

use common::big::{Big, scaled};
use tetra::grid::{Q, S};
use tetra::predicates::deep::{self, Int, Place};
use tetra::predicates::{
    Point, insphere, insphere_exact, insphere_filter, orient3d, orient3d_exact, orient3d_filter, plane_det, plane_det_exact,
    plane_det_filter,
};

fn big(x: i64) -> Big {
    Big::from_i128(x as i128)
}

/// Leibniz determinant of a 3 x 3 matrix.
fn det3(m: &[[Big; 3]; 3]) -> Big {
    const PERMUTATIONS: [([usize; 3], bool); 6] =
        [([0, 1, 2], false), ([1, 2, 0], false), ([2, 0, 1], false), ([0, 2, 1], true), ([2, 1, 0], true), ([1, 0, 2], true)];
    let mut sum = Big::from_i128(0);
    for (p, odd) in PERMUTATIONS {
        let term = m[0][p[0]].mul(&m[1][p[1]]).mul(&m[2][p[2]]);
        sum = if odd { sum.sub(&term) } else { sum.add(&term) };
    }
    sum
}

fn sub_points(p: &Point, q: &Point) -> [Big; 3] {
    [big(p[0] - q[0]), big(p[1] - q[1]), big(p[2] - q[2])]
}

fn dot(u: &[Big; 3], v: &[Big; 3]) -> Big {
    u[0].mul(&v[0]).add(&u[1].mul(&v[1])).add(&u[2].mul(&v[2]))
}

/// sign det(b - a, c - a, d - a) = sign ((b - a) x (c - a)) . (d - a).
fn oracle_orient(a: &Point, b: &Point, c: &Point, d: &Point) -> i32 {
    det3(&[sub_points(b, a), sub_points(c, a), sub_points(d, a)]).sign()
}

/// +1 if e is strictly inside the circumsphere of the non-degenerate tet (a, b, c, d), 0 on it, -1 outside.
/// With a at the origin the centre x solves 2 P . x = |P|^2 for P = b - a, c - a, d - a; by Cramer's rule
/// x = N / den, and e (E = e - a) is inside iff |E - x|^2 < |x|^2, i.e. sign(2 E . N - |E|^2 den) * sign(den) > 0.
fn oracle_inside(a: &Point, b: &Point, c: &Point, d: &Point, e: &Point) -> i32 {
    inside_rows([sub_points(b, a), sub_points(c, a), sub_points(d, a)], sub_points(e, a))
}

/// `oracle_inside` on the differences from a: the rows b - a, c - a, d - a and E = e - a (any common scale).
fn inside_rows(rows: [[Big; 3]; 3], e_rel: [Big; 3]) -> i32 {
    let two = big(2);
    let matrix: [[Big; 3]; 3] = rows.clone().map(|r| r.map(|v| v.mul(&two)));
    let rhs: [Big; 3] = rows.map(|r| dot(&r, &r));
    let den = det3(&matrix);
    assert_ne!(den.sign(), 0, "oracle_inside needs a non-degenerate tet");
    let numerator: [Big; 3] = [0, 1, 2].map(|k| {
        let mut replaced = matrix.clone();
        for i in 0..3 {
            replaced[i][k] = rhs[i].clone();
        }
        det3(&replaced)
    });
    let value = two.mul(&dot(&e_rel, &numerator)).sub(&dot(&e_rel, &e_rel).mul(&den));
    value.sign() * den.sign()
}

// ---------------------------------------------------------------------------------------------------------------
// Checks shared by every case.

#[derive(Default, Debug)]
struct Tally {
    cases: u64,
    orient_filter_hits: u64,
    insphere_filter_hits: u64,
    insphere_cases: u64,
    orient_zero: u64,
    insphere_zero: u64,
}

/// Checks orient3d and insphere of one 5-point case against the oracle and the filters against the exact paths.
fn check_case(points: &[Point; 5], tally: &mut Tally) {
    let [a, b, c, d, e] = points;
    tally.cases += 1;
    let expected_orient = oracle_orient(a, b, c, d);
    let exact = orient3d_exact(a, b, c, d);
    assert_eq!(exact, expected_orient, "orient3d_exact {points:?}");
    assert_eq!(orient3d(a, b, c, d), expected_orient, "orient3d {points:?}");
    if let Some(sign) = orient3d_filter(a, b, c, d) {
        tally.orient_filter_hits += 1;
        assert_eq!(sign, expected_orient, "orient3d_filter {points:?}");
    }
    tally.orient_zero += (expected_orient == 0) as u64;

    let insphere_exact_value = insphere_exact(a, b, c, d, e);
    if let Some(sign) = insphere_filter(a, b, c, d, e) {
        tally.insphere_filter_hits += 1;
        assert_eq!(sign, insphere_exact_value, "insphere_filter disagrees with insphere_exact {points:?}");
    }
    tally.insphere_cases += 1;
    if expected_orient != 0 {
        let expected = oracle_inside(a, b, c, d, e) * expected_orient;
        assert_eq!(insphere_exact_value, expected, "insphere_exact {points:?}");
        assert_eq!(insphere(a, b, c, d, e), expected, "insphere {points:?}");
        tally.insphere_zero += (expected == 0) as u64;
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Random cases (xorshift64*, fixed seeds).

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Uniform in [lo, hi].
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }

    fn point(&mut self, lo: i64, hi: i64) -> Point {
        [self.range(lo, hi), self.range(lo, hi), self.range(lo, hi)]
    }
}

const EXTREMES: [i64; 7] = [0, 1, 2, S / 2, S - 2, S - 1, S];

/// Five points of the given mode: 0 full range, 1 tiny range [0, 4], 2 tiny cluster at a random base, 3 Q lattice,
/// 4 extreme coordinates, 5 exactly coplanar or cospherical constructions with optional one-unit shifts.
fn random_case(rng: &mut Rng, mode: u32) -> [Point; 5] {
    match mode {
        0 => [(); 5].map(|_| rng.point(0, S)),
        1 => [(); 5].map(|_| rng.point(0, 4)),
        2 => {
            let base = rng.point(0, S - 64);
            [(); 5].map(|_| {
                let o = rng.point(0, 64);
                [base[0] + o[0], base[1] + o[1], base[2] + o[2]]
            })
        }
        3 => [(); 5].map(|_| rng.point(0, S / Q).map(|c| c * Q)),
        4 => [(); 5].map(|_| [0; 3].map(|_| EXTREMES[rng.range(0, 6) as usize])),
        _ => {
            let mut points = if rng.next().is_multiple_of(2) { coplanar_case(rng) } else { cospherical_case(rng) };
            if rng.next().is_multiple_of(2) {
                let (k, axis) = (rng.range(0, 4) as usize, rng.range(0, 2) as usize);
                points[k][axis] += if rng.next().is_multiple_of(2) { 1 } else { -1 };
            }
            points
        }
    }
}

/// a, b, c random near the centre; d = a + s u + t v and e likewise, all exactly in one plane.
fn coplanar_case(rng: &mut Rng) -> [Point; 5] {
    let span = 1 << 30;
    let a = rng.point(S / 2 - span, S / 2 + span);
    let u = rng.point(-span / 4, span / 4);
    let v = rng.point(-span / 4, span / 4);
    let at = |s: i64, t: i64| [0, 1, 2].map(|i| a[i] + s * u[i] + t * v[i]);
    [a, at(1, 0), at(0, 1), at(rng.range(-3, 3), rng.range(-3, 3)), at(rng.range(-3, 3), rng.range(-3, 3))]
}

/// Five distinct points of the integer sphere x^2 + y^2 + z^2 = 25^2, scaled and centred in the cube.
fn cospherical_case(rng: &mut Rng) -> [Point; 5] {
    let sphere = integer_sphere(25, 1 << 34);
    let mut chosen: Vec<usize> = Vec::new();
    while chosen.len() < 5 {
        let k = rng.range(0, sphere.len() as i64 - 1) as usize;
        if !chosen.contains(&k) {
            chosen.push(k);
        }
    }
    [0, 1, 2, 3, 4].map(|i| sphere[chosen[i]])
}

/// Integer points of the sphere of radius r, scaled by k about the cube centre.
fn integer_sphere(r: i64, k: i64) -> Vec<Point> {
    let mut points = Vec::new();
    for x in -r..=r {
        for y in -r..=r {
            let z2 = r * r - x * x - y * y;
            if z2 < 0 {
                continue;
            }
            let z = (z2 as f64).sqrt().round() as i64;
            if z * z == z2 {
                for z in if z == 0 { vec![0] } else { vec![z, -z] } {
                    points.push([S / 2 + k * x, S / 2 + k * y, S / 2 + k * z]);
                }
            }
        }
    }
    points
}

fn run_random(cases_per_mode: u64, seed: u64) -> [Tally; 6] {
    let mut tallies: [Tally; 6] = Default::default();
    for (mode, tally) in tallies.iter_mut().enumerate() {
        let mut rng = Rng(seed ^ (0x9e37_79b9_7f4a_7c15u64.wrapping_mul(mode as u64 + 1)));
        for _ in 0..cases_per_mode {
            check_case(&random_case(&mut rng, mode as u32), tally);
        }
    }
    tallies
}

fn report(tallies: &[Tally; 6]) {
    const NAMES: [&str; 6] = ["full range", "tiny range", "tiny cluster", "Q lattice", "extremes", "constructed"];
    for (name, t) in NAMES.iter().zip(tallies) {
        println!(
            "{name:>12}: {} cases, orient3d filter {:.4}% (zero {}), insphere filter {:.4}% (zero {})",
            t.cases,
            100.0 * t.orient_filter_hits as f64 / t.cases as f64,
            t.orient_zero,
            100.0 * t.insphere_filter_hits as f64 / t.insphere_cases as f64,
            t.insphere_zero,
        );
    }
}

#[test]
fn random_cases_match_the_oracle() {
    let tallies = run_random(3_000, 0x5eed_0001);
    report(&tallies);
    // The constructed and tiny modes must exercise the exact paths and the zero results.
    assert!(tallies[1].orient_zero > 0 && tallies[1].insphere_zero > 0);
    assert!(tallies[5].orient_zero > 0 && tallies[5].insphere_zero > 0);
}

/// Acceptance batch: 10^6 random cases over all modes; the filter hit rate on full-range input must exceed 99%.
#[test]
#[ignore = "long: cargo test --release -- --ignored"]
fn million_random_cases_match_the_oracle() {
    let per_mode = 1_000_000 / 6 + 1;
    let tallies = run_random(per_mode, 0x5eed_1000);
    report(&tallies);
    let full = &tallies[0];
    assert!(full.orient_filter_hits as f64 / full.cases as f64 > 0.99);
    assert!(full.insphere_filter_hits as f64 / full.insphere_cases as f64 > 0.99);
}

// ---------------------------------------------------------------------------------------------------------------
// Exactly constructed degenerate structures.

/// Coplanar quadruples give 0; moving d by one unit along axis k gives sign(n_k), n = (b - a) x (c - a).
#[test]
fn coplanar_points_are_zero_and_one_unit_off_is_signed() {
    let mut rng = Rng(0xc0_91a4);
    for _ in 0..2_000 {
        let [a, b, c, d, _] = coplanar_case(&mut rng);
        if oracle_orient(&a, &b, &c, &[a[0], a[1], a[2] + 1]) == 0 && oracle_orient(&a, &b, &c, &[a[0] + 1, a[1], a[2]]) == 0 {
            continue; // a, b, c collinear
        }
        assert_eq!(orient3d(&a, &b, &c, &d), 0);
        assert_eq!(orient3d(&b, &d, &a, &c), 0);
        let n = tetra::predicates::triangle_normal(&a, &b, &c);
        for k in 0..3 {
            for delta in [-1i64, 1] {
                let mut moved = d;
                moved[k] += delta;
                assert_eq!(orient3d(&a, &b, &c, &moved), n[k].signum() as i32 * delta as i32, "axis {k} delta {delta}");
            }
        }
    }
}

/// For every ordered choice of a non-degenerate tet and a fifth point from a cospherical set: insphere = 0; moving the
/// fifth point one unit towards the centre along an axis gives +orient, away from it -orient.
fn check_cospherical_set(points: &[Point], centre2: [i64; 3]) -> u64 {
    let mut checked = 0;
    let n = points.len();
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                for l in k + 1..n {
                    let (a, b, c, d) = (&points[i], &points[j], &points[k], &points[l]);
                    let orient = orient3d(a, b, c, d);
                    if orient == 0 {
                        continue;
                    }
                    for (m, e) in points.iter().enumerate() {
                        if [i, j, k, l].contains(&m) {
                            continue;
                        }
                        assert_eq!(insphere(a, b, c, d, e), 0, "cospherical {a:?} {b:?} {c:?} {d:?} {e:?}");
                        for axis in 0..3 {
                            // centre2 is twice the centre, so the comparison stays integral.
                            let towards = (centre2[axis] - 2 * e[axis]).signum();
                            if towards == 0 {
                                continue;
                            }
                            let mut inner = *e;
                            inner[axis] += towards;
                            assert_eq!(insphere(a, b, c, d, &inner), orient, "inward {e:?} axis {axis}");
                            let mut outer = *e;
                            outer[axis] -= towards;
                            if (0..=S).contains(&outer[axis]) {
                                assert_eq!(insphere(a, b, c, d, &outer), -orient, "outward {e:?} axis {axis}");
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    checked
}

fn box_corners(lo: Point, hi: Point) -> Vec<Point> {
    (0..8).map(|m| [0, 1, 2].map(|i| if m >> i & 1 == 0 { lo[i] } else { hi[i] })).collect()
}

#[test]
fn cube_corners_are_cospherical_at_full_magnitude() {
    // The real cube corners: the largest differences and lifts insphere meets (I256 at its widest).
    let checked = check_cospherical_set(&box_corners([0; 3], [S; 3]), [S; 3]);
    assert!(checked > 0);
}

#[test]
fn box_corners_are_cospherical() {
    let lo = [S / 4 + 3 * Q, S / 4 + 5 * Q, S / 4 + 7 * Q];
    let hi = [3 * S / 4 - Q, S / 2 + 11 * Q, 3 * S / 4 - 9 * Q];
    let checked = check_cospherical_set(&box_corners(lo, hi), [lo[0] + hi[0], lo[1] + hi[1], lo[2] + hi[2]]);
    assert!(checked > 0);
}

#[test]
fn integer_sphere_points_are_cospherical() {
    let sphere = integer_sphere(25, 1 << 34);
    assert!(sphere.len() > 30, "{} points", sphere.len());
    // A sample of the sphere keeps the debug run short; every ordered 4 + 1 choice of the sample is checked.
    let sample: Vec<Point> = sphere.iter().step_by(sphere.len() / 12).copied().collect();
    let checked = check_cospherical_set(&sample, [S; 3]);
    assert!(checked > 0);
}

/// Largest insphere magnitudes: the regular tet of alternate cube corners with the centre and other corners.
#[test]
fn extreme_configurations_match_the_oracle() {
    let (a, b, c, d) = ([S, 0, 0], [0, S, 0], [0, 0, S], [S, S, S]);
    let mut tally = Tally::default();
    for e in [[S / 2; 3], [0; 3], [1, 0, 0], [0, 1, 1], [S - 1, S, 0], [S, S, 0]] {
        for order in [[a, b, c, d, e], [b, a, c, d, e], [d, c, b, a, e]] {
            check_case(&order, &mut tally);
        }
    }
    assert_eq!(insphere(&a, &b, &c, &d, &[0; 3]), 0);
    assert_eq!(insphere(&a, &b, &c, &d, &[S / 2; 3]), orient3d(&a, &b, &c, &d));
}

/// Every 5-subset (in index order) of {0, S/2, S}^3 against the oracle.
#[test]
#[ignore = "long: cargo test --release -- --ignored"]
fn all_subsets_of_the_extreme_lattice_match_the_oracle() {
    let values = [0, S / 2, S];
    let points: Vec<Point> = (0..27).map(|m| [values[m % 3], values[m / 3 % 3], values[m / 9]]).collect();
    let mut tally = Tally::default();
    for i in 0..27 {
        for j in i + 1..27 {
            for k in j + 1..27 {
                for l in k + 1..27 {
                    for m in l + 1..27 {
                        check_case(&[points[i], points[j], points[k], points[l], points[m]], &mut tally);
                    }
                }
            }
        }
    }
    println!("27-point lattice: {} cases, orient3d zero {}, insphere zero {}", tally.cases, tally.orient_zero, tally.insphere_zero);
    assert_eq!(tally.cases, 80_730);
}

// ---------------------------------------------------------------------------------------------------------------
// The direction predicate (T4.2b; docs/mimari/gorunen-yuzeyler.md "6. Kesinlik").

/// The oracle: the Leibniz determinant of the three normals as rows (the core takes n1 . (n2 x n3) in I256).
fn oracle_plane_det(n1: &[i128; 3], n2: &[i128; 3], n3: &[i128; 3]) -> i32 {
    det3(&[n1.map(Big::from_i128), n2.map(Big::from_i128), n3.map(Big::from_i128)]).sign()
}

fn cross_i128(a: &[i128; 3], b: &[i128; 3]) -> [i128; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The normal of the plane through e, a and b: (a - e) x (b - e), below 2^82 for grid points.
fn plane_normal(e: &Point, a: &Point, b: &Point) -> [i128; 3] {
    let d = |p: &Point| [0, 1, 2].map(|k| (p[k] - e[k]) as i128);
    cross_i128(&d(a), &d(b))
}

/// One case: the predicate equals the oracle and the filter, when it answers, the exact path. Returns (filter
/// answered, oracle sign).
fn check_plane_det(n: [[i128; 3]; 3]) -> (bool, i32) {
    let expected = oracle_plane_det(&n[0], &n[1], &n[2]);
    let exact = plane_det_exact(&n[0], &n[1], &n[2]);
    assert_eq!(exact, expected, "exact path on {n:?}");
    let filter = plane_det_filter(&n[0], &n[1], &n[2]);
    if let Some(f) = filter {
        assert_eq!(f, expected, "filter on {n:?}");
    }
    assert_eq!(plane_det(&n[0], &n[1], &n[2]), expected);
    // The determinant changes sign with a swap of rows and keeps it under a cyclic shift.
    assert_eq!(plane_det(&n[1], &n[0], &n[2]), -expected);
    assert_eq!(plane_det(&n[1], &n[2], &n[0]), expected);
    (filter.is_some(), expected)
}

#[test]
fn plane_det_matches_the_oracle() {
    let mut rng = Rng(0x5eed_d1e5);
    let wide = |rng: &mut Rng, bits: u32| -> i128 {
        let v = ((rng.next() as i128) << 64 | rng.next() as i128) >> (128 - bits);
        if v.unsigned_abs() >= 1 << 81 { v / 2 } else { v }
    };
    let (mut cases, mut zeros, mut random, mut random_filtered) = (0u32, 0u32, 0u32, 0u32);
    let mut tally = |(_, sign): (bool, i32)| {
        cases += 1;
        zeros += (sign == 0) as u32;
    };
    for k in 0..3000 {
        // Full range components, and normals of planes through a common grid point e as the wedge uses them: the
        // filter should decide nearly all of these.
        let e = rng.point(0, S);
        let (a, b, c, d, f, g) = (rng.point(0, S), rng.point(0, S), rng.point(0, S), rng.point(0, S), rng.point(0, S), rng.point(0, S));
        for n in [[0; 3].map(|_| [0; 3].map(|_| wide(&mut rng, 83))), [plane_normal(&e, &a, &b), plane_normal(&e, &c, &d), plane_normal(&e, &f, &g)]] {
            let (f, sign) = check_plane_det(n);
            tally((f, sign));
            random += 1;
            random_filtered += f as u32;
        }
        // Three planes through one line: the third normal is a small combination of the first two (det 0); then one
        // unit off.
        let (n1, n2) = ([0; 3].map(|_| wide(&mut rng, 76)), [0; 3].map(|_| wide(&mut rng, 76)));
        let (x, y) = (rng.range(-5, 5) as i128, rng.range(-5, 5) as i128);
        let mut n3 = [0, 1, 2].map(|i| x * n1[i] + y * n2[i]);
        assert_eq!(tally_zero(check_plane_det([n1, n2, n3])), 0);
        tally(check_plane_det([n1, n2, n3]));
        n3[k % 3] += 1;
        tally(check_plane_det([n1, n2, n3]));
        // Equal and opposite planes.
        tally(check_plane_det([n1, n1, n2]));
        tally(check_plane_det([n1, n2, n1.map(|v| -3 * v)]));
        // Planes through e and points on a common line through e: their normals all lie in one plane.
        let dir = [0; 3].map(|_| rng.range(-1000, 1000));
        let on_line = |t: i64| [0, 1, 2].map(|i| (e[i] + t * dir[i]).clamp(0, S));
        let (p, q) = (on_line(rng.range(1, 1000)), on_line(-rng.range(1, 1000)));
        if p != e && q != e {
            tally(check_plane_det([plane_normal(&e, &p, &a), plane_normal(&e, &q, &b), plane_normal(&e, &p, &c)]));
        }
        // Small components: many zeros and ties.
        tally(check_plane_det([0; 3].map(|_| [0; 3].map(|_| rng.range(-2, 2) as i128))));
    }
    println!("plane_det: {cases} cases, {zeros} zero; the filter answered {random_filtered} of {random} random cases");
    assert!(zeros > 3000, "degenerate cases occur: {zeros}");
    assert!(random_filtered as f64 > 0.99 * random as f64, "filter hit rate {random_filtered} of {random}");
}

fn tally_zero((_, sign): (bool, i32)) -> i32 {
    sign
}

// ---------------------------------------------------------------------------------------------------------------
// Deep points (T5.17a, docs/mimari/sayisal-model.md "Derin noktalar"): dyadic points below the grid, of any depth,
// against the same oracle. The oracle scales every coordinate to the deepest exponent of the five points and works on
// its own integers; nothing of the core's deep arithmetic is reused but the limbs of the numerators.

/// A random integer in [0, 2^bits).
fn fraction(rng: &mut Rng, bits: u32) -> Int {
    let (mut x, mut have) = (Int::ZERO, 0);
    while have < bits {
        let take = (bits - have).min(60);
        x = x.shl(take as u64).add(&Int::from_i64((rng.next() >> (64 - take)) as i64));
        have += take;
    }
    x
}

/// The grid point p moved by the deep vector t / 2^e (every component in [0, 1)).
fn moved(p: &Point, t: &[Int; 3], e: u32) -> Place {
    Place::from_scaled([0, 1, 2].map(|k| Int::from_i64(p[k]).shl(e as u64).add(&t[k])), e)
}

/// A random position with up to e fractional bits whose grid cell lies in [lo, hi)^3.
fn deep_point(rng: &mut Rng, lo: i64, hi: i64, e: u32) -> Place {
    let cell = rng.point(lo, hi - 1);
    moved(&cell, &[fraction(rng, e), fraction(rng, e), fraction(rng, e)], e)
}

/// Checks orient3d and insphere of five positions against the oracle, and that swapping two points turns both signs.
/// Returns the signs (insphere's only for a tet that is not flat).
fn check_deep(p: &[Place; 5], what: &str) -> (i32, Option<i32>) {
    let e = p.iter().map(|x| x.pos().exponent()).max().unwrap();
    let s: Vec<[Big; 3]> = p.iter().map(|x| scaled(x.pos(), e)).collect();
    let from_a = |i: usize| -> [Big; 3] { [0, 1, 2].map(|k| s[i][k].sub(&s[0][k])) };
    let rows = [from_a(1), from_a(2), from_a(3)];
    let orient = det3(&rows).sign();
    assert_eq!(deep::orient3d(&p[0], &p[1], &p[2], &p[3]), orient, "{what}: orient3d {p:?}");
    assert_eq!(deep::orient3d(&p[1], &p[0], &p[2], &p[3]), -orient, "{what}: orient3d, two points swapped {p:?}");
    assert_eq!(deep::orient3d(&p[3], &p[1], &p[2], &p[0]), -orient, "{what}: orient3d, the ends swapped {p:?}");
    if orient == 0 {
        return (0, None);
    }
    let inside = inside_rows(rows, from_a(4)) * orient;
    assert_eq!(deep::insphere(&p[0], &p[1], &p[2], &p[3], &p[4]), inside, "{what}: insphere {p:?}");
    assert_eq!(deep::insphere(&p[0], &p[2], &p[1], &p[3], &p[4]), -inside, "{what}: insphere, two points swapped {p:?}");
    (orient, Some(inside))
}

#[test]
fn deep_points_match_the_oracle() {
    // Depths from one bit to 400 (past the 512 inline bits of the core's integers and past the range of the filter),
    // over the whole cube, in a cluster and in one grid cell; a fifth of the positions are grid points. Constructed
    // cases: a point in the plane of three others and on the line of two (exact midpoints), five points of an integer
    // sphere moved together by a deep vector (cospherical), and that set with one point moved by one unit of the
    // deepest bit.
    let mut rng = Rng(0x0dee_9001_7e57);
    let sphere = integer_sphere(25, 1 << 30);
    let (mut flat, mut on_sphere, mut off_sphere, mut cases) = (0, 0, 0, 0);
    for round in 0..2400u32 {
        let e = [1, 7, 24, 48, 61, 90, 200, 400][(round % 8) as usize];
        let span = [S, 1 << 20, 1][(round / 8 % 3) as usize];
        let base = rng.range(0, S - span);
        let mut p: [Place; 5] = std::array::from_fn(|i| if (round as usize + i).is_multiple_of(5) { Place::Grid(rng.point(base, base + span)) } else { deep_point(&mut rng, base, base + span, e) });
        let what = format!("round {round}, {e} bits");
        match round % 6 {
            1 => p[3] = deep::midpoint(&deep::midpoint(&p[0], &p[1]), &p[2]),
            2 => p[2] = deep::midpoint(&p[0], &p[1]),
            3 | 4 => {
                let shift = [fraction(&mut rng, e), fraction(&mut rng, e), fraction(&mut rng, e)];
                let mut chosen: Vec<usize> = Vec::new();
                while chosen.len() < 5 {
                    let k = rng.range(0, sphere.len() as i64 - 1) as usize;
                    if !chosen.contains(&k) {
                        chosen.push(k);
                    }
                }
                p = std::array::from_fn(|i| moved(&sphere[chosen[i]], &shift, e));
                if round % 6 == 4 {
                    let mut nudged = shift.clone();
                    nudged[(round % 3) as usize] = nudged[(round % 3) as usize].add(&Int::from_i64(if round % 2 == 0 { 1 } else { -1 }));
                    p[4] = moved(&sphere[chosen[4]], &nudged, e);
                }
            }
            _ => {}
        }
        let (orient, inside) = check_deep(&p, &what);
        cases += 1;
        flat += (orient == 0) as u32;
        match (round % 6, inside) {
            (1 | 2, _) => assert_eq!(orient, 0, "{what}: a point in the plane of the others"),
            (3, Some(inside)) => {
                assert_eq!(inside, 0, "{what}: five points of one sphere");
                on_sphere += 1;
            }
            (4, Some(inside)) => {
                assert_ne!(inside, 0, "{what}: one unit of the deepest bit off the sphere");
                off_sphere += 1;
            }
            _ => {}
        }
    }
    println!("deep points: {cases} cases, {flat} flat, {on_sphere} on a sphere, {off_sphere} one unit off it");
    assert!(flat >= 800 && on_sphere >= 200 && off_sphere >= 200, "{flat} flat, {on_sphere} on a sphere, {off_sphere} off it");
}

#[test]
fn a_chain_of_midpoints_stays_on_its_segment_at_any_depth() {
    // The subsegments R3 makes: the midpoint of a segment's end and the last midpoint, 300 levels deep. Each lies on
    // the segment (collinear with its ends against two other points), between its neighbours, and is one bit deeper.
    let (a, b): (Point, Point) = ([3 * Q + 1, 5 * Q, 7 * Q + 3], [9 * Q, 2 * Q + 1, 11 * Q]);
    let (c, d): (Point, Point) = ([S / 2, S / 3, S / 5], [S / 7, S / 2, S / 9]);
    let mut at = Place::Grid(b);
    for level in 1..=300u32 {
        let next = deep::midpoint(&a, &at);
        assert_eq!(next.pos().exponent(), level, "level {level}");
        assert_eq!(next.pos().depth(), 16 + level);
        assert_eq!(deep::orient3d(&a, &b, &next, &c), 0, "level {level}");
        assert_eq!(deep::orient3d(&a, &next, &c, &d), deep::orient3d(&a, &b, &c, &d), "level {level}: the same side as the segment");
        assert_eq!(deep::dot_sign(&next, &at, &a, &b), 1, "level {level}: before the last midpoint");
        assert_eq!(deep::dot_sign(&a, &next, &a, &b), 1, "level {level}: after the end");
        at = next;
    }
}

#[test]
#[ignore = "a measurement: cargo test --release --test predicates_oracle deep_predicate_time -- --ignored --nocapture"]
fn deep_predicate_time() {
    // ns per call (docs/mimari/sayisal-model.md "Derin noktalar"): the grid's predicates, and the deep ones at 24, 48 and
    // 100 fractional bits, on random points (the filter decides) and on constructed flat and cospherical ones (the
    // integers decide).
    use std::hint::black_box;
    use std::time::Instant;
    const CASES: usize = 2048;
    const REPEATS: usize = 20;
    let sphere = integer_sphere(25, 1 << 30);
    let per_call = |f: &mut dyn FnMut() -> i32| {
        let started = Instant::now();
        let mut sum = 0;
        for _ in 0..REPEATS {
            sum += f();
        }
        black_box(sum);
        started.elapsed().as_secs_f64() * 1e9 / (REPEATS * CASES) as f64
    };
    let mut rng = Rng(0x71_3e);
    let grid: Vec<[Point; 5]> = (0..CASES).map(|_| [(); 5].map(|_| rng.point(0, S))).collect();
    let o = per_call(&mut || grid.iter().map(|p| orient3d(&p[0], &p[1], &p[2], &p[3])).sum());
    let i = per_call(&mut || grid.iter().map(|p| insphere(&p[0], &p[1], &p[2], &p[3], &p[4])).sum());
    println!("grid: orient3d {o:.1} ns, insphere {i:.1} ns");
    for e in [24u32, 48, 100] {
        let random: Vec<[Place; 5]> = (0..CASES).map(|_| std::array::from_fn(|_| deep_point(&mut rng, 0, S, e))).collect();
        let flat: Vec<[Place; 5]> = random
            .iter()
            .map(|p| {
                let mut q = p.clone();
                q[3] = deep::midpoint(&deep::midpoint(&p[0], &p[1]), &p[2]);
                q
            })
            .collect();
        let round: Vec<[Place; 5]> = (0..CASES)
            .map(|k| {
                let shift = [fraction(&mut rng, e), fraction(&mut rng, e), fraction(&mut rng, e)];
                std::array::from_fn(|i| moved(&sphere[(k * 7 + i * 11) % sphere.len()], &shift, e))
            })
            .collect();
        let orient = |set: &Vec<[Place; 5]>| per_call(&mut || set.iter().map(|p| deep::orient3d(&p[0], &p[1], &p[2], &p[3])).sum());
        let sphere_time = |set: &Vec<[Place; 5]>| per_call(&mut || set.iter().map(|p| deep::insphere(&p[0], &p[1], &p[2], &p[3], &p[4])).sum());
        println!(
            "{e} bits: orient3d {:.0} ns random, {:.0} ns flat; insphere {:.0} ns random, {:.0} ns on a sphere",
            orient(&random),
            orient(&flat),
            sphere_time(&random),
            sphere_time(&round)
        );
    }
}
