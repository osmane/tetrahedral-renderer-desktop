//! A plain sign-magnitude big integer for test oracles (little-endian base-2^32 magnitude without leading zero
//! limbs): independent of the core's I256, used by `predicates_oracle.rs` and `camera.rs`.

use std::cmp::Ordering;

use tetra::predicates::deep::{Int, Pos};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Big {
    negative: bool,
    magnitude: Vec<u32>,
}

impl Big {
    pub fn from_i128(x: i128) -> Big {
        let mut m = x.unsigned_abs();
        let mut magnitude = Vec::new();
        while m > 0 {
            magnitude.push(m as u32);
            m >>= 32;
        }
        Big { negative: x < 0, magnitude }
    }

    pub fn sign(&self) -> i32 {
        if self.magnitude.is_empty() {
            0
        } else if self.negative {
            -1
        } else {
            1
        }
    }

    pub fn negated(&self) -> Big {
        Big { negative: !self.negative && !self.magnitude.is_empty(), magnitude: self.magnitude.clone() }
    }

    pub fn mul(&self, other: &Big) -> Big {
        if self.magnitude.is_empty() || other.magnitude.is_empty() {
            return Big::from_i128(0);
        }
        let mut out = vec![0u64; self.magnitude.len() + other.magnitude.len()];
        for (i, &x) in self.magnitude.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &y) in other.magnitude.iter().enumerate() {
                let t = out[i + j] + x as u64 * y as u64 + carry;
                out[i + j] = t & 0xffff_ffff;
                carry = t >> 32;
            }
            out[i + other.magnitude.len()] += carry;
        }
        Big::normalized(self.negative != other.negative, out.into_iter().map(|v| v as u32).collect())
    }

    pub fn add(&self, other: &Big) -> Big {
        if self.negative == other.negative {
            return Big::normalized(self.negative, magnitude_add(&self.magnitude, &other.magnitude));
        }
        match magnitude_cmp(&self.magnitude, &other.magnitude) {
            Ordering::Less => Big::normalized(other.negative, magnitude_sub(&other.magnitude, &self.magnitude)),
            _ => Big::normalized(self.negative, magnitude_sub(&self.magnitude, &other.magnitude)),
        }
    }

    pub fn sub(&self, other: &Big) -> Big {
        self.add(&other.negated())
    }

    fn normalized(negative: bool, mut magnitude: Vec<u32>) -> Big {
        while magnitude.last() == Some(&0) {
            magnitude.pop();
        }
        Big { negative: negative && !magnitude.is_empty(), magnitude }
    }
}

fn magnitude_cmp(a: &[u32], b: &[u32]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn magnitude_add(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len().max(b.len()) + 1);
    let mut carry = 0u64;
    for i in 0..a.len().max(b.len()) {
        let t = *a.get(i).unwrap_or(&0) as u64 + *b.get(i).unwrap_or(&0) as u64 + carry;
        out.push(t as u32);
        carry = t >> 32;
    }
    out.push(carry as u32);
    out
}

/// a - b for |a| >= |b|.
fn magnitude_sub(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for (i, &limb) in a.iter().enumerate() {
        let mut t = limb as i64 - *b.get(i).unwrap_or(&0) as i64 - borrow;
        borrow = 0;
        if t < 0 {
            t += 1 << 32;
            borrow = 1;
        }
        out.push(t as u32);
    }
    out
}

impl Big {
    pub fn zero() -> Big {
        Big::from_i128(0)
    }

    /// The nearest f64, roughly (for prefilters only).
    pub fn to_f64(&self) -> f64 {
        let m = self.magnitude.iter().rev().fold(0.0, |acc, &limb| acc * 4294967296.0 + limb as f64);
        if self.negative { -m } else { m }
    }

    /// Compares a / b with c / d for positive b and d.
    pub fn fraction_cmp(a: &Big, b: &Big, c: &Big, d: &Big) -> Ordering {
        debug_assert!(b.sign() > 0 && d.sign() > 0);
        a.mul(d).sub(&c.mul(b)).sign().cmp(&0)
    }
}

/// The oracle's integer of an `Int`: nothing of the core's deep arithmetic is reused but the limbs.
pub fn big_of(x: &Int) -> Big {
    let limb = Big::from_i128(1 << 64);
    let magnitude = x.limbs().iter().rev().fold(Big::zero(), |acc, &l| acc.mul(&limb).add(&Big::from_i128(l as i128)));
    if x.is_negative() { magnitude.negated() } else { magnitude }
}

pub fn pow2(mut n: u32) -> Big {
    let mut power = Big::from_i128(1);
    while n > 0 {
        let step = n.min(62);
        power = power.mul(&Big::from_i128(1 << step));
        n -= step;
    }
    power
}

/// The coordinates of a position times 2^e, for e at least its exponent.
pub fn scaled(p: Pos, e: u32) -> BigV {
    match p {
        Pos::Grid(g) => g.map(|c| Big::from_i128(c as i128).mul(&pow2(e))),
        Pos::Deep(d) => [0, 1, 2].map(|k| big_of(&d.numerators()[k]).mul(&pow2(e - d.exponent()))),
    }
}

pub type BigV = [Big; 3];

pub fn bigv(v: &[i128; 3]) -> BigV {
    v.map(Big::from_i128)
}

pub fn cross(a: &BigV, b: &BigV) -> BigV {
    [a[1].mul(&b[2]).sub(&a[2].mul(&b[1])), a[2].mul(&b[0]).sub(&a[0].mul(&b[2])), a[0].mul(&b[1]).sub(&a[1].mul(&b[0]))]
}

pub fn dot(a: &BigV, b: &BigV) -> Big {
    a[0].mul(&b[0]).add(&a[1].mul(&b[1])).add(&a[2].mul(&b[2]))
}
