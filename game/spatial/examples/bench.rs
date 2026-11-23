//! Times the index beside a brute scan, in a release build on this machine (no
//! bar): `cargo run --release --manifest-path game/Cargo.toml -p exact-game-spatial
//! --example bench`.
//!
//! The world is a plane of boxes, one in each cell of two units, each a quarter
//! unit in half extent; queries are about random points of it, one at a time
//! into a kept list and batched into kept lists. Each reading is the median of
//! five runs. A last line times a crowded cell: 2,000 points in one cell, each
//! asking for its 16 nearest, in one batch. Then each of the index's cells is
//! printed beside the readings kept in `kept/readings.txt`, marked where it is
//! more than a tenth slower than the base's or the last lane's.

use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_spatial::{
    self as spatial, Aabb, Extent, Filter, Grid, Nearest, RayRequest, Within,
};
use std::time::Instant;
#[path = "kept/readings.rs"]
mod readings;

struct Two;

impl Grid for Two {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 8;
}

struct Plane;

impl Game for Plane {
    type Args = u32;
    fn registration() -> Registration {
        spatial::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, n: &u32) {
        let width = side(*n);
        for i in 0..*n {
            let at = place(i, width, 0);
            let pose = Transform(Pose {
                translation: at,
                ..Pose::IDENTITY
            });
            w.spawn((
                pose,
                Extent {
                    half: Vec3::splat(0.25),
                },
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

fn side(n: u32) -> u32 {
    (n as f64).sqrt().ceil() as u32
}

fn place(i: u32, width: u32, moved: u32) -> Vec3 {
    let (x, y) = ((i % width) as f32, (i / width) as f32);
    let wiggle = 0.6 + 0.3 * (i % 3) as f32;
    Vec3::new(
        (x + moved as f32 * 3.0) % width as f32 * 2.0 + wiggle,
        y * 2.0 + wiggle,
        1.0,
    )
}

/// A deterministic source of numbers (SplitMix64).
struct Rng(u64);

impl Rng {
    fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.bits() >> 40) as f32 / 16_777_216.0)
    }
}

/// The median of five runs of `f`, in milliseconds.
fn median(mut f: impl FnMut()) -> f64 {
    let mut runs: Vec<f64> = (0..5)
        .map(|_| {
            let start = Instant::now();
            f();
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[2]
}

const QUERIES: usize = 10_000;

/// Times for one size: the refresh after 1 % moved, 10,000 `within` of radius two
/// cells one by one and batched, 10,000 rays of ten cells, and the same queries
/// asked of a scan of every box.
fn size(n: u32, brute: bool) -> [f64; 6] {
    let width = side(n);
    let mut sim = Sim::new::<Plane>(n, 1, Identity::default()).unwrap();
    sim.edit(|w| {
        spatial::of(w);
    });
    let mut rng = Rng(u64::from(n));
    let extent = width as f32 * 2.0;
    let point = |rng: &mut Rng| Vec3::new(rng.range(0.0, extent), rng.range(0.0, extent), 1.0);
    let within: Vec<Within> = (0..QUERIES)
        .map(|_| Within {
            center: point(&mut rng),
            radius: 4.0,
            filter: Filter::ALL,
        })
        .collect();
    let rays: Vec<RayRequest> = (0..QUERIES)
        .map(|_| {
            let a = rng.range(0.0, std::f32::consts::TAU);
            let direction = Vec3::new(
                exact_game_core::math::cos(a),
                exact_game_core::math::sin(a),
                0.0,
            );
            RayRequest {
                origin: point(&mut rng),
                direction,
                max: Some(20.0),
                filter: Filter::ALL,
            }
        })
        .collect();

    let movers: Vec<Entity> = sim.edit(|w| {
        let all: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
        all.into_iter().step_by(100).collect()
    });
    let mut runs: Vec<f64> = (1..=5)
        .map(|moved| {
            sim.edit(|w| {
                for e in &movers {
                    w.require_mut::<Transform>(*e).0.translation = place(e.index, width, moved);
                }
            });
            sim.edit(|w| {
                let start = Instant::now();
                spatial::of(w);
                start.elapsed().as_secs_f64() * 1e3
            })
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    let refresh = runs[2];

    let (one, batched, ray) = sim.edit(|w| {
        let view = spatial::of(w);
        let (mut kept, mut hits) = (Vec::new(), Vec::new());
        let one = median(|| {
            for q in &within {
                kept.clear();
                view.within_into(q.center, q.radius, q.filter, &mut kept);
                std::hint::black_box(&kept);
            }
        });
        let mut out = vec![Vec::new(); QUERIES];
        let batched = median(|| view.within_each(&within, &mut out));
        let ray = median(|| {
            for q in &rays {
                hits.clear();
                view.ray_into(q.origin, q.direction, q.max, q.filter, &mut hits);
                std::hint::black_box(&hits);
            }
        });
        (one, batched, ray)
    });
    let (mut brute_within, mut brute_ray) = (f64::NAN, f64::NAN);
    if brute {
        let boxes: Vec<(Entity, Aabb)> = sim.edit(|w| {
            let mut all = Vec::new();
            w.query::<(&WorldPose, &Extent)>()
                .for_each_entity(|e, (p, x)| {
                    all.push((e, Aabb::of(&p.0, None, x.half)));
                });
            all
        });
        brute_within = median(|| {
            for q in &within {
                let r2 = f64::from(q.radius) * f64::from(q.radius);
                let found: Vec<Entity> = boxes
                    .iter()
                    .filter(|(_, b)| gaps(b, q.center).iter().map(|g| g.0 * g.0).sum::<f64>() <= r2)
                    .map(|(e, _)| *e)
                    .collect();
                std::hint::black_box(found);
            }
        });
        brute_ray = median(|| {
            for q in &rays {
                let d = q.direction;
                let d = [d.x, d.y, d.z].map(f64::from);
                let mut hits: Vec<(f64, Entity)> = boxes
                    .iter()
                    .filter_map(|(e, b)| {
                        let (mut t0, mut t1) = (0.0f64, 20.0f64);
                        for (i, (_, lo, hi, o)) in gaps(b, q.origin).into_iter().enumerate() {
                            let (a, c) = ((lo - o) / d[i], (hi - o) / d[i]);
                            (t0, t1) = (t0.max(a.min(c)), t1.min(a.max(c)));
                        }
                        (t0 <= t1).then_some((t0, *e))
                    })
                    .collect();
                hits.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.index.cmp(&b.1.index)));
                std::hint::black_box(hits);
            }
        });
    }
    [refresh, one, batched, ray, brute_within, brute_ray]
}

/// Each axis of a box against a point, in `f64`: the gap from the point to the
/// box, the box's least and greatest coordinate, and the point's.
fn gaps(b: &Aabb, p: Vec3) -> [(f64, f64, f64, f64); 3] {
    let axis = |lo: f32, hi: f32, p: f32| {
        let (lo, hi, p) = (f64::from(lo), f64::from(hi), f64::from(p));
        ((lo - p).max(p - hi).max(0.0), lo, hi, p)
    };
    [
        axis(b.min.x, b.max.x, p.x),
        axis(b.min.y, b.max.y, p.y),
        axis(b.min.z, b.max.z, p.z),
    ]
}

/// 2,000 points in one cell, each asking for its 16 nearest in one batch.
struct Crowd;

impl Game for Crowd {
    type Args = ();
    fn registration() -> Registration {
        spatial::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        for i in 0..2_000u32 {
            let at = Vec3::new(
                0.1 + (i % 45) as f32 * 0.04,
                0.1 + (i / 45) as f32 * 0.04,
                1.0,
            );
            let pose = Transform(Pose {
                translation: at,
                ..Pose::IDENTITY
            });
            w.spawn((pose, Extent { half: Vec3::ZERO }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn crowded() -> f64 {
    let mut sim = Sim::new::<Crowd>((), 1, Identity::default()).unwrap();
    sim.edit(|w| {
        let points: Vec<Nearest> = w
            .query::<&WorldPose>()
            .iter()
            .map(|(_, p)| Nearest {
                point: p.0.translation,
                max: Some(4.0),
                k: 16,
                filter: Filter::ALL,
            })
            .collect();
        let view = spatial::of(w);
        let mut out = vec![Vec::new(); points.len()];
        median(|| view.nearest_each(&points, &mut out))
    })
}

fn main() {
    println!("| entities | refresh, 1 % moved (ms) | 10,000 within (ms) | batched (ms) | 10,000 rays (ms) | scan: within (ms) | scan: rays (ms) |");
    println!("|---:|---:|---:|---:|---:|---:|---:|");
    let mut cells = Vec::new();
    for n in [250, 1_000, 4_000, 16_000, 64_000] {
        let t = size(n, true);
        println!(
            "| {n} | {:.3} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} |",
            t[0], t[1], t[2], t[3], t[4], t[5]
        );
        for (name, ms) in ["refresh", "within", "batched", "ray"].iter().zip(t) {
            cells.push((format!("bench,{n},{name}"), ms));
        }
    }
    let crowd = crowded();
    println!("\n2,000 in one cell, each asking for its 16 nearest, batched: {crowd:.2} ms");
    cells.push(("bench,crowded".to_string(), crowd));
    println!("\n{}", readings::header());
    for (cell, ms) in cells {
        println!("{}", readings::beside(&cell, ms));
    }
}
