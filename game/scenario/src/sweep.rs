//! Declarative feel traces and single-thread CoW parameter sweeps (LLP 1183.015 A7).
//!
//! Runs candidate edits sequentially on the owning thread via [`Sim::fork`],
//! sharing unchanged CoW pages without violating `Sim`'s `!Send` storage model.

use exact_game_core::{Checkpoint, ForkBudget, Read, Sim, Tick, World};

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
}
