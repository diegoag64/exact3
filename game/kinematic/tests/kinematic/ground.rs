//! A walk over a heightfield (LLP 1183.008.010 H3): a character dropped at
//! points off the grid's lines stands where the surface its samples make puts
//! it, and one walking across a cell's diagonal stands on it at the end, by the
//! diagonal the heightfield states.

#[cfg(debug_assertions)]
use super::refused;
use super::{registration, text, Check, Few};
use exact_game_collide::{Heightfield, Seed, Source};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{walk_among, Character};

/// A slope rising a quarter in `x` and a half in `z`, with a saddle over the
/// cells `[4, 4]` to `[5, 5]`.
fn height([i, j]: [i32; 2]) -> f32 {
    let slope = 0.25 * i as f32 + 0.5 * j as f32;
    match (i, j) {
        (4..=5, 4..=5) => slope + 0.25 * (i - 4) as f32 * (j - 4) as f32,
        _ => slope,
    }
}

/// The surface's height and upward unit normal at `(x, z)`, by the stated
/// diagonal: from `[i, j]` to `[i + 1, j + 1]`.
fn surface(x: f32, z: f32) -> (f32, Vec3) {
    let (i, j) = (x.floor() as i32, z.floor() as i32);
    let (fx, fz) = (x - i as f32, z - j as f32);
    let h = |a, b| height([i + a, j + b]);
    let (dx, dz) = match fx >= fz {
        true => (h(1, 0) - h(0, 0), h(1, 1) - h(1, 0)),
        false => (h(1, 1) - h(0, 1), h(0, 1) - h(0, 0)),
    };
    (
        h(0, 0) + fx * dx + fz * dz,
        Vec3::new(-dx, 1.0, -dz).normalize_or_zero(),
    )
}

/// A slim character, so the place its foot touches stays in one triangle.
fn character() -> Character {
    Character::new(0.05, 0.4)
}

/// Where a standing character's centre is over `(x, z)`: its foot's ball a
/// radius and a skin from the surface along its normal.
fn standing(x: f32, z: f32) -> f32 {
    let c = character();
    let (y, n) = surface(x, z);
    y + (c.radius + c.skin) / n.y + c.height * 0.5 - c.radius
}

pub struct Field;
impl Game for Field {
    type Args = ();
    fn registration() -> Registration {
        registration::<Few>()
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Transform(Pose::IDENTITY),));
        let at = Pose {
            translation: Vec3::new(0.0, 30.0, 0.0),
            ..Pose::IDENTITY
        };
        w.spawn((Transform(at), character()));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

const OWNER: Entity = Entity {
    index: 0,
    generation: 0,
};
const ME: Entity = Entity {
    index: 1,
    generation: 0,
};

fn walk_on(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Field>((), 1, Identity::default()).map_err(text)?;
    let f: fn([i32; 2]) -> f32 = height;
    let hf = Heightfield::new(OWNER, 1, Vec3::ZERO, 1.0, [-8, -8], [8, 8], f).seeded(seeds);
    let sources: [&dyn Source; 1] = [&hf];
    sim.edit(|w| {
        for (x, z) in [
            (0.3, 0.7),
            (2.6, -3.2),
            (4.7, 4.25),
            (4.25, 4.7),
            (5.15, 4.6),
        ] {
            w.require_mut::<Transform>(ME).0.translation = Vec3::new(x, 30.0, z);
            let stood = walk_among(w, ME, Vec3::new(0.0, -40.0, 0.0), &sources);
            let at = w.require::<Transform>(ME).0.translation;
            let want = standing(x, z);
            ensure!(
                stood.grounded && stood.ground == Some(OWNER) && (at.y - want).abs() < 1e-3,
                "dropped at ({x}, {z}) it stood {stood:?} at height {}, not the surface's {want}",
                at.y
            );
        }
        // Across the saddle cell's diagonal, a twentieth a tick.
        w.require_mut::<Transform>(ME).0.translation = Vec3::new(4.2, 30.0, 4.5);
        walk_among(w, ME, Vec3::new(0.0, -40.0, 0.0), &sources);
        let mut last = None;
        for _ in 0..12 {
            last = Some(walk_among(w, ME, Vec3::new(0.05, -0.05, 0.0), &sources));
        }
        let at = w.require::<Transform>(ME).0.translation;
        let want = standing(at.x, at.z);
        let ended = last.expect("walked");
        ensure!(
            ended.grounded && at.x > 4.75 && (at.y - want).abs() < 2e-3,
            "walking across the diagonal it ended {ended:?} at {at:?}, not at the surface's \
             height {want}"
        );
        Ok(())
    })
}

#[test]
fn a_walk_stands_on_a_heightfield_off_the_grid_and_across_a_diagonal() {
    walk_on(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_the_other_diagonal_is_refused() {
    refused(walk_on(&[Seed::OtherDiagonal]), "not the surface's");
}
