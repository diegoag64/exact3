//! Math with one result on every architecture (LLP 1183 §1).
//!
//! Simulation code computes with these types and functions and never with the host's
//! (`f32::sin`, `powf`): the transcendental functions here are computed in software,
//! and the arithmetic is IEEE addition, multiplication, division and square root,
//! which are exact on wasm32, aarch64 and x86-64. Nothing here fuses a multiply with
//! an add.

#![forbid(unsafe_code)]

pub mod mix;
#[doc(hidden)]
pub mod shader_fns;
mod vector;

pub use vector::{Pose, Quat, Vec2, Vec3};

macro_rules! unary {
    ($($(#[$doc:meta])* $name:ident = $f:ident;)*) => {$(
        $(#[$doc])*
        #[inline]
        pub fn $name(x: f32) -> f32 {
            libm::$f(x)
        }
    )*};
}

unary! {
    /// The sine of an angle in radians.
    sin = sinf;
    /// The cosine of an angle in radians.
    cos = cosf;
    /// The tangent of an angle in radians.
    tan = tanf;
    /// The angle in radians whose sine is `x`.
    asin = asinf;
    /// The angle in radians whose cosine is `x`.
    acos = acosf;
    /// The angle in radians whose tangent is `x`.
    atan = atanf;
    /// `e` raised to `x`.
    exp = expf;
    /// The natural logarithm.
    ln = logf;
    /// The base-2 logarithm.
    log2 = log2f;
    /// The largest integer at most `x`.
    floor = floorf;
    /// The smallest integer at least `x`.
    ceil = ceilf;
    /// The nearest integer, halves away from zero.
    round = roundf;
}

/// The correctly rounded square root, preserving signed zero; negative inputs
/// return NaN. Uses the IEEE instruction shared by the supported architectures.
#[inline]
pub fn sqrt(x: f32) -> f32 {
    x.sqrt()
}

/// The angle in radians of the point `(x, y)` from the positive x axis.
#[inline]
pub fn atan2(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}

/// `x` raised to `y`.
#[inline]
pub fn powf(x: f32, y: f32) -> f32 {
    libm::powf(x, y)
}

/// The sine and cosine of one angle.
#[inline]
pub fn sin_cos(x: f32) -> (f32, f32) {
    (sin(x), cos(x))
}

/// A value that can be mixed with another of its type: what a track and a frame's
/// phase interpolate.
pub trait Lerp: Copy {
    /// `self` at `t = 0`, `to` at `t = 1`.
    fn lerp(self, to: Self, t: f32) -> Self;
}

impl Lerp for f32 {
    #[inline]
    fn lerp(self, to: f32, t: f32) -> f32 {
        mix::exact_lerp(self, to, t)
    }
}

/// A colour channel (`[u8; 4]` mixes channel by channel) under one integer rule.
///
/// The fraction `t`, held to `0..=1`, becomes a weight `w = floor(t * 256 + 0.5)`
/// in `0..=256`, and a channel `a` mixed toward `b` is
/// `floor((a * (256 - w) + b * w + 128) / 256)`. Each end is exact (`w` of 0
/// gives `a`, of 256 gives `b`), a midpoint rounds half up (0 and 255 at `t = 0.5`
/// give 128), and two equal ends give that value at every `t`: an alpha of 255 at
/// both ends, which an opaque look's ends must have, stays 255 across the mix.
impl Lerp for u8 {
    #[inline]
    fn lerp(self, to: u8, t: f32) -> u8 {
        let weight = mix::exact_colour_weight(t);
        mix::exact_colour_channel(u32::from(self), u32::from(to), weight) as u8
    }
}

impl<T: Lerp, const N: usize> Lerp for [T; N] {
    fn lerp(mut self, to: Self, t: f32) -> Self {
        for (a, b) in self.iter_mut().zip(to) {
            *a = a.lerp(b, t);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The functions are the software ones: these bit patterns are the same on every
    /// architecture the test runs on.
    #[test]
    fn transcendental_functions_have_pinned_bits() {
        assert_eq!(sin(1.0).to_bits(), 0x3f57_6aa4);
        assert_eq!(cos(1.0).to_bits(), 0x3f0a_5140);
        assert_eq!(atan2(1.0, 2.0).to_bits(), 0x3eed_6338);
        assert_eq!(
            powf(2.5, 1.5).to_bits(),
            0x407c_fb72,
            "{:#x}",
            powf(2.5, 1.5).to_bits()
        );
        assert_eq!(exp(1.0).to_bits(), 0x402d_f854, "{:#x}", exp(1.0).to_bits());
        assert_eq!(
            sqrt(2.0).to_bits(),
            0x3fb5_04f3,
            "{:#x}",
            sqrt(2.0).to_bits()
        );
    }

    #[test]
    fn a_quarter_turn_about_z_takes_x_to_y() {
        let turn = Quat::from_axis_angle(Vec3::Z, core::f32::consts::FRAC_PI_2);
        let v = turn.rotate(Vec3::X);
        assert!((v - Vec3::Y).length() < 1e-6, "{v:?}");
        let back = turn.inverse() * turn;
        assert!((back.w - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_pose_is_forty_bytes_and_round_trips() {
        assert_eq!(core::mem::size_of::<Pose>(), 40);
        let pose = Pose {
            translation: Vec3::new(1.0, -0.0, 3.5),
            rotation: Quat::from_axis_angle(Vec3::Y, 0.3),
            scale: Vec3::ONE,
        };
        let bytes = exact_game_data::encode(&pose);
        assert_eq!(bytes.len(), 40);
        assert_eq!(exact_game_data::decode::<Pose>(&bytes).unwrap(), pose);
        assert_eq!(pose.transform(Vec3::ZERO), pose.translation);
    }

    #[test]
    fn mixing_is_exact_at_both_ends() {
        let (a, b) = (Vec2::new(1.0, 2.0), Vec2::new(-3.0, 0.5));
        assert_eq!(a.lerp(b, 0.0), a);
        assert_eq!(a.lerp(b, 1.0), b);
        let (p, q) = (Quat::IDENTITY, Quat::from_axis_angle(Vec3::Z, 1.0));
        let mid = p.lerp(q, 0.5);
        assert!((mid.length() - 1.0).abs() < 1e-6);
    }
}
