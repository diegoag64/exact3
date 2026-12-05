//! Declarative feel traces and single-thread CoW parameter sweeps (LLP 1183.015 A7).
//!
//! Runs candidate edits sequentially on the owning thread via [`Sim::fork`],
//! sharing unchanged CoW pages without violating `Sim`'s `!Send` storage model.

use exact_game_core::{Checkpoint, ForkBudget, Read, Sim, Tick, World};
#[cfg(not(target_arch = "wasm32"))]
use exact_game_core::{FrozenSnapshot, Game};

/// Summary metrics extracted from a scalar probe sampled each tick.
#[derive(Clone, Debug, PartialEq)]
pub struct FeelTrace {
    pub samples: Vec<(Tick, f32)>,
    pub apex_value: f32,
    pub ticks_to_apex: u64,
    pub final_value: f32,
}

impl FeelTrace {
    /// Steps `sim` for `ticks` ticks, sampling `probe` after each tick.
    pub fn capture(sim: &mut Sim, ticks: u64, mut probe: impl FnMut(&Read<'_>) -> f32) -> Self {
        let start = sim.tick();
        let mut samples = Vec::with_capacity(ticks as usize);
        let mut apex_value = f32::NEG_INFINITY;
        let mut ticks_to_apex = 0_u64;
        for step_i in 1..=ticks {
            sim.step(1);
            let value = probe(&sim.world());
            if value > apex_value {
                apex_value = value;
                ticks_to_apex = step_i;
            }
            samples.push((Tick(start.0 + step_i), value));
        }
        let final_value = samples.last().map(|&(_, v)| v).unwrap_or(0.0);
        if samples.is_empty() {
            apex_value = 0.0;
        }
        Self {
            samples,
            apex_value,
            ticks_to_apex,
            final_value,
        }
    }
}

/// Target bounds for scoring a [`FeelTrace`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FeelTarget {
    pub apex_value: f32,
    pub ticks_to_apex: u64,
    pub apex_tolerance: f32,
    pub ticks_tolerance: u64,
}

impl FeelTarget {
    /// Non-negative error score (`0.0` is an exact hit).
    pub fn error(&self, trace: &FeelTrace) -> f32 {
        let da = (trace.apex_value - self.apex_value).abs();
        let dt = trace.ticks_to_apex.abs_diff(self.ticks_to_apex) as f32;
        da + dt * 0.1
    }

    pub fn satisfied(&self, trace: &FeelTrace) -> bool {
        (trace.apex_value - self.apex_value).abs() <= self.apex_tolerance
            && trace.ticks_to_apex.abs_diff(self.ticks_to_apex) <= self.ticks_tolerance
    }
}

/// Result for one swept parameter candidate.
#[derive(Clone, Debug)]
pub struct SweepOutcome<P> {
    pub param: P,
    pub trace: FeelTrace,
    pub error: f32,
    pub satisfied: bool,
    pub pages_copied: u64,
}

/// Evaluates `candidates` sequentially from `base` on the owning thread using CoW
/// [`Checkpoint::open`] / [`Sim::fork`], applying `apply_edit` before stepping
/// `horizon_ticks`. Returns outcomes sorted from lowest error to highest.
pub fn sweep_forks<P: Clone>(
    base: &Checkpoint,
    candidates: &[P],
    horizon_ticks: u64,
    budget: ForkBudget,
    target: FeelTarget,
    mut apply_edit: impl FnMut(&mut World, &P),
    mut probe: impl FnMut(&Read<'_>) -> f32,
) -> Result<Vec<SweepOutcome<P>>, String> {
    let mut parent = base.open();
    let mut results = Vec::with_capacity(candidates.len());

    for param in candidates {
        let mut child = parent
            .fork(budget)
            .map_err(|e| format!("fork refused: {e}"))?;
        child.edit(|w| apply_edit(w, param));
        #[cfg(debug_assertions)]
        let before_pages = child.counters().pages_copied();
        #[cfg(not(debug_assertions))]
        let before_pages = 0_u64;

        let trace = FeelTrace::capture(&mut child, horizon_ticks, &mut probe);

        #[cfg(debug_assertions)]
        let pages_copied = child.counters().pages_copied().saturating_sub(before_pages);
        #[cfg(not(debug_assertions))]
        let pages_copied = before_pages;

        let error = target.error(&trace);
        let satisfied = target.satisfied(&trace);
        results.push(SweepOutcome {
            param: param.clone(),
            trace,
            error,
            satisfied,
            pages_copied,
        });
    }

    results.sort_by(|a, b| a.error.total_cmp(&b.error));
    Ok(results)
}

/// Multi-core counterpart to [`sweep_forks`] over a `Send + Sync`
/// [`FrozenSnapshot`] (LLP 1183.018 F3).
///
/// Opens one local parent [`Sim`] per worker thread, forks each assigned
/// candidate under `budget`, and sorts deterministically by `(error, candidate_index)`.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
pub fn sweep_forks_parallel<G: Game, P: Clone + Send + Sync>(
    snapshot: &FrozenSnapshot,
    candidates: &[P],
    horizon_ticks: u64,
    budget: ForkBudget,
    target: FeelTarget,
    threads: usize,
    apply_edit: &(impl Fn(&mut World, &P) + Sync),
    probe: &(impl Fn(&Read<'_>) -> f32 + Sync),
) -> Result<Vec<SweepOutcome<P>>, String> {
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    type WorkerOutcomes<T> = Result<Vec<(usize, SweepOutcome<T>)>, String>;
    let worker_count = threads.max(1).min(candidates.len());
    let worker_results: Vec<WorkerOutcomes<P>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(worker_count);
        for worker_idx in 0..worker_count {
            handles.push(s.spawn(move || -> WorkerOutcomes<P> {
                let mut parent = snapshot
                    .open::<G>()
                    .map_err(|e| format!("sweep snapshot open refused: {e}"))?;
                let mut out = Vec::new();
                for idx in (worker_idx..candidates.len()).step_by(worker_count) {
                    let param = &candidates[idx];
                    let mut child = parent
                        .fork(budget)
                        .map_err(|e| format!("fork refused: {e}"))?;
                    child.edit(|w| apply_edit(w, param));
                    #[cfg(debug_assertions)]
                    let before_pages = child.counters().pages_copied();
                    #[cfg(not(debug_assertions))]
                    let before_pages = 0_u64;

                    let trace = FeelTrace::capture(&mut child, horizon_ticks, |r| probe(r));

                    #[cfg(debug_assertions)]
                    let pages_copied = child.counters().pages_copied().saturating_sub(before_pages);
                    #[cfg(not(debug_assertions))]
                    let pages_copied = before_pages;

                    let error = target.error(&trace);
                    let satisfied = target.satisfied(&trace);
                    out.push((
                        idx,
                        SweepOutcome {
                            param: param.clone(),
                            trace,
                            error,
                            satisfied,
                            pages_copied,
                        },
                    ));
                }
                Ok(out)
            }));
        }
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    let mut indexed = Vec::with_capacity(candidates.len());
    for res in worker_results {
        indexed.extend(res?);
    }
    indexed.sort_by(|(ia, a), (ib, b)| a.error.total_cmp(&b.error).then_with(|| ia.cmp(ib)));
    Ok(indexed.into_iter().map(|(_, outcome)| outcome).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_core::{components, Data, Game, Identity, Input, Registration};

    #[derive(Clone, Copy, PartialEq, Data)]
    struct Jumper {
        y: f32,
        vy: f32,
    }
    components! { saved: [Jumper] }

    struct JumpGame;
    impl Game for JumpGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            w.spawn(Jumper { y: 0.0, vy: 0.0 });
        }
        fn tick(w: &mut World, _: &Input, _: &()) {
            let dt = w.dt();
            for (_, mut j) in w.query::<&mut Jumper>().iter() {
                j.vy -= 9.8 * dt;
                j.y = (j.y + j.vy * dt).max(0.0);
                if j.y == 0.0 && j.vy < 0.0 {
                    j.vy = 0.0;
                }
            }
        }
    }

    #[test]
    fn single_thread_cow_sweep_finds_target_jump_apex() {
        let mut sim = Sim::new::<JumpGame>((), 7, Identity::default()).unwrap();
        let base_hash = sim.hash();
        let ckpt = sim.checkpoint();

        let candidates = [4.0_f32, 6.0, 8.0, 10.0, 12.0];
        // For vy = 8.0, g = 9.8: apex ~ 8^2 / (2*9.8) ~ 3.26m around tick ~48.
        let target = FeelTarget {
            apex_value: 3.2,
            ticks_to_apex: 48,
            apex_tolerance: 0.25,
            ticks_tolerance: 4,
        };
        let ranked = sweep_forks(
            &ckpt,
            &candidates,
            90,
            ForkBudget {
                ticks: 120,
                bytes: 1024 * 1024,
            },
            target,
            |w, &vy| {
                for (_, mut j) in w.query::<&mut Jumper>().iter() {
                    j.vy = vy;
                }
            },
            |r| {
                r.query::<&Jumper>()
                    .iter()
                    .next()
                    .map(|(_, j)| j.y)
                    .unwrap_or(0.0)
            },
        )
        .unwrap();

        assert_eq!(ranked[0].param, 8.0);
        assert!(ranked[0].satisfied);
        // Original simulation is untouched.
        assert_eq!(sim.hash(), base_hash);
    }

    #[test]
    fn parallel_sweep_matches_serial() {
        let mut sim = Sim::new::<JumpGame>((), 7, Identity::default()).unwrap();
        let ckpt = sim.checkpoint();
        let snap = sim.freeze();
        let candidates = [4.0_f32, 6.0, 8.0, 6.0, 10.0, 12.0, 8.0, 5.0];
        let target = FeelTarget {
            apex_value: 3.2,
            ticks_to_apex: 48,
            apex_tolerance: 0.25,
            ticks_tolerance: 4,
        };
        let budget = ForkBudget {
            ticks: 120,
            bytes: 1024 * 1024,
        };
        let serial = sweep_forks(
            &ckpt,
            &candidates,
            90,
            budget,
            target,
            |w, &vy| {
                for (_, mut j) in w.query::<&mut Jumper>().iter() {
                    j.vy = vy;
                }
            },
            |r| {
                r.query::<&Jumper>()
                    .iter()
                    .next()
                    .map(|(_, j)| j.y)
                    .unwrap_or(0.0)
            },
        )
        .unwrap();

        for threads in [1, 2, 4] {
            let parallel = sweep_forks_parallel::<JumpGame, f32>(
                &snap,
                &candidates,
                90,
                budget,
                target,
                threads,
                &|w, &vy| {
                    for (_, mut j) in w.query::<&mut Jumper>().iter() {
                        j.vy = vy;
                    }
                },
                &|r| {
                    r.query::<&Jumper>()
                        .iter()
                        .next()
                        .map(|(_, j)| j.y)
                        .unwrap_or(0.0)
                },
            )
            .unwrap();
            assert_eq!(parallel.len(), serial.len());
            for (p, s) in parallel.iter().zip(&serial) {
                assert_eq!(p.param, s.param);
                assert_eq!(p.trace, s.trace);
                assert_eq!(p.error, s.error);
                assert_eq!(p.satisfied, s.satisfied);
            }
        }
    }
}
