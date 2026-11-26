//! The acceptance check of the collide crate:
//! `cargo test --manifest-path game/Cargo.toml -p exact-game-collide`.
//!
//! 1. `shapes`: every pair of shapes against an independent `f64` reference;
//!    `edges`: cases at the shapes' edges whose answers are known exactly.
//! 2. `queries`: every world query equals a scan of every collider.
//! 3. `extents`: extents follow colliders, in proportion to what changed, and
//!    after a restore, a load and a fork; what a game takes off is put back, so
//!    a run and its load agree.
//! 4. `work`: a query tests what the index gives it, not the world.
//! 9. `layers`: a sensor blocks nothing, and a collider on other layers is not
//!    seen.
//!
//! And `contacts`: the contact list keeps a pair's entries in order. The
//! binary `tests/allocations.rs` checks that queries allocate nothing of their
//! own after a warm-up.
//!
//! Each `seeded_` test is a failure its check must refuse.

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        let held: bool = $cond;
        if !held {
            return Err(format!($($why)+));
        }
    };
}

mod contacts;
mod edges;
mod extents;
mod heightfield;
mod layers;
mod offsets;
mod parts;
mod queries;
mod reference;
mod shapes;
mod versions;
mod work;

use exact_game_collide::{self as collide, Collider, Shape};
use exact_game_core::engine::EngineKey;
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_spatial::Grid;
use std::any::Any;

pub type Check = Result<(), String>;

/// The entities an overlap found, in its order.
pub fn entities(found: Vec<collide::Overlap>) -> Vec<Entity> {
    found.into_iter().map(|o| o.entity).collect()
}

/// A check that must fail, and fail for the reason named.
pub fn refused<T: std::fmt::Debug>(result: Result<T, String>, because: &str) {
    match result {
        Ok(found) => panic!("the seeded failure passed: {found:?}"),
        Err(why) => {
            eprintln!("refused: {why}");
            assert!(
                why.contains(because),
                "the seeded failure was refused for another reason: {why}"
            )
        }
    }
}

/// A grid of two-unit cells.
pub struct Two;
impl Grid for Two {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
}

/// Holds the key that reads the crate's counted work.
pub struct Meter(pub EngineKey);
impl Capability for Meter {
    fn name(&self) -> &'static str {
        "collide-test-meter"
    }
    fn checkpoint(&self) -> Box<dyn Any> {
        Box::new(())
    }
    fn restore(&mut self, _: &dyn Any) {}
    fn save(&self, _: &mut data::Writer) {}
    fn load(&mut self, _: &mut data::Reader) -> Result<(), data::DecodeError> {
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Bytes(0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn registration() -> Registration {
    collide::register::<Two>(Registration::new()).capability(None, |key| Box::new(Meter(key)))
}

pub fn work(w: &World) -> collide::Work {
    collide::work(w, &w.capability::<Meter>().0)
}

pub fn reset_work(w: &World) {
    collide::reset_work(w, &w.capability::<Meter>().0);
}

/// A generator of numbers that a seed fixes: SplitMix64.
pub struct Rng(pub u64);
impl Rng {
    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// A number in `[lo, hi)`.
    pub fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.bits() >> 40) as f32 / 16_777_216.0)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.bits() % n
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.f(0.0, 1.0) < p
    }
    pub fn v(&mut self, lo: f32, hi: f32) -> Vec3 {
        Vec3::new(self.f(lo, hi), self.f(lo, hi), self.f(lo, hi))
    }
    /// A rotation uniform over all rotations.
    pub fn turn(&mut self) -> Quat {
        let u1 = self.f(0.0, 1.0);
        let (s2, c2) = math::sin_cos(self.f(0.0, std::f32::consts::TAU));
        let (s3, c3) = math::sin_cos(self.f(0.0, std::f32::consts::TAU));
        let (a, b) = (math::sqrt(1.0 - u1), math::sqrt(u1));
        Quat {
            x: a * s2,
            y: a * c2,
            z: b * s3,
            w: b * c3,
        }
        .normalize()
    }
    /// A shape of `size` about, of the kind given (0 a sphere, 1 a capsule, 2 a
    /// box).
    pub fn shape(&mut self, kind: u64, size: f32) -> Shape {
        match kind {
            0 => Shape::Sphere {
                radius: size * self.f(0.1, 1.0),
            },
            1 => Shape::Capsule {
                radius: size * self.f(0.1, 0.8),
                half_height: size * self.f(0.0, 1.2),
            },
            _ => Shape::Box {
                half: self.v(0.05, 1.0) * size,
            },
        }
    }
    /// A pose about `center`, within `spread`, turned, and scaled the same on
    /// every axis or, for a box, by axis.
    pub fn pose(&mut self, center: Vec3, spread: f32, boxed: bool) -> Pose {
        let scale = match boxed && self.chance(0.5) {
            true => self.v(0.5, 2.0),
            false => Vec3::splat(self.f(0.5, 2.0)),
        };
        Pose {
            translation: center + self.v(-spread, spread),
            rotation: self.turn(),
            scale,
        }
    }
}

/// A collider at random: of a random kind, size, offset, layers, and a sensor
/// one time in eight.
pub fn collider(rng: &mut Rng, size: f32) -> Collider {
    let kind = rng.below(3);
    let mut c = Collider::new(rng.shape(kind, size));
    if rng.chance(0.3) {
        c = c.at(rng.v(-0.5, 0.5) * size);
    }
    c.on = 1 << rng.below(3);
    c.touches = (rng.bits() as u32) | 1;
    c.sensor = rng.chance(0.125);
    c
}
