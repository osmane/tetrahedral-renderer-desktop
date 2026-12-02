//! Implicit points and their predicates (T5.2a): the intersection of a line through two grid points with the plane of a
//! grid triangle (LPI) and of three such planes (TPI). docs/mimari/ic-ice-gecme.md "3. Kesin kesişim düzenlemesi",
//! docs/mimari/sayisal-model.md "Dolaylı yüklem".
//!
//! An implicit point is never turned into coordinates for a decision. Its side of a plane is a polynomial in the
//! coordinates of the points that define it: for an LPI the sign of a 2 x 2 determinant of exact `i128` plane values
//! (below 2^247, I256), for a TPI a sum of three plane-determinant products (below 2^373, I512). An f64 filter decides
//! first; the exact value decides when the filter cannot (K7). The two points of a line are ordered along it with the
//! same 2 x 2 form. Rounding an implicit point to the intersection grid divides its rational coordinates exactly.

use std::cmp::Ordering;
use std::ops::{Add, Neg, Sub};

use super::deep::{Int, Place};
use super::{EPS, I256, PLANE_DET_BOUND, Point, cross_i256, det3_exact, det3_f64, plane_det, triangle_normal};

/// Error bound of the 2 x 2 filter on exact `i128` values: four conversions to f64, two products and a subtraction
/// stay within 4.1 eps of the permanent |a d| + |b c|; the bound leaves room for computing the permanent in f64.
const LPI_BOUND: f64 = 8.0 * EPS;
/// Error bound of the TPI side filter: each plane determinant is within `PLANE_DET_BOUND` of its permanent; the
/// conversion of the offsets, the three products and the two sums add 4.1 eps.
const TPI_BOUND: f64 = PLANE_DET_BOUND + 6.0 * EPS;

/// The plane of a grid triangle (a, b, c): its normal (b - a) x (c - a) and the point a. `eval` has the sign of
/// orient3d(a, b, c, x).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plane {
    pub normal: [i128; 3],
    pub point: Point,
}

impl Plane {
    /// The plane of a non-degenerate grid triangle (None for collinear points).
    pub fn of(a: &Point, b: &Point, c: &Point) -> Option<Self> {
        let normal = triangle_normal(a, b, c);
        (normal != [0; 3]).then_some(Self { normal, point: *a })
    }

    /// normal . (x - point), exactly: six times the signed volume of the tet (a, b, c, x) (below 2^123).
    pub fn eval(&self, x: &Point) -> i128 {
        (0..3).map(|k| self.normal[k] * (x[k] - self.point[k]) as i128).sum()
    }

    /// The side of grid point x: +1 on the side the normal points to, 0 on the plane, -1 on the other side.
    pub fn side(&self, x: &Point) -> i32 {
        self.eval(x).signum() as i32
    }
}

/// The point where the line through grid points p and q crosses a plane that does not contain the line direction:
/// x = p + t (q - p), t = g(p) / (g(p) - g(q)) for the plane's `eval` g.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lpi {
    pub p: Point,
    pub q: Point,
    /// g(p) and g(q), exact; they differ.
    gp: i128,
    gq: i128,
}

impl Lpi {
    /// None when the line is parallel to the plane (g(p) = g(q)).
    pub fn new(p: &Point, q: &Point, plane: &Plane) -> Option<Self> {
        let (gp, gq) = (plane.eval(p), plane.eval(q));
        (gp != gq).then_some(Self { p: *p, q: *q, gp, gq })
    }

    /// The side of the point with respect to a plane, as `Plane::side` gives it for grid points. The value is
    /// f(x) = (g(p) f(q) - g(q) f(p)) / (g(p) - g(q)).
    pub fn side(&self, plane: &Plane) -> i32 {
        let (fp, fq) = (plane.eval(&self.p), plane.eval(&self.q));
        ad_bc(self.gp, fq, self.gq, fp) * (self.gp - self.gq).signum() as i32
    }

    /// `side`'s f64 filter alone: the certified sign, or None.
    pub fn side_filter(&self, plane: &Plane) -> Option<i32> {
        let (fp, fq) = (plane.eval(&self.p), plane.eval(&self.q));
        ad_bc_filter(self.gp, fq, self.gq, fp).map(|s| s * (self.gp - self.gq).signum() as i32)
    }

    /// `side` evaluated exactly (I256).
    pub fn side_exact(&self, plane: &Plane) -> i32 {
        let (fp, fq) = (plane.eval(&self.p), plane.eval(&self.q));
        ad_bc_exact(self.gp, fq, self.gq, fp) * (self.gp - self.gq).signum() as i32
    }

    /// The order of two points on the same line (the same p and q) along p -> q: Less if self comes first. With
    /// t_i = g_i(p) / (g_i(p) - g_i(q)), sign(t_2 - t_1) = sign(g_1(p) g_2(q) - g_2(p) g_1(q)) s_1 s_2.
    pub fn cmp_along(&self, other: &Lpi) -> Ordering {
        debug_assert!(self.p == other.p && self.q == other.q, "points of one line");
        let s = ad_bc(self.gp, other.gq, other.gp, self.gq) * (self.gp - self.gq).signum() as i32 * (other.gp - other.gq).signum() as i32;
        0.cmp(&s)
    }

    /// The parameter t of the point on p -> q as a fraction (numerator, denominator), denominator positive.
    pub fn parameter(&self) -> (i128, i128) {
        let d = self.gp - self.gq;
        if d < 0 { (-self.gp, -d) } else { (self.gp, d) }
    }

    /// The nearest multiple of 2^k to each coordinate, ties away from zero (docs/mimari/ic-ice-gecme.md "4. Temsil").
    /// x_i = (q_i g(p) - p_i g(q)) / (g(p) - g(q)): the numerator is below 2^165, the denominator below 2^124.
    pub fn round(&self, k: u32) -> Point {
        let den = I512::from_i128(self.gp - self.gq);
        [0, 1, 2].map(|i| {
            let num = I256::mul_i128(self.q[i] as i128, self.gp) - I256::mul_i128(self.p[i] as i128, self.gq);
            round_quotient(I512::from_i256(num), den, k)
        })
    }

    /// The nearest multiple of 2^-bits to each coordinate, ties away from zero: the point on the intersection grid
    /// `bits` fractional bits below the grid (T5.17c; docs/mimari/ic-ice-gecme.md "5."), a grid point where that
    /// lies on the grid. `round_below(0)` is `round(0)`. The depth has no ceiling (K56): the division is in integers
    /// of any size.
    pub fn round_below(&self, bits: u32) -> Place {
        let int = Int::from_i128;
        let den = int(self.gp - self.gq);
        let c = [0, 1, 2].map(|i| {
            let num = int(self.q[i] as i128).mul(&int(self.gp)).sub(&int(self.p[i] as i128).mul(&int(self.gq)));
            num.shl(bits as u64).div_round(&den)
        });
        Place::from_scaled(c, bits)
    }
}

/// The common point of three planes whose normals are linearly independent: by Cramer's rule
/// x = (e_1 (n_2 x n_3) + e_2 (n_3 x n_1) + e_3 (n_1 x n_2)) / det(n_1, n_2, n_3), e_j = n_j . p_j.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tpi {
    pub planes: [Plane; 3],
    /// Sign of det(n_1, n_2, n_3), not zero.
    delta: i32,
}

impl Tpi {
    /// None when the normals are dependent (the planes have no single common point).
    pub fn new(planes: [Plane; 3]) -> Option<Self> {
        let [a, b, c] = planes.map(|p| p.normal);
        let delta = plane_det(&a, &b, &c);
        (delta != 0).then_some(Self { planes, delta })
    }

    /// The offsets of the three planes from a point of the query plane, n_j . (p_j - c) (below 2^123), and the three
    /// determinants det(n_c, n_{j+1}, n_{j+2}) whose weighted sum is the side value times det(n_1, n_2, n_3).
    fn offsets(&self, plane: &Plane) -> [i128; 3] {
        self.planes.map(|p| (0..3).map(|k| p.normal[k] * (p.point[k] - plane.point[k]) as i128).sum())
    }

    fn cyclic(&self, j: usize) -> ([i128; 3], [i128; 3]) {
        (self.planes[(j + 1) % 3].normal, self.planes[(j + 2) % 3].normal)
    }

    /// The side of the point with respect to a plane, as `Plane::side` gives it for grid points:
    /// sign(sum_j d_j det(n_c, n_{j+1}, n_{j+2})) sign(det(n_1, n_2, n_3)), d_j the offsets from the query plane.
    pub fn side(&self, plane: &Plane) -> i32 {
        self.side_filter(plane).unwrap_or_else(|| self.side_exact(plane))
    }

    /// `side`'s f64 filter alone: the certified sign, or None.
    pub fn side_filter(&self, plane: &Plane) -> Option<i32> {
        let d = self.offsets(plane);
        let (mut value, mut permanent) = (0.0f64, 0.0f64);
        for (j, &dj) in d.iter().enumerate() {
            let (b, c) = self.cyclic(j);
            let (det, perm) = det3_f64(&plane.normal, &b, &c);
            let df = dj as f64;
            value += df * det;
            permanent += df.abs() * perm;
        }
        let bound = TPI_BOUND * permanent;
        if value > bound {
            Some(self.delta)
        } else if -value > bound {
            Some(-self.delta)
        } else {
            None
        }
    }

    /// `side` evaluated exactly (I512).
    pub fn side_exact(&self, plane: &Plane) -> i32 {
        let d = self.offsets(plane);
        let mut value = I512::ZERO;
        for (j, &dj) in d.iter().enumerate() {
            let (b, c) = self.cyclic(j);
            value = value + I512::mul_i256_i128(det3_exact(&plane.normal, &b, &c), dj);
        }
        value.signum() * self.delta
    }

    /// The nearest multiple of 2^k to each coordinate, ties away from zero. The numerators are below 2^288, the
    /// denominator below 2^246.
    pub fn round(&self, k: u32) -> Point {
        let [n1, n2, n3] = self.planes.map(|p| p.normal);
        let e = self.planes.map(|p| (0..3).map(|k| p.normal[k] * p.point[k] as i128).sum::<i128>());
        let crosses = [cross_i256(&n2, &n3), cross_i256(&n3, &n1), cross_i256(&n1, &n2)];
        let den = I512::from_i256(det3_exact(&n1, &n2, &n3));
        [0, 1, 2].map(|i| {
            let num = (0..3).fold(I512::ZERO, |acc, j| acc + I512::mul_i256_i128(crosses[j][i], e[j]));
            round_quotient(num, den, k)
        })
    }

    /// The nearest multiple of 2^-bits to each coordinate, ties away from zero (`Lpi::round_below`): Cramer's rule in
    /// integers of any size.
    pub fn round_below(&self, bits: u32) -> Place {
        let n = self.planes.map(|p| p.normal.map(Int::from_i128));
        let e = self.planes.map(|p| Int::from_i128((0..3).map(|k| p.normal[k] * p.point[k] as i128).sum::<i128>()));
        let cross = |a: &[Int; 3], b: &[Int; 3]| -> [Int; 3] { [0, 1, 2].map(|i| a[(i + 1) % 3].mul(&b[(i + 2) % 3]).sub(&a[(i + 2) % 3].mul(&b[(i + 1) % 3]))) };
        let crosses = [cross(&n[1], &n[2]), cross(&n[2], &n[0]), cross(&n[0], &n[1])];
        let den = (0..3).fold(Int::ZERO, |acc, i| acc.add(&n[0][i].mul(&crosses[0][i])));
        let c = [0, 1, 2].map(|i| {
            let num = (0..3).fold(Int::ZERO, |acc, j| acc.add(&crosses[j][i].mul(&e[j])));
            num.shl(bits as u64).div_round(&den)
        });
        Place::from_scaled(c, bits)
    }
}

/// sign(a d - b c) for exact i128 values below 2^123 in magnitude.
fn ad_bc(a: i128, d: i128, b: i128, c: i128) -> i32 {
    ad_bc_filter(a, d, b, c).unwrap_or_else(|| ad_bc_exact(a, d, b, c))
}

fn ad_bc_filter(a: i128, d: i128, b: i128, c: i128) -> Option<i32> {
    let (x, y) = (a as f64 * d as f64, b as f64 * c as f64);
    let det = x - y;
    let bound = LPI_BOUND * (x.abs() + y.abs());
    if det > bound {
        Some(1)
    } else if -det > bound {
        Some(-1)
    } else {
        None
    }
}

fn ad_bc_exact(a: i128, d: i128, b: i128, c: i128) -> i32 {
    (I256::mul_i128(a, d) - I256::mul_i128(b, c)).signum()
}

/// The nearest multiple of 2^k to num / den (den not zero), ties away from zero. |num / den| must be below 2^62.
fn round_quotient(num: I512, den: I512, k: u32) -> i64 {
    let (num, den) = if den.signum() < 0 { (-num, -den) } else { (num, den) };
    debug_assert!(den.signum() > 0);
    let negative = num.signum() < 0;
    let m = if negative { -num } else { num };
    // floor((2 m + den 2^k) / (2 den 2^k)): halves go up, away from zero for the magnitude.
    let unit = den.shl(k);
    let q = floor_quotient(m.shl(1) + unit, unit.shl(1));
    let r = (q as i64) << k;
    if negative { -r } else { r }
}

/// floor(n / d) for n >= 0 and d > 0 with a quotient below 2^63, by long division.
fn floor_quotient(mut n: I512, d: I512) -> u64 {
    let mut q = 0u64;
    for b in (0..63).rev() {
        let s = d.shl(b);
        if s.cmp_magnitude(&n) != Ordering::Greater {
            n = n - s;
            q |= 1 << b;
        }
    }
    debug_assert!(d.cmp_magnitude(&n) == Ordering::Greater, "the quotient fits 63 bits");
    q
}

/// 512-bit two's-complement integer for the TPI predicates and the exact rounding of implicit points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct I512 {
    /// Little-endian 64-bit limbs.
    limbs: [u64; 8],
}

impl I512 {
    pub const ZERO: Self = Self { limbs: [0; 8] };

    pub fn from_i128(x: i128) -> Self {
        Self::from_i256(I256::from_i128(x))
    }

    pub fn from_i256(x: I256) -> Self {
        let fill = if x.signum() < 0 { u64::MAX } else { 0 };
        let mut limbs = [fill; 8];
        limbs[..4].copy_from_slice(&x.limbs);
        Self { limbs }
    }

    /// Exact product of an I256 (below 2^255 in magnitude) and an i128.
    pub fn mul_i256_i128(a: I256, b: i128) -> Self {
        let negative = (a.signum() < 0) != (b < 0) && a.signum() != 0 && b != 0;
        let a = if a.signum() < 0 { -a } else { a };
        let m = b.unsigned_abs();
        let bl = [m as u64, (m >> 64) as u64];
        let mut out = [0u64; 8];
        for i in 0..4 {
            let mut carry = 0u128;
            for (j, &bj) in bl.iter().enumerate() {
                let t = a.limbs[i] as u128 * bj as u128 + out[i + j] as u128 + carry;
                out[i + j] = t as u64;
                carry = t >> 64;
            }
            out[i + 2] = carry as u64;
        }
        let magnitude = Self { limbs: out };
        if negative { -magnitude } else { magnitude }
    }

    /// -1, 0 or +1.
    pub fn signum(&self) -> i32 {
        if self.limbs[7] >> 63 == 1 {
            -1
        } else if self.limbs == [0; 8] {
            0
        } else {
            1
        }
    }

    /// Shift left by n < 64 bits (a non-negative value that stays below 2^511).
    fn shl(self, n: u32) -> Self {
        debug_assert!(n < 64 && self.signum() >= 0);
        if n == 0 {
            return self;
        }
        let mut limbs = [0u64; 8];
        for (i, limb) in limbs.iter_mut().enumerate() {
            *limb = self.limbs[i] << n | if i > 0 { self.limbs[i - 1] >> (64 - n) } else { 0 };
        }
        debug_assert!(self.limbs[7] >> (63 - n) == 0, "I512 shift overflow");
        Self { limbs }
    }

    /// Order of two non-negative values.
    fn cmp_magnitude(&self, other: &Self) -> Ordering {
        self.limbs.iter().rev().cmp(other.limbs.iter().rev())
    }
}

impl Neg for I512 {
    type Output = Self;

    fn neg(self) -> Self {
        let mut limbs = self.limbs.map(|l| !l);
        for limb in &mut limbs {
            let (sum, carry) = limb.overflowing_add(1);
            *limb = sum;
            if !carry {
                break;
            }
        }
        Self { limbs }
    }
}

impl Add for I512 {
    type Output = Self;

    /// Two's-complement addition; the predicates' values never overflow (debug-checked).
    fn add(self, other: Self) -> Self {
        let mut limbs = [0u64; 8];
        let mut carry = false;
        for (i, limb) in limbs.iter_mut().enumerate() {
            let (s1, c1) = self.limbs[i].overflowing_add(other.limbs[i]);
            let (s2, c2) = s1.overflowing_add(carry as u64);
            *limb = s2;
            carry = c1 || c2;
        }
        let sum = Self { limbs };
        debug_assert!((self.signum() < 0) != (other.signum() < 0) || (sum.signum() < 0) == (self.signum() < 0), "I512 overflow");
        sum
    }
}

impl Sub for I512 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        self + -other
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::predicates::orient3d;

    const S: i64 = 1 << 40;

    #[test]
    fn i512_products_and_signs() {
        let big = I256::mul_i128(1 << 120, 1 << 120); // 2^240
        let p = I512::mul_i256_i128(big, 1 << 120); // 2^360
        assert_eq!(p.limbs[5], 1 << 40);
        assert_eq!(p.signum(), 1);
        assert_eq!(I512::mul_i256_i128(-big, 1 << 120), -p);
        assert_eq!(I512::mul_i256_i128(big, -(1 << 120)), -p);
        assert_eq!(I512::mul_i256_i128(-big, -(1 << 120)), p);
        assert_eq!(I512::mul_i256_i128(big, 0), I512::ZERO);
        assert_eq!(I512::mul_i256_i128(I256::ZERO, -5), I512::ZERO);
        assert_eq!((p - p).signum(), 0);
        assert_eq!(I512::from_i128(-7) + I512::from_i128(7), I512::ZERO);
        assert_eq!(I512::from_i256(I256::from_i128(-1)).limbs, [u64::MAX; 8]);
        assert_eq!(I512::from_i128(3).shl(63).limbs[..2], [1 << 63, 1]);
    }

    #[test]
    fn rounding_goes_to_the_nearest_multiple_with_ties_away_from_zero() {
        let r = |num: i128, den: i128, k: u32| round_quotient(I512::from_i128(num), I512::from_i128(den), k);
        assert_eq!(r(1000, 1, 8), 1024); // 3.9 units of 256
        assert_eq!(r(1151, 1, 8), 1024);
        assert_eq!(r(1152, 1, 8), 1280); // 4.5 -> 5
        assert_eq!(r(-1152, 1, 8), -1280);
        assert_eq!(r(1152, -1, 8), -1280);
        assert_eq!(r(1, 3, 0), 0);
        assert_eq!(r(2, 3, 0), 1);
        assert_eq!(r(3, 2, 0), 2);
        assert_eq!(r(7 << 20, 7, 4), 1 << 20);
        assert_eq!(r(0, 5, 8), 0);
    }

    #[test]
    fn a_line_through_a_plane_is_where_it_is() {
        // The plane z = 100 and the line from (0, 0, 0) to (300, 600, 300): the point (100, 200, 100).
        let plane = Plane::of(&[0, 0, 100], &[1, 0, 100], &[0, 1, 100]).unwrap();
        let x = Lpi::new(&[0, 0, 0], &[300, 600, 300], &plane).unwrap();
        assert_eq!(x.round(0), [100, 200, 100]);
        assert_eq!(x.round(2), [100, 200, 100]);
        assert_eq!(x.round(8), [0, 256, 0]);
        // Below the grid a grid point stays a grid point, at any depth.
        assert_eq!([x.round_below(0), x.round_below(1), x.round_below(77)], [Place::Grid([100, 200, 100]), Place::Grid([100, 200, 100]), Place::Grid([100, 200, 100])]);
        // The line from the origin to (3, 3, 3) meets the plane x + y + z = 1 at (1/3, 1/3, 1/3): on the grid 0; one
        // bit below it 1/2 (the nearest half: 2/3 rounds to 1); two bits below 1/4 (4/3 rounds to 1); three bits
        // below 3/8 (8/3 rounds to 3).
        let third = Lpi::new(&[0, 0, 0], &[3, 3, 3], &Plane::of(&[1, 0, 0], &[0, 1, 0], &[0, 0, 1]).unwrap()).unwrap();
        assert_eq!(third.round(0), [0, 0, 0]);
        let numerators = |p: &Place| match p {
            Place::Grid(g) => (0, g.map(Int::from_i64)),
            Place::Deep(d) => (d.exponent(), d.numerators().clone()),
        };
        let all = |c: i64| [0; 3].map(|_| Int::from_i64(c));
        assert_eq!(numerators(&third.round_below(0)), (0, all(0)));
        assert_eq!(numerators(&third.round_below(1)), (1, all(1)));
        assert_eq!(numerators(&third.round_below(2)), (2, all(1)));
        assert_eq!(numerators(&third.round_below(3)), (3, all(3)));
        assert_eq!(x.parameter(), (100, 300));
        // Its side of planes through it is zero, of moved planes that of the grid point (100, 200, 100).
        for (pts, through) in [
            ([[100, 0, 0], [100, 1, 0], [100, 0, 1]], true),
            ([[101, 0, 0], [101, 1, 0], [101, 0, 1]], false),
            ([[99, 0, 0], [99, 1, 0], [99, 0, 1]], false),
            ([[0, 200, 0], [0, 200, 1], [1, 200, 0]], true),
        ] {
            let p = Plane::of(&pts[0], &pts[1], &pts[2]).unwrap();
            let expected = if through { 0 } else { orient3d(&pts[0], &pts[1], &pts[2], &[100, 200, 100]) };
            assert_eq!(x.side(&p), expected, "{pts:?}");
            assert_eq!(x.side_exact(&p), expected);
        }
        assert!(Lpi::new(&[0, 0, 0], &[1, 1, 0], &plane).is_none(), "parallel");
        // Two points of one line in order.
        let y = Lpi::new(&[0, 0, 0], &[300, 600, 300], &Plane::of(&[0, 0, 200], &[1, 0, 200], &[0, 1, 200]).unwrap()).unwrap();
        assert_eq!(x.cmp_along(&y), Ordering::Less);
        assert_eq!(y.cmp_along(&x), Ordering::Greater);
        assert_eq!(x.cmp_along(&x), Ordering::Equal);
    }

    #[test]
    fn three_planes_meet_where_they_meet() {
        let at = |n: [i64; 3], c: i64| -> Plane {
            // A plane n . x = c through a grid point on it.
            let p = if n[0] != 0 { [c / n[0], 0, 0] } else if n[1] != 0 { [0, c / n[1], 0] } else { [0, 0, c / n[2]] };
            Plane { normal: n.map(|v| v as i128), point: p }
        };
        let t = Tpi::new([at([1, 0, 0], 3 << 30), at([0, 1, 0], 5 << 30), at([0, 0, 1], 7 << 30)]).unwrap();
        assert_eq!(t.round(0), [3 << 30, 5 << 30, 7 << 30]);
        assert_eq!(t.round_below(40), Place::Grid([3 << 30, 5 << 30, 7 << 30]));
        let tilted = Plane::of(&[0, 0, 0], &[S, 0, S / 2], &[0, S, S / 4]).unwrap();
        let x = [3i64 << 30, 5 << 30, 7 << 30];
        assert_eq!(t.side(&tilted), tilted.side(&x));
        assert_eq!(t.side_exact(&tilted), tilted.side(&x));
        let through = Plane::of(&x, &[0, 5 << 30, 0], &[3 << 30, 0, 0]).unwrap();
        assert_eq!((t.side(&through), t.side_exact(&through)), (0, 0));
        assert!(Tpi::new([at([1, 0, 0], 1), at([2, 0, 0], 4), at([0, 0, 1], 1)]).is_none());
        // A rational point: x + y + z = 1, x - y = 0, z = 0 meets at (1/2, 1/2, 0); scaled by 2^20 + 1.
        let s = (1 << 20) + 1;
        let planes = [
            Plane { normal: [1, 1, 1], point: [s, 0, 0] },
            Plane { normal: [1, -1, 0], point: [0, 0, 0] },
            Plane { normal: [0, 0, 1], point: [0, 0, 0] },
        ];
        let t = Tpi::new(planes).unwrap();
        assert_eq!(t.round(0), [(s + 1) / 2, (s + 1) / 2, 0], "ties away from zero");
        assert_eq!(t.round(4), [(s / 2 + 8) / 16 * 16, (s / 2 + 8) / 16 * 16, 0]);
    }
}
