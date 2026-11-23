//! A walk meets a collider whose entity had a spatial offset before it: the
//! collider owns the entity's box, so the wall stops the character where collide
//! places it, not where the offset put its box.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, Check, Few, Meter};
use exact_game_collide::{self as collide, Collider, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, walk, Character};
use exact_game_spatial::{Extent, Grid, Offset};

/// A grid of two-unit cells that registers offsets.
pub struct TwoOffsets;
impl Grid for TwoOffsets {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
    const OFFSETS: bool = true;
}

/// A character at the origin and, at `x = 3`, an entity with an extent about
/// `(100, 0, 0)`.
pub struct Ahead;

impl Game for Ahead {
    type Args = ();
    fn registration() -> Registration {
        let r = collide::register::<TwoOffsets>(Registration::new());
        kinematic::register::<Few>(r).capability(None, |key| Box::new(Meter(key)))
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Transform(Pose::IDENTITY), Character::new(0.5, 2.0)));
        let at = Pose {
            translation: Vec3::new(3.0, 0.0, 0.0),
            ..Pose::IDENTITY
        };
        let off = Offset(Vec3::new(100.0, 0.0, 0.0));
        w.spawn((Transform(at), Extent { half: Vec3::ONE }, off));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The entity at `x = 3` is given a box collider of half extent one; a walk of
/// four along `x` stops at its face, less the character's radius and skin.
fn ahead(seeds: &[collide::Seed]) -> Check {
    let mut sim = Sim::new::<Ahead>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    inject(&mut sim, &[], seeds);
    sim.step(1);
    sim.edit(|w| {
        let walker = w
            .query::<&Character>()
            .iter()
            .map(|r| r.0)
            .next()
            .expect("one");
        let wall = w
            .query::<&Extent>()
            .iter()
            .map(|r| r.0)
            .next()
            .expect("one");
        w.insert(wall, Collider::new(Shape::Box { half: Vec3::ONE }));
        let walked = walk(w, walker, Vec3::new(4.0, 0.0, 0.0));
        let x = w.require::<Transform>(walker).0.translation.x;
        ensure!(
            walked.hit == Some(wall) && (x - 1.49).abs() < 0.02,
            "a walk of four toward the wall at 3 ended at {x}, hitting {:?}",
            walked.hit
        );
        Ok(())
    })
}

#[test]
fn a_walk_meets_a_collider_whose_entity_had_an_offset() {
    ahead(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_offset_kept_beside_the_wall_is_refused() {
    refused(ahead(&[collide::Seed::OffsetKept]), "a walk of four");
}
