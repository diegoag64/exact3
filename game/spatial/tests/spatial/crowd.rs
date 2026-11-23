//! A crowded cell costs what changed (LLP 1177.010 W10): with 1,000 and 64,000
//! entities in one cell, or on the coarse list, taking ten out and putting them
//! elsewhere compares each with at most one node of a set for each bit of an
//! index, and moves no other.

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
/// index, and the leaf), and moving nothing; two cell edits each; ten rows read.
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
            !cfg!(debug_assertions) || counted && work.compared <= 20 * 33 && work.shifted == 0,
            "ten of {n} entities {what} leaving did {work:?}, past 20 cell edits, {} comparisons and no \
             index shifted",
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
        refused(crowded(n, false, &[Seed::Shifting]), "no index shifted");
        refused(crowded(n, true, &[Seed::Shifting]), "no index shifted");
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
