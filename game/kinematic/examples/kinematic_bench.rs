//! The cost of one `raycast`, one `sweep` and one `walk` among 64,000 static
//! colliders: the median of 30 batches of 100, each timed whole.
//! `cargo run --release --example kinematic_bench`.

use exact_game_collide::{self as collide, Cast, Collider, Filter, Ray, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, walk, Character, Limits};
use exact_game_spatial::Grid;
use std::time::Instant;

struct Cells;
impl Grid for Cells {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
}

struct Bound;
impl Limits for Bound {
    const PAIRS: usize = 64;
}

struct Tiles;
impl Game for Tiles {
    type Args = ();
    fn registration() -> Registration {
        kinematic::register::<Bound>(collide::register::<Cells>(Registration::new()))
    }
    fn setup(w: &mut World, _: &()) {
        let (n, side) = (64_000u32, 253u32);
        for i in 0..n {
            let at = Vec3::new((i % side) as f32 - 126.5, -0.5, (i / side) as f32 - 126.5);
            let pose = Pose {
                translation: at,
                ..Pose::IDENTITY
            };
            let half = Vec3::new(0.5, 0.5 + (i % 7) as f32 * 0.02, 0.5);
            w.spawn((Transform(pose), Collider::new(Shape::Box { half })));
        }
        let start = Pose {
            translation: Vec3::new(0.2, 1.2, 0.3),
            ..Pose::IDENTITY
        };
        w.spawn((Transform(start), Character::new(0.5, 2.0)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn median(sim: &mut Sim, what: &str, mut op: impl FnMut(&mut World, u32)) {
    let mut samples: Vec<f64> = (0..30)
        .map(|_| {
            sim.edit(|w| {
                let _ = collide::of(w);
                let began = Instant::now();
                for i in 0..100 {
                    op(w, i);
                }
                began.elapsed().as_secs_f64() * 1e6 / 100.0
            })
        })
        .collect();
    samples.sort_by(f64::total_cmp);
    println!(
        "{what:<8} {:8.2} µs (median of 30 batches of 100)",
        samples[15]
    );
}

fn main() {
    let mut sim = Sim::new::<Tiles>((), 1, Identity::default()).unwrap();
    sim.step(1);
    let e = sim.edit(|w| w.query::<&Character>().iter().map(|r| r.0).next().unwrap());
    median(&mut sim, "raycast", |w, i| {
        let ray = Ray {
            origin: Vec3::new(i as f32 * 0.01, 3.0, 0.4),
            direction: Vec3::new(1.0, -0.2, 0.7),
            max: 30.0,
            filter: Filter::ALL,
        };
        std::hint::black_box(collide::of(w).raycast(&ray));
    });
    median(&mut sim, "sweep", |w, i| {
        let cast = Cast {
            shape: Shape::Sphere { radius: 0.4 },
            pose: Pose {
                translation: Vec3::new(i as f32 * 0.01, 2.0, 0.4),
                ..Pose::IDENTITY
            },
            motion: Vec3::new(6.0, -2.0, 3.0),
            filter: Filter::ALL,
        };
        std::hint::black_box(collide::of(w).sweep(&cast));
    });
    median(&mut sim, "walk", |w, i| {
        let turn = if i % 50 < 25 { 0.05 } else { -0.05 };
        std::hint::black_box(walk(w, e, Vec3::new(turn, -0.1, 0.03)));
    });
}
