//! What `advance` costs for each playing entity, and what one sample costs, of a clip,
//! of a blend and of a blend of rotations: medians of 30 runs, printed. No bar: run it
//! in release and read it.

mod common;

use common::{library, sim, Args, Scene};
use exact_game_clips::{sample, Blending, Clip, ClipId, Key, Kind, Library, Space, SpaceId};
use exact_game_core::math::{Quat, Vec3};
use std::hint::black_box;
use std::time::Instant;

/// The median of 30 timings of `run`, in nanoseconds.
fn median(mut run: impl FnMut()) -> f64 {
    let mut times: Vec<f64> = (0..30)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed().as_nanos() as f64
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[15]
}

#[test]
fn the_cost_of_advance_and_of_a_sample() {
    let n = 10_000;
    let (mut playing, mut none) = (
        sim(Args {
            scene: Scene::Rest,
            entities: n,
            playing: n,
            ..Args::default()
        }),
        sim(Args {
            scene: Scene::Rest,
            entities: n,
            playing: 0,
            ..Args::default()
        }),
    );
    let (all, rest) = (median(|| playing.step(1)), median(|| none.step(1)));
    let library = library();
    let clip = library.clip(ClipId::of("wave"));
    let samples = 1_000;
    let one = median(|| {
        for i in 0..samples {
            let s = sample(black_box(clip), i % 24, 0.5);
            black_box(s.get::<f32>("x"));
        }
    });
    // A blend of three clips: the plane at a point inside its first triangle.
    let blending = Blending::new(SpaceId::of("plane"), [0.3, 0.3]);
    let blend = median(|| {
        for i in 0..samples {
            let s = black_box(&blending).sample(&library, (i % 4) as f32 * 0.25);
            black_box(s.get::<f32>("x"));
        }
    });
    // Blends of rotations about three axes: on a line, and on a triangle.
    let names = ["a", "b", "c"];
    let clips = [Vec3::X, Vec3::Y, Vec3::Z]
        .iter()
        .zip(names)
        .map(|(axis, name)| {
            let q = Quat::from_axis_angle(Vec3::new(0.6, 0.0, 0.8), 0.7)
                * Quat::from_axis_angle(*axis, 1.3);
            let keys = vec![Key::linear(0, q)];
            Clip::build(name, 30)
                .channel("r", Kind::Rotation, keys)
                .finish()
                .unwrap()
        });
    let corners = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
    let points: Vec<_> = (0..3).map(|i| (corners[i], ClipId::of(names[i]))).collect();
    let spaces = vec![
        Space::line("two", &[(0.0, ClipId::of("a")), (1.0, ClipId::of("b"))]),
        Space::plane("three", &points, &[[0, 1, 2]]),
    ];
    let turns = Library::new(clips.collect(), spaces).unwrap();
    let [two, three] = [("two", [0.3, 0.0]), ("three", [0.3, 0.3])].map(|(space, param)| {
        let blending = Blending::new(SpaceId::of(space), param);
        median(|| {
            for i in 0..samples {
                let s = black_box(&blending).sample(&turns, (i % 4) as f32 * 0.25);
                black_box(s.get::<Quat>("r"));
            }
        })
    });
    println!(
        "advance: {:.1} ns a playing entity, {:.1} ns a finished one ({all:.0} and {rest:.0} ns \
         a tick of {n}); sample and read a number channel: {:.1} ns; a blend of three clips \
         sampled and read: {:.1} ns; a blend of rotations sampled and read: {:.1} ns of two, \
         {:.1} ns of three",
        all / n as f64,
        rest / n as f64,
        one / samples as f64,
        blend / samples as f64,
        two / samples as f64,
        three / samples as f64
    );
}
