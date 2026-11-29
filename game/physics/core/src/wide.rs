//! Wide intermediates for spatial geometry and rotating a central inertia.
use exact_game_math::{Quat, Vec3};
use std::ops::{Add, Div, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point(pub [f64; 3]);

impl From<Vec3> for Point {
    fn from(v: Vec3) -> Self {
        Self([v.x.into(), v.y.into(), v.z.into()])
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + other.0[i]))
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] - other.0[i]))
    }
}

impl Neg for Point {
    type Output = Self;

    fn neg(self) -> Self {
        Self(self.0.map(|x| -x))
    }
}

impl Mul<f64> for Point {
    type Output = Self;

    fn mul(self, scalar: f64) -> Self {
        Self(self.0.map(|x| x * scalar))
    }
}

impl Div<f64> for Point {
    type Output = Self;

    fn div(self, scalar: f64) -> Self {
        Self(self.0.map(|x| x / scalar))
    }
}

/// A binary32 rotation applied in binary64, so that a translation added
/// afterwards loses nothing of the turned point.
pub fn turn(q: Quat, v: Point) -> Point {
    let u = Point([q.x, q.y, q.z].map(f64::from));
    let t = u.cross(v) * 2.;
    v + t * f64::from(q.w) + u.cross(t)
}

impl Point {
    pub const ZERO: Self = Self([0.; 3]);

    pub fn dot(self, other: Self) -> f64 {
        let [x, y, z] = self.0;
        let [a, b, c] = other.0;
        x * a + y * b + z * c
    }

    pub fn cross(self, other: Self) -> Self {
        let [x, y, z] = self.0;
        let [a, b, c] = other.0;
        Self([y * c - z * b, z * a - x * c, x * b - y * a])
    }

    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }

    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }

    pub fn unit(self) -> Self {
        let length = self.length();
        if length == 0. {
            Self::ZERO
        } else {
            self / length
        }
    }

    pub fn to_vec(self) -> Vec3 {
        let [x, y, z] = self.0.map(|x| crate::norm_zero(x as f32));
        Vec3::new(x, y, z)
    }
}
