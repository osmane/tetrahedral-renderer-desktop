//! Dyadic points and their exact predicates (test code; T5.8's prototype, docs/mimari/ortuk-ek-noktalar.md "5.", and
//! T5.15's oracle, docs/mimari/kanitli-yerlestirme.md "5."). A dyadic point is a grid point with F more fractional
//! bits: its coordinates are i128 in units of 2^-F grid steps (|x| <= 2^(40+F), F <= 60). The filters are Shewchuk's
//! expressions on the differences rounded to f64, with an extra term for that rounding; the exact paths use a
//! fixed-width sign-magnitude integer. `insphere_sos` adds the lexicographic symbolic perturbation of the paper's "5.".

use std::cmp::Ordering;

/// A signed integer of N 64-bit limbs (sign and magnitude); products must fit.
#[derive(Clone, Copy, Debug)]
pub struct W<const N: usize> {
    neg: bool,
    mag: [u64; N],
}

impl<const N: usize> W<N> {
    pub fn zero() -> Self {
        Self { neg: false, mag: [0; N] }
    }

    pub fn from_i128(x: i128) -> Self {
        let m = x.unsigned_abs();
        let mut mag = [0u64; N];
        mag[0] = m as u64;
        mag[1] = (m >> 64) as u64;
        Self { neg: x < 0, mag }
    }

    fn len(m: &[u64; N]) -> usize {
        (0..N).rev().find(|&i| m[i] != 0).map_or(0, |i| i + 1)
    }

    fn cmp_mag(a: &[u64; N], b: &[u64; N]) -> Ordering {
        for i in (0..N).rev() {
            match a[i].cmp(&b[i]) {
                Ordering::Equal => {}
                o => return o,
            }
        }
        Ordering::Equal
    }

    fn add_mag(a: &[u64; N], b: &[u64; N]) -> [u64; N] {
        let mut out = [0u64; N];
        let mut carry = 0u128;
        for i in 0..N {
            let s = a[i] as u128 + b[i] as u128 + carry;
            out[i] = s as u64;
            carry = s >> 64;
        }
        assert_eq!(carry, 0, "overflow");
        out
    }

    /// a - b for |a| >= |b|.
    fn sub_mag(a: &[u64; N], b: &[u64; N]) -> [u64; N] {
        let mut out = [0u64; N];
        let mut borrow = 0i128;
        for i in 0..N {
            let d = a[i] as i128 - b[i] as i128 - borrow;
            if d < 0 {
                out[i] = (d + (1i128 << 64)) as u64;
                borrow = 1;
            } else {
                out[i] = d as u64;
                borrow = 0;
            }
        }
        out
    }

    pub fn add(self, o: Self) -> Self {
        if self.neg == o.neg {
            return Self { neg: self.neg, mag: Self::add_mag(&self.mag, &o.mag) };
        }
        match Self::cmp_mag(&self.mag, &o.mag) {
            Ordering::Less => Self { neg: o.neg, mag: Self::sub_mag(&o.mag, &self.mag) },
            _ => Self { neg: self.neg, mag: Self::sub_mag(&self.mag, &o.mag) },
        }
    }

    pub fn neg(self) -> Self {
        Self { neg: !self.neg, mag: self.mag }
    }

    pub fn sub(self, o: Self) -> Self {
        self.add(o.neg())
    }

    pub fn mul(self, o: Self) -> Self {
        let (la, lb) = (Self::len(&self.mag), Self::len(&o.mag));
        assert!(la + lb <= N + 1, "overflow");
        let mut out = [0u64; N];
        for i in 0..la {
            let mut carry = 0u128;
            for j in 0..lb {
                if i + j >= N {
                    assert!(self.mag[i] as u128 * o.mag[j] as u128 + carry == 0, "overflow");
                    break;
                }
                let t = out[i + j] as u128 + self.mag[i] as u128 * o.mag[j] as u128 + carry;
                out[i + j] = t as u64;
                carry = t >> 64;
            }
            if i + lb < N {
                out[i + lb] = carry as u64;
            } else {
                assert_eq!(carry, 0, "overflow");
            }
        }
        Self { neg: self.neg != o.neg, mag: out }
    }

    /// self * 2^bits.
    pub fn shl(self, bits: u32) -> Self {
        assert!(self.bits() + bits <= 64 * N as u32 || self.signum() == 0, "overflow");
        let (limbs, rest) = ((bits / 64) as usize, bits % 64);
        let mut out = [0u64; N];
        for (i, o) in out.iter_mut().enumerate().skip(limbs) {
            *o = self.mag[i - limbs] << rest;
            if rest > 0 && i > limbs {
                *o |= self.mag[i - limbs - 1] >> (64 - rest);
            }
        }
        Self { neg: self.neg, mag: out }
    }

    /// The number of bits of the magnitude.
    pub fn bits(&self) -> u32 {
        match Self::len(&self.mag) {
            0 => 0,
            l => 64 * (l as u32 - 1) + (64 - self.mag[l - 1].leading_zeros()),
        }
    }

    pub fn signum(&self) -> i32 {
        if Self::len(&self.mag) == 0 {
            0
        } else if self.neg {
            -1
        } else {
            1
        }
    }

    /// Signed comparison.
    pub fn cmp(&self, o: &Self) -> Ordering {
        self.sub(*o).signum().cmp(&0)
    }

    /// An approximation (for reports only).
    pub fn to_f64(self) -> f64 {
        let m = self.mag.iter().rev().fold(0.0, |acc, &l| acc * 18446744073709551616.0 + l as f64);
        if self.neg { -m } else { m }
    }
}

pub type W8 = W<8>;

/// A dyadic point: grid coordinates times 2^F.
pub type P = [i128; 3];

pub const U: f64 = f64::EPSILON / 2.0;

pub fn diff(a: &P, b: &P) -> [i128; 3] {
    [0, 1, 2].map(|k| a[k] - b[k])
}

/// orient3d's filter on dyadic points: the differences are rounded once to f64 (relative error <= U), so the three
/// factors of each term add 3U to Shewchuk's (7 + 56U)U; 11U bounds both with the rounding of the permanent.
pub fn orient3d_filter(a: &P, b: &P, c: &P, d: &P) -> Option<i32> {
    let f = |x: [i128; 3]| x.map(|v| v as f64);
    let [adx, ady, adz] = f(diff(a, d));
    let [bdx, bdy, bdz] = f(diff(b, d));
    let [cdx, cdy, cdz] = f(diff(c, d));
    let (bdxcdy, cdxbdy) = (bdx * cdy, cdx * bdy);
    let (cdxady, adxcdy) = (cdx * ady, adx * cdy);
    let (adxbdy, bdxady) = (adx * bdy, bdx * ady);
    let det = adz * (bdxcdy - cdxbdy) + bdz * (cdxady - adxcdy) + cdz * (adxbdy - bdxady);
    let permanent = (bdxcdy.abs() + cdxbdy.abs()) * adz.abs() + (cdxady.abs() + adxcdy.abs()) * bdz.abs() + (adxbdy.abs() + bdxady.abs()) * cdz.abs();
    let bound = 11.0 * U * permanent;
    // det = (a - d) . ((b - d) x (c - d)) is negative when d lies on the side of the right-hand normal of (a, b, c),
    // where the core's orient3d is positive.
    if det > bound {
        Some(-1)
    } else if -det > bound {
        Some(1)
    } else {
        None
    }
}

pub fn orient3d_exact(a: &P, b: &P, c: &P, d: &P) -> i32 {
    let w = |x: [i128; 3]| x.map(W8::from_i128);
    let [adx, ady, adz] = w(diff(a, d));
    let [bdx, bdy, bdz] = w(diff(b, d));
    let [cdx, cdy, cdz] = w(diff(c, d));
    let det = adz
        .mul(bdx.mul(cdy).sub(cdx.mul(bdy)))
        .add(bdz.mul(cdx.mul(ady).sub(adx.mul(cdy))))
        .add(cdz.mul(adx.mul(bdy).sub(bdx.mul(ady))));
    -det.signum()
}

/// The core's orient3d on dyadic points: +1 if d lies on the side the right-hand normal of (a, b, c) points to.
pub fn orient3d(a: &P, b: &P, c: &P, d: &P) -> i32 {
    orient3d_filter(a, b, c, d).unwrap_or_else(|| orient3d_exact(a, b, c, d))
}

/// insphere's filter on dyadic points: Shewchuk's (16 + 224U)U plus 5U for the rounded factors of the degree-5 terms;
/// 24U bounds both.
pub fn insphere_filter(a: &P, b: &P, c: &P, d: &P, e: &P) -> Option<i32> {
    let f = |x: [i128; 3]| x.map(|v| v as f64);
    let [aex, aey, aez] = f(diff(a, e));
    let [bex, bey, bez] = f(diff(b, e));
    let [cex, cey, cez] = f(diff(c, e));
    let [dex, dey, dez] = f(diff(d, e));
    let (aexbey, bexaey) = (aex * bey, bex * aey);
    let (bexcey, cexbey) = (bex * cey, cex * bey);
    let (cexdey, dexcey) = (cex * dey, dex * cey);
    let (dexaey, aexdey) = (dex * aey, aex * dey);
    let (aexcey, cexaey) = (aex * cey, cex * aey);
    let (bexdey, dexbey) = (bex * dey, dex * bey);
    let (ab, bc, cd, da, ac, bd) = (aexbey - bexaey, bexcey - cexbey, cexdey - dexcey, dexaey - aexdey, aexcey - cexaey, bexdey - dexbey);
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
    let permanent = ((cexdey.abs() + dexcey.abs()) * bezp + (dexbey.abs() + bexdey.abs()) * cezp + (bexcey.abs() + cexbey.abs()) * dezp) * alift
        + ((dexaey.abs() + aexdey.abs()) * cezp + (aexcey.abs() + cexaey.abs()) * dezp + (cexdey.abs() + dexcey.abs()) * aezp) * blift
        + ((aexbey.abs() + bexaey.abs()) * dezp + (bexdey.abs() + dexbey.abs()) * aezp + (dexaey.abs() + aexdey.abs()) * bezp) * clift
        + ((bexcey.abs() + cexbey.abs()) * aezp + (cexaey.abs() + aexcey.abs()) * bezp + (aexbey.abs() + bexaey.abs()) * cezp) * dlift;
    let bound = 24.0 * U * permanent;
    if det > bound {
        Some(-1)
    } else if -det > bound {
        Some(1)
    } else {
        None
    }
}

pub fn insphere_exact(a: &P, b: &P, c: &P, d: &P, e: &P) -> i32 {
    let w = |x: [i128; 3]| x.map(W8::from_i128);
    let [aex, aey, aez] = w(diff(a, e));
    let [bex, bey, bez] = w(diff(b, e));
    let [cex, cey, cez] = w(diff(c, e));
    let [dex, dey, dez] = w(diff(d, e));
    let m = |p: W8, q: W8, r: W8, s: W8| p.mul(q).sub(r.mul(s));
    let ab = m(aex, bey, bex, aey);
    let bc = m(bex, cey, cex, bey);
    let cd = m(cex, dey, dex, cey);
    let da = m(dex, aey, aex, dey);
    let ac = m(aex, cey, cex, aey);
    let bd = m(bex, dey, dex, bey);
    let abc = aez.mul(bc).sub(bez.mul(ac)).add(cez.mul(ab));
    let bcd = bez.mul(cd).sub(cez.mul(bd)).add(dez.mul(bc));
    let cda = cez.mul(da).add(dez.mul(ac)).add(aez.mul(cd));
    let dab = dez.mul(ab).add(aez.mul(bd)).add(bez.mul(da));
    let lift = |x: W8, y: W8, z: W8| x.mul(x).add(y.mul(y)).add(z.mul(z));
    let (alift, blift, clift, dlift) = (lift(aex, aey, aez), lift(bex, bey, bez), lift(cex, cey, cez), lift(dex, dey, dez));
    let det = dlift.mul(abc).sub(clift.mul(dab)).add(blift.mul(cda)).sub(alift.mul(bcd));
    -det.signum()
}

/// The core's insphere on dyadic points: for a positively oriented tet (a, b, c, d), +1 if e is strictly inside its
/// circumsphere, 0 on it, -1 outside; reversed for a negatively oriented tet.
pub fn insphere(a: &P, b: &P, c: &P, d: &P, e: &P) -> i32 {
    insphere_filter(a, b, c, d, e).unwrap_or_else(|| insphere_exact(a, b, c, d, e))
}

/// insphere with the lexicographic symbolic perturbation (docs/mimari/kanitli-yerlestirme.md "5."): the lifted height
/// of each point is |p|^2 - eps_p, eps_p >> eps_q when p precedes q in the lexicographic order of the coordinates.
/// The determinant D of the rows (p, h_p, 1) is linear in each height: D(eps) = D_0 - sum eps_p C_p, where C_p is the
/// cofactor of h_p, (-1)^(i + 4) times the 4 x 4 determinant of the other four rows with columns (x, y, z, 1); that
/// determinant is -orient3d of the four points in their order. The core's sign is -sign(D). If D_0 = 0, the term of
/// the first point (in the order) with a non-zero cofactor decides: the sign is that of its cofactor. Never 0 unless
/// the five points are coplanar.
pub fn insphere_sos(a: &P, b: &P, c: &P, d: &P, e: &P) -> i32 {
    let s = insphere(a, b, c, d, e);
    if s != 0 {
        return s;
    }
    let pts = [a, b, c, d, e];
    let mut order = [0usize, 1, 2, 3, 4];
    order.sort_by(|&i, &j| pts[i].cmp(pts[j]));
    for &i in &order {
        let o: Vec<&P> = (0..5).filter(|&j| j != i).map(|j| pts[j]).collect();
        let s = orient3d(o[0], o[1], o[2], o[3]);
        if s != 0 {
            // (-1)^(i + 1 + 4) with the row counted from 1, times the minor's sign -s.
            let parity = if (i + 5) % 2 == 0 { 1 } else { -1 };
            return -parity * s;
        }
    }
    0
}
