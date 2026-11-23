//! Exact arithmetic over the bits of `f32` values, for the extreme cases. Every
//! finite `f32` is an integer multiple of 2^-149, so a magnitude is held as that
//! integer (below 2^278), a difference of two exactly, and a sum of three squares
//! of differences (below 2^558) exactly, in ten 64-bit limbs. Nothing here
//! rounds, so nothing here shares the crate's `f64` arithmetic.

use super::*;
use std::cmp::Ordering;

/// An unsigned integer of 640 bits, least limb first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Big([u64; 10]);

impl Big {
    pub const ZERO: Big = Big([0; 10]);

    /// `|x|` times 2^149.
    pub fn of(x: f32) -> Big {
        let bits = x.to_bits() & 0x7fff_ffff;
        assert!(bits < 0x7f80_0000, "{x} is finite");
        let (e, m) = (bits >> 23, bits & 0x7f_ffff);
        let (m, shift) = match e {
            0 => (m as u64, 0),
            _ => ((m | 1 << 23) as u64, e - 1),
        };
        let mut out = Big::ZERO;
        let (limb, bit) = ((shift / 64) as usize, shift % 64);
        out.0[limb] = m << bit;
        if bit > 0 {
            out.0[limb + 1] = m >> (64 - bit);
        }
        out
    }

    pub fn add(self, other: Big) -> Big {
        let (mut out, mut carry) = (Big::ZERO, 0u128);
        for i in 0..10 {
            let sum = self.0[i] as u128 + other.0[i] as u128 + carry;
            out.0[i] = sum as u64;
            carry = sum >> 64;
        }
        assert_eq!(carry, 0, "a sum fits");
        out
    }

    /// `self - other`, which is at least zero.
    pub fn sub(self, other: Big) -> Big {
        let (mut out, mut borrow) = (Big::ZERO, 0i128);
        for i in 0..10 {
            let d = self.0[i] as i128 - other.0[i] as i128 - borrow;
            out.0[i] = d as u64;
            borrow = (d < 0) as i128;
        }
        assert_eq!(borrow, 0, "a difference is at least zero");
        out
    }

    pub fn mul(self, other: Big) -> Big {
        let mut wide = [0u128; 20];
        for i in 0..10 {
            for j in 0..10 {
                let p = self.0[i] as u128 * other.0[j] as u128;
                wide[i + j] += p & u64::MAX as u128;
                wide[i + j + 1] += p >> 64;
            }
        }
        let mut out = Big::ZERO;
        let mut carry = 0u128;
        for (i, w) in wide.iter().enumerate() {
            let sum = w + carry;
            if i < 10 {
                out.0[i] = sum as u64;
            } else {
                assert_eq!(sum, 0, "a product fits");
            }
            carry = sum >> 64;
        }
        out
    }

    pub fn square(self) -> Big {
        self.mul(self)
    }
}

impl PartialOrd for Big {
    fn partial_cmp(&self, other: &Big) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Big {
    fn cmp(&self, other: &Big) -> Ordering {
        self.0.iter().rev().cmp(other.0.iter().rev())
    }
}

/// `a - b`, exactly, times 2^149, for `a` at least `b`.
pub fn diff(a: f32, b: f32) -> Big {
    assert!(a >= b, "{a} is at least {b}");
    let (pa, pb) = (a >= 0.0, b >= 0.0);
    match (pa, pb) {
        (true, true) => Big::of(a).sub(Big::of(b)),
        (true, false) => Big::of(a).add(Big::of(b)),
        _ => Big::of(b).sub(Big::of(a)),
    }
}

/// The square of the distance from a point to the box's nearest point, times
/// 2^298.
pub fn near2(b: &Aabb, p: Vec3) -> Big {
    let axes = |v: Vec3| [v.x, v.y, v.z];
    let (lo, hi, p) = (axes(b.min), axes(b.max), axes(p));
    (0..3).fold(Big::ZERO, |sum, i| {
        let gap = if p[i] < lo[i] {
            diff(lo[i], p[i])
        } else if p[i] > hi[i] {
            diff(p[i], hi[i])
        } else {
            Big::ZERO
        };
        sum.add(gap.square())
    })
}

/// Whether `d` is within one step of an `f32` of the root of `square` (times
/// 2^298): the `f32` before it squares to no more, and the one after it to no
/// less.
pub fn rounds(d: f32, square: Big) -> bool {
    let (before, after) = (d.next_down().max(0.0), d.next_up());
    Big::of(before).square() <= square && square <= Big::of(after).square()
}
