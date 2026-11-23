//! A `nearest` request takes the exact distance of what its `f32` distance
//! cannot refuse, not of every entry it walks: at most twice `k` and the cells
//! it reaches, at 1,000 and 64,000 entities, one to a cell and sixteen to a
//! cell (LLP 1177.010 W10).

use super::*;

/// A lattice of `n` points, one to a cell or sixteen to a cell, a few
/// hundredths of a unit apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Packed {
    pub n: u32,
    pub per: u32,
}

struct Lattice;
impl Game for Lattice {
    type Args = Packed;
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, args: &Packed) {
        let width = ((args.n / args.per) as f64).sqrt().ceil() as u32;
        for i in 0..args.n {
            let cell = i / args.per;
            let (x, y) = ((cell % width) as f32 * CELL, (cell / width) as f32 * CELL);
            let j = i % args.per;
            let at = Vec3::new(
                x + 0.4 + (j % 4) as f32 * 0.3,
                y + 0.4 + (j / 4) as f32 * 0.3,
                1.0,
            );
            let pose = Pose {
                translation: at,
                ..Pose::IDENTITY
            };
            w.spawn((
                Transform(pose),
                Extent {
                    half: Vec3::splat(0.02),
                },
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Packed) {}
}

/// 200 requests for the 8 nearest within 4 units of points about the
/// lattice's middle, one by one and in a batch. The bound, stated before the
/// run: exact distances at most 2 (k + cells reached) for the requests
/// together, and every answer the scan's.
fn exact(n: u32, per: u32, seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Lattice>(Packed { n, per }, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| {
        let all = boxes(w);
        let mut rng = Rng(n as u64 + per as u64);
        let middle = all[all.len() / 2].1.min;
        let points: Vec<Vec3> = (0..200)
            .map(|_| middle + Vec3::new(rng.range(-6.0, 6.0), rng.range(-6.0, 6.0), 0.0))
            .collect();
        let requests: Vec<_> = points
            .iter()
            .map(|&point| spatial::Nearest {
                point,
                max: Some(4.0),
                k: 8,
                filter: Filter::ALL,
            })
            .collect();
        for batch in [false, true] {
            spatial::of(w);
            meter::reset_work(w);
            let view = spatial::of(w);
            let mut out = vec![Vec::new(); requests.len()];
            match batch {
                true => view.nearest_each(&requests, &mut out),
                false => {
                    for (q, out) in requests.iter().zip(&mut out) {
                        view.nearest_into(q.point, q.max, q.k, q.filter, out);
                    }
                }
            }
            let work = meter::work(w);
            for (q, found) in requests.iter().zip(&out) {
                let want = brute_nearest(&all, q.point, q.max, q.k, &Made::ALL);
                ensure!(same_near(found, &want), "nearest found {found:?}, not {want:?}");
            }
            let bound = 2 * (8 * requests.len() as u64 + work.cells);
            eprintln!(
                "{n} at {per} a cell, batch {batch}: {} exact of {} entries, {} cells, bound {bound}",
                work.exact, work.entries, work.cells
            );
            ensure!(
                !cfg!(debug_assertions) || work.exact <= bound,
                "{n} at {per} a cell took {} exact distances of {} entries walked, past {bound}",
                work.exact,
                work.entries
            );
        }
        Ok(())
    })
}

#[test]
fn a_nearest_request_takes_exact_distances_for_what_f32_cannot_refuse() {
    for n in [1_000, 64_000] {
        for per in [1, 16] {
            exact(n, per, &[]).unwrap();
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_exact_distance_an_entry_is_refused() {
    refused(exact(64_000, 16, &[Seed::ExactEach]), "exact distances");
}
