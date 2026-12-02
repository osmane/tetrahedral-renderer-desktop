//! Deep points and the exact predicates on them (T5.17a; docs/mimari/sayisal-model.md "Derin noktalar"; K7, K56).
//!
//! A deep point lies below the grid: its coordinates are dyadic rationals c / 2^e, a grid coordinate with e more
//! fractional bits. The depth has no ceiling (K56), so the numerators are integers of any size (`Int`). A position is
//! a grid point or a deep one (`Pos`); a predicate on grid points alone is the grid's predicate, unchanged
//! (`super::orient3d` and the others: the fast path). With a deep point among them the differences are taken exactly
//! at the largest exponent of the points (the common scale 2^e does not change a sign), an interval filter in f64
//! tries to certify the sign, and the same expression in `Int` decides when it cannot.
//!
//! The filter is sound by construction: every f64 operation rounds to nearest, so its result is within half an ulp of
//! the exact one and the next floats below and above enclose it (`Iv`). No error bound has to be derived.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use super::{PlaneFrame, Point};
use crate::grid::{Q_BITS, S, depth as grid_depth};

/// Limbs an `Int` holds without a heap allocation: 512 bits, which holds insphere's determinant up to 59 fractional
/// bits (5 (41 + e) + 10 bits).
const INLINE: usize = 8;
/// Limbs of the stack buffer an operation's result is built in before it is trimmed.
const STACK: usize = 2 * INLINE + 2;
/// The deepest common exponent at which the differences of two positions fit an i128: a coordinate times 2^e is at most
/// 2^(40 + e), so a difference is below 2^127.
const NARROW: u32 = 86;

/// A signed integer of any size: sign and magnitude, the magnitude in little-endian 64-bit limbs without leading
/// zero limbs. Zero has no limbs and is not negative, so equal values have equal records.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Int {
    neg: bool,
    mag: Mag,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Mag {
    /// At most `INLINE` limbs: their count and the limbs, zero past the count.
    Inline(u8, [u64; INLINE]),
    /// More than `INLINE` limbs, the last one not zero.
    Heap(Vec<u64>),
}

fn cmp_mag(a: &[u64], b: &[u64]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

/// a + b into `out` (one limb longer than the longer of the two).
fn add_mag(a: &[u64], b: &[u64], out: &mut [u64]) {
    let mut carry = 0u128;
    for (i, o) in out.iter_mut().enumerate() {
        let s = a.get(i).copied().unwrap_or(0) as u128 + b.get(i).copied().unwrap_or(0) as u128 + carry;
        *o = s as u64;
        carry = s >> 64;
    }
    debug_assert_eq!(carry, 0);
}

/// a - b into `out` (as long as a), for a >= b.
fn sub_mag(a: &[u64], b: &[u64], out: &mut [u64]) {
    let mut borrow = false;
    for (i, o) in out.iter_mut().enumerate() {
        let (d, under) = a[i].overflowing_sub(b.get(i).copied().unwrap_or(0));
        let (d, under_too) = d.overflowing_sub(borrow as u64);
        *o = d;
        borrow = under || under_too;
    }
    debug_assert!(!borrow);
}

/// a * b into `out` (as long as both together, zero on entry).
fn mul_mag(a: &[u64], b: &[u64], out: &mut [u64]) {
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u128;
        for (j, &y) in b.iter().enumerate() {
            let t = out[i + j] as u128 + x as u128 * y as u128 + carry;
            out[i + j] = t as u64;
            carry = t >> 64;
        }
        out[i + b.len()] = carry as u64;
    }
}

impl Int {
    pub const ZERO: Int = Int { neg: false, mag: Mag::Inline(0, [0; INLINE]) };

    pub fn from_i128(x: i128) -> Int {
        let m = x.unsigned_abs();
        Int::from_mag(x < 0, &[m as u64, (m >> 64) as u64])
    }

    pub fn from_i64(x: i64) -> Int {
        Int::from_i128(x as i128)
    }

    /// The integer of a sign and a magnitude (leading zero limbs allowed).
    fn from_mag(neg: bool, m: &[u64]) -> Int {
        let n = m.iter().rposition(|&l| l != 0).map_or(0, |i| i + 1);
        if n <= INLINE {
            let mut limbs = [0u64; INLINE];
            limbs[..n].copy_from_slice(&m[..n]);
            Int { neg: neg && n > 0, mag: Mag::Inline(n as u8, limbs) }
        } else {
            Int { neg, mag: Mag::Heap(m[..n].to_vec()) }
        }
    }

    /// The integer whose magnitude `fill` writes into a zeroed buffer of n limbs.
    fn build(neg: bool, n: usize, fill: impl FnOnce(&mut [u64])) -> Int {
        if n <= STACK {
            let mut buffer = [0u64; STACK];
            fill(&mut buffer[..n]);
            Int::from_mag(neg, &buffer[..n])
        } else {
            let mut buffer = vec![0u64; n];
            fill(&mut buffer);
            Int::from_mag(neg, &buffer)
        }
    }

    /// The limbs of the magnitude.
    pub fn limbs(&self) -> &[u64] {
        match &self.mag {
            Mag::Inline(n, limbs) => &limbs[..*n as usize],
            Mag::Heap(limbs) => limbs,
        }
    }

    pub fn is_negative(&self) -> bool {
        self.neg
    }

    pub fn is_zero(&self) -> bool {
        self.limbs().is_empty()
    }

    pub fn signum(&self) -> i32 {
        match (self.is_zero(), self.neg) {
            (true, _) => 0,
            (false, true) => -1,
            (false, false) => 1,
        }
    }

    /// The number of bits of the magnitude (0 for zero).
    pub fn bits(&self) -> u64 {
        match self.limbs() {
            [] => 0,
            [.., last] => 64 * self.limbs().len() as u64 - last.leading_zeros() as u64,
        }
    }

    /// The number of zero bits below the lowest one bit; None for zero.
    pub fn trailing_zeros(&self) -> Option<u64> {
        let i = self.limbs().iter().position(|&l| l != 0)?;
        Some(64 * i as u64 + self.limbs()[i].trailing_zeros() as u64)
    }

    pub fn neg(&self) -> Int {
        Int { neg: !self.neg && !self.is_zero(), mag: self.mag.clone() }
    }

    pub fn add(&self, o: &Int) -> Int {
        let (a, b) = (self.limbs(), o.limbs());
        if self.neg == o.neg {
            return Int::build(self.neg, a.len().max(b.len()) + 1, |out| add_mag(a, b, out));
        }
        match cmp_mag(a, b) {
            Ordering::Equal => Int::ZERO,
            Ordering::Greater => Int::build(self.neg, a.len(), |out| sub_mag(a, b, out)),
            Ordering::Less => Int::build(o.neg, b.len(), |out| sub_mag(b, a, out)),
        }
    }

    pub fn sub(&self, o: &Int) -> Int {
        let (a, b) = (self.limbs(), o.limbs());
        if self.neg != o.neg || o.is_zero() || self.is_zero() {
            // Different signs add up; a zero operand leaves the other (negated when it is the subtrahend).
            if o.is_zero() {
                return self.clone();
            }
            if self.is_zero() {
                return o.neg();
            }
            return Int::build(self.neg, a.len().max(b.len()) + 1, |out| add_mag(a, b, out));
        }
        match cmp_mag(a, b) {
            Ordering::Equal => Int::ZERO,
            Ordering::Greater => Int::build(self.neg, a.len(), |out| sub_mag(a, b, out)),
            Ordering::Less => Int::build(!self.neg, b.len(), |out| sub_mag(b, a, out)),
        }
    }

    pub fn mul(&self, o: &Int) -> Int {
        let (a, b) = (self.limbs(), o.limbs());
        if a.is_empty() || b.is_empty() {
            return Int::ZERO;
        }
        Int::build(self.neg != o.neg, a.len() + b.len(), |out| mul_mag(a, b, out))
    }

    /// self * 2^bits.
    pub fn shl(&self, bits: u64) -> Int {
        let a = self.limbs();
        if a.is_empty() || bits == 0 {
            return self.clone();
        }
        let (limbs, rest) = ((bits / 64) as usize, (bits % 64) as u32);
        Int::build(self.neg, a.len() + limbs + 1, |out| {
            for (i, &l) in a.iter().enumerate() {
                out[i + limbs] |= l << rest;
                if rest > 0 {
                    out[i + limbs + 1] |= l >> (64 - rest);
                }
            }
        })
    }

    /// floor(self / 2^bits).
    pub fn shr_floor(&self, bits: u64) -> Int {
        let a = self.limbs();
        let (limbs, rest) = ((bits / 64) as usize, (bits % 64) as u32);
        if limbs >= a.len() {
            return if self.neg { Int::from_i64(-1) } else { Int::ZERO };
        }
        let truncated = Int::build(self.neg, a.len() - limbs, |out| {
            for (i, o) in out.iter_mut().enumerate() {
                *o = a[i + limbs] >> rest;
                if rest > 0 && i + limbs + 1 < a.len() {
                    *o |= a[i + limbs + 1] << (64 - rest);
                }
            }
        });
        // The magnitude was cut towards zero: a negative value with bits cut off lies one below.
        let cut = self.trailing_zeros().is_some_and(|z| z < bits);
        if self.neg && cut { truncated.sub(&Int::from_i64(1)) } else { truncated }
    }

    /// The integer nearest to self / d (d not zero), ties away from zero: the rounding of a rational coordinate. By
    /// binary long division of the magnitudes: the quotient's bits, one by one. For the rounding of an intersection
    /// point below the grid (`Lpi::round_below`), a few times a refined scene: not a path of every step.
    pub fn div_round(&self, d: &Int) -> Int {
        assert!(!d.is_zero(), "a division by zero");
        let (n, d, negative) = (self.magnitude(), d.magnitude(), self.neg != d.neg);
        // floor((2 n + d) / (2 d)): halves go up, away from zero for the magnitude.
        let (n, d) = (n.shl(1).add(&d), d.shl(1));
        let (mut q, mut r) = (Int::ZERO, Int::ZERO);
        for bit in (0..n.bits()).rev() {
            r = r.shl(1);
            if n.limbs()[(bit / 64) as usize] >> (bit % 64) & 1 == 1 {
                r = r.add(&Int::from_i64(1));
            }
            q = q.shl(1);
            if r >= d {
                r = r.sub(&d);
                q = q.add(&Int::from_i64(1));
            }
        }
        if negative { q.neg() } else { q }
    }

    /// The magnitude as an integer.
    fn magnitude(&self) -> Int {
        Int { neg: false, mag: self.mag.clone() }
    }

    /// The value, if its magnitude is below 2^127.
    fn to_i128(&self) -> Option<i128> {
        let m = match *self.limbs() {
            [] => 0,
            [l] => l as u128,
            [l, h] if h < 1 << 63 => (h as u128) << 64 | l as u128,
            _ => return None,
        };
        Some(if self.neg { -(m as i128) } else { m as i128 })
    }

    /// The value, if it fits an i64.
    pub fn to_i64(&self) -> Option<i64> {
        match *self.limbs() {
            [] => Some(0),
            [l] if !self.neg && l <= i64::MAX as u64 => Some(l as i64),
            [l] if self.neg && l <= 1 << 63 => Some((l as i64).wrapping_neg()),
            _ => None,
        }
    }
}

impl fmt::Display for Int {
    /// In hexadecimal: a decimal form would need a division.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let limbs = self.limbs();
        let Some((last, rest)) = limbs.split_last() else { return write!(f, "0") };
        write!(f, "{}0x{last:x}", if self.neg { "-" } else { "" })?;
        rest.iter().rev().try_for_each(|l| write!(f, "{l:016x}"))
    }
}

impl Ord for Int {
    fn cmp(&self, o: &Int) -> Ordering {
        match (self.neg, o.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(self.limbs(), o.limbs()),
            (true, true) => cmp_mag(o.limbs(), self.limbs()),
        }
    }
}

impl PartialOrd for Int {
    fn partial_cmp(&self, o: &Int) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// An enclosure of a real number between two floats. Every operation rounds to nearest, so the exact result of an
/// operation on floats lies within half an ulp of the computed one: the next float below the computed lower end and
/// the next one above the computed upper end enclose every value the operands' enclosures allow. An end that
/// overflows becomes infinite and stays a valid bound; an operation on an infinite end gives the whole line.
#[derive(Clone, Copy, Debug)]
struct Iv {
    lo: f64,
    hi: f64,
}

impl Iv {
    const ALL: Iv = Iv { lo: f64::NEG_INFINITY, hi: f64::INFINITY };

    /// The enclosure of an integer: exact up to 53 bits; otherwise its leading 53 bits cut towards zero and that
    /// plus one unit in the last place. An integer too large for the exponent range is not enclosed.
    fn of(x: &Int) -> Iv {
        let bits = x.bits();
        if bits == 0 {
            return Iv { lo: 0.0, hi: 0.0 };
        }
        if bits > 1000 {
            return Iv::ALL;
        }
        let limbs = x.limbs();
        // The leading 53 bits (all of them for a shorter magnitude), and whether any bit below is set.
        let shift = bits.saturating_sub(53);
        let (word, bit) = ((shift / 64) as usize, (shift % 64) as u32);
        let mut top = limbs[word] >> bit;
        if bit > 0 && word + 1 < limbs.len() {
            top |= limbs[word + 1] << (64 - bit);
        }
        let exact = x.trailing_zeros().is_some_and(|z| z >= shift);
        let scale = f64::from_bits((1023 + shift) << 52);
        let low = top as f64 * scale;
        let high = if exact { low } else { (top + 1) as f64 * scale };
        if x.neg { Iv { lo: -high, hi: -low } } else { Iv { lo: low, hi: high } }
    }

    /// The enclosure of an i128: the cast rounds to nearest, so the floats next to it enclose a value past 53 bits.
    fn of_i128(x: i128) -> Iv {
        let f = x as f64;
        if x.unsigned_abs() < 1 << 53 { Iv { lo: f, hi: f } } else { Iv { lo: f.next_down(), hi: f.next_up() } }
    }

    fn finite(&self) -> bool {
        self.lo.is_finite() && self.hi.is_finite()
    }

    fn add(self, o: Iv) -> Iv {
        if !self.finite() || !o.finite() {
            return Iv::ALL;
        }
        Iv { lo: (self.lo + o.lo).next_down(), hi: (self.hi + o.hi).next_up() }
    }

    fn sub(self, o: Iv) -> Iv {
        if !self.finite() || !o.finite() {
            return Iv::ALL;
        }
        Iv { lo: (self.lo - o.hi).next_down(), hi: (self.hi - o.lo).next_up() }
    }

    fn mul(self, o: Iv) -> Iv {
        if !self.finite() || !o.finite() {
            return Iv::ALL;
        }
        let p = [self.lo * o.lo, self.lo * o.hi, self.hi * o.lo, self.hi * o.hi];
        let lo = p[0].min(p[1]).min(p[2]).min(p[3]);
        let hi = p[0].max(p[1]).max(p[2]).max(p[3]);
        Iv { lo: lo.next_down(), hi: hi.next_up() }
    }

    /// The sign every value of the enclosure has, if they agree and it is not zero.
    fn sign(self) -> Option<i32> {
        if self.lo > 0.0 {
            Some(1)
        } else if self.hi < 0.0 {
            Some(-1)
        } else {
            None
        }
    }
}

/// The arithmetic a determinant is written in once and evaluated in twice: in enclosures and in integers.
trait Ring: Clone {
    fn add(&self, o: &Self) -> Self;
    fn sub(&self, o: &Self) -> Self;
    fn mul(&self, o: &Self) -> Self;
}

impl Ring for Iv {
    fn add(&self, o: &Iv) -> Iv {
        Iv::add(*self, *o)
    }
    fn sub(&self, o: &Iv) -> Iv {
        Iv::sub(*self, *o)
    }
    fn mul(&self, o: &Iv) -> Iv {
        Iv::mul(*self, *o)
    }
}

impl Ring for Int {
    fn add(&self, o: &Int) -> Int {
        Int::add(self, o)
    }
    fn sub(&self, o: &Int) -> Int {
        Int::sub(self, o)
    }
    fn mul(&self, o: &Int) -> Int {
        Int::mul(self, o)
    }
}

/// a b - c d.
fn cross2<R: Ring>(a: &R, b: &R, c: &R, d: &R) -> R {
    a.mul(b).sub(&c.mul(d))
}

/// u . v.
fn dot3<R: Ring>(u: &[R; 3], v: &[R; 3]) -> R {
    u[0].mul(&v[0]).add(&u[1].mul(&v[1])).add(&u[2].mul(&v[2]))
}

/// u x v.
fn cross3<R: Ring>(u: &[R; 3], v: &[R; 3]) -> [R; 3] {
    [cross2(&u[1], &v[2], &u[2], &v[1]), cross2(&u[2], &v[0], &u[0], &v[2]), cross2(&u[0], &v[1], &u[1], &v[0])]
}

/// (u x v) . w: the determinant of orient3d for u = b - a, v = c - a, w = d - a.
fn det3<R: Ring>(u: &[R; 3], v: &[R; 3], w: &[R; 3]) -> R {
    dot3(&cross3(u, v), w)
}

/// The 4 x 4 determinant of the rows (p, |p|^2) for the four differences from the query point of insphere, in the
/// expansion of the grid's exact evaluation (`super::insphere_exact`): its sign is the opposite of insphere's.
fn det_sphere<R: Ring>(a: &[R; 3], b: &[R; 3], c: &[R; 3], d: &[R; 3]) -> R {
    let ab = cross2(&a[0], &b[1], &b[0], &a[1]);
    let bc = cross2(&b[0], &c[1], &c[0], &b[1]);
    let cd = cross2(&c[0], &d[1], &d[0], &c[1]);
    let da = cross2(&d[0], &a[1], &a[0], &d[1]);
    let ac = cross2(&a[0], &c[1], &c[0], &a[1]);
    let bd = cross2(&b[0], &d[1], &d[0], &b[1]);
    let abc = a[2].mul(&bc).sub(&b[2].mul(&ac)).add(&c[2].mul(&ab));
    let bcd = b[2].mul(&cd).sub(&c[2].mul(&bd)).add(&d[2].mul(&bc));
    let cda = c[2].mul(&da).add(&d[2].mul(&ac)).add(&a[2].mul(&cd));
    let dab = d[2].mul(&ab).add(&a[2].mul(&bd)).add(&b[2].mul(&da));
    let lift = |p: &[R; 3]| dot3(p, p);
    lift(d).mul(&abc).sub(&lift(c).mul(&dab)).add(&lift(b).mul(&cda)).sub(&lift(a).mul(&bcd))
}

/// The sign of an expression of the differences p - q of N pairs of positions, scaled to their deepest exponent e:
/// the interval filter first, the integers when it cannot tell. Up to `NARROW` bits the differences are taken in
/// i128, without an allocation; the integers are the same either way.
fn sign_of<const N: usize>(pairs: [(Pos, Pos); N], f: impl Fn(&[[Iv; 3]; N]) -> Iv, exact: impl Fn(&[[Int; 3]; N]) -> Int) -> i32 {
    let e = pairs.iter().map(|(p, q)| p.exponent().max(q.exponent())).max().unwrap_or(0);
    if e <= NARROW {
        let rows: [[i128; 3]; N] = std::array::from_fn(|i| narrow_diff(pairs[i].0, pairs[i].1, e));
        let enclosed: [[Iv; 3]; N] = std::array::from_fn(|i| rows[i].map(Iv::of_i128));
        return f(&enclosed).sign().unwrap_or_else(|| exact(&rows.map(|r| r.map(Int::from_i128))).signum());
    }
    let rows: [[Int; 3]; N] = std::array::from_fn(|i| diff(pairs[i].0, pairs[i].1, e));
    let enclosed: [[Iv; 3]; N] = std::array::from_fn(|i| std::array::from_fn(|k| Iv::of(&rows[i][k])));
    f(&enclosed).sign().unwrap_or_else(|| exact(&rows).signum())
}

/// A deep point: (c[0], c[1], c[2]) / 2^e in grid units, with e >= 1 fractional bits and in lowest terms (not every
/// numerator is even). A point of the grid is never deep, so two positions are the same point exactly when they are
/// equal.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Deep {
    e: u32,
    c: [Int; 3],
}

impl Deep {
    /// The fractional bits below the grid.
    pub fn exponent(&self) -> u32 {
        self.e
    }

    /// The numerators: the coordinates times 2^exponent.
    pub fn numerators(&self) -> &[Int; 3] {
        &self.c
    }

    /// The grid point at or below it on every axis (floor): where a use that decides nothing may take it to be.
    pub fn near(&self) -> Point {
        [0, 1, 2].map(|k| self.c[k].shr_floor(self.e as u64).to_i64().expect("a point of the cube"))
    }
}

/// A point that some operation made: of the grid or deep (boxed: a deep point holds its numerators inline).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Grid(Point),
    Deep(Box<Deep>),
}

impl Place {
    /// The point c / 2^e in lowest terms: of the grid if every numerator is a multiple of 2^e.
    pub fn from_scaled(c: [Int; 3], e: u32) -> Place {
        // The common factor of two; a zero numerator has every factor.
        let twos = c.iter().filter_map(Int::trailing_zeros).min().unwrap_or(u64::MAX).min(e as u64);
        let c = if twos == 0 { c } else { c.map(|x| x.shr_floor(twos)) };
        match e - twos as u32 {
            0 => Place::Grid(c.map(|x| x.to_i64().expect("a grid coordinate"))),
            e => Place::Deep(Box::new(Deep { e, c })),
        }
    }

    pub fn pos(&self) -> Pos<'_> {
        match self {
            Place::Grid(p) => Pos::Grid(p),
            Place::Deep(p) => Pos::Deep(p),
        }
    }
}

/// A position: a grid point or a deep point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pos<'a> {
    Grid(&'a Point),
    Deep(&'a Deep),
}

impl<'a> From<&'a Point> for Pos<'a> {
    fn from(p: &'a Point) -> Self {
        Pos::Grid(p)
    }
}

impl<'a> From<&'a Deep> for Pos<'a> {
    fn from(p: &'a Deep) -> Self {
        Pos::Deep(p)
    }
}

impl<'a> From<&'a Place> for Pos<'a> {
    fn from(p: &'a Place) -> Self {
        p.pos()
    }
}

impl<'a> Pos<'a> {
    /// The fractional bits below the grid: 0 for a grid point.
    pub fn exponent(&self) -> u32 {
        match self {
            Pos::Grid(_) => 0,
            Pos::Deep(p) => p.e,
        }
    }

    pub fn is_deep(&self) -> bool {
        matches!(self, Pos::Deep(_))
    }

    /// The grid point, if it is one.
    pub fn grid(self) -> Option<&'a Point> {
        match self {
            Pos::Grid(p) => Some(p),
            Pos::Deep(_) => None,
        }
    }

    /// The grid point at or below it on every axis: itself for a grid point (`Deep::near`).
    pub fn near(&self) -> Point {
        match self {
            Pos::Grid(p) => **p,
            Pos::Deep(p) => p.near(),
        }
    }

    /// The midpoint level (docs/mimari/sayisal-model.md "Ek noktaların koordinatları"): that of the grid for a grid
    /// point, the grid's 16 levels and the fractional bits for a deep one.
    pub fn depth(&self) -> u32 {
        match self {
            Pos::Grid(p) => grid_depth(p),
            Pos::Deep(p) => Q_BITS + p.e,
        }
    }

    /// True if every coordinate is in [0, S] (`grid::in_cube`).
    pub fn in_cube(&self) -> bool {
        match self {
            Pos::Grid(p) => crate::grid::in_cube(p),
            Pos::Deep(p) => p.c.iter().all(|c| !c.is_negative() && *c <= Int::from_i64(S).shl(p.e as u64)),
        }
    }

    /// True if every coordinate is in (0, S) (`grid::strictly_inside`).
    pub fn strictly_inside(&self) -> bool {
        match self {
            Pos::Grid(p) => crate::grid::strictly_inside(p),
            Pos::Deep(p) => p.c.iter().all(|c| c.signum() > 0 && *c < Int::from_i64(S).shl(p.e as u64)),
        }
    }

    /// The coordinates as f64, for display and hints (K7: no decision): a grid point exactly, a deep one with the
    /// twelve leading bits of its fraction.
    pub fn to_f64(&self) -> [f64; 3] {
        match self {
            Pos::Grid(p) => p.map(|x| x as f64),
            Pos::Deep(p) => {
                let kept = p.e.min(12);
                p.c.clone().map(|c| c.shr_floor((p.e - kept) as u64).to_i64().expect("a point of the cube") as f64 / (1u64 << kept) as f64)
            }
        }
    }

    /// The point as an owned value.
    pub fn place(&self) -> Place {
        match self {
            Pos::Grid(p) => Place::Grid(**p),
            Pos::Deep(p) => Place::Deep(Box::new((*p).clone())),
        }
    }

    /// Coordinate k times 2^e, for e at least the point's exponent.
    fn scaled(&self, k: usize, e: u32) -> Int {
        match self {
            Pos::Grid(p) => Int::from_i64(p[k]).shl(e as u64),
            Pos::Deep(p) => p.c[k].shl((e - p.e) as u64),
        }
    }
}

impl fmt::Display for Pos<'_> {
    /// A grid point as its coordinates (`[x, y, z]`, as the array prints); a deep point as its numerators in
    /// hexadecimal over its power of two.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Pos::Grid(p) => write!(f, "{p:?}"),
            Pos::Deep(p) => write!(f, "[{}, {}, {}] / 2^{}", p.c[0], p.c[1], p.c[2], p.e),
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.pos().fmt(f)
    }
}

/// (p - q) 2^e in i128, for e at least the exponents of both and at most `NARROW`.
fn narrow_diff(p: Pos, q: Pos, e: u32) -> [i128; 3] {
    let at = |x: Pos, k: usize| match x {
        Pos::Grid(g) => (g[k] as i128) << e,
        Pos::Deep(d) => d.c[k].to_i128().expect("a coordinate of the cube") << (e - d.e),
    };
    [0, 1, 2].map(|k| at(p, k) - at(q, k))
}

/// (p - q) 2^e, for e at least the exponents of both.
fn diff(p: Pos, q: Pos, e: u32) -> [Int; 3] {
    match (p, q) {
        (Pos::Grid(p), Pos::Grid(q)) => [0, 1, 2].map(|k| Int::from_i64(p[k] - q[k]).shl(e as u64)),
        _ => [0, 1, 2].map(|k| p.scaled(k, e).sub(&q.scaled(k, e))),
    }
}

/// The exact midpoint of two positions: a grid point when it lies on the grid, a deep point otherwise. Never fails:
/// the depth is unbounded (K56).
pub fn midpoint<'a>(a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>) -> Place {
    let (a, b) = (a.into(), b.into());
    let e = a.exponent().max(b.exponent());
    Place::from_scaled([0, 1, 2].map(|k| a.scaled(k, e).add(&b.scaled(k, e))), e + 1)
}

/// `super::orient3d` on positions: the sign of ((b - a) x (c - a)) . (d - a).
pub fn orient3d<'a>(a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>, c: impl Into<Pos<'a>>, d: impl Into<Pos<'a>>) -> i32 {
    let (a, b, c, d) = (a.into(), b.into(), c.into(), d.into());
    if let (Pos::Grid(a), Pos::Grid(b), Pos::Grid(c), Pos::Grid(d)) = (a, b, c, d) {
        return super::orient3d(a, b, c, d);
    }
    sign_of([(b, a), (c, a), (d, a)], |r| det3(&r[0], &r[1], &r[2]), |r| det3(&r[0], &r[1], &r[2]))
}

/// `super::orient3d_det` on positions: the value of ((b - a) x (c - a)) . (d - a), six times the signed volume of the
/// tet, as an integer over a power of two: (v, k) for v / 2^k.
pub fn orient3d_det<'a>(a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>, c: impl Into<Pos<'a>>, d: impl Into<Pos<'a>>) -> (Int, u32) {
    let (a, b, c, d) = (a.into(), b.into(), c.into(), d.into());
    if let (Pos::Grid(a), Pos::Grid(b), Pos::Grid(c), Pos::Grid(d)) = (a, b, c, d) {
        return (Int::from_i128(super::orient3d_det(a, b, c, d)), 0);
    }
    let e = a.exponent().max(b.exponent()).max(c.exponent()).max(d.exponent());
    (det3(&diff(b, a, e), &diff(c, a, e), &diff(d, a, e)), 3 * e)
}

/// The squared length of (b - a) as an integer over a power of two: (v, k) for v / 2^k.
pub fn length2<'a>(a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>) -> (Int, u32) {
    let (a, b) = (a.into(), b.into());
    let e = a.exponent().max(b.exponent());
    let d = diff(b, a, e);
    (dot3(&d, &d), 2 * e)
}

/// Compares two values x / 2^j and y / 2^k (`orient3d_det`, `length2`).
pub fn cmp_scaled((x, j): &(Int, u32), (y, k): &(Int, u32)) -> Ordering {
    let e = (*j).max(*k);
    x.shl((e - j) as u64).cmp(&y.shl((e - k) as u64))
}

/// Whether w lies strictly between x and b on their line (exact): collinear with them, past x and before b.
pub fn strictly_between<'a>(x: impl Into<Pos<'a>>, w: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>) -> bool {
    let (x, w, b) = (x.into(), w.into(), b.into());
    let e = x.exponent().max(w.exponent()).max(b.exponent());
    let (d, u) = (diff(b, x, e), diff(w, x, e));
    let along = dot3(&u, &d);
    cross3(&u, &d).iter().all(Int::is_zero) && along.signum() > 0 && along < dot3(&d, &d)
}

/// Whether the centroid of `face` lies in the closed triangle `tri` of a facet plane with the given frame (exact:
/// every point is scaled by three and by the deepest exponent), as the audit's `isaret-parca` asks.
pub fn centroid_in_triangle(frame: &PlaneFrame, face: [Pos; 3], tri: [Pos; 3]) -> bool {
    let e = face.iter().chain(&tri).map(Pos::exponent).max().unwrap_or(0);
    let at = |p: Pos| -> [Int; 3] { [0, 1, 2].map(|k| p.scaled(k, e)) };
    let three = Int::from_i64(3);
    let corner = tri.map(|p| at(p).map(|x| x.mul(&three)));
    let centre = face.map(at).into_iter().reduce(|sum, p| [0, 1, 2].map(|k| sum[k].add(&p[k]))).expect("three corners");
    let (i, j) = match frame.drop {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    (0..3).all(|k| {
        let (a, b) = (&corner[k], &corner[(k + 1) % 3]);
        let det = cross2(&b[i].sub(&a[i]), &centre[j].sub(&a[j]), &b[j].sub(&a[j]), &centre[i].sub(&a[i]));
        det.signum() * frame.sign >= 0
    })
}

/// The doubled area of the projection of triangle (a, b, c) along `axis`: the magnitude of that component of
/// (b - a) x (c - a), as an integer over a power of two (`Sum`).
pub fn area2_along<'a>(axis: usize, a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>, c: impl Into<Pos<'a>>) -> (Int, u32) {
    let (a, b, c) = (a.into(), b.into(), c.into());
    let e = a.exponent().max(b.exponent()).max(c.exponent());
    let n = &cross3(&diff(b, a, e), &diff(c, a, e))[axis];
    (if n.is_negative() { n.neg() } else { n.clone() }, 2 * e)
}

/// A sum of values v / 2^k (`orient3d_det`, `area2_along`), exact: the volumes of a set of tets, the areas of a set of
/// faces. The values of grid points are summed in i128 (`add_grid`: the fast path, no integer of any size is made);
/// only a value with a deep point goes to the other part.
#[derive(Clone, Debug)]
pub struct Sum {
    grid: i128,
    value: Int,
    exponent: u32,
}

impl Sum {
    pub const ZERO: Sum = Sum { grid: 0, value: Int::ZERO, exponent: 0 };

    pub fn add(&mut self, (v, k): &(Int, u32)) {
        let e = self.exponent.max(*k);
        self.value = self.value.shl((e - self.exponent) as u64).add(&v.shl((e - k) as u64));
        self.exponent = e;
    }

    /// Adds a grid value (an integer): the doubled areas of a facet's faces or the volumes of a star, whose sum
    /// stays below 2^127.
    pub fn add_grid(&mut self, v: i128) {
        self.grid += v;
    }

    /// The whole sum as an integer over a power of two.
    fn total(&self) -> (Int, u32) {
        (self.value.add(&Int::from_i128(self.grid).shl(self.exponent as u64)), self.exponent)
    }

    /// The sum of the values of an iterator.
    pub fn of(values: impl Iterator<Item = (Int, u32)>) -> Sum {
        let mut sum = Sum::ZERO;
        values.for_each(|x| sum.add(&x));
        sum
    }
}

impl PartialEq for Sum {
    fn eq(&self, o: &Sum) -> bool {
        if self.value.is_zero() && o.value.is_zero() {
            return self.grid == o.grid;
        }
        cmp_scaled(&self.total(), &o.total()) == Ordering::Equal
    }
}

/// `super::Quality` on positions: V^2 / L^3 of a tet, compared exactly. The ratio has no scale (both parts carry
/// 2^(6 e) at the tet's exponent e), so a tet with a deep vertex keeps its two integers at its own scale.
#[derive(Clone, Debug)]
pub enum Quality {
    Grid(super::Quality),
    Deep(Box<[Int; 2]>),
}

impl Quality {
    pub fn of<'a>(a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>, c: impl Into<Pos<'a>>, d: impl Into<Pos<'a>>) -> Self {
        let p = [a.into(), b.into(), c.into(), d.into()];
        if let [Pos::Grid(a), Pos::Grid(b), Pos::Grid(c), Pos::Grid(d)] = p {
            return Quality::Grid(super::Quality::of(a, b, c, d));
        }
        let e = p.iter().map(Pos::exponent).max().unwrap_or(0);
        let v = det3(&diff(p[1], p[0], e), &diff(p[2], p[0], e), &diff(p[3], p[0], e));
        let mut longest = Int::ZERO;
        for i in 0..4 {
            for j in i + 1..4 {
                let d = diff(p[i], p[j], e);
                longest = longest.max(dot3(&d, &d));
            }
        }
        Quality::Deep(Box::new([v.mul(&v), longest.mul(&longest).mul(&longest)]))
    }

    /// V^2 and L^3 at one scale.
    fn parts(&self) -> [Int; 2] {
        match self {
            Quality::Grid(q) => [Int::from_mag(false, &q.v2), Int::from_mag(false, &q.l3)],
            Quality::Deep(parts) => (**parts).clone(),
        }
    }
}

impl Ord for Quality {
    fn cmp(&self, o: &Quality) -> Ordering {
        if let (Quality::Grid(x), Quality::Grid(y)) = (self, o) {
            return x.cmp(y);
        }
        let ([v, l], [w, m]) = (self.parts(), o.parts());
        v.mul(&m).cmp(&w.mul(&l))
    }
}

impl PartialOrd for Quality {
    fn partial_cmp(&self, o: &Quality) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl PartialEq for Quality {
    /// Equal ratios, as the order has them.
    fn eq(&self, o: &Quality) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}

impl Eq for Quality {}

/// `super::insphere` on positions: for a positively oriented tet (a, b, c, d), +1 if e is strictly inside its
/// circumsphere, 0 on it, -1 outside; reversed for a negatively oriented tet.
pub fn insphere<'a>(a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>, c: impl Into<Pos<'a>>, d: impl Into<Pos<'a>>, e: impl Into<Pos<'a>>) -> i32 {
    let (a, b, c, d, q) = (a.into(), b.into(), c.into(), d.into(), e.into());
    if let (Pos::Grid(a), Pos::Grid(b), Pos::Grid(c), Pos::Grid(d), Pos::Grid(q)) = (a, b, c, d, q) {
        return super::insphere(a, b, c, d, q);
    }
    -sign_of([(a, q), (b, q), (c, q), (d, q)], |r| det_sphere(&r[0], &r[1], &r[2], &r[3]), |r| det_sphere(&r[0], &r[1], &r[2], &r[3]))
}

/// The lexicographic order of positions (x, then y, then z), exact for grid and deep points: the order of the
/// symbolic perturbation (`insphere_perturbed`; docs/mimari/kanitli-yerlestirme.md "5.").
pub fn cmp_lex(a: Pos, b: Pos) -> Ordering {
    if let (Pos::Grid(p), Pos::Grid(q)) = (a, b) {
        return p.cmp(q);
    }
    let e = a.exponent().max(b.exponent());
    (0..3).map(|k| a.scaled(k, e).cmp(&b.scaled(k, e))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
}

/// `insphere` with the lexicographic symbolic perturbation (T6.25a, K41, K74; docs/mimari/kanitli-yerlestirme.md "5."):
/// the lifted height of each point p is |p|^2 - eps_p, eps_p > 0 infinitesimal and far larger for a point earlier in
/// the lexicographic order (`cmp_lex`). For a positively oriented tet (a, b, c, d): +1 if e is inside its perturbed
/// circumsphere, -1 outside; never 0 for five distinct points with (a, b, c, d) not flat. Where `insphere` is not 0 it
/// is its sign. On the sphere, the earliest of the five points with a coefficient decides: e (coefficient 1) puts e
/// inside; a vertex v of the tet (coefficient minus its barycentric coordinate of e) puts e outside where e and v are
/// on one side of the plane of the face opposite v, inside where they are on opposite sides. The perturbed Delaunay
/// mesh is a Delaunay mesh of the points; it is unique and does not depend on the insertion order.
pub fn insphere_perturbed<'a>(a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>, c: impl Into<Pos<'a>>, d: impl Into<Pos<'a>>, e: impl Into<Pos<'a>>) -> i32 {
    let p: [Pos; 5] = [a.into(), b.into(), c.into(), d.into(), e.into()];
    let s = insphere(p[0], p[1], p[2], p[3], p[4]);
    if s != 0 {
        return s;
    }
    let mut order = [0usize, 1, 2, 3, 4];
    order.sort_by(|&i, &j| cmp_lex(p[i], p[j]));
    for i in order {
        if i == 4 {
            return 1;
        }
        // The barycentric coordinate of e for vertex i: the tet with e in place of vertex i, over a positive volume.
        let mut q = [p[0], p[1], p[2], p[3]];
        q[i] = p[4];
        let o = orient3d(q[0], q[1], q[2], q[3]);
        if o != 0 {
            return -o;
        }
    }
    unreachable!("the query point has a coefficient")
}

/// `super::dot_sign` on positions: the sign of (b - a) . (d - c).
pub fn dot_sign<'a>(a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>, c: impl Into<Pos<'a>>, d: impl Into<Pos<'a>>) -> i32 {
    let (a, b, c, d) = (a.into(), b.into(), c.into(), d.into());
    if let (Pos::Grid(a), Pos::Grid(b), Pos::Grid(c), Pos::Grid(d)) = (a, b, c, d) {
        return super::dot_sign(a, b, c, d);
    }
    sign_of([(b, a), (d, c)], |r| dot3(&r[0], &r[1]), |r| dot3(&r[0], &r[1]))
}

/// The side of a position of the plane normal . x = offset (`mesh::Facet::side`): the sign of normal . p - offset.
pub fn plane_side<'a>(normal: &[i128; 3], offset: i128, p: impl Into<Pos<'a>>) -> i32 {
    match p.into() {
        Pos::Grid(p) => ((0..3).map(|k| normal[k] * p[k] as i128).sum::<i128>() - offset).signum() as i32,
        Pos::Deep(p) => {
            let n = normal.map(Int::from_i128);
            dot3(&n, &p.c).sub(&Int::from_i128(offset).shl(p.e as u64)).signum()
        }
    }
}

/// `super::orient2d_in_plane` on positions: the orientation of a, b, c in a facet plane, seen from the side its
/// normal points to.
pub fn orient2d_in_plane<'a>(frame: &PlaneFrame, a: impl Into<Pos<'a>>, b: impl Into<Pos<'a>>, c: impl Into<Pos<'a>>) -> i32 {
    let (a, b, c) = (a.into(), b.into(), c.into());
    if let (Pos::Grid(a), Pos::Grid(b), Pos::Grid(c)) = (a, b, c) {
        return super::orient2d_in_plane(frame, a, b, c);
    }
    // The remaining axes in cyclic order, as in the grid's evaluation.
    let (i, j) = match frame.drop {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    sign_of([(b, a), (c, a)], |r| cross2(&r[0][i], &r[1][j], &r[0][j], &r[1][i]), |r| cross2(&r[0][i], &r[1][j], &r[0][j], &r[1][i])) * frame.sign
}

/// A vector known exactly and used up to a positive scale (docs/mimari/gorunen-yuzeyler.md "6. Kesinlik"): a direction
/// from a point (the eye of a view), or the normal of a plane through it. Made of grid points alone it is the grid's,
/// in i128 (`Grid`: every component below 2^82 in magnitude, as `super::plane_det` asks). With a deep point among its
/// makers it holds integers of any size, at the scale of the deepest exponent (`Wide`). Every decision on directions
/// is a sign, and a positive scale does not change a sign: two directions of one line may differ in scale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dir {
    Grid([i128; 3]),
    Wide(Arc<[Int; 3]>),
}

/// The largest magnitude (exclusive) of a component of the i128 vectors a cross product is taken of: the directions
/// between points of the cube (2^41), the corners of a frustum, an axis.
const CROSS_MAX: u128 = 1 << 62;

impl Dir {
    /// The direction from p to q: q - p, at the scale of the deeper of the two.
    pub fn between<'a>(p: impl Into<Pos<'a>>, q: impl Into<Pos<'a>>) -> Dir {
        match (p.into(), q.into()) {
            (Pos::Grid(p), Pos::Grid(q)) => Dir::Grid([0, 1, 2].map(|k| (q[k] - p[k]) as i128)),
            (p, q) => Dir::Wide(Arc::new(diff(q, p, p.exponent().max(q.exponent())))),
        }
    }

    /// The components as integers of any size.
    fn ints(&self) -> Cow<'_, [Int; 3]> {
        match self {
            Dir::Grid(v) => Cow::Owned(v.map(Int::from_i128)),
            Dir::Wide(v) => Cow::Borrowed(v),
        }
    }

    /// The i128 components, if no deep point made the direction.
    pub fn grid(&self) -> Option<&[i128; 3]> {
        match self {
            Dir::Grid(v) => Some(v),
            Dir::Wide(_) => None,
        }
    }

    pub fn is_zero(&self) -> bool {
        match self {
            Dir::Grid(v) => *v == [0; 3],
            Dir::Wide(v) => v.iter().all(Int::is_zero),
        }
    }

    /// True if the vector lies along axis k, either way: its other two components are zero and it is not zero.
    pub fn along(&self, k: usize) -> bool {
        let v = self.ints();
        (0..3).all(|j| j == k || v[j].is_zero()) && !v[k].is_zero()
    }

    /// The opposite direction.
    pub fn neg(&self) -> Dir {
        match self {
            Dir::Grid(v) => Dir::Grid(v.map(|x| -x)),
            Dir::Wide(v) => Dir::Wide(Arc::new([v[0].neg(), v[1].neg(), v[2].neg()])),
        }
    }

    /// self x o, for directions between points (or as small: i128 components below 2^62).
    pub fn cross(&self, o: &Dir) -> Dir {
        if let (Dir::Grid(a), Dir::Grid(b)) = (self, o) {
            debug_assert!(a.iter().chain(b).all(|x| x.unsigned_abs() < CROSS_MAX));
            return Dir::Grid([a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]);
        }
        Dir::Wide(Arc::new(cross3(&self.ints(), &o.ints())))
    }

    /// The sign of self . o: the side of the plane through the eye with normal `self` that the direction o points to.
    /// In i128 for grid vectors (a normal below 2^82 and a direction between points, or smaller ones).
    pub fn dot_sign(&self, o: &Dir) -> i32 {
        match (self, o) {
            (Dir::Grid(a), Dir::Grid(b)) => dot_i128(a, b),
            _ => dot3(&self.ints(), &o.ints()).signum(),
        }
    }

    /// `dot_sign` with a grid vector given by its components.
    pub fn dot_sign_grid(&self, o: &[i128; 3]) -> i32 {
        match self {
            Dir::Grid(a) => dot_i128(a, o),
            Dir::Wide(a) => dot3(a, &o.map(Int::from_i128)).signum(),
        }
    }

    /// The projection frame of a plane with this normal (`PlaneFrame::from_normal`): the axis of its largest component
    /// (the lowest of equal ones) and that component's sign. None for the zero vector.
    pub fn frame(&self) -> Option<PlaneFrame> {
        match self {
            Dir::Grid(v) => PlaneFrame::from_normal(*v),
            Dir::Wide(v) => {
                let mut drop = 0;
                for i in 1..3 {
                    if cmp_mag(v[i].limbs(), v[drop].limbs()) == Ordering::Greater {
                        drop = i;
                    }
                }
                (!v[drop].is_zero()).then(|| PlaneFrame { drop, sign: v[drop].signum() })
            }
        }
    }

    /// The components as f64 up to a positive scale, for display and hints (K7: no decision): a grid vector as it is,
    /// a wide one cut to the leading bits of its largest component, so that no size overflows.
    pub fn to_f64(&self) -> [f64; 3] {
        match self {
            Dir::Grid(v) => v.map(|x| x as f64),
            Dir::Wide(v) => {
                let shift = v.iter().map(Int::bits).max().unwrap_or(0).saturating_sub(100);
                [0, 1, 2].map(|k| v[k].shr_floor(shift).to_i128().expect("cut to 100 bits") as f64)
            }
        }
    }
}

/// The sign of a . b in i128: the bits of the two vectors' largest components together are at most 124.
fn dot_i128(a: &[i128; 3], b: &[i128; 3]) -> i32 {
    let bits = |v: &[i128; 3]| v.iter().map(|x| 128 - x.unsigned_abs().leading_zeros()).max().unwrap_or(0);
    debug_assert!(bits(a) + bits(b) <= 124);
    (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).signum() as i32
}

/// `super::plane_det` on directions: the sign of det(n1, n2, n3) = n1 . (n2 x n3), the side of the direction n2 x n3
/// of the plane with normal n1. Grid vectors take the grid's predicate; with a wide one among them the determinant is
/// evaluated in enclosures first and in integers when they cannot tell.
pub fn plane_det(n1: &Dir, n2: &Dir, n3: &Dir) -> i32 {
    if let (Dir::Grid(a), Dir::Grid(b), Dir::Grid(c)) = (n1, n2, n3) {
        return super::plane_det(a, b, c);
    }
    let (a, b, c) = (n1.ints(), n2.ints(), n3.ints());
    let enclosed = |v: &[Int; 3]| -> [Iv; 3] { std::array::from_fn(|k| Iv::of(&v[k])) };
    det3(&enclosed(&b), &enclosed(&c), &enclosed(&a)).sign().unwrap_or_else(|| det3(&b, &c, &a).signum())
}

impl Dir {
    /// self x o in integers of any size, for vectors of any size (`cross` asks for small grid ones).
    pub fn cross_wide(&self, o: &Dir) -> Dir {
        Dir::Wide(Arc::new(cross3(&self.ints(), &o.ints())))
    }
}

/// The linear form x -> u . (x - e) on closed grid boxes (docs/mimari/kesit-dizini.md "3."): whether it is strictly
/// positive, or strictly negative, at every point of a box. A linear form is least and greatest on a box at the corners
/// picked by the signs of u's components, so one corner decides each question; its sign is exact (an enclosure first,
/// the integers when it cannot tell). The eye e may be deep; the boxes are the grid's.
pub struct BoxForm<'a> {
    u: [Int; 3],
    enclosed: [Iv; 3],
    e: Pos<'a>,
    /// u_k < 0: the form is least at the box's high end on axis k.
    neg: [bool; 3],
}

impl<'a> BoxForm<'a> {
    pub fn new(u: &Dir, e: Pos<'a>) -> Self {
        let u = u.ints().into_owned();
        let enclosed = std::array::from_fn(|k| Iv::of(&u[k]));
        let neg = [0, 1, 2].map(|k| u[k].is_negative());
        Self { u, enclosed, e, neg }
    }

    /// The sign of u . (c - e).
    fn sign_at(&self, c: &Point) -> i32 {
        match self.e {
            Pos::Grid(e) => {
                // Differences of cube points are below 2^42: exact in f64.
                let d = [0, 1, 2].map(|k| c[k] - e[k]);
                let enclosed = d.map(|x| Iv::of_i128(x as i128));
                dot3(&self.enclosed, &enclosed).sign().unwrap_or_else(|| dot3(&self.u, &d.map(Int::from_i64)).signum())
            }
            e => {
                let d = diff(Pos::Grid(c), e, e.exponent());
                let enclosed = std::array::from_fn(|k| Iv::of(&d[k]));
                dot3(&self.enclosed, &enclosed).sign().unwrap_or_else(|| dot3(&self.u, &d).signum())
            }
        }
    }

    /// True if u . (x - e) > 0 at every point x of the closed box lo..hi.
    pub fn positive_on(&self, lo: &Point, hi: &Point) -> bool {
        let least = [0, 1, 2].map(|k| if self.neg[k] { hi[k] } else { lo[k] });
        self.sign_at(&least) > 0
    }

    /// True if u . (x - e) < 0 at every point x of the closed box lo..hi.
    pub fn negative_on(&self, lo: &Point, hi: &Point) -> bool {
        let greatest = [0, 1, 2].map(|k| if self.neg[k] { lo[k] } else { hi[k] });
        self.sign_at(&greatest) < 0
    }
}

/// Coordinate k of p against the grid value `at`, exactly.
pub fn cmp_coordinate(p: Pos, k: usize, at: i64) -> Ordering {
    match p {
        Pos::Grid(g) => g[k].cmp(&at),
        Pos::Deep(d) => d.c[k].cmp(&Int::from_i64(at).shl(d.e as u64)),
    }
}

/// The plane through the grid point e and the line where the plane of the triangle f meets the axis plane x_k = at
/// (docs/mimari/sahne-hucreleri.md "6.5", yeni yönler): its normal μ, signed so that a point x of the triangle's plane
/// has μ . (x - e) of the sign of x_k - at. With n' the triangle's normal turned towards e and h = n' . (e - f0) > 0,
/// μ = h x̂_k + (at - e_k) n', since then μ . (x - e) = h (x_k - at). Its components reach 2^125 for grid points: the
/// direction is wide. None if e lies in the triangle's plane or the triangle is degenerate.
pub fn membrane_cut(f: [Pos; 3], e: &Point, k: usize, at: i64) -> Option<Dir> {
    let x = f.iter().map(Pos::exponent).max().unwrap_or(0);
    // The normal at the scale 2^(2x), the eye's height above the plane at 2^(3x).
    let n = cross3(&diff(f[1], f[0], x), &diff(f[2], f[0], x));
    let h = dot3(&n, &diff(Pos::Grid(e), f[0], x));
    if h.is_zero() {
        return None;
    }
    let (n, h) = if h.is_negative() { (n.map(|c| c.neg()), h.neg()) } else { (n, h) };
    let d = Int::from_i64(at - e[k]).shl(x as u64);
    let mut mu = n.map(|c| c.mul(&d));
    mu[k] = mu[k].add(&h);
    Some(Dir::Wide(Arc::new(mu)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{Q, S};
    use crate::rng::Rng;

    /// The perturbed insphere of five points as an unordered set: the four first as a tet in its positive order.
    fn perturbed(p: &[Point; 5]) -> Option<i32> {
        let o = super::super::orient3d(&p[0], &p[1], &p[2], &p[3]);
        match o {
            0 => None,
            1 => Some(insphere_perturbed(&p[0], &p[1], &p[2], &p[3], &p[4])),
            _ => Some(insphere_perturbed(&p[0], &p[2], &p[1], &p[3], &p[4])),
        }
    }

    #[test]
    fn the_perturbed_insphere_breaks_every_tie_consistently() {
        // T6.25a: cospherical sets (cube and box corners, lattice points on circles) and random points. Where insphere
        // tells, the perturbed one agrees; it is never 0; and it is symmetric: for a face (a, b, c) with d and e on
        // its two sides, "e inside the sphere of (a, b, c, d)" and "d inside the sphere of (a, c, b, e)" agree (the
        // face is locally Delaunay from both tets or from neither).
        let mut rng = Rng::new(17);
        let mut sets: Vec<Vec<Point>> = Vec::new();
        let cube: Vec<Point> = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { 4 * Q } else { 2 * Q })).collect();
        sets.push(cube);
        sets.push((0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { [7, 5, 3][i] * Q } else { Q })).collect());
        // Lattice points on two circles in parallel planes: a cospherical prism.
        let ring: Vec<[i64; 2]> = vec![[5, 0], [3, 4], [0, 5], [-3, 4], [-5, 0], [-4, -3], [0, -5], [4, -3]];
        sets.push(ring.iter().flat_map(|&[x, y]| [[(10 + x) * Q, (10 + y) * Q, 8 * Q], [(10 + x) * Q, (10 + y) * Q, 12 * Q]]).collect());
        sets.push((0..12).map(|_| [0, 1, 2].map(|_| rng.range(1, 64) * Q)).collect());
        let (mut ties, mut checked) = (0, 0);
        for set in &sets {
            let n = set.len();
            for _ in 0..4000 {
                let mut idx = [0usize; 5];
                for k in 0..5 {
                    loop {
                        let i = rng.below(n as u64) as usize;
                        if !idx[..k].contains(&i) {
                            idx[k] = i;
                            break;
                        }
                    }
                }
                let p = idx.map(|i| set[i]);
                let Some(s) = perturbed(&p) else { continue };
                assert_ne!(s, 0, "{p:?}");
                let o = super::super::orient3d(&p[0], &p[1], &p[2], &p[3]);
                let plain = if o > 0 { super::super::insphere(&p[0], &p[1], &p[2], &p[3], &p[4]) } else { super::super::insphere(&p[0], &p[2], &p[1], &p[3], &p[4]) };
                if plain != 0 {
                    assert_eq!(s, plain, "{p:?}");
                } else {
                    ties += 1;
                }
                // The face (a, b, c) with d and e on its two sides.
                let (a, b, c, d, e) = (p[0], p[1], p[2], p[3], p[4]);
                let (sd, se) = (super::super::orient3d(&a, &b, &c, &d), super::super::orient3d(&a, &b, &c, &e));
                if sd * se < 0 {
                    let (a, b) = if sd > 0 { (a, b) } else { (b, a) };
                    assert_eq!(insphere_perturbed(&a, &b, &c, &d, &e), insphere_perturbed(&a, &c, &b, &e, &d), "{p:?}");
                    checked += 1;
                }
            }
        }
        assert!(ties > 500 && checked > 2000, "{ties} ties, {checked} faces");
        // Lexicographic order: a deep point between two grid points.
        let (g0, g1) = ([Q, Q, Q], [Q, Q, Q + 1]);
        let mid = super::midpoint(&g0, &g1);
        assert_eq!(cmp_lex(Pos::Grid(&g0), mid.pos()), Ordering::Less);
        assert_eq!(cmp_lex(mid.pos(), Pos::Grid(&g1)), Ordering::Less);
        assert_eq!(cmp_lex(mid.pos(), mid.pos()), Ordering::Equal);
    }

    #[test]
    fn the_cube_is_the_perturbed_delaunay_mesh_of_its_corners() {
        // K10, T6.25a: the six tets about the main diagonal; every inner face is locally Delaunay with the perturbed
        // insphere: the vertex across it is outside each tet's perturbed sphere.
        let mesh = crate::mesh::Mesh::new_cube(1);
        let mut faces = 0;
        for t in mesh.active_tets() {
            let r = mesh.tet(t);
            for i in 0..4 {
                let crate::mesh::Neighbor::Tet(u) = r.neighbor(i) else { continue };
                let ru = mesh.tet(u);
                let far = ru.vertices().into_iter().find(|v| !r.vertices().contains(v)).unwrap();
                let q = r.vertices().map(|v| mesh.pos(v));
                assert_eq!(insphere_perturbed(q[0], q[1], q[2], q[3], mesh.pos(far)), -1, "tet {t} face {i}");
                faces += 1;
            }
        }
        assert_eq!(faces, 12, "six inner faces, from both sides");
    }

    fn int(x: i128) -> Int {
        Int::from_i128(x)
    }

    /// A random i128 of up to `bits` bits.
    fn random(rng: &mut Rng, bits: u32) -> i128 {
        let x = ((rng.next_u64() as u128) << 64 | rng.next_u64() as u128) >> (128 - bits.clamp(1, 127));
        if rng.next_u64() & 1 == 0 { x as i128 } else { -(x as i128) }
    }

    #[test]
    fn integers_agree_with_i128() {
        let mut rng = Rng::new(7);
        for round in 0..20_000 {
            let bits = 1 + round % 60;
            let (x, y) = (random(&mut rng, bits), random(&mut rng, 1 + (round * 7) % 60));
            assert_eq!(int(x).add(&int(y)), int(x + y), "{x} + {y}");
            assert_eq!(int(x).sub(&int(y)), int(x - y), "{x} - {y}");
            assert_eq!(int(x).mul(&int(y)), int(x * y), "{x} * {y}");
            assert_eq!(int(x).cmp(&int(y)), x.cmp(&y), "{x} ? {y}");
            assert_eq!(int(x).signum(), x.signum() as i32);
            assert_eq!(int(x).neg(), int(-x));
            let s = round % 7;
            assert_eq!(int(x).shl(s as u64), int(x << s), "{x} << {s}");
            assert_eq!(int(x).shr_floor(s as u64), int(x >> s), "{x} >> {s}");
            assert_eq!(int(x).bits(), (128 - x.unsigned_abs().leading_zeros()) as u64);
            assert_eq!(int(x).trailing_zeros(), (x != 0).then(|| x.trailing_zeros() as u64));
            assert_eq!(int(x).to_i64(), i64::try_from(x).ok(), "{x}");
        }
        assert_eq!(int(i64::MIN as i128).to_i64(), Some(i64::MIN));
        assert_eq!(Int::ZERO.neg(), Int::ZERO);
        assert_eq!(int(5).sub(&int(5)), Int::ZERO);
    }

    #[test]
    fn division_rounds_to_the_nearest_integer() {
        let mut rng = Rng::new(17);
        for round in 0..20_000u32 {
            let (n, d) = (random(&mut rng, 1 + round % 100), random(&mut rng, 1 + (round * 7) % 60));
            if d == 0 {
                continue;
            }
            // The nearest integer, ties away from zero, in i128: twice the remainder against the divisor.
            let (q, r) = (n / d, n % d);
            let expected = if 2 * r.abs() >= d.abs() { q + (n.signum() * d.signum()) } else { q };
            assert_eq!(int(n).div_round(&int(d)), int(expected), "{n} / {d}");
        }
        // Halves go away from zero; exact quotients stay; large operands keep the identity (q d) / d = q.
        assert_eq!([int(5).div_round(&int(2)), int(-5).div_round(&int(2)), int(5).div_round(&int(-2)), int(-5).div_round(&int(-2))], [int(3), int(-3), int(-3), int(3)]);
        assert_eq!([int(0).div_round(&int(7)), int(7).div_round(&int(7)), int(-21).div_round(&int(7)), int(3).div_round(&int(7))], [int(0), int(1), int(-3), int(0)]);
        for round in 0..500u64 {
            let (q, d) = (int(random(&mut rng, 120)).shl(64 * (round % 9)), int(random(&mut rng, 100)).shl(round % 300).add(&int(1)));
            assert_eq!(q.mul(&d).div_round(&d), q, "round {round}");
            // Less than half of the divisor more does not move the quotient.
            let below_half = d.magnitude().shr_floor(1).sub(&int(1));
            if below_half.signum() > 0 {
                assert_eq!(q.mul(&d).add(&below_half).div_round(&d), q, "round {round}");
            }
        }
    }

    #[test]
    fn large_integers_keep_their_identities() {
        // Past the inline limbs: (x 2^k + y)(x 2^k - y) = x^2 2^(2k) - y^2, and shifts undo each other.
        let mut rng = Rng::new(11);
        for round in 0..2_000u64 {
            let (x, y) = (int(random(&mut rng, 120)), int(random(&mut rng, 120)));
            let k = 64 * (round % 12) + round % 61;
            let big = x.shl(k);
            let product = big.add(&y).mul(&big.sub(&y));
            assert_eq!(product, x.mul(&x).shl(2 * k).sub(&y.mul(&y)), "round {round}");
            assert_eq!(big.shr_floor(k), x);
            assert_eq!(big.bits(), if x.is_zero() { 0 } else { x.bits() + k });
            assert_eq!(big.add(&y).sub(&big), y);
            assert_eq!(big.cmp(&big.add(&int(1))), Ordering::Less);
            // floor on a negative value with bits cut off: -(x 2^k + 1) / 2^k lies just below -x.
            if k > 0 {
                assert_eq!(big.add(&int(1)).neg().shr_floor(k), x.neg().sub(&int(1)), "round {round}");
            }
        }
    }

    #[test]
    fn enclosures_hold_the_integer() {
        let mut rng = Rng::new(3);
        for round in 0..20_000u64 {
            let x = int(random(&mut rng, 1 + (round % 127) as u32)).shl(round % 300);
            let iv = Iv::of(&x);
            assert!(iv.lo <= iv.hi, "{x:?}");
            // The ends are integers times a power of two: compare them exactly as integers.
            let exact = |f: f64| {
                let (bits, negative) = (f.abs().to_bits(), f < 0.0);
                let (mantissa, exponent) = ((bits & ((1 << 52) - 1)) | 1 << 52, (bits >> 52) as i64 - 1075);
                assert!(exponent >= 0 || f == 0.0 || mantissa.trailing_zeros() as i64 >= -exponent, "{f}");
                let m = if f == 0.0 { Int::ZERO } else if exponent >= 0 { int(mantissa as i128).shl(exponent as u64) } else { int((mantissa >> -exponent) as i128) };
                if negative { m.neg() } else { m }
            };
            assert!(exact(iv.lo) <= x && x <= exact(iv.hi), "{x:?} not in [{}, {}]", iv.lo, iv.hi);
            if x.bits() <= 53 {
                assert_eq!(iv.lo, iv.hi);
            }
        }
        assert!(!Iv::of(&int(1).shl(2000)).finite());
    }

    /// A random position: a grid point, or a deep point of up to `deep` fractional bits.
    fn position(rng: &mut Rng, deep: u32) -> Place {
        let e = if deep == 0 { 0 } else { (rng.next_u64() % (deep as u64 + 1)) as u32 };
        let grid = [0, 1, 2].map(|_| (rng.next_u64() % (S as u64 / Q as u64 + 1)) as i64 * Q);
        if e == 0 {
            return Place::Grid(grid);
        }
        Place::from_scaled(grid.map(|c| int(c as i128).shl(e as u64).add(&int((rng.next_u64() % (1 << e.min(62))) as i128))), e)
    }

    #[test]
    fn lowest_terms_and_midpoints() {
        assert_eq!(Place::from_scaled([int(8), int(12), int(0)], 2), Place::Grid([2, 3, 0]));
        let Place::Deep(p) = Place::from_scaled([int(8), int(12), int(2)], 2) else { panic!("a deep point") };
        assert_eq!((p.exponent(), p.numerators().clone(), p.near()), (1, [int(4), int(6), int(1)], [2, 3, 0]));
        assert_eq!(Pos::Deep(&p).depth(), Q_BITS + 1);
        // The midpoint of grid points is the grid's where that exists.
        let (a, b) = ([0, 4, 6], [2, 8, 10]);
        assert_eq!(midpoint(&a, &b), Place::Grid([1, 6, 8]));
        let m = midpoint(&a, &[3, 8, 10]);
        let Place::Deep(d) = &m else { panic!("a deep midpoint") };
        assert_eq!((d.exponent(), d.numerators().clone()), (1, [int(3), int(12), int(16)]));
        // Halving again and again goes one bit deeper each time, and back to the grid point by doubling.
        let mut at = m.clone();
        for level in 2..200u32 {
            at = midpoint(&a, &at);
            let Place::Deep(d) = &at else { panic!("level {level}") };
            assert_eq!(d.exponent(), level);
            assert_eq!(orient3d(&a, &[3, 8, 10], &at, &[5, 5, 5]), 0, "the midpoint lies on the segment");
            assert_eq!(dot_sign(&a, &at, &a, &[3, 8, 10]), 1);
            assert_eq!(dot_sign(&at, &m, &a, &[3, 8, 10]), 1, "it lies before the first midpoint");
        }
    }

    #[test]
    fn positions_print_and_know_the_cube() {
        let grid = Place::Grid([1, 2, 3]);
        assert_eq!(format!("{grid} and {}", grid.pos()), "[1, 2, 3] and [1, 2, 3]");
        let deep = Place::from_scaled([int(3), int(-10), int(1 << 70)], 1);
        assert_eq!(format!("{deep}"), "[0x3, -0xa, 0x400000000000000000] / 2^1");
        assert!(!deep.pos().in_cube() && !deep.pos().strictly_inside());
        let on_side = Place::from_scaled([int(0), int(5), int(S as i128 * 2)], 1);
        assert!(on_side.pos().in_cube() && !on_side.pos().strictly_inside());
        let inside = midpoint(&[1, 1, 1], &[2, 4, 6]);
        assert!(inside.pos().in_cube() && inside.pos().strictly_inside() && inside.pos().is_deep());
        // Volumes and lengths: the tet (0, x, y, z) / 2 has an eighth of the volume and a quarter of the lengths.
        let (o, x, y, z) = ([0, 0, 0], [6, 0, 0], [0, 6, 0], [0, 0, 6]);
        let half = |p: &Point| midpoint(&o, &midpoint(&o, p));
        let (hx, hy, hz) = (half(&[6, 0, 0]), half(&[0, 6, 0]), half(&[0, 0, 6]));
        assert_eq!(orient3d_det(&o, &x, &y, &z), (int(216), 0));
        let small = orient3d_det(&o, &hx, &hy, &hz);
        assert_eq!(cmp_scaled(&(small.0.shl(6), small.1), &(int(216), 0)), Ordering::Equal, "{small:?}");
        assert_eq!(cmp_scaled(&length2(&o, &hx), &length2(&o, &[1, 1, 0])), Ordering::Greater);
        assert_eq!(cmp_scaled(&length2(&o, &hx), &(int(9), 2)), Ordering::Equal);
    }

    #[test]
    fn qualities_and_volumes_compare_across_scales() {
        let (o, x, y, z) = ([0, 0, 0], [8, 0, 0], [0, 8, 0], [0, 0, 8]);
        let flat = [0, 0, 1];
        let grid = Quality::of(&o, &x, &y, &z);
        let worse = Quality::of(&o, &x, &y, &flat);
        assert!(matches!(grid, Quality::Grid(_)) && worse < grid);
        // The same shape an eighth of the size, with deep corners: the same quality; a flatter deep tet is worse.
        let small = |p: &Point| midpoint(&o, &midpoint(&o, &midpoint(&o, &midpoint(&o, p))));
        let (sx, sy, sz) = (small(&x), small(&y), small(&z));
        let deep = Quality::of(&o, &sx, &sy, &sz);
        assert!(matches!(deep, Quality::Deep(_)) && deep == grid && deep.cmp(&grid) == Ordering::Equal);
        let squashed = Quality::of(&o, &sx, &sy, &small(&[0, 0, 2]));
        assert!(squashed < deep && squashed < grid && worse < deep);
        assert_eq!(squashed.clone().max(deep.clone()), grid);
        // Volumes: the cube's six-tet sum against eight times an eighth, at mixed scales.
        let whole = Sum::of([orient3d_det(&o, &x, &y, &z)].into_iter());
        let m = |p: &Point, q: &Point| midpoint(p, q);
        let (hx, hy, hz) = (m(&o, &[1, 0, 0]), m(&o, &[0, 1, 0]), m(&o, &[0, 0, 1]));
        let unit = orient3d_det(&o, &hx, &hy, &hz);
        let mut parts = Sum::ZERO;
        for _ in 0..4096 {
            parts.add(&unit);
        }
        assert!(parts == whole && Sum::ZERO != whole, "{parts:?} against {whole:?}");
    }

    #[test]
    fn betweenness_and_areas() {
        let (x, b) = ([0, 0, 0], [8, 4, 12]);
        let mut w = midpoint(&x, &b);
        for _ in 0..40 {
            assert!(strictly_between(&x, &w, &b) && !strictly_between(&w, &x, &b) && !strictly_between(&x, &b, &w));
            assert!(strictly_between(&w, &midpoint(&w, &b), &b));
            w = midpoint(&x, &w);
        }
        assert!(!strictly_between(&x, &x, &b) && !strictly_between(&x, &b, &b) && !strictly_between(&x, &[4, 2, 7], &b));
        // A face of a plane and the triangles of that plane that hold its centroid, grid and deep corners mixed.
        let frame = PlaneFrame::from_normal([0, 0, 5]).unwrap();
        let tri: [Point; 3] = [[0, 0, 7], [6, 0, 7], [0, 6, 7]];
        let (h, k) = (midpoint(&tri[0], &[1, 0, 7]), midpoint(&tri[0], &[0, 1, 7]));
        let pos = |p: &'static Point| Pos::Grid(p);
        static CORNERS: [Point; 6] = [[0, 0, 7], [6, 0, 7], [0, 6, 7], [3, 0, 7], [6, 6, 7], [5, 5, 7]];
        let big = [pos(&CORNERS[0]), pos(&CORNERS[1]), pos(&CORNERS[2])];
        assert!(centroid_in_triangle(&frame, [big[0], h.pos(), k.pos()], big));
        assert!(centroid_in_triangle(&frame, big, big) && centroid_in_triangle(&frame, [big[0], big[1], h.pos()], big));
        assert!(!centroid_in_triangle(&frame, [pos(&CORNERS[1]), pos(&CORNERS[4]), pos(&CORNERS[5])], big));
        assert!(!centroid_in_triangle(&frame, [big[0], h.pos(), k.pos()], [big[0], big[2], big[1]]), "the other orientation");
        // The triangle (0, 2e1, 2e2) has doubled area 4 along z; the one with its corners halved, a quarter of it.
        let (o, p, q) = ([0, 0, 0], [2, 0, 0], [0, 2, 0]);
        assert_eq!(area2_along(2, &o, &p, &q), (int(4), 0));
        let quarter = area2_along(2, &o, &midpoint(&o, &[1, 0, 0]), &midpoint(&o, &[0, 1, 0]));
        assert_eq!(cmp_scaled(&quarter, &(int(1), 2)), Ordering::Equal);
        assert_eq!(cmp_scaled(&area2_along(0, &o, &p, &q), &(Int::ZERO, 0)), Ordering::Equal);
        let mut sum = Sum::ZERO;
        (0..16).for_each(|_| sum.add(&quarter));
        assert!(sum == Sum::of([area2_along(2, &o, &p, &q)].into_iter()));
        // Grid values go to the i128 part: the same sum whichever part holds a term.
        let mut mixed = Sum::ZERO;
        (0..8).for_each(|_| mixed.add(&quarter));
        mixed.add_grid(2);
        let mut grid = Sum::ZERO;
        grid.add_grid(4);
        assert!(mixed == sum && grid == sum && sum == grid && mixed == grid);
        mixed.add_grid(1);
        assert!(mixed != sum && mixed != grid);
        grid.add_grid(1);
        assert!(mixed == grid && grid != Sum::ZERO && Sum::ZERO == Sum::ZERO);
    }

    #[test]
    fn grid_points_take_the_grid_s_predicates() {
        let mut rng = Rng::new(5);
        for _ in 0..2_000 {
            let p: Vec<Place> = (0..5).map(|_| position(&mut rng, 0)).collect();
            let g: Vec<&Point> = p.iter().map(|x| x.pos().grid().unwrap()).collect();
            assert_eq!(orient3d(&p[0], &p[1], &p[2], &p[3]), super::super::orient3d(g[0], g[1], g[2], g[3]));
            assert_eq!(insphere(&p[0], &p[1], &p[2], &p[3], &p[4]), super::super::insphere(g[0], g[1], g[2], g[3], g[4]));
        }
    }

    /// The positions doubled in exponent: every grid point as a deep-scaled numerator triple, so that the deep path
    /// runs on points whose answer the grid's predicates give.
    fn forced_deep(p: &Point, e: u32) -> Deep {
        Deep { e, c: p.map(|c| int(c as i128).shl(e as u64)) }
    }

    #[test]
    fn the_deep_path_gives_the_grid_s_signs_on_grid_points() {
        // A deep record that is not in lowest terms never comes from `Place::from_scaled`; made here by hand, it sends
        // grid points down the deep path: the filter and the integers must give the grid's sign, degenerate cases
        // (coplanar, cospherical) among them.
        let mut rng = Rng::new(9);
        let corner = |k: usize| [((k & 1) as i64) * 4 * Q, ((k >> 1 & 1) as i64) * 4 * Q, ((k >> 2 & 1) as i64) * 4 * Q];
        for round in 0..4_000 {
            let p: Vec<Point> = if round % 4 == 0 {
                // Five corners of a cube: coplanar fours and cospherical fives.
                (0..5).map(|_| corner((rng.next_u64() % 8) as usize)).collect()
            } else {
                (0..5).map(|_| *position(&mut rng, 0).pos().grid().unwrap()).collect()
            };
            let e = 1 + (round % 90) as u32;
            let d: Vec<Deep> = p.iter().map(|x| forced_deep(x, e)).collect();
            assert_eq!(orient3d(&d[0], &d[1], &d[2], &d[3]), super::super::orient3d(&p[0], &p[1], &p[2], &p[3]), "{p:?}");
            assert_eq!(insphere(&d[0], &d[1], &d[2], &d[3], &d[4]), super::super::insphere(&p[0], &p[1], &p[2], &p[3], &p[4]), "{p:?}");
            assert_eq!(dot_sign(&d[0], &d[1], &d[2], &d[3]), super::super::dot_sign(&p[0], &p[1], &p[2], &p[3]), "{p:?}");
            // Mixed: one deep among grid points.
            assert_eq!(orient3d(&p[0], &d[1], &p[2], &p[3]), super::super::orient3d(&p[0], &p[1], &p[2], &p[3]), "{p:?}");
            assert_eq!(insphere(&p[0], &p[1], &p[2], &d[3], &p[4]), super::super::insphere(&p[0], &p[1], &p[2], &p[3], &p[4]), "{p:?}");
            let normal = crate::predicates::triangle_normal(&p[0], &p[1], &p[2]);
            if let Some(frame) = PlaneFrame::from_normal(normal) {
                assert_eq!(orient2d_in_plane(&frame, &d[0], &d[1], &d[2]), super::super::orient2d_in_plane(&frame, &p[0], &p[1], &p[2]), "{p:?}");
                assert_eq!(orient2d_in_plane(&frame, &d[1], &d[0], &p[3]), super::super::orient2d_in_plane(&frame, &p[1], &p[0], &p[3]), "{p:?}");
                let offset: i128 = (0..3).map(|k| normal[k] * p[0][k] as i128).sum();
                assert_eq!(plane_side(&normal, offset, &d[3]), plane_side(&normal, offset, &p[3]), "{p:?}");
                assert_eq!(plane_side(&normal, offset, &p[3]), super::super::orient3d(&p[0], &p[1], &p[2], &p[3]), "{p:?}");
                assert_eq!(plane_side(&normal, offset, &d[1]), 0);
            }
        }
    }

    /// The wide form of a grid direction: the same vector as integers of any size, times `scale`.
    fn widened(v: &[i128; 3], scale: i128) -> Dir {
        Dir::Wide(Arc::new(v.map(|x| int(x).mul(&int(scale)))))
    }

    #[test]
    fn wide_directions_give_the_grid_s_signs() {
        // Directions between grid points, the normals of the planes through three of them and the direction predicate
        // on these: forced down the wide path (alone, mixed with grid vectors and at other positive scales), the
        // signs are the grid's. Every third round the normals share a line or a plane: the sign is zero or near it.
        let mut rng = Rng::new(21);
        let (mut zeros, mut wide_only) = (0, 0);
        for round in 0..3_000 {
            let p: Vec<Point> = (0..7).map(|_| *position(&mut rng, 0).pos().grid().unwrap()).collect();
            let ray = |k: usize| Dir::between(&p[0], &p[k]);
            let mut n: Vec<Dir> = vec![ray(1).cross(&ray(2)), ray(3).cross(&ray(4)), ray(5).cross(&ray(6))];
            if round % 3 == 0 {
                // Three planes through one line (0, 1), or the last equal to the first.
                n[1] = ray(1).cross(&ray(3));
                n[2] = if round % 2 == 0 { ray(1).cross(&ray(5)) } else { n[0].clone() };
            }
            let g: Vec<&[i128; 3]> = n.iter().map(|d| d.grid().unwrap()).collect();
            let expected = super::super::plane_det(g[0], g[1], g[2]);
            zeros += (expected == 0) as u32;
            assert_eq!(plane_det(&n[0], &n[1], &n[2]), expected);
            let scales = [1, 3, 1 << 40, (1 << 90) + 7];
            let w: Vec<Dir> = (0..3).map(|k| widened(g[k], scales[(round + k) % 4])).collect();
            assert_eq!(plane_det(&w[0], &w[1], &w[2]), expected, "round {round}: all wide");
            for k in 0..3 {
                let mut mixed = n.clone();
                mixed[k] = w[k].clone();
                assert_eq!(plane_det(&mixed[0], &mixed[1], &mixed[2]), expected, "round {round}: wide at {k}");
            }
            // Dots, crosses, zero, the opposite and the frame.
            let (a, b) = (ray(1), ray(2));
            let (wa, wb) = (widened(a.grid().unwrap(), 5), widened(b.grid().unwrap(), 1 << 70));
            assert_eq!(n[0].dot_sign(&ray(3)), wide_dot(&w[0], &ray(3)));
            assert_eq!(n[0].dot_sign(&ray(3)), w[0].dot_sign(&widened(ray(3).grid().unwrap(), 9)));
            assert_eq!(n[0].dot_sign(&ray(3)), ray(3).dot_sign_grid(g[0]));
            assert_eq!(n[0].dot_sign(&ray(3)), widened(ray(3).grid().unwrap(), 9).dot_sign_grid(g[0]));
            assert_eq!(n[0].dot_sign(&ray(1)), 0, "a normal and a direction of its plane");
            let wide_cross = wa.cross(&wb);
            assert!(wide_cross.grid().is_none() && wa.cross(&b).grid().is_none());
            wide_only += 1;
            assert_eq!(plane_det(&wide_cross, &n[1], &n[2]), expected, "round {round}: a wide cross product");
            assert_eq!(plane_det(&wide_cross.neg(), &n[1], &n[2]), -expected);
            assert_eq!(plane_det(&n[0].neg(), &n[1], &n[2]), -expected);
            assert!(wa.cross(&wa).is_zero() && a.cross(&a).is_zero() && !wa.is_zero());
            assert_eq!(wide_cross.frame(), n[0].frame(), "round {round}");
            assert_eq!(wide_cross.neg().frame().map(|f| f.axis()), n[0].frame().map(|f| f.axis().map(|x| -x)));
            // The f64 form keeps the direction: the wide one is the grid's up to a positive scale.
            let (f, wf) = (n[0].to_f64(), wide_cross.to_f64());
            let largest = |v: &[f64; 3]| v.iter().fold(0.0f64, |m, x| m.max(x.abs()));
            if largest(&f) > 0.0 {
                assert!((0..3).all(|k| (f[k] / largest(&f) - wf[k] / largest(&wf)).abs() < 1e-9), "{f:?} / {wf:?}");
            }
        }
        assert!(zeros >= 1000 && wide_only == 3_000, "{zeros} zero signs");
        assert_eq!(Dir::Grid([0, 0, 0]).frame(), None);
        assert_eq!(widened(&[0, 0, 0], 1).frame(), None);
        assert_eq!(widened(&[-3, 3, 1], 1 << 100).frame().map(|f| (f.dropped_axis(), f.axis())), Some((0, [-1, 0, 0])));
    }

    /// `Dir::dot_sign` with the first operand wide.
    fn wide_dot(wide: &Dir, o: &Dir) -> i32 {
        assert!(wide.grid().is_none());
        wide.dot_sign(o)
    }

    #[test]
    fn directions_between_deep_points() {
        // A direction with a deep end is wide and points as the grid direction between the ends' cells does: the
        // deep point p + (q - p) / 2^j lies on the line from p to q, so its direction from p is that of q, the
        // direction between two such points is parallel to it, and the planes through p and each of them are one.
        let mut rng = Rng::new(31);
        for round in 0..2_000 {
            let p: Vec<Point> = (0..4).map(|_| *position(&mut rng, 0).pos().grid().unwrap()).collect();
            if p[0] == p[1] {
                continue;
            }
            let mut near = midpoint(&p[0], &p[1]);
            for _ in 0..(20 + round % 80) {
                near = midpoint(&p[0], &near);
            }
            let nearer = midpoint(&p[0], &near);
            assert!(near.pos().is_deep() || round % 80 < 4, "round {round}");
            let (grid, deep) = (Dir::between(&p[0], &p[1]), Dir::between(&p[0], &near));
            assert!(grid.cross(&deep).is_zero() && deep.cross(&Dir::between(&nearer, &near)).is_zero());
            assert_eq!(Dir::between(&nearer, &near).dot_sign(&grid), 1);
            assert_eq!(Dir::between(&near, &nearer).dot_sign(&grid), -1);
            assert_eq!(Dir::between(&near, &p[1]).dot_sign(&deep), 1);
            // The plane through p0, the deep point and p2 is the plane through p0, p1 and p2.
            let (n, m) = (grid.cross(&Dir::between(&p[0], &p[2])), deep.cross(&Dir::between(&p[0], &p[2])));
            let side = Dir::between(&p[0], &p[3]);
            assert_eq!(n.dot_sign(&side), m.dot_sign(&side), "round {round}");
            assert_eq!(n.dot_sign(&side), orient3d(&p[0], &p[1], &p[2], &p[3]));
            assert_eq!(m.dot_sign(&Dir::between(&p[0], &nearer)), 0);
            let other = Dir::between(&p[0], &p[3]).cross(&Dir::between(&p[0], &p[2]));
            assert_eq!(plane_det(&n, &other, &side), plane_det(&m, &other, &side), "round {round}");
            // An eye below the grid: the side of a grid point of the plane through the deep eye and two grid points.
            let from = |q: &Point| Dir::between(&near, q);
            assert_eq!(from(&p[1]).cross(&from(&p[2])).dot_sign(&from(&p[3])), orient3d(&near, &p[1], &p[2], &p[3]), "round {round}");
        }
        let half = midpoint(&[0, 0, 0], &[1, 3, 5]);
        assert_eq!(half.pos().to_f64(), [0.5, 1.5, 2.5]);
        assert_eq!(Pos::Grid(&[7, 8, 9]).to_f64(), [7.0, 8.0, 9.0]);
        let mut fine = half.clone();
        (0..60).for_each(|_| fine = midpoint(&[0, 0, 0], &fine));
        assert!(fine.pos().to_f64().iter().all(|&x| (0.0..0.01).contains(&x)));
    }

    #[test]
    fn the_filter_never_contradicts_the_integers() {
        // Random deep points, and near-degenerate ones: a point of a plane or of a sphere moved by one unit of the
        // deepest bit. Whenever the enclosure names a sign, the integers name the same.
        let mut rng = Rng::new(13);
        let (mut certified, mut all) = (0u32, 0u32);
        for round in 0..6_000 {
            let deep = [20, 48, 60, 100, 300][round % 5];
            let mut p: Vec<Place> = (0..5).map(|_| position(&mut rng, deep)).collect();
            if round % 3 == 0 {
                // d on the plane of a, b, c (their centroid-like midpoint), then perhaps nudged.
                let on = midpoint(&midpoint(&p[0], &p[1]), &p[2]);
                p[3] = if round % 2 == 0 { on } else { midpoint(&on, &midpoint(&on, &midpoint(&on, &p[4]))) };
            }
            let e = p.iter().map(|x| x.pos().exponent()).max().unwrap();
            let pos: Vec<Pos> = p.iter().map(|x| x.pos()).collect();
            let rows3 = [diff(pos[1], pos[0], e), diff(pos[2], pos[0], e), diff(pos[3], pos[0], e)];
            let rows4 = [diff(pos[0], pos[4], e), diff(pos[1], pos[4], e), diff(pos[2], pos[4], e), diff(pos[3], pos[4], e)];
            let enclose = |r: &[Int; 3]| -> [Iv; 3] { std::array::from_fn(|k| Iv::of(&r[k])) };
            let i3: Vec<[Iv; 3]> = rows3.iter().map(enclose).collect();
            let i4: Vec<[Iv; 3]> = rows4.iter().map(enclose).collect();
            for (filtered, exact) in [
                (det3(&i3[0], &i3[1], &i3[2]).sign(), det3(&rows3[0], &rows3[1], &rows3[2]).signum()),
                (det_sphere(&i4[0], &i4[1], &i4[2], &i4[3]).sign(), det_sphere(&rows4[0], &rows4[1], &rows4[2], &rows4[3]).signum()),
            ] {
                all += 1;
                if let Some(s) = filtered {
                    certified += 1;
                    assert_eq!(s, exact, "round {round}");
                }
            }
        }
        assert!(certified * 2 > all, "the filter certified {certified} of {all}");
    }
}
