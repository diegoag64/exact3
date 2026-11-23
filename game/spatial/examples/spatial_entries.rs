//! What an entry visited costs: 10,000 fixed requests of each kind, single and
//! batched, at 1,000 and 64,000 entities spread one to a cell or clustered
//! sixteen to a cell, and the refresh after 1 % and every entity moved.
//!
//! `cargo run --release -p exact-game-spatial --example spatial_entries` runs
//! every reading five times and prints each cell's median beside the readings
//! kept in `kept/readings.txt` (the base's and the last lane's), marking a
//! cell more than a tenth slower than either. Run it first and last on a
//! change to this crate. A development build prints the entries and cells
//! each request kind visited, the denominators, which are the same in both.
//! Times include cell lookup and putting the answer in order.
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_spatial::{
    self as spatial, Extent, Filter, Grid, InBox, Nearest, RayRequest, Within,
};
use std::{hint::black_box, time::Instant};
#[path = "../tests/spatial/meter.rs"]
mod meter;
#[path = "kept/readings.rs"]
mod readings;

struct Two;
impl Grid for Two {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 8;
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Args {
    n: u32,
    clustered: bool,
}
fn point(i: u32, args: Args) -> Vec3 {
    let per = if args.clustered { 16 } else { 1 };
    let width = ((args.n / per) as f64).sqrt().ceil() as u32;
    let cell = i / per;
    let (x, y) = ((cell % width) as f32 * 2.0, (cell / width) as f32 * 2.0);
    if args.clustered {
        Vec3::new(
            x + 0.4 + (i % 4) as f32 * 0.3,
            y + 0.4 + (i / 4 % 4) as f32 * 0.3,
            1.0,
        )
    } else {
        let wiggle = 0.6 + 0.3 * (i % 3) as f32;
        Vec3::new(x + wiggle, y + wiggle, 1.0)
    }
}
struct Field;
impl Game for Field {
    type Args = Args;
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, args: &Args) {
        for i in 0..args.n {
            w.spawn((
                Transform(Pose {
                    translation: point(i, *args),
                    ..Pose::IDENTITY
                }),
                Extent {
                    half: Vec3::splat(if args.clustered { 0.02 } else { 0.25 }),
                },
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Args) {}
}
/// Each cell's name, time in nanoseconds, and entries and cells visited.
type Row = (String, u128, u64, u64);

fn measure(args: Args, out: &mut Vec<Row>) {
    let mut sim = Sim::new::<Field>(args, 1, Identity::default()).unwrap();
    let mut rng = 1u64;
    let mut next = || {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        (rng >> 32) as u32
    };
    let centers: Vec<_> = (0..10_000)
        .map(|_| {
            let p = point(next() % args.n, args);
            p + Vec3::new(
                (next() % 1024) as f32 / 1024.0 - 0.5,
                (next() % 1024) as f32 / 1024.0 - 0.5,
                0.0,
            )
        })
        .collect();
    let balls: Vec<_> = centers
        .iter()
        .map(|&center| Within {
            center,
            radius: 4.0,
            filter: Filter::ALL,
        })
        .collect();
    let boxes: Vec<_> = centers
        .iter()
        .map(|&p| InBox {
            min: p - Vec3::splat(4.0),
            max: p + Vec3::splat(4.0),
            filter: Filter::ALL,
        })
        .collect();
    let near: Vec<_> = centers
        .iter()
        .map(|&point| Nearest {
            point,
            max: Some(4.0),
            k: 8,
            filter: Filter::ALL,
        })
        .collect();
    let rays: Vec<_> = centers
        .iter()
        .map(|&origin| RayRequest {
            origin,
            direction: Vec3::new(1.0, 0.3, 0.0),
            max: Some(20.0),
            filter: Filter::ALL,
        })
        .collect();
    sim.edit(|w| {
        spatial::of(w);
    });
    for batch in [false, true] {
        for kind in 0..4 {
            let (mut entities, mut nearest, mut hits) = (
                vec![Vec::new(); centers.len()],
                vec![Vec::new(); centers.len()],
                vec![Vec::new(); centers.len()],
            );
            let mut times = Vec::new();
            let mut counted = None;
            for pass in 0..4 {
                sim.edit(|w| {
                    meter::reset_work(w);
                    let view = spatial::of(w);
                    let start = Instant::now();
                    match (kind, batch) {
                        (0, true) => view.within_each(&balls, &mut entities),
                        (1, true) => view.in_box_each(&boxes, &mut entities),
                        (2, true) => view.nearest_each(&near, &mut nearest),
                        (3, true) => view.ray_each(&rays, &mut hits),
                        (0, false) => {
                            for (q, out) in balls.iter().zip(&mut entities) {
                                out.clear();
                                view.within_into(q.center, q.radius, q.filter, out);
                            }
                        }
                        (1, false) => {
                            for (q, out) in boxes.iter().zip(&mut entities) {
                                out.clear();
                                view.in_box_into(q.min, q.max, q.filter, out);
                            }
                        }
                        (2, false) => {
                            for (q, out) in near.iter().zip(&mut nearest) {
                                out.clear();
                                view.nearest_into(q.point, q.max, q.k, q.filter, out);
                            }
                        }
                        (3, false) => {
                            for (q, out) in rays.iter().zip(&mut hits) {
                                out.clear();
                                view.ray_into(q.origin, q.direction, q.max, q.filter, out);
                            }
                        }
                        _ => unreachable!(),
                    }
                    let ns = start.elapsed().as_nanos();
                    black_box((&entities, &nearest, &hits));
                    if pass > 0 {
                        times.push(ns);
                    }
                    if pass == 1 {
                        counted = Some(meter::work(w));
                    }
                });
            }
            times.sort_unstable();
            let count = counted.expect("a counted pass");
            let cell = format!(
                "{},{},{},{}",
                args.n,
                ["uniform", "clustered"][usize::from(args.clustered)],
                ["within", "in_box", "nearest", "ray"][kind],
                ["single", "batched"][usize::from(batch)],
            );
            out.push((cell, times[1], count.entries, count.cells));
        }
    }
    let all: Vec<_> = sim.edit(|w| w.query::<&Extent>().iter().map(|r| r.0).collect());
    // 1 % moved three cells over and back; every entity moved a hundredth of a
    // unit and back, as a game's movers do in a tick.
    for (step, by) in [(100, 6.0), (1, 0.01)] {
        let mut times = Vec::new();
        let mut rows = 0;
        for pass in 0..6 {
            sim.edit(|w| {
                for &e in all.iter().step_by(step) {
                    w.require_mut::<Transform>(e).0.translation.x +=
                        if pass % 2 == 0 { by } else { -by };
                }
                w.propagate();
            });
            sim.edit(|w| {
                meter::reset_work(w);
                let start = Instant::now();
                spatial::of(w);
                times.push(start.elapsed().as_nanos());
                rows = meter::work(w).rows;
            });
        }
        times.sort_unstable();
        let cell = format!(
            "refresh,{},{},{}%",
            args.n,
            ["uniform", "clustered"][usize::from(args.clustered)],
            100 / step,
        );
        out.push((cell, times[2], rows, 0));
    }
}
fn main() {
    let runs = if cfg!(debug_assertions) { 1 } else { 5 };
    let mut all: Vec<Vec<Row>> = Vec::new();
    for _ in 0..runs {
        let mut rows = Vec::new();
        for n in [1_000, 64_000] {
            for clustered in [false, true] {
                measure(Args { n, clustered }, &mut rows);
            }
        }
        all.push(rows);
    }
    if cfg!(debug_assertions) {
        println!("cell entries cells");
        for (cell, _, entries, cells) in &all[0] {
            println!("{cell} {entries} {cells}");
        }
        return;
    }
    println!("{}", readings::header());
    for (i, (cell, ..)) in all[0].iter().enumerate() {
        let mut ns: Vec<u128> = all.iter().map(|rows| rows[i].1).collect();
        ns.sort_unstable();
        println!("{}", readings::beside(cell, ns[runs / 2] as f64 / 1e6));
    }
}
