//! Exact geometric predicates on integer points (K7; docs/mimari/sayisal-model.md "Yüklemler").
//!
//! orient3d and insphere first evaluate an f64 filter with Shewchuk's static error bound and return its sign only when
//! the bound certifies it; otherwise the exact integer evaluation decides (`i128` for orient3d and the in-plane
//! orientation, `I256` for insphere). The f64 value never decides on its own.
//!
//! Domain: coordinates in [0, MAX_COORD]. Differences are then at most 2^40 in magnitude, exact in f64 (< 2^53), and
//! the exact sums fit: orient3d < 2^123 (i128), insphere < 2^207 (I256).
//!
//! The direction predicate (`plane_det`) takes plane normals through a common point instead of points: its inputs are
//! below 2^82 in magnitude and its value below 2^248 (I256, with an I256 x i128 product).
//!
//! `*_filter` and `*_exact` are public so that tests can check each path and measure the filter's hit rate.

use std::ops::{Add, Neg, Sub};

pub mod deep;
mod implicit;
pub use implicit::{I512, Lpi, Plane, Tpi};

/// A grid point (docs/mimari/sayisal-model.md "Izgara").
pub type Point = [i64; 3];

/// Largest coordinate the predicates accept; the grid cube is [0, S]^3 with S = MAX_COORD (`grid::S`).
pub const MAX_COORD: i64 = 1 << 40;

/// Unit roundoff of f64 (Shewchuk's epsilon, 2^-53).
const EPS: f64 = f64::EPSILON / 2.0;
/// Shewchuk's o3derrboundA.
const ORIENT3D_BOUND: f64 = (7.0 + 56.0 * EPS) * EPS;
/// Shewchuk's isperrboundA.
const INSPHERE_BOUND: f64 = (16.0 + 224.0 * EPS) * EPS;
/// Error bound of the direction predicate's filter. Its inputs are rounded to f64 (they need not fit 53 bits), so each
/// of the six terms carries eight roundings: three inputs, two products and a subtraction of the cross product, the
/// outer product and two sums. The bound covers γ_8 with room for the rounding of the permanent.
const PLANE_DET_BOUND: f64 = (10.0 + 128.0 * EPS) * EPS;
/// Largest magnitude of a `plane_det` input component (exclusive).
const PLANE_DET_MAX: u128 = 1 << 82;

#[inline]
fn in_domain(p: &Point) -> bool {
    p.iter().all(|&c| (0..=MAX_COORD).contains(&c))
}

#[inline]
fn diff_f64(p: &Point, q: &Point) -> [f64; 3] {
    [(p[0] - q[0]) as f64, (p[1] - q[1]) as f64, (p[2] - q[2]) as f64]
}

#[inline]
fn diff_i128(p: &Point, q: &Point) -> [i128; 3] {
    [(p[0] - q[0]) as i128, (p[1] - q[1]) as i128, (p[2] - q[2]) as i128]
}

/// Sign of ((b - a) x (c - a)) . (d - a): +1 if d lies on the side the right-hand normal of (a, b, c) points to
/// (seen from d, a, b, c run counterclockwise), 0 if the four points are coplanar, -1 otherwise.
#[inline]
pub fn orient3d(a: &Point, b: &Point, c: &Point, d: &Point) -> i32 {
    orient3d_filter(a, b, c, d).unwrap_or_else(|| orient3d_exact(a, b, c, d))
}

/// orient3d's f64 filter: the certified sign, or None when the error bound cannot separate it from zero.
#[inline]
pub fn orient3d_filter(a: &Point, b: &Point, c: &Point, d: &Point) -> Option<i32> {
    debug_assert!(in_domain(a) && in_domain(b) && in_domain(c) && in_domain(d));
    let [ux, uy, uz] = diff_f64(b, a);
    let [vx, vy, vz] = diff_f64(c, a);
    let [wx, wy, wz] = diff_f64(d, a);
    let uyvz = uy * vz;
    let uzvy = uz * vy;
    let uzvx = uz * vx;
    let uxvz = ux * vz;
    let uxvy = ux * vy;
    let uyvx = uy * vx;
    let det = wx * (uyvz - uzvy) + wy * (uzvx - uxvz) + wz * (uxvy - uyvx);
    let permanent = wx.abs() * (uyvz.abs() + uzvy.abs())
        + wy.abs() * (uzvx.abs() + uxvz.abs())
        + wz.abs() * (uxvy.abs() + uyvx.abs());
    let bound = ORIENT3D_BOUND * permanent;
    if det > bound {
        Some(1)
    } else if -det > bound {
        Some(-1)
    } else {
        None
    }
}

/// orient3d evaluated exactly in i128.
pub fn orient3d_exact(a: &Point, b: &Point, c: &Point, d: &Point) -> i32 {
    orient3d_det(a, b, c, d).signum() as i32
}

/// Exact value of ((b - a) x (c - a)) . (d - a): six times the signed volume of the tet (|value| < 2^123).
pub fn orient3d_det(a: &Point, b: &Point, c: &Point, d: &Point) -> i128 {
    debug_assert!(in_domain(a) && in_domain(b) && in_domain(c) && in_domain(d));
    let [ux, uy, uz] = diff_i128(b, a);
    let [vx, vy, vz] = diff_i128(c, a);
    let [wx, wy, wz] = diff_i128(d, a);
    wx * (uy * vz - uz * vy) + wy * (uz * vx - ux * vz) + wz * (ux * vy - uy * vx)
}

/// In-sphere test: for a positively oriented tet (a, b, c, d) (orient3d > 0), +1 if e is strictly inside its
/// circumsphere, 0 on it, -1 outside. For a negatively oriented tet the sign is reversed.
///
/// Evaluated as -sign(det) of the 4 x 4 matrix with rows (p - e, |p - e|^2) for p = a, b, c, d.
#[inline]
pub fn insphere(a: &Point, b: &Point, c: &Point, d: &Point, e: &Point) -> i32 {
    insphere_filter(a, b, c, d, e).unwrap_or_else(|| insphere_exact(a, b, c, d, e))
}

/// insphere's f64 filter (Shewchuk's expression and permanent): the certified result, or None.
#[inline]
pub fn insphere_filter(a: &Point, b: &Point, c: &Point, d: &Point, e: &Point) -> Option<i32> {
    debug_assert!(in_domain(a) && in_domain(b) && in_domain(c) && in_domain(d) && in_domain(e));
    let [aex, aey, aez] = diff_f64(a, e);
    let [bex, bey, bez] = diff_f64(b, e);
    let [cex, cey, cez] = diff_f64(c, e);
    let [dex, dey, dez] = diff_f64(d, e);

    let aexbey = aex * bey;
    let bexaey = bex * aey;
    let ab = aexbey - bexaey;
    let bexcey = bex * cey;
    let cexbey = cex * bey;
    let bc = bexcey - cexbey;
    let cexdey = cex * dey;
    let dexcey = dex * cey;
    let cd = cexdey - dexcey;
    let dexaey = dex * aey;
    let aexdey = aex * dey;
    let da = dexaey - aexdey;
    let aexcey = aex * cey;
    let cexaey = cex * aey;
    let ac = aexcey - cexaey;
    let bexdey = bex * dey;
    let dexbey = dex * bey;
    let bd = bexdey - dexbey;

    let abc = aez * bc - bez * ac + cez * ab;
    let bcd = bez * cd - cez * bd + dez * bc;
    let cda = cez * da + dez * ac + aez * cd;
    let dab = dez * ab + aez * bd + bez * da;

    let alift = aex * aex + aey * aey + aez * aez;
    let blift = bex * bex + bey * bey + bez * bez;
    let clift = cex * cex + cey * cey + cez * cez;
    let dlift = dex * dex + dey * dey + dez * dez;

    let det = (dlift * abc - clift * dab) + (blift * cda - alift * bcd);

    let (aezp, bezp, cezp, dezp) = (aez.abs(), bez.abs(), cez.abs(), dez.abs());
    let permanent = ((cexdey.abs() + dexcey.abs()) * bezp
        + (dexbey.abs() + bexdey.abs()) * cezp
        + (bexcey.abs() + cexbey.abs()) * dezp)
        * alift
        + ((dexaey.abs() + aexdey.abs()) * cezp
            + (aexcey.abs() + cexaey.abs()) * dezp
            + (cexdey.abs() + dexcey.abs()) * aezp)
            * blift
        + ((aexbey.abs() + bexaey.abs()) * dezp
            + (bexdey.abs() + dexbey.abs()) * aezp
            + (dexaey.abs() + aexdey.abs()) * bezp)
            * clift
        + ((bexcey.abs() + cexbey.abs()) * aezp
            + (cexaey.abs() + aexcey.abs()) * bezp
            + (aexbey.abs() + bexaey.abs()) * cezp)
            * dlift;
    let bound = INSPHERE_BOUND * permanent;
    // A positively oriented tet with e inside gives det < 0.
    if det > bound {
        Some(-1)
    } else if -det > bound {
        Some(1)
    } else {
        None
    }
}

/// insphere evaluated exactly: 2 x 2 and 3 x 3 minors and the lifts in i128, the four lift products in I256.
pub fn insphere_exact(a: &Point, b: &Point, c: &Point, d: &Point, e: &Point) -> i32 {
    debug_assert!(in_domain(a) && in_domain(b) && in_domain(c) && in_domain(d) && in_domain(e));
    let [aex, aey, aez] = diff_i128(a, e);
    let [bex, bey, bez] = diff_i128(b, e);
    let [cex, cey, cez] = diff_i128(c, e);
    let [dex, dey, dez] = diff_i128(d, e);

    // |minor2| < 2^81, |minor3| < 2^123, lift < 2^82.
    let ab = aex * bey - bex * aey;
    let bc = bex * cey - cex * bey;
    let cd = cex * dey - dex * cey;
    let da = dex * aey - aex * dey;
    let ac = aex * cey - cex * aey;
    let bd = bex * dey - dex * bey;

    let abc = aez * bc - bez * ac + cez * ab;
    let bcd = bez * cd - cez * bd + dez * bc;
    let cda = cez * da + dez * ac + aez * cd;
    let dab = dez * ab + aez * bd + bez * da;

    let alift = aex * aex + aey * aey + aez * aez;
    let blift = bex * bex + bey * bey + bez * bez;
    let clift = cex * cex + cey * cey + cez * cez;
    let dlift = dex * dex + dey * dey + dez * dez;

    let det = I256::mul_i128(dlift, abc) - I256::mul_i128(clift, dab) + I256::mul_i128(blift, cda)
        - I256::mul_i128(alift, bcd);
    -det.signum()
}

/// Direction predicate (docs/mimari/gorunen-yuzeyler.md "6. Kesinlik"): the sign of det(n1, n2, n3) = n1 . (n2 x n3)
/// for normals of planes through a common point (components below 2^82 in magnitude). It gives the side of the
/// intersection direction n2 x n3 of two planes with respect to the third plane; for three planes with a common line
/// (or two equal planes) it is 0. The value is below 2^248: the f64 filter decides when it can, else I256.
#[inline]
pub fn plane_det(n1: &[i128; 3], n2: &[i128; 3], n3: &[i128; 3]) -> i32 {
    #[cfg(feature = "counters")]
    counters::count(0);
    plane_det_filter(n1, n2, n3).unwrap_or_else(|| {
        let sign = plane_det_exact(n1, n2, n3);
        #[cfg(feature = "counters")]
        {
            counters::count(1);
            if sign == 0 {
                counters::count(2);
            }
        }
        sign
    })
}

/// `plane_det` for normals that the caller also holds as f64, each component converted as `x as f64` (a caller that
/// tests one normal many times converts it once): the same filter on the same f64 values, the same exact evaluation
/// when it fails, the same sign.
#[inline]
pub fn plane_det_f64(f1: &[f64; 3], f2: &[f64; 3], f3: &[f64; 3], n1: &[i128; 3], n2: &[i128; 3], n3: &[i128; 3]) -> i32 {
    debug_assert!([(f1, n1), (f2, n2), (f3, n3)].iter().all(|(f, n)| **f == n.map(|x| x as f64)));
    #[cfg(feature = "counters")]
    counters::count(0);
    let (det, permanent) = det3_floats(f1, f2, f3);
    let bound = PLANE_DET_BOUND * permanent;
    if det > bound {
        1
    } else if -det > bound {
        -1
    } else {
        let sign = plane_det_exact(n1, n2, n3);
        #[cfg(feature = "counters")]
        {
            counters::count(1);
            if sign == 0 {
                counters::count(2);
            }
        }
        sign
    }
}

/// The calls of `plane_det` on this thread since `plane_det_counts_reset`, those of them the filter left to the exact
/// evaluation, and those of these whose sign is 0. Only with the `counters` feature (a measurement's;
/// docs/mimari/gorus-hizi.md).
#[cfg(feature = "counters")]
pub fn plane_det_counts() -> [u64; 3] {
    counters::read()
}

#[cfg(feature = "counters")]
pub fn plane_det_counts_reset() {
    counters::reset();
}

#[cfg(feature = "counters")]
mod counters {
    use std::cell::Cell;

    thread_local! {
        static COUNTS: Cell<[u64; 3]> = const { Cell::new([0; 3]) };
    }

    #[inline]
    pub fn count(k: usize) {
        COUNTS.with(|c| {
            let mut counts = c.get();
            counts[k] += 1;
            c.set(counts);
        });
    }

    pub fn read() -> [u64; 3] {
        COUNTS.with(Cell::get)
    }

    pub fn reset() {
        COUNTS.with(|c| c.set([0; 3]));
    }
}

/// `plane_det`'s f64 filter: the certified sign, or None.
pub fn plane_det_filter(n1: &[i128; 3], n2: &[i128; 3], n3: &[i128; 3]) -> Option<i32> {
    let (det, permanent) = det3_f64(n1, n2, n3);
    let bound = PLANE_DET_BOUND * permanent;
    if det > bound {
        Some(1)
    } else if -det > bound {
        Some(-1)
    } else {
        None
    }
}

/// `plane_det` evaluated exactly: the cross product in I256, then I256 x i128 products.
pub fn plane_det_exact(n1: &[i128; 3], n2: &[i128; 3], n3: &[i128; 3]) -> i32 {
    det3_exact(n1, n2, n3).signum()
}

/// det(n1, n2, n3) in f64 and its permanent (the same expression with absolute values): `PLANE_DET_BOUND` times the
/// permanent bounds the error (inputs below 2^82 in magnitude).
fn det3_f64(n1: &[i128; 3], n2: &[i128; 3], n3: &[i128; 3]) -> (f64, f64) {
    debug_assert!([n1, n2, n3].iter().all(|n| n.iter().all(|x| x.unsigned_abs() < PLANE_DET_MAX)));
    det3_floats(&n1.map(|x| x as f64), &n2.map(|x| x as f64), &n3.map(|x| x as f64))
}

/// `det3_f64` on the normals converted to f64.
#[inline]
fn det3_floats(n1: &[f64; 3], n2: &[f64; 3], n3: &[f64; 3]) -> (f64, f64) {
    let [ax, ay, az] = *n1;
    let [bx, by, bz] = *n2;
    let [cx, cy, cz] = *n3;
    let (bycz, bzcy, bzcx, bxcz, bxcy, bycx) = (by * cz, bz * cy, bz * cx, bx * cz, bx * cy, by * cx);
    let det = ax * (bycz - bzcy) + ay * (bzcx - bxcz) + az * (bxcy - bycx);
    let permanent =
        ax.abs() * (bycz.abs() + bzcy.abs()) + ay.abs() * (bzcx.abs() + bxcz.abs()) + az.abs() * (bxcy.abs() + bycx.abs());
    (det, permanent)
}

/// det(n1, n2, n3) = n1 . (n2 x n3) exactly (below 2^248 for inputs below 2^82).
fn det3_exact(n1: &[i128; 3], n2: &[i128; 3], n3: &[i128; 3]) -> I256 {
    debug_assert!([n1, n2, n3].iter().all(|n| n.iter().all(|x| x.unsigned_abs() < PLANE_DET_MAX)));
    let c = cross_i256(n2, n3);
    c[0].mul_wide(n1[0]) + c[1].mul_wide(n1[1]) + c[2].mul_wide(n1[2])
}

/// The cross product of two i128 vectors exactly (components below 2^255 in magnitude).
fn cross_i256(a: &[i128; 3], b: &[i128; 3]) -> [I256; 3] {
    [
        I256::mul_i128(a[1], b[2]) - I256::mul_i128(a[2], b[1]),
        I256::mul_i128(a[2], b[0]) - I256::mul_i128(a[0], b[2]),
        I256::mul_i128(a[0], b[1]) - I256::mul_i128(a[1], b[0]),
    ]
}

/// Sign of the dot product (b - a) . (d - c), exact in i128 (|value| < 2^84). Orders collinear points along a line:
/// for x, y on the line through p and q, dot_sign(x, y, p, q) > 0 means y lies beyond x in the direction p -> q.
pub fn dot_sign(a: &Point, b: &Point, c: &Point, d: &Point) -> i32 {
    debug_assert!(in_domain(a) && in_domain(b) && in_domain(c) && in_domain(d));
    let u = diff_i128(b, a);
    let v = diff_i128(d, c);
    (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).signum() as i32
}

/// Exact normal of triangle (a, b, c): (b - a) x (c - a). Components are below 2^81 in magnitude.
pub fn triangle_normal(a: &Point, b: &Point, c: &Point) -> [i128; 3] {
    let [ux, uy, uz] = diff_i128(b, a);
    let [vx, vy, vz] = diff_i128(c, a);
    [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx]
}

/// Projection frame of a facet plane for in-plane orientation: the axis of the normal's largest component is dropped
/// and the result is corrected by that component's sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaneFrame {
    drop: usize,
    sign: i32,
}

impl PlaneFrame {
    /// Frame of an integer normal; None for the zero vector. Equal magnitudes drop the lowest axis.
    pub fn from_normal(n: [i128; 3]) -> Option<Self> {
        let mut drop = 0;
        for i in 1..3 {
            if n[i].unsigned_abs() > n[drop].unsigned_abs() {
                drop = i;
            }
        }
        (n[drop] != 0).then(|| Self { drop, sign: n[drop].signum() as i32 })
    }

    /// The dropped axis (0 = x, 1 = y, 2 = z).
    pub fn dropped_axis(&self) -> usize {
        self.drop
    }

    /// The unit vector of the dropped axis, signed like the normal's component there.
    pub fn axis(&self) -> [i128; 3] {
        let mut w = [0; 3];
        w[self.drop] = self.sign as i128;
        w
    }

    /// The 2D coordinates of a point in this frame: the remaining axes in cyclic order, the second negated when the
    /// normal's dropped component is negative, so that the plain 2D orientation of projected points equals
    /// `orient2d_in_plane`.
    pub fn project(&self, p: &Point) -> [i64; 2] {
        let (i, j) = match self.drop {
            0 => (1, 2),
            1 => (2, 0),
            _ => (0, 1),
        };
        [p[i], if self.sign < 0 { -p[j] } else { p[j] }]
    }
}

/// Orientation of a, b, c inside a facet plane, seen from the side its normal points to: +1 counterclockwise,
/// 0 collinear, -1 clockwise. The points are assumed to lie in the plane; otherwise this is the orientation of their
/// projection along the dropped axis. Exact in i128.
pub fn orient2d_in_plane(frame: &PlaneFrame, a: &Point, b: &Point, c: &Point) -> i32 {
    debug_assert!(in_domain(a) && in_domain(b) && in_domain(c));
    let wide = |p: &Point| p.map(|x| x as i128);
    orient2d_in_plane_wide(frame, &wide(a), &wide(b), &wide(c))
}

/// `orient2d_in_plane` on scaled points (each coordinate a grid coordinate times a small factor, below 2^60 in
/// magnitude): a point with rational coordinates, such as a midpoint or a centroid, is compared after multiplying
/// every point by the same denominator. Exact in i128.
pub fn orient2d_in_plane_wide(frame: &PlaneFrame, a: &[i128; 3], b: &[i128; 3], c: &[i128; 3]) -> i32 {
    debug_assert!([a, b, c].iter().all(|p| p.iter().all(|x| x.unsigned_abs() < 1 << 60)));
    // The remaining axes in cyclic order, so that the 2D determinant equals the dropped component of (b-a) x (c-a).
    let (i, j) = match frame.drop {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let det = (b[i] - a[i]) * (c[j] - a[j]) - (b[j] - a[j]) * (c[i] - a[i]);
    det.signum() as i32 * frame.sign
}

/// 256-bit two's-complement integer with just what insphere needs: i128 x i128 products, addition, subtraction, sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct I256 {
    /// Little-endian 64-bit limbs.
    limbs: [u64; 4],
}

impl I256 {
    pub const ZERO: Self = Self { limbs: [0; 4] };

    pub fn from_i128(x: i128) -> Self {
        let lo = x as u128;
        let hi = if x < 0 { u128::MAX } else { 0 };
        Self { limbs: [lo as u64, (lo >> 64) as u64, hi as u64, (hi >> 64) as u64] }
    }

    /// Exact product of two i128 values (at most 2^254 in magnitude).
    pub fn mul_i128(a: i128, b: i128) -> Self {
        let magnitude = Self { limbs: mul_u128(a.unsigned_abs(), b.unsigned_abs()) };
        if (a < 0) != (b < 0) { -magnitude } else { magnitude }
    }

    /// Exact product with an i128; the result must fit (below 2^255 in magnitude; debug-checked).
    pub fn mul_wide(self, b: i128) -> Self {
        let negative = self.signum() < 0;
        let a = if negative { -self } else { self };
        let m = b.unsigned_abs();
        let (b0, b1) = (m as u64 as u128, m >> 64);
        let mut out = [0u64; 6];
        for (i, &limb) in a.limbs.iter().enumerate() {
            let mut carry = 0u128;
            for (j, bj) in [b0, b1].into_iter().enumerate() {
                let t = limb as u128 * bj + out[i + j] as u128 + carry;
                out[i + j] = t as u64;
                carry = t >> 64;
            }
            let mut k = i + 2;
            while carry > 0 {
                let t = out[k] as u128 + carry;
                out[k] = t as u64;
                carry = t >> 64;
                k += 1;
            }
        }
        debug_assert!(out[4] == 0 && out[5] == 0 && out[3] >> 63 == 0, "I256 product overflow");
        let magnitude = Self { limbs: [out[0], out[1], out[2], out[3]] };
        if negative != (b < 0) { -magnitude } else { magnitude }
    }

    /// -1, 0 or +1.
    pub fn signum(&self) -> i32 {
        if self.limbs[3] >> 63 == 1 {
            -1
        } else if self.limbs == [0; 4] {
            0
        } else {
            1
        }
    }
}

impl Neg for I256 {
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

impl Add for I256 {
    type Output = Self;

    /// Two's-complement addition; the operands of insphere never overflow (debug-checked).
    fn add(self, other: Self) -> Self {
        let mut limbs = [0u64; 4];
        let mut carry = false;
        for (i, limb) in limbs.iter_mut().enumerate() {
            let (s1, c1) = self.limbs[i].overflowing_add(other.limbs[i]);
            let (s2, c2) = s1.overflowing_add(carry as u64);
            *limb = s2;
            carry = c1 || c2;
        }
        let sum = Self { limbs };
        debug_assert!(
            self.signum() < 0 && other.signum() >= 0
                || self.signum() >= 0 && other.signum() < 0
                || (sum.signum() < 0) == (self.signum() < 0),
            "I256 overflow"
        );
        sum
    }
}

impl Sub for I256 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        self + -other
    }
}

/// Exact tet quality V^2 / L^3: V the orient3d determinant (six times the volume), L the largest squared edge length.
/// Scale-invariant; small for flat tets (slivers, needles, caps). Comparisons are exact (V^2 L'^3 against V'^2 L^3 in
/// 512 bits), so choosing between tetrahedralizations by quality takes no f64 decision (K7). Used by edge removal
/// (docs/mimari/ag-islemleri.md "Kenar kaldırma").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quality {
    /// V^2 (< 2^246).
    v2: [u64; 4],
    /// L^3 (< 2^246).
    l3: [u64; 4],
}

impl Quality {
    pub fn of(a: &Point, b: &Point, c: &Point, d: &Point) -> Self {
        let v = orient3d_det(a, b, c, d).unsigned_abs();
        let p = [a, b, c, d];
        let mut longest: u128 = 0;
        for i in 0..4 {
            for j in i + 1..4 {
                let len2: u128 = (0..3).map(|k| ((p[i][k] - p[j][k]) as i128).pow(2) as u128).sum();
                longest = longest.max(len2);
            }
        }
        let l2 = mul_u128(longest, longest);
        let l3 = mul_u256(&l2, &[longest as u64, (longest >> 64) as u64, 0, 0]);
        debug_assert!(l3[4..].iter().all(|&x| x == 0), "L^3 fits in 256 bits");
        Self { v2: mul_u128(v, v), l3: [l3[0], l3[1], l3[2], l3[3]] }
    }
}

impl Ord for Quality {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let lhs = mul_u256(&self.v2, &other.l3);
        let rhs = mul_u256(&other.v2, &self.l3);
        lhs.iter().rev().cmp(rhs.iter().rev())
    }
}

impl PartialOrd for Quality {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Full 512-bit product of two 256-bit values, little-endian limbs.
fn mul_u256(a: &[u64; 4], b: &[u64; 4]) -> [u64; 8] {
    let mut out = [0u64; 8];
    for i in 0..4 {
        let mut carry: u128 = 0;
        for j in 0..4 {
            let t = out[i + j] as u128 + a[i] as u128 * b[j] as u128 + carry;
            out[i + j] = t as u64;
            carry = t >> 64;
        }
        out[i + 4] = carry as u64;
    }
    out
}

/// Full 256-bit product of two u128 values, little-endian limbs.
fn mul_u128(a: u128, b: u128) -> [u64; 4] {
    let (a0, a1) = (a as u64 as u128, a >> 64);
    let (b0, b1) = (b as u64 as u128, b >> 64);
    let p00 = a0 * b0;
    let p01 = a0 * b1;
    let p10 = a1 * b0;
    let p11 = a1 * b1;
    let mid = (p00 >> 64) + (p01 as u64 as u128) + (p10 as u64 as u128);
    let high = (mid >> 64) + (p01 >> 64) + (p10 >> 64) + (p11 as u64 as u128);
    [p00 as u64, mid as u64, high as u64, ((high >> 64) + (p11 >> 64)) as u64]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_products_match_narrow_ones() {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = |bits: u32| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let v = (x as i128) << 64 | (x.rotate_left(29) as i128);
            v >> (128 - bits)
        };
        for _ in 0..2000 {
            let (a, b, c) = (next(100), next(60), next(60));
            assert_eq!(I256::mul_i128(a, b).mul_wide(c), I256::mul_i128(a, b * c), "{a} {b} {c}");
            assert_eq!(I256::mul_i128(a, b).mul_wide(-c), -I256::mul_i128(a, b * c));
        }
        assert_eq!(I256::mul_i128(i128::MAX, 1).mul_wide(0), I256::ZERO);
        let big = I256::mul_i128(1 << 100, 1 << 100); // 2^200
        assert_eq!(big.mul_wide(1 << 50), I256::mul_i128(1 << 125, 1 << 125));
        assert_eq!((-big).mul_wide(-(1 << 50)).signum(), 1);
    }

    #[test]
    fn plane_det_of_dependent_planes_is_zero() {
        let n1 = [(1i128 << 81) - 3, -(1 << 80) + 7, 12345];
        let n2 = [-(1i128 << 79) + 1, (1 << 81) - 1, -(1 << 81) + 5];
        let common = [0, 1, 2].map(|k| n1[k] - n2[k]);
        assert_eq!(plane_det(&n1, &n2, &common), 0, "three planes through one line");
        assert_eq!(plane_det(&n1, &n1, &n2), 0, "two equal planes");
        assert_eq!(plane_det(&n1, &n2, &n2.map(|x| -x)), 0, "opposite normals");
        assert_eq!(plane_det(&[1, 0, 0], &[0, 1, 0], &[0, 0, 1]), 1);
        assert_eq!(plane_det(&[0, 1, 0], &[1, 0, 0], &[0, 0, 1]), -1);
    }

    const O: Point = [0, 0, 0];
    const X: Point = [1, 0, 0];
    const Y: Point = [0, 1, 0];
    const Z: Point = [0, 0, 1];

    fn both_orient(a: &Point, b: &Point, c: &Point, d: &Point) -> i32 {
        let exact = orient3d_exact(a, b, c, d);
        if let Some(f) = orient3d_filter(a, b, c, d) {
            assert_eq!(f, exact);
        }
        assert_eq!(orient3d(a, b, c, d), exact);
        exact
    }

    fn both_insphere(a: &Point, b: &Point, c: &Point, d: &Point, e: &Point) -> i32 {
        let exact = insphere_exact(a, b, c, d, e);
        if let Some(f) = insphere_filter(a, b, c, d, e) {
            assert_eq!(f, exact);
        }
        assert_eq!(insphere(a, b, c, d, e), exact);
        exact
    }

    #[test]
    fn dot_sign_orders_collinear_points_at_full_range() {
        let m = MAX_COORD;
        assert_eq!(dot_sign(&O, &X, &O, &X), 1);
        assert_eq!(dot_sign(&X, &O, &O, &X), -1);
        assert_eq!(dot_sign(&O, &Y, &O, &X), 0);
        // Corner to corner across the cube: |value| = 3 * 2^80, beyond f64's exact range.
        assert_eq!(dot_sign(&[0; 3], &[m; 3], &[0; 3], &[m; 3]), 1);
        assert_eq!(dot_sign(&[0; 3], &[m; 3], &[m; 3], &[0; 3]), -1);
        // (m, -m, 1) . (1, 1, 0) = 0 exactly; one unit more is positive.
        assert_eq!(dot_sign(&[0, m, 0], &[m, 0, 1], &[0, 0, 0], &[1, 1, 0]), 0);
        assert_eq!(dot_sign(&[0, m, 0], &[m, 0, 1], &[0, 0, 0], &[2, 1, 0]), 1);
    }

    #[test]
    fn positive_tet_is_the_right_handed_corner() {
        // (x - o) x (y - o) = z: d = z is on the normal's side.
        assert_eq!(both_orient(&O, &X, &Y, &Z), 1);
        assert_eq!(both_orient(&O, &Y, &X, &Z), -1);
        assert_eq!(both_orient(&O, &X, &Y, &[5, 7, 0]), 0);
        // Even permutations keep the sign, odd ones flip it.
        assert_eq!(both_orient(&X, &Y, &O, &Z), 1);
        assert_eq!(both_orient(&O, &X, &Z, &Y), -1);
    }

    #[test]
    fn insphere_inside_on_and_outside_the_circumsphere() {
        // Circumsphere of (o, x, y, z) scaled by 4: centre (2, 2, 2), radius^2 12.
        let [o, x, y, z] = [O, X, Y, Z].map(|p| p.map(|c| 4 * c));
        assert_eq!(both_orient(&o, &x, &y, &z), 1);
        assert_eq!(both_insphere(&o, &x, &y, &z, &[1, 1, 1]), 1);
        assert_eq!(both_insphere(&o, &x, &y, &z, &[4, 4, 4]), 0);
        assert_eq!(both_insphere(&o, &x, &y, &z, &[4, 4, 0]), 0);
        assert_eq!(both_insphere(&o, &x, &y, &z, &[5, 4, 4]), -1);
        // A negatively oriented tet reverses the sign.
        assert_eq!(both_insphere(&o, &y, &x, &z, &[1, 1, 1]), -1);
    }

    #[test]
    fn in_plane_orientation_follows_the_normal() {
        // One triangle per dominant axis and normal sign; counterclockwise around its own normal is +1.
        let triangles: [[Point; 3]; 4] = [
            [[0, 0, 5], [4, 1, 5], [1, 3, 5]],  // normal +z
            [[0, 0, 5], [1, 3, 5], [4, 1, 5]],  // normal -z
            [[2, 0, 0], [2, 4, 1], [2, 1, 3]],  // normal +x
            [[0, 7, 0], [1, 7, 3], [4, 7, 1]],  // normal +y
        ];
        for [a, b, c] in triangles {
            let frame = PlaneFrame::from_normal(triangle_normal(&a, &b, &c)).unwrap();
            assert_eq!(orient2d_in_plane(&frame, &a, &b, &c), 1);
            assert_eq!(orient2d_in_plane(&frame, &a, &c, &b), -1);
            assert_eq!(orient2d_in_plane(&frame, &b, &c, &a), 1);
            let mid = [0, 1, 2].map(|i| (a[i] + b[i]) * 2); // collinear with 2a and 2b
            let (a2, b2) = (a.map(|v| 2 * v), b.map(|v| 2 * v));
            assert_eq!(orient2d_in_plane(&frame, &a2, &b2, &mid), 0);
        }
        // A tilted plane: normal (1, 2, 3) drops z with sign +.
        let frame = PlaneFrame::from_normal([1, 2, 3]).unwrap();
        assert_eq!(frame.dropped_axis(), 2);
        assert_eq!(PlaneFrame::from_normal([0, -5, 5]).unwrap().dropped_axis(), 1);
        assert!(PlaneFrame::from_normal([0, 0, 0]).is_none());
    }

    #[test]
    fn i256_products_at_the_limits() {
        assert_eq!(I256::mul_i128(i128::MAX, i128::MAX).limbs, [1, 0, u64::MAX, (1 << 62) - 1]);
        assert_eq!(I256::mul_i128(i128::MIN, i128::MIN).limbs, [0, 0, 0, 1 << 62]);
        // MIN * MAX + MIN * MIN = MIN * (MAX + MIN) = -MIN = 2^127.
        let sum = I256::mul_i128(i128::MIN, i128::MAX) + I256::mul_i128(i128::MIN, i128::MIN);
        assert_eq!(sum.limbs, [0, 1 << 63, 0, 0]);
        assert_eq!(I256::mul_i128(i128::MIN, i128::MAX).signum(), -1);
        assert_eq!(I256::mul_i128(-3, 0), I256::ZERO);
        assert_eq!(I256::mul_i128(-3, 7), I256::from_i128(-21));
        assert_eq!(I256::mul_i128(-3, -7), I256::from_i128(21));
    }

    #[test]
    fn quality_prefers_round_tets_and_is_scale_invariant() {
        let regular = |k: i64| [[k, 0, 0], [0, k, 0], [0, 0, k], [k, k, k]];
        let [a, b, c, d] = regular(1 << 20);
        let round = Quality::of(&a, &b, &c, &d);
        let [a2, b2, c2, d2] = regular(1 << 30);
        assert_eq!(round.cmp(&Quality::of(&a2, &b2, &c2, &d2)), std::cmp::Ordering::Equal);
        // A sliver: four nearly coplanar points.
        let sliver = Quality::of(&[0, 0, 0], &[1 << 20, 0, 0], &[0, 1 << 20, 0], &[1 << 20, 1 << 20, 1]);
        assert!(sliver < round);
        let flat = Quality::of(&[0, 0, 0], &[1 << 20, 0, 0], &[0, 1 << 20, 0], &[1 << 20, 1 << 20, 0]);
        assert!(flat < sliver);
        // Extreme coordinates stay exact.
        let big = Quality::of(&[0, 0, 0], &[MAX_COORD, 0, 0], &[0, MAX_COORD, 0], &[0, 0, MAX_COORD]);
        assert!(big > sliver && big < round);
    }

    #[test]
    fn i256_carries_and_signs() {
        let max = I256::from_i128(i128::MAX);
        let one = I256::from_i128(1);
        let carried = max + one; // 2^127 needs the third limb's sign extension to stay positive
        assert_eq!(carried.limbs, [0, 1 << 63, 0, 0]);
        assert_eq!(carried.signum(), 1);
        assert_eq!(carried - one, max);
        assert_eq!(I256::from_i128(-1).limbs, [u64::MAX; 4]);
        assert_eq!(I256::from_i128(-1) + one, I256::ZERO);
        assert_eq!(-I256::ZERO, I256::ZERO);
        assert_eq!(I256::from_i128(5) - I256::from_i128(9), I256::from_i128(-4));
        assert_eq!(I256::ZERO.signum(), 0);
    }
}
