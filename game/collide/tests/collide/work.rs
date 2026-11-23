//! Check 4: a raycast, an overlap and a sweep each test no more colliders than
//! the spatial index gives as candidates for their volume, and a number bounded
//! independently of the world: counted at 1,000 and 64,000 colliders on a
//! lattice whose spacing puts about ten in each request's volume.

#[cfg(debug_assertions)]
use super::refused;
use super::{registration, reset_work, work, Check};
use exact_game_collide::{self as collide, Cast, Collider, Filter, Probe, Ray, Seed, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;

/// The most colliders one request tests, at any size of world, stated before
/// the run: its volume holds about ten.
const BOUND: u64 = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Spread {
    pub colliders: u32,
}

pub struct Even;

/// A collider every two units on a cubic lattice centred on the origin.
pub fn lattice(w: &mut World, n: u32) {
    let side = (n as f64).cbrt().round() as u32;
    let half = side as f32;
    for i in 0..n {
        let at = Vec3::new(
            (i % side) as f32 * 2.0 - half,
            (i / side % side) as f32 * 2.0 - half,
            (i / (side * side)) as f32 * 2.0 - half,
        );
        let pose = Pose {
            translation: at,
            ..Pose::IDENTITY
        };
        let shape = match i % 2 {
            0 => Shape::Sphere { radius: 0.4 },
            _ => Shape::Box {
                half: Vec3::splat(0.35),
            },
        };
        w.spawn((Transform(pose), Collider::new(shape)));
    }
}

impl Game for Even {
    type Args = Spread;
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, s: &Spread) {
        lattice(w, s.colliders);
    }
    fn tick(_: &mut World, _: &Input, _: &Spread) {}
}

fn requests() -> (Ray, Probe, Cast) {
    let at = Vec3::new(0.3, 0.2, 0.1);
    let ray = Ray {
        origin: at,
        direction: Vec3::X,
        max: 18.0,
        filter: Filter::ALL,
    };
    let pose = Pose {
        translation: at,
        ..Pose::IDENTITY
    };
    let probe = Probe {
        shape: Shape::Sphere { radius: 2.2 },
        pose,
        filter: Filter::ALL,
    };
    let cast = Cast {
        shape: Shape::Sphere { radius: 0.3 },
        pose,
        motion: Vec3::new(0.0, 0.0, 14.0),
        filter: Filter::ALL,
    };
    (ray, probe, cast)
}

fn counted(n: u32, seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Even>(Spread { colliders: n }, 1, Identity::default())
        .map_err(|e| format!("{e:?}"))?;
    #[cfg(debug_assertions)]
    sim.edit(|w| seeds.iter().for_each(|s| collide::inject(w, *s)));
    #[cfg(not(debug_assertions))]
    let _ = seeds;
    sim.step(1);
    let (ray, probe, cast) = requests();
    sim.edit(|w| {
        let _ = collide::of(w);
        for (what, ask) in [
            ("raycast", 0),
            ("raycast_all", 1),
            ("overlap", 2),
            ("sweep", 3),
            ("sweep_all", 4),
        ] {
            reset_work(w);
            let view = collide::of(w);
            let found = match ask {
                0 => view.raycast(&ray).into_iter().count(),
                1 => view.raycast_all(&ray).len(),
                2 => view.overlap(&probe).len(),
                3 => view.sweep(&cast).into_iter().count(),
                _ => view.sweep_all(&cast).len(),
            };
            let done = work(w);
            eprintln!("{n} colliders, {what}: found {found}, {done:?}");
            ensure!(
                done.tested <= done.candidates && done.tested <= BOUND,
                "a {what} at {n} colliders tested {} colliders, past its {} candidates or \
                 the bound of {BOUND}",
                done.tested,
                done.candidates
            );
            ensure!(found > 0, "a {what} at {n} colliders found nothing");
        }
        Ok(())
    })
}

fn law(seeds: &[Seed]) -> Check {
    if !cfg!(debug_assertions) {
        return Ok(());
    }
    counted(1_000, seeds)?;
    counted(64_000, seeds)
}

#[test]
fn a_query_tests_what_is_near_it() {
    law(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_scan_is_refused() {
    refused(law(&[Seed::QueryScansAll]), "past its");
}
