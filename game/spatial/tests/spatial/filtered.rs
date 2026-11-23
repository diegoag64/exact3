//! A filter costs what it finds (LLP 1177.010 W10): with `F` entities on the
//! filter's layer among `N` in reach, a `within` walks at most `F` entries for
//! each cell or coarse list it reaches that holds them, however large `N`.
//!
//! The bound, stated before the run: eight requests, one at a time and as a
//! batch, each reach one cell, or the coarse list, that holds the entities; each
//! walks at most the five on layer 1 and one more (`entries <= 8 * (5 + 1)`),
//! and looks at no more runs than the three masks held (`runs <= 8 * 3`). The
//! world holds 1,000 or 64,000 in one cell, or all on the coarse list.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Mix {
    pub entities: u32,
    pub coarse: bool,
}

struct Mixed;
impl Game for Mixed {
    type Args = Mix;
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, args: &Mix) {
        let half = Vec3::splat(if args.coarse { 5.0 } else { 0.0 });
        for i in 0..args.entities {
            let layers = match i % (args.entities / 5) {
                0 => 1,
                n if n % 2 == 0 => 2,
                _ => 2 | 8,
            };
            let at = Vec3::new(0.25 + (i % 97) as f32 * 0.015, 0.5, 0.5);
            w.spawn((
                Transform(Pose {
                    translation: at,
                    ..Pose::IDENTITY
                }),
                Extent { half },
                Layers(layers),
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Mix) {}
}

fn filtered(entities: u32, coarse: bool, seeds: &[Seed]) -> Check {
    let mut sim =
        Sim::new::<Mixed>(Mix { entities, coarse }, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| {
        spatial::of(w);
        for batch in [false, true] {
            let q = spatial::Within {
                center: Vec3::new(1.0, 0.5, 0.5),
                radius: 1.0,
                filter: Filter::layers(1 | 4),
            };
            let mut out = vec![Vec::new(); 8];
            meter::reset_work(w);
            let view = spatial::of(w);
            if batch {
                view.within_each(&[q; 8], &mut out);
            } else {
                for out in &mut out {
                    view.within_into(q.center, q.radius, q.filter, out);
                }
            }
            ensure!(
                out.iter().all(|o| o.len() == 5),
                "the filter found {:?} of the five on its layer",
                out.iter().map(Vec::len).collect::<Vec<_>>()
            );
            let work = meter::work(w);
            let (bound, runs) = (8 * (5 + 1), 8 * 3);
            eprintln!("{entities} on layers, coarse {coarse}, batch {batch}: {work:?}");
            ensure!(
                !cfg!(debug_assertions) || work.entries <= bound && work.runs <= runs,
                "a filter walked {} entries and {} runs among {entities}, past {bound} and {runs}",
                work.entries,
                work.runs
            );
        }
        proven(w, "with entities on layers")
    })
}

#[test]
fn a_filter_walks_only_what_it_names() {
    for n in [1_000, 64_000] {
        filtered(n, false, &[]).unwrap();
        filtered(n, true, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_walk_that_filters_after_visiting_is_refused() {
    for n in [1_000, 64_000] {
        refused(
            filtered(n, false, &[Seed::FilterAfterVisit]),
            "a filter walked",
        );
        refused(
            filtered(n, true, &[Seed::FilterAfterVisit]),
            "a filter walked",
        );
    }
}
