//! The look store's deadlines follow change (LLP 1177.010 W10): a present that
//! changes one tracked look costs that look's rows and no more, at 100 looks and
//! at 800: each row's deadline read once and set once in the index, and nothing
//! left for a later present to replay. Once every tracked look is removed, the
//! index keeps storage for no more rows at 800 than at 100. Its seeded failures
//! (a keeper that rereads every row, one that leaves a batch for the next edit
//! to replay, and one that keeps its storage) are refused. It reads work
//! counters, so it is development-only.
#![cfg(debug_assertions)]

use exact_game_core::*;

/// A bell whose ring lasts `ticks`.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Bell {
    pub ticks: u32,
}

/// The ring, a track.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring(pub Track<f32>);

/// A look with no track, beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plain(pub u32);

components! {
    saved: [Bell],
    looks: [Plain],
    tracks: [Ring(0)],
}

/// The game; `SEED` names a seeded keeper.
pub struct Bells<const SEED: u8>;

impl<const SEED: u8> Game for Bells<SEED> {
    type Args = u32;
    fn registration() -> Registration {
        let registration = Registration::new().list(list());
        match SEED {
            1 => registration.seed_deadlines(DeadlineFault::RereadsEveryRow),
            2 => registration.seed_deadlines(DeadlineFault::ReplaysLastBatch),
            3 => registration.seed_deadlines(DeadlineFault::KeepsStorage),
            _ => registration,
        }
    }
    fn setup(w: &mut World, bells: &u32) {
        for ticks in 0..*bells {
            w.spawn(Bell { ticks });
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Bell>(w, |_, bell, out| {
            out.look(Plain(bell.ticks));
            out.look(Ring(Track {
                value: 0.0,
                target: 1.0,
                start: Tick(0),
                phase: Phase::ZERO,
                ticks: bell.ticks + 100,
                curve: Curve::EaseOut,
            }));
        });
    }
}

fn bell(index: u32) -> Entity {
    Entity {
        index,
        generation: 0,
    }
}

/// At each size, one bell's change costs its two rows and no more (the bound,
/// stated before the run: each row's deadline read once and its entry set once,
/// four in all, no fixed overhead and no replay of an earlier batch), and the
/// latest deadline follows it.
fn work_follows_change<const SEED: u8>() -> Result<(), String> {
    for bells in [100u32, 800] {
        let mut sim = Sim::new::<Bells<SEED>>(bells, 1, Identity::default()).unwrap();
        sim.present(&Settings::default());
        sim.present(&Settings::default());
        let first = sim.looks_until();
        if first != Some(Tick(u64::from(bells) + 99)) {
            return Err(format!("{bells} bells end at {first:?}"));
        }
        for (at, ticks) in [(0, 5_000), (1, 6_000)] {
            let before = sim.deadline_work();
            sim.edit(|w| w.require_mut::<Bell>(bell(at)).ticks = ticks);
            sim.present(&Settings::default());
            let work = sim.deadline_work() - before;
            if work > 4 {
                return Err(format!("one changed bell of {bells} cost {work}"));
            }
            if sim.looks_until() != Some(Tick(u64::from(ticks) + 100)) {
                return Err(format!("{bells} bells end at {:?}", sim.looks_until()));
            }
        }
    }
    Ok(())
}

#[test]
fn deadlines_cost_the_rows_a_present_changed_at_two_sizes() {
    work_follows_change::<0>().unwrap();
}

#[test]
fn seeded_deadlines_that_reread_every_row_are_refused() {
    let error = work_follows_change::<1>().expect_err("rereading every row was not refused");
    assert!(error.contains("one changed bell of 100 cost"), "{error}");
}

#[test]
fn seeded_a_batch_left_for_the_next_edit_to_replay_is_refused() {
    let error = work_follows_change::<2>().expect_err("a replayed batch was not refused");
    assert!(error.contains("one changed bell of 100 cost"), "{error}");
}

/// Every bell is removed, and a present that changes nothing follows: the index
/// keeps storage for at most 16 rows (the bound, stated before the run), at 100
/// bells and at 800.
fn storage_follows_removal<const SEED: u8>() -> Result<(), String> {
    for bells in [100u32, 800] {
        let mut sim = Sim::new::<Bells<SEED>>(bells, 1, Identity::default()).unwrap();
        sim.present(&Settings::default());
        sim.edit(|w| {
            for at in 0..bells {
                w.despawn(bell(at));
            }
        });
        sim.present(&Settings::default());
        sim.present(&Settings::default());
        let held = sim.deadline_storage();
        if held > 16 || sim.looks_until().is_some() {
            return Err(format!(
                "with {bells} bells removed, the deadlines hold storage for {held} rows and \
                 end at {:?}",
                sim.looks_until()
            ));
        }
    }
    Ok(())
}

#[test]
fn removed_deadlines_release_their_storage_at_two_sizes() {
    storage_follows_removal::<0>().unwrap();
}

#[test]
fn seeded_deadlines_that_keep_their_storage_are_refused() {
    let error = storage_follows_removal::<3>().expect_err("kept storage was not refused");
    assert!(error.contains("with 100 bells removed"), "{error}");
}
