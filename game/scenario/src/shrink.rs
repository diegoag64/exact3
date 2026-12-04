//! Predicate-gated input-schedule shrinking over CoW forks (LLP 1183.015 A5;
//! LLP 1183.008.001 I3–I4).
//!
//! Operates on explicit `(Tick, InputEvent)` schedules re-executed from a
//! [`Checkpoint`] via [`Sim::fork`], preserving the observed failure predicate
//! (not the world hash) under a bounded evaluation budget.

use exact_game_core::{Checkpoint, ForkBudget, InputEvent, Sim, Tick};

/// One scheduled input event delivered at `tick`.
#[derive(Clone, Debug, PartialEq)]
pub struct ScheduledInput {
    pub tick: Tick,
    pub event: InputEvent,
}

/// Outcome of a bounded shrink search.
#[derive(Clone, Debug)]
pub struct ShrinkReport {
    pub original_ticks: u64,
    pub shrunk_ticks: u64,
    pub original_inputs: usize,
    pub shrunk_inputs: usize,
    pub evaluations: usize,
    pub budget_exhausted: bool,
    pub reduced_schedule: Vec<ScheduledInput>,
    pub failing_hash: u64,
}

/// Replays `schedule` from `parent` up to `horizon_ticks`, returning the earliest
/// offset tick (`1..=horizon_ticks`) where `predicate(&sim)` returns `true`, along
/// with its state hash.
fn first_failing_tick(
    parent: &mut Sim,
    schedule: &[ScheduledInput],
    horizon_ticks: u64,
    budget: ForkBudget,
    predicate: &mut impl FnMut(&Sim) -> bool,
) -> Result<Option<(u64, u64)>, String> {
    let mut sim = parent
        .fork(budget)
        .map_err(|e| format!("shrink fork refused: {e}"))?;
    let base_tick = sim.tick().0;
    let mut idx = 0;
    for step in 1..=horizon_ticks {
        let target_tick = base_tick + step - 1;
        while idx < schedule.len() && schedule[idx].tick.0 <= target_tick {
            sim.input(schedule[idx].event.clone())
                .map_err(|e| format!("shrink input refused: {e}"))?;
            idx += 1;
        }
        sim.step(1);
        if predicate(&sim) {
            return Ok(Some((step, sim.hash())));
        }
    }
    Ok(None)
}

/// Shrinks `schedule` and `horizon_ticks` from `base` while preserving `predicate(&sim) == true`.
///
/// Returns `Ok(None)` if the original schedule never triggers `predicate`.
pub fn shrink_schedule(
    base: &Checkpoint,
    schedule: &[ScheduledInput],
    horizon_ticks: u64,
    max_evaluations: usize,
    budget: ForkBudget,
    mut predicate: impl FnMut(&Sim) -> bool,
) -> Result<Option<ShrinkReport>, String> {
    let mut parent = base.open();
    let mut sorted = schedule.to_vec();
    sorted.sort_by_key(|s| s.tick.0);

    let mut evaluations = 1;
    let Some((earliest_step, mut failing_hash)) =
        first_failing_tick(&mut parent, &sorted, horizon_ticks, budget, &mut predicate)?
    else {
        return Ok(None);
    };

    let base_tick = parent.tick().0;
    let mut best_ticks = earliest_step;
    let mut best_schedule: Vec<ScheduledInput> = sorted
        .into_iter()
        .filter(|s| s.tick.0 < base_tick + best_ticks)
        .collect();
    let mut budget_exhausted = false;

    // Coarse-to-fine delta debugging: drop halves, then quarters, down to individual events.
    let mut granularity = 2_usize;
    while !best_schedule.is_empty() && evaluations < max_evaluations {
        let chunk = best_schedule.len().div_ceil(granularity);
        let mut improved = false;
        let mut i = 0;
        while i < best_schedule.len() {
            if evaluations >= max_evaluations {
                budget_exhausted = true;
                break;
            }
            let end = (i + chunk).min(best_schedule.len());
            let mut candidate = Vec::with_capacity(best_schedule.len() - (end - i));
            candidate.extend_from_slice(&best_schedule[..i]);
            candidate.extend_from_slice(&best_schedule[end..]);

            evaluations += 1;
            if let Some((step, hash)) =
                first_failing_tick(&mut parent, &candidate, best_ticks, budget, &mut predicate)?
            {
                best_ticks = step;
                failing_hash = hash;
                best_schedule = candidate
                    .into_iter()
                    .filter(|s| s.tick.0 < base_tick + best_ticks)
                    .collect();
                improved = true;
                break;
            }
            i = end;
        }
        if budget_exhausted {
            break;
        }
        if !improved {
            if granularity >= best_schedule.len() {
                break;
            }
            granularity = (granularity * 2).min(best_schedule.len());
        }
    }

    Ok(Some(ShrinkReport {
        original_ticks: horizon_ticks,
        shrunk_ticks: best_ticks,
        original_inputs: schedule.len(),
        shrunk_inputs: best_schedule.len(),
        evaluations,
        budget_exhausted,
        reduced_schedule: best_schedule,
        failing_hash,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_core::{
        components, Data, Game, Identity, Input, InputKind, Player, Registration, World,
    };

    #[derive(Clone, Copy, PartialEq, Data)]
    struct Counter {
        hits: u32,
        noise: u32,
    }
    components! { saved: [Counter] }

    struct ShrinkGame;
    impl Game for ShrinkGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            w.spawn(Counter { hits: 0, noise: 0 });
        }
        fn tick(w: &mut World, input: &Input, _: &()) {
            let p = input.player(Player(0));
            let boom = p.pressed("boom");
            let wiggle = p.pressed("wiggle");
            for (_, mut c) in w.query::<&mut Counter>().iter() {
                if boom {
                    c.hits += 1;
                }
                if wiggle {
                    c.noise += 1;
                }
            }
        }
    }

    fn press(tick: u64, name: &str) -> ScheduledInput {
        ScheduledInput {
            tick: Tick(tick),
            event: InputEvent {
                player: Player(0),
                at: Tick(tick),
                kind: InputKind::Pressed(name.into()),
            },
        }
    }

    #[test]
    fn shrinks_noisy_schedule_to_essential_inputs_and_earliest_tick() {
        let mut sim = Sim::new::<ShrinkGame>((), 1, Identity::default()).unwrap();
        let ckpt = sim.checkpoint();

        // 10 noisy inputs + 2 essential "boom" inputs causing failure (hits >= 2) at tick 16.
        let mut schedule = Vec::new();
        for t in [1, 2, 4, 6, 8, 9, 11, 13, 18, 22] {
            schedule.push(press(t, "wiggle"));
        }
        schedule.push(press(5, "boom"));
        schedule.push(press(15, "boom"));

        let report = shrink_schedule(
            &ckpt,
            &schedule,
            30,
            64,
            ForkBudget {
                ticks: 40,
                bytes: 1024 * 1024,
            },
            |s| {
                s.world()
                    .query::<&Counter>()
                    .iter()
                    .next()
                    .is_some_and(|(_, c)| c.hits >= 2)
            },
        )
        .unwrap()
        .expect("failure should be observed");

        assert_eq!(report.original_inputs, 12);
        assert_eq!(report.shrunk_inputs, 2);
        assert_eq!(report.shrunk_ticks, 16);
        assert!(!report.budget_exhausted);
    }
}
