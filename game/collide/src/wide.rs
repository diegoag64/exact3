//! Points and directions in `f64`, made exactly from `f32` inputs.
//!
//! Every test computes here: a product of two `f32` values is exact in `f64`, and
//! IEEE addition, subtraction, multiplication, division and square root give the
//! same bits on arm64, x86-64 and wasm32. Nothing here fuses a multiply with an
//! add.

use exact_game_core::math::Vec3;
use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct W {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl W {
    pub const ZERO: W = W::new(0.0, 0.0, 0.0);
    pub const X: W = W::new(1.0, 0.0, 0.0);
    pub const Y: W = W::new(0.0, 1.0, 0.0);
    pub const Z: W = W::new(0.0, 0.0, 1.0);

    pub const fn new(x: f64, y: f64, z: f64) -> W {
        W { x, y, z }
    }

    /// A vector of `f32`, exactly.
    pub fn of(v: Vec3) -> W {
        W::new(f64::from(v.x), f64::from(v.y), f64::from(v.z))
    }

    /// The nearest vector of `f32`.
    pub fn narrow(self) -> Vec3 {
        Vec3::new(self.x as f32, self.y as f32, self.z as f32)
    }

    pub fn at(self, i: usize) -> f64 {
        [self.x, self.y, self.z][i]
    }

    pub fn dot(self, o: W) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn cross(self, o: W) -> W {
        W::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// The largest magnitude among the coordinates.
    pub fn most(self) -> f64 {
        self.x.abs().max(self.y.abs()).max(self.z.abs())
    }

    pub fn abs(self) -> W {
        W::new(self.x.abs(), self.y.abs(), self.z.abs())
    }

    pub fn max(self, o: W) -> W {
        W::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }

    pub fn min(self, o: W) -> W {
        W::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }

    /// The vector at length one, scaled by its largest coordinate first so no
    /// square overflows or underflows; `None` for zero.
    pub fn unit(self) -> Option<W> {
        let big = self.most();
        if big == 0.0 || !big.is_finite() {
            return None;
        }
        let s = self * (1.0 / big);
        Some(s * (1.0 / s.length()))
    }

    /// A unit vector at right angles to this one, which is not zero.
    pub fn across(self) -> W {
        let other = if self.x.abs() <= self.y.abs() && self.x.abs() <= self.z.abs() {
            W::X
        } else if self.y.abs() <= self.z.abs() {
            W::Y
        } else {
            W::Z
        };
        self.cross(other).unit().unwrap_or(W::Y)
    }
}

impl Add for W {
    type Output = W;
    fn add(self, o: W) -> W {
        W::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for W {
    type Output = W;
    fn sub(self, o: W) -> W {
        W::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Neg for W {
    type Output = W;
    fn neg(self) -> W {
        W::new(-self.x, -self.y, -self.z)
    }
}

impl Mul<f64> for W {
    type Output = W;
    fn mul(self, k: f64) -> W {
        W::new(self.x * k, self.y * k, self.z * k)
    }
}

/// A list of at most `N` items held inline, so a test between shapes allocates
/// nothing.
#[derive(Clone, Copy)]
pub struct Few<T, const N: usize> {
    items: [T; N],
    len: usize,
}

impl<T: Copy + Default, const N: usize> Few<T, N> {
    pub fn new() -> Self {
        Few {
            items: [T::default(); N],
            len: 0,
        }
    }

    /// Adds an item; there is room for `N`.
    pub fn push(&mut self, x: T) {
        self.items[self.len] = x;
        self.len += 1;
    }

    pub fn as_slice(&self) -> &[T] {
        &self.items[..self.len]
    }

    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.items[..self.len]
    }
}

impl<T: Copy + Default, const N: usize> Extend<T> for Few<T, N> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, items: I) {
        items.into_iter().for_each(|x| self.push(x));
    }
}

/// The greatest `f32` at most `x`.
pub fn below(x: f64) -> f32 {
    let f = x as f32;
    match f64::from(f) > x {
        true => f.next_down(),
        false => f,
    }
}

/// The least `f32` at least `x`.
pub fn above(x: f64) -> f32 {
    let f = x as f32;
    match f64::from(f) < x {
        true => f.next_up(),
        false => f,
    }
}

/// Clamps `x` to `[lo, hi]`, refusing NaN or inverted bounds unconditionally in every profile.
pub use exact_game_core::data::refusal::clamp_f64 as clamp;

/// The corners of a box, rounded outward to `f32`.
pub fn outward(lo: W, hi: W) -> (Vec3, Vec3) {
    (
        Vec3::new(below(lo.x), below(lo.y), below(lo.z)),
        Vec3::new(above(hi.x), above(hi.y), above(hi.z)),
    )
}
