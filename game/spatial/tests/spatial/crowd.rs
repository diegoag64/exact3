//! A crowded cell costs what changed (LLP 1177.010 W10): with 1,000 and 64,000
//! entities in one cell, or on the coarse list, taking ten out and putting them
//! elsewhere compares each with at most one node of a set for each bit of an
//! index, and moves at most one other: the last entry of its run, into the gap
//! it leaves.

use super::*;

/// `entities` in one cell, as points; or, when `coarse`, as boxes too large for
/// the grid, each on the coarse list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Crowded {
    pub entities: u32,
    pub coarse: bool,
}

pub struct Crowd;

impl Game for Crowd {
    type Args = Crowded;
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, args: &Crowded) {
        let half = Vec3::splat(if args.coarse { 5.0 } else { 0.0 });
        for i in 0..args.entities {
            let at = Vec3::new(0.25 + (i % 97) as f32 * 0.015, 0.5, 0.5);
            let pose = Pose {
                translation: at,
                ..Pose::IDENTITY
            };
            w.spawn((Transform(pose), Extent { half }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Crowded) {}
}

/// The ten that leave: the first index, the last, and eight between.
fn leaving(n: u32) -> Vec<u32> {
    (0..10).map(|j| j * (n - 1) / 9).collect()
}

/// The bound, stated before the run: each of the ten leaves one set and joins
/// another, each edit comparing it with at most 33 nodes (one for each bit of an
/// index, and the leaf); each leaving moves at most one other entry, and each
/// joining none; two cell edits each; ten rows read.
fn crowded(n: u32, coarse: bool, seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Crowd>(
        Crowded {
            entities: n,
            coarse,
        },
        1,
        Identity::default(),
    )
    .map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| -> Check {
        spatial::of(w);
        let all: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
        for i in leaving(n) {
            let e = all[i as usize];
            match coarse {
                true => w.insert(e, Extent { half: Vec3::ZERO }),
                false => w.require_mut::<Transform>(e).0.translation += Vec3::new(4.0 * CELL, 0.0, 0.0),
            }
        }
        w.propagate();
        meter::reset_work(w);
        spatial::of(w);
        let work = meter::work(w);
        let what = if coarse { "on the coarse list" } else { "in one cell" };
        eprintln!("{n} entities {what}, ten leaving: {work:?}");
        let counted = work.rows == 10 && work.cell_edits == 20;
        ensure!(
            !cfg!(debug_assertions) || counted && work.compared <= 20 * 33 && work.shifted <= 10,
            "ten of {n} entities {what} leaving did {work:?}, past 20 cell edits, {} comparisons and \
             ten entries shifted",
            20 * 33
        );
        let found = spatial::of(w).within(Vec3::new(1.0, 0.5, 0.5), 1.0, Filter::ALL);
        let stayed = if coarse { n } else { n - 10 };
        ensure!(
            found.len() == stayed as usize,
            "{} of the {stayed} about the cell are found",
            found.len()
        );
        proven(w, &format!("after ten of {n} {what} left"))
    })
}

#[test]
fn a_crowded_cell_and_coarse_list_cost_what_changed() {
    for n in [1_000, 64_000] {
        crowded(n, false, &[]).unwrap();
        crowded(n, true, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_set_that_shifts_is_refused() {
    for n in [1_000, 64_000] {
        refused(crowded(n, false, &[Seed::Shifting]), "ten entries shifted");
        refused(crowded(n, true, &[Seed::Shifting]), "ten entries shifted");
    }
}

/// A crowded cell and coarse list through random churn: entities spawned into
/// them, despawned, moved out and back, and grown onto the coarse list and
/// shrunk off it; the sets the index keeps are those a rebuild makes after every
/// round.
fn churned(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Crowd>(
        Crowded {
            entities: 2_000,
            coarse: false,
        },
        1,
        Identity::default(),
    )
    .map_err(text)?;
    inject(&mut sim, seeds);
    let mut rng = Rng(4242);
    for round in 0..30 {
        sim.edit(|w| -> Check {
            for _ in 0..60 {
                let all: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
                let e = all[rng.below(all.len() as u64) as usize];
                match rng.below(5) {
                    0 => drop(w.despawn(e)),
                    1 => {
                        let at = Vec3::new(rng.range(0.0, 1.9), 0.5, 0.5);
                        let pose = Pose {
                            translation: at,
                            ..Pose::IDENTITY
                        };
                        w.spawn((Transform(pose), Extent { half: Vec3::ZERO }));
                    }
                    2 => w.require_mut::<Transform>(e).0.translation.x = rng.range(-4.0, 6.0),
                    3 => w.insert(
                        e,
                        Extent {
                            half: Vec3::splat(5.0),
                        },
                    ),
                    _ => w.insert(e, Extent { half: Vec3::ZERO }),
                }
            }
            w.propagate();
            let found = spatial::of(w).within(Vec3::new(1.0, 0.5, 0.5), 1.0, Filter::ALL);
            let brute = brute_within(&boxes(w), Vec3::new(1.0, 0.5, 0.5), 1.0, &Made::ALL);
            ensure!(
                found == brute,
                "after round {round}, the crowded cell holds {} of {}",
                found.len(),
                brute.len()
            );
            proven(w, &format!("after round {round} of churn"))
        })?;
    }
    Ok(())
}

#[test]
fn a_crowded_cell_holds_what_a_rebuild_holds_through_churn() {
    churned(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_crowded_cell_that_keeps_what_left_is_refused() {
    refused(churned(&[Seed::ChangedOnly]), "after round");
}

/// A `nearest` request in a crowded cell keeps only its `k` best (LLP 1177.010
/// W10). With `m` points in one cell and 16 requests from within it for their 8
/// nearest, asked as a batch and one at a time, the bound stated before the run
/// is: no selection holds more than 8 entries, and the entries the requests
/// visit are at most the cell's `m` occupants for each request, once each.
fn kept(m: u32, seeds: &[Seed]) -> Check {
    let args = Crowded {
        entities: m,
        coarse: false,
    };
    let mut sim = Sim::new::<Crowd>(args, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| -> Check {
        let all = boxes(w);
        let requests: Vec<spatial::Nearest> = (0..16)
            .map(|j| spatial::Nearest {
                point: Vec3::new(0.2 + j as f32 * 0.1, 0.5, 0.5),
                max: None,
                k: 8,
                filter: Filter::ALL,
            })
            .collect();
        spatial::of(w);
        meter::reset_work(w);
        let mut out = vec![Vec::new(); requests.len()];
        spatial::of(w).nearest_each(&requests, &mut out);
        let work = meter::work(w);
        eprintln!("16 nearest requests among {m} in one cell: {work:?}");
        ensure!(
            !cfg!(debug_assertions) || work.selected <= 8 && work.entries <= 16 * m as u64,
            "16 requests for the 8 nearest among {m} in one cell: a selection held {} entries \
             and they visited {}, past 8 and {}",
            work.selected,
            work.entries,
            16 * m
        );
        for (q, found) in requests.iter().zip(&out) {
            let expected = brute_nearest(&all, q.point, q.max, q.k, &Made::ALL);
            ensure!(
                same_near(found, &expected),
                "the 8 nearest {:?} among {m} in one cell are {found:?}, and a scan's {expected:?}",
                q.point
            );
            let mut one = Vec::new();
            spatial::of(w).nearest_into(q.point, q.max, q.k, q.filter, &mut one);
            ensure!(
                one == *found,
                "a request alone answered {one:?}, in a batch {found:?}"
            );
        }
        Ok(())
    })
}

#[test]
fn a_nearest_request_in_a_crowded_cell_keeps_only_its_best() {
    for m in [1_000, 8_000] {
        kept(m, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_selection_that_collects_before_it_cuts_is_refused() {
    for m in [1_000, 8_000] {
        refused(kept(m, &[Seed::CollectThenCut]), "a selection held");
    }
}

/// The crowded reading: 2,000 points in one cell, each asking for its 16
/// nearest in one batch. Each request visits the cell's 2,000 once, and holds 16.
#[test]
fn the_crowded_reading() {
    let args = Crowded {
        entities: 2_000,
        coarse: false,
    };
    let mut sim = Sim::new::<Crowd>(args, 1, Identity::default()).unwrap();
    sim.edit(|w| {
        let requests: Vec<spatial::Nearest> = w
            .query::<&WorldPose>()
            .iter()
            .map(|(_, p)| spatial::Nearest {
                point: p.0.translation,
                max: Some(4.0),
                k: 16,
                filter: Filter::ALL,
            })
            .collect();
        spatial::of(w);
        meter::reset_work(w);
        let mut out = vec![Vec::new(); requests.len()];
        let start = std::time::Instant::now();
        spatial::of(w).nearest_each(&requests, &mut out);
        let took = start.elapsed();
        let work = meter::work(w);
        eprintln!("2,000 in one cell, k = 16, batched: {took:?}, {work:?}");
        assert!(out.iter().all(|o| o.len() == 16));
        if cfg!(debug_assertions) {
            assert!(
                work.entries <= 2_000 * 2_000 && work.selected <= 16,
                "{work:?}"
            );
        }
    });
}

/// Two cells, the sparse one filled first: 3 points about (10, 0, 0) and 50
/// about the origin.
pub struct Two2;

impl Game for Two2 {
    type Args = ();
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        for i in 0..53 {
            let x = if i < 3 { 10.5 } else { 0.5 + i as f32 * 0.01 };
            let pose = Pose {
                translation: Vec3::new(x, 0.5, 0.5),
                ..Pose::IDENTITY
            };
            w.spawn((Transform(pose), Extent { half: Vec3::ZERO }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The readings that tell a developer a cell is crowded, the most entries a
/// cell holds and the least cell that holds as many, after a refresh: of the
/// build, 50 at the origin; after ten of those move to the sparse cell, 40
/// there still; after 27 more are taken off, 13 in each, so the origin's;
/// and after a write that moves nothing, the same.
fn crowding(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Two2>((), 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| -> Check {
        let all: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
        let read = |w: &mut World, step: &dyn Fn(&mut World)| {
            step(w);
            w.propagate();
            meter::reset_work(w);
            spatial::of(w);
            let work = meter::work(w);
            (work.crowded, work.crowded_cell)
        };
        let readings = [
            read(w, &|_| {}),
            read(w, &|w| {
                for e in &all[3..13] {
                    w.require_mut::<Transform>(*e).0.translation.x = 10.25;
                }
            }),
            read(w, &|w| {
                all[13..40].iter().for_each(|e| assert!(w.despawn(*e)))
            }),
            read(w, &|w| {
                let same = *w.require::<Transform>(all[40]);
                w.insert(all[40], same);
            }),
        ];
        let origin = Some([0; 3]);
        ensure!(
            !cfg!(debug_assertions)
                || readings == [(50, origin), (40, origin), (13, origin), (13, origin)],
            "the crowded readings were {readings:?}, not 50, 40, 13 and 13 at the origin's cell"
        );
        Ok(())
    })
}

#[test]
fn the_fullest_cell_is_read() {
    crowding(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_reading_of_the_last_cell_is_refused() {
    refused(crowding(&[Seed::CrowdedLast]), "the crowded readings");
}
