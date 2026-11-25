//! The acceptance check of the kinematic tier:
//! `cargo test --manifest-path game/Cargo.toml -p exact-game-physics-kinematic`.
//!
//! 5. `triggers`: each pair's `Began` and `Ended` exactly once, in order, across
//!    a load, a rollback and a fork; and an update's work follows what moved;
//!    `pairs`: a pair ends when both its entities go, an update writes once
//!    within its bound, a fork reports its own world, and two sensors touch.
//! 6. `walking`: the character's behaviours against hand-computed positions;
//!    with 7, what a walk costs, and 9, that sensors and other layers do not
//!    stop it; `limits`: it is never left inside, holds to a plane and walks to
//!    its limits; `skin`: it keeps its skin, and far from the origin a position
//!    is checked as stored.
//! 8. `digest`: two runs of a fixed script hash alike at every tick, its digest
//!    is pinned, and a run restored at tick 300 continues to it.
//!
//! And for LLP 1183.008.010: `paged`, the pairs in pages, their cost at two
//! sizes; `bodies`, characters that block one another and walk in entity
//! order; `ground`, a walk over a heightfield; `riding`, ground that carries.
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

mod bodies;
mod carry;
mod digest;
mod ground;
mod limits;
mod offsets;
mod paged;
mod pairs;
mod riding;
mod skin;
mod sources;
mod triggers;
mod walking;

use exact_game_collide as collide;
use exact_game_core::engine::EngineKey;
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, Limits};
use exact_game_spatial::Grid;
use std::any::Any;

pub type Check = Result<(), String>;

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

pub fn text(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

pub struct Two;
impl Grid for Two {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
}

pub struct Few;
impl Limits for Few {
    const PAIRS: usize = 64;
    const BODIES: bool = true;
}

/// Holds the key that reads the crates' counted work.
pub struct Meter(pub EngineKey);
impl Capability for Meter {
    fn name(&self) -> &'static str {
        "kinematic-test-meter"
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

pub fn registration<L: Limits>() -> Registration {
    let r = collide::register::<Two>(Registration::new());
    kinematic::register::<L>(r).capability(None, |key| Box::new(Meter(key)))
}

pub fn work(w: &World) -> (kinematic::Work, collide::Work) {
    let key = &w.capability::<Meter>().0;
    (kinematic::work(w, key), collide::work(w, key))
}

pub fn reset_work(w: &World) {
    let key = &w.capability::<Meter>().0;
    kinematic::reset_work(w, key);
    collide::reset_work(w, key);
}

pub fn inject(sim: &mut Sim, seeds: &[kinematic::Seed], collide_seeds: &[collide::Seed]) {
    #[cfg(debug_assertions)]
    sim.edit(|w| {
        seeds.iter().for_each(|s| kinematic::inject(w, *s));
        collide_seeds.iter().for_each(|s| collide::inject(w, *s));
    });
    #[cfg(not(debug_assertions))]
    let _ = (sim, seeds, collide_seeds);
}
