//! Checks 3, 4 and 6: a tick sees its own write; after a rollback, a fork and a
//! load the answers are a continuous run's, and the refresh after a restore reads
//! the pages it replaced; an entity that leaves leaves the index, and an index
//! reused is found as its new entity only.

use super::work::{movers, place, K};
use super::*;

pub mod moving {
    use exact_game_core::Data;

    /// A lattice slot that moves every tick.
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    pub struct Mover(pub u32);

    exact_game_core::components! {
        saved: [Mover],
    }
}

use moving::Mover;

/// A lattice whose movers move every tick, and one of which is despawned and
/// spawned again, at the index it freed, every third tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Drifting {
    pub entities: u32,
    pub width: u32,
    pub scattered: bool,
    pub extent: bool,
}

impl Drifting {
    pub fn new(entities: u32, scattered: bool, extent: bool) -> Drifting {
        let width = (entities as f64).sqrt() as u32 * 8 / 5;
        Drifting {
            entities,
            width,
            scattered,
            extent,
        }
    }
    pub fn movers(&self) -> Vec<u32> {
        match self.scattered {
            true => movers(self.entities, K),
            false => (100..100 + K).collect(),
        }
    }
}

pub fn drift_setup(w: &mut World, d: &Drifting) {
    let moving = d.movers();
    for i in 0..d.entities {
        let e = w.spawn((Transform(Pose {
            translation: place(i, d.width, 0),
            ..Pose::IDENTITY
        }),));
        if d.extent {
            w.insert(
                e,
                Extent {
                    half: Vec3::splat(0.25),
                },
            );
        }
        if moving.contains(&i) {
            w.insert(e, Mover(i));
        }
    }
}

pub fn drift_tick(w: &mut World, d: &Drifting) {
    let t = w.tick().0 as u32;
    let all: Vec<(Entity, u32)> = w.query::<&Mover>().iter().map(|(e, m)| (e, m.0)).collect();
    for (e, slot) in &all {
        w.require_mut::<Transform>(*e).0.translation = place(*slot, d.width, (t + 1) % 5);
    }
    if t % 3 == 2 {
        let (e, slot) = all[0];
        w.despawn(e);
        let at = Transform(Pose {
            translation: place(slot, d.width, 2),
            ..Pose::IDENTITY
        });
        let e = w.spawn((at, Mover(slot)));
        if d.extent {
            w.insert(
                e,
                Extent {
                    half: Vec3::splat(0.25),
                },
            );
        }
    }
}

/// The game that asks in its tick, before it moves anything: so the index it
/// keeps lags the world's poses when a tick ends, and a checkpoint is taken then.
pub struct Asking;

impl Game for Asking {
    type Args = Drifting;
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new().list(moving::list()))
    }
    fn setup(w: &mut World, d: &Drifting) {
        drift_setup(w, d);
    }
    fn tick(w: &mut World, _: &Input, d: &Drifting) {
        let c = place(d.movers()[0], d.width, 1);
        let _ = spatial::of(w).within(c, 3.0 * CELL, Filter::ALL);
        let _ = spatial::of(w).ray_first(c, Vec3::X, Some(10.0), Filter::ALL);
        drift_tick(w, d);
    }
}

/// Every kind of answer about the movers' neighbourhoods, as numbers.
pub fn survey(w: &mut World, d: &Drifting) -> Vec<u64> {
    let mut out = Vec::new();
    let view = spatial::of(w);
    let entity = |out: &mut Vec<u64>, e: Entity| out.extend([e.index as u64, e.generation as u64]);
    for &slot in d.movers().iter().step_by(3) {
        let c = place(slot, d.width, 1);
        view.within(c, 3.0 * CELL, Filter::ALL)
            .into_iter()
            .for_each(|e| entity(&mut out, e));
        for near in view.nearest(c, None, 3, Filter::ALL) {
            entity(&mut out, near.entity);
            out.push(near.distance.to_bits() as u64);
        }
        for hit in view.ray(c, Vec3::new(1.0, 0.2, 0.0), Some(12.0 * CELL), Filter::ALL) {
            entity(&mut out, hit.entity);
            out.extend([hit.distance, hit.normal.x, hit.normal.y].map(|x| x.to_bits() as u64));
        }
        out.push(u64::MAX);
    }
    out
}

/// Check 3: a tick that moves a parentless entity sees its new world pose at
/// once (LLP 1183.005 P2); one that moves a parented entity finds it at its
/// last world pose until `propagate` runs, and at its new place afterwards.
fn sees_its_write(seeds: &[Seed]) -> Check {
    let d = Drifting::new(200, false, true);
    let mut sim = Sim::new::<Asking>(d, 5, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.step(2);
    sim.edit(|w| {
        let e = w.query::<&Mover>().iter().map(|r| r.0).next().unwrap();
        let old = w.require::<WorldPose>(e).0.translation;
        let new = old + Vec3::new(0.0, 40.0 * CELL, 0.0);
        let there = |w: &mut World, entity: Entity, at: Vec3| {
            spatial::of(w).within(at, 0.5, Filter::ALL).contains(&entity)
        };
        ensure!(
            there(w, e, old),
            "{e} is not found at {old:?} before it moves"
        );
        w.require_mut::<Transform>(e).0.translation = new;
        ensure!(
            there(w, e, new) && !there(w, e, old),
            "{e} moved without a parent, and it is not found at {new:?} and only there"
        );
        // Under a parent, WorldPose still follows the pose step.
        let parent = w.spawn(Transform(Pose::IDENTITY));
        let child_old = old + Vec3::new(10.0 * CELL, 0.0, 0.0);
        let child_new = child_old + Vec3::new(0.0, 40.0 * CELL, 0.0);
        let child = w.spawn((
            Transform(Pose {
                translation: child_old,
                ..Pose::IDENTITY
            }),
            Extent {
                half: Vec3::splat(0.25),
            },
        ));
        w.set_parent(child, Some(parent)).map_err(text)?;
        w.propagate();
        ensure!(
            there(w, child, child_old),
            "{child} is not found at {child_old:?} before it moves"
        );
        w.require_mut::<Transform>(child).0.translation = child_new;
        ensure!(
            there(w, child, child_old) && !there(w, child, child_new),
            "{child} moved before the pose step: it is found where its last world pose is not"
        );
        w.propagate();
        ensure!(
            there(w, child, child_new) && !there(w, child, child_old),
            "{child} moved and the pose step ran, and it is not found at {child_new:?} and only there"
        );
        Ok(())
    })
}

#[test]
fn a_tick_sees_its_own_write() {
    sees_its_write(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_answers_kept_from_before_the_write_are_refused() {
    refused(
        sees_its_write(&[Seed::RefreshOncePerTick]),
        "is not found at",
    );
}

/// Check 4: a run with a checkpoint, eight ticks and a restore answers as a
/// continuous run at every tick after it, and so does a fork and a load of it;
/// the proof holds after every step. The refresh after the restore reads at most
/// the rows of the pages the eight ticks wrote: those of the movers' rows, and of
/// the rows a despawn and a spawn changed, which are a mover's.
fn rollback(n: u32, scattered: bool, seeds: &[Seed]) -> Check {
    let d = Drifting::new(n, scattered, true);
    let mut a = Sim::new::<Asking>(d, 9, Identity::default()).map_err(text)?;
    let mut seen = vec![a.edit(|w| survey(w, &d))];
    for _ in 0..24 {
        a.step(1);
        seen.push(a.edit(|w| survey(w, &d)));
    }
    let mut b = Sim::new::<Asking>(d, 9, Identity::default()).map_err(text)?;
    inject(&mut b, seeds);
    b.hold_confirmation();
    b.step(6);
    let checkpoint = b.checkpoint();
    for t in 7..=14 {
        b.step(1);
        b.edit(|w| proven(w, &format!("at tick {t}, before the restore")))?;
    }
    b.restore(&checkpoint).map_err(text)?;
    let work = b.edit(|w| {
        meter::reset_work(w);
        spatial::of(w);
        meter::work(w)
    });
    let mut pages: Vec<u32> = d.movers().iter().map(|i| i / 512).collect();
    pages.dedup();
    let bound = pages.len() as u64 * 512;
    eprintln!("{n} entities, scattered {scattered}: the refresh after the restore {work:?}, bound {bound} rows");
    ensure!(
        work.rows <= bound && work.moved <= work.rows && work.rebuilds == 0,
        "the refresh after a restore at {n} entities did {work:?}, past the {bound} rows of the \
         {} pages the ticks wrote",
        pages.len()
    );
    let check = |sim: &mut Sim, what: &str| -> Check {
        let t = sim.tick().0 as usize;
        sim.edit(|w| proven(w, &format!("at tick {t} {what}")))?;
        let now = sim.edit(|w| survey(w, &d));
        ensure!(
            now == seen[t],
            "the answers at tick {t} {what} are not a continuous run's"
        );
        Ok(())
    };
    check(&mut b, "after the restore")?;
    for _ in 6..14 {
        b.step(1);
        check(&mut b, "after the restore")?;
    }
    // Forked and saved between ticks, where the index the tick asked lags the
    // pose step that ended it.
    b.step(1);
    let mut fork = b
        .fork(ForkBudget {
            ticks: 10,
            bytes: 0,
        })
        .map_err(text)?;
    let mut loaded = Sim::load::<Asking>(&b.save()).map_err(text)?;
    for _ in 15..24 {
        for (sim, what) in [
            (&mut b, "after the restore"),
            (&mut fork, "in a fork"),
            (&mut loaded, "after a load"),
        ] {
            check(sim, what)?;
            sim.step(1);
        }
    }
    Ok(())
}

#[test]
fn a_rollback_a_fork_and_a_load_answer_as_a_continuous_run() {
    rollback(1_000, false, &[]).unwrap();
    rollback(64_000, false, &[]).unwrap();
    rollback(64_000, true, &[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_restore_that_rebuilds_is_refused() {
    refused(
        rollback(1_000, false, &[Seed::RebuildOnRestore]),
        "past the 512 rows",
    );
    refused(
        rollback(64_000, false, &[Seed::RebuildOnRestore]),
        "past the 512 rows",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_index_kept_in_the_checkpoint_is_refused() {
    refused(
        rollback(1_000, false, &[Seed::CheckpointIndex]),
        "in a fork",
    );
}

/// The entities a box about the point finds.
fn found(w: &mut World, at: Vec3) -> Vec<Entity> {
    spatial::of(w).in_box(at - Vec3::splat(0.1), at + Vec3::splat(0.1), Filter::ALL)
}

/// Check 6: a despawned entity leaves the index, and the entity spawned at its
/// index is found as itself, with its own handle, at the same place and the same
/// box; so do an entity whose extent or whose pose is taken off, and the children
/// of a despawned parent.
fn leaves(seeds: &[Seed]) -> Check {
    let d = Drifting::new(200, false, true);
    let mut sim = Sim::new::<Asking>(d, 5, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| {
        let at = Vec3::new(-7.0, -9.0, 0.0);
        let posed = Transform(Pose {
            translation: at,
            ..Pose::IDENTITY
        });
        let extent = Extent {
            half: Vec3::splat(0.5),
        };
        let a = w.spawn((posed, extent));
        w.propagate();
        ensure!(found(w, at) == [a], "{a} is not found where it was spawned");
        w.despawn(a);
        ensure!(found(w, at).is_empty(), "a despawned {a} is still found");
        let b = w.spawn((posed, extent));
        w.propagate();
        ensure!(
            b.index == a.index && b != a,
            "the index of {a} was not reused"
        );
        ensure!(
            found(w, at) == [b],
            "the index of {a}, reused, is found as {:?}, not as {b}",
            found(w, at)
        );
        w.despawn(b);
        let c = w.spawn((posed, extent));
        w.propagate();
        ensure!(
            found(w, at) == [c],
            "an index reused between two asks is found as {:?}, not as {c}",
            found(w, at)
        );
        w.remove::<Extent>(c);
        ensure!(
            found(w, at).is_empty(),
            "{c} is found after its extent was taken off"
        );
        w.insert(c, extent);
        ensure!(
            found(w, at) == [c],
            "{c} is not found after its extent came back"
        );
        w.remove::<Transform>(c);
        w.propagate();
        ensure!(
            found(w, at).is_empty(),
            "{c} is found after its pose was taken off"
        );
        let parent = w.spawn((posed, extent));
        let child = w.spawn((Transform(Pose::IDENTITY), extent));
        w.set_parent(child, Some(parent)).map_err(text)?;
        w.propagate();
        ensure!(
            found(w, at) == [parent, child],
            "a parent and its child are not both found"
        );
        w.despawn(parent);
        ensure!(
            found(w, at).is_empty(),
            "the child of a despawned parent is still found"
        );
        proven(w, "after the despawns")
    })
}

#[test]
fn what_leaves_the_world_leaves_the_index() {
    leaves(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_refresh_blind_to_removals_is_refused() {
    refused(leaves(&[Seed::ChangedOnly]), "a despawned");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_entry_that_keeps_its_old_handle_is_refused() {
    refused(leaves(&[Seed::KeepsOldHandle]), "is found as");
}
