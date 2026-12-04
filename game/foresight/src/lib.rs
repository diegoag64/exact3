//! Single-threaded host-side foresight, butterfly divergence, retroactive tuning,
//! entity-carry rewind, retained-pose hitstop, and playable PNG moments
//! (LLP 1183.016).
//!
//! All rollouts run strictly between ticks on the simulation's owning thread
//! (`&mut Sim` / `&Checkpoint`) under explicit tick, fork-byte, page-copy, and
//! trace-sample budgets. Nothing calls `fork` inside `tick` (LLP 1183.003 T4)
//! and nothing shares `!Send` `Rc` storage across threads.
#![forbid(unsafe_code)]

pub mod carry;
pub mod hitstop;
pub mod moment;

pub use carry::{CarryEnvelope, ScrubWindow};
pub use hitstop::HitstopPoseTracker;
pub use moment::{
    decode_playable_png, encode_playable_png, inject_moment_into_png, MomentRefusal,
    PlayableMoment, CHUNK_TYPE, MAX_MOMENT_BYTES,
};

use exact_game_core::{Checkpoint, Entity, ForkBudget, InputEvent, Read, Sim, Tick, World};
use exact_game_math::Vec3;
use std::collections::BTreeMap;

/// Explicit resource bounds enforced across every foresight rollout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForesightBudget {
    pub branches: u32,
    pub horizon_ticks: u32,
    pub fork_bytes: u64,
    pub max_trace_samples: usize,
    pub max_pages_copied: u64,
}

impl Default for ForesightBudget {
    fn default() -> Self {
        Self {
            branches: 16,
            horizon_ticks: 90,
            fork_bytes: 2 * 1024 * 1024,
            max_trace_samples: 8192,
            max_pages_copied: 100_000,
        }
    }
}

/// One candidate input event applied during a foresight branch rollout.
#[derive(Clone, Debug, PartialEq)]
pub struct BranchInput {
    pub offset_tick: u32,
    pub event: InputEvent,
}

/// Sampled 3D position ribbon emitted for a host-side overlay pass (LLP 1183.008.021 L6).
#[derive(Clone, Debug, PartialEq)]
pub struct BranchTrace {
    pub branch_index: usize,
    pub samples: Vec<(Tick, Vec3)>,
    pub end_hash: u64,
    pub truncated: bool,
}

/// Result of a multi-branch precognition rollout.
#[derive(Clone, Debug)]
pub struct PrecognitionReport {
    pub branches: Vec<BranchTrace>,
    pub total_samples: usize,
    pub pages_copied: u64,
    pub truncated: bool,
}

/// Rolls out up to `budget.branches` candidate input schedules sequentially on
/// `&mut Sim` between ticks, sampling `sample_pos` each tick into host-side
/// trajectory ribbons. Leaves `sim` bit-unchanged.
pub fn rollout_branches(
    sim: &mut Sim,
    candidates: &[Vec<BranchInput>],
    budget: ForesightBudget,
    mut sample_pos: impl FnMut(&Read<'_>) -> Option<Vec3>,
) -> Result<PrecognitionReport, String> {
    let branch_cap = candidates.len().min(budget.branches as usize);
    let mut branches = Vec::with_capacity(branch_cap);
    let mut total_samples = 0usize;
    let mut pages_copied = 0u64;
    let mut any_truncated = candidates.len() > branch_cap;
    let fork_budget = ForkBudget {
        ticks: u64::from(budget.horizon_ticks) + 1,
        bytes: budget.fork_bytes,
    };

    for (branch_index, schedule) in candidates.iter().take(branch_cap).enumerate() {
        let mut child = sim
            .fork(fork_budget)
            .map_err(|e| format!("foresight fork refused: {e}"))?;
        let mut sorted = schedule.clone();
        sorted.sort_by_key(|b| b.offset_tick);
        let mut idx = 0usize;
        let mut samples = Vec::new();
        let mut branch_truncated = false;

        #[cfg(debug_assertions)]
        let before_pages = child.counters().pages_copied();
        #[cfg(not(debug_assertions))]
        let before_pages = 0u64;

        for step in 0..budget.horizon_ticks {
            if total_samples >= budget.max_trace_samples || pages_copied >= budget.max_pages_copied
            {
                branch_truncated = true;
                any_truncated = true;
                break;
            }
            while idx < sorted.len() && sorted[idx].offset_tick <= step {
                child
                    .input(sorted[idx].event.clone())
                    .map_err(|e| format!("foresight input refused: {e}"))?;
                idx += 1;
            }
            child.step(1);
            if let Some(pos) = sample_pos(&child.world()) {
                samples.push((child.tick(), pos));
                total_samples += 1;
            }
            #[cfg(debug_assertions)]
            {
                let copied_now = child.counters().pages_copied().saturating_sub(before_pages);
                if pages_copied.saturating_add(copied_now) > budget.max_pages_copied {
                    branch_truncated = true;
                    any_truncated = true;
                    break;
                }
            }
        }

        #[cfg(debug_assertions)]
        {
            pages_copied = pages_copied
                .saturating_add(child.counters().pages_copied().saturating_sub(before_pages));
        }
        let _ = before_pages;

        branches.push(BranchTrace {
            branch_index,
            samples,
            end_hash: child.hash(),
            truncated: branch_truncated,
        });
    }

    Ok(PrecognitionReport {
        branches,
        total_samples,
        pages_copied,
        truncated: any_truncated,
    })
}

/// Result of re-running a past input window under an edited parameter set
/// ("Retroactive Tuning").
#[derive(Clone, Debug, PartialEq)]
pub struct RetroactiveDiff {
    pub original_ribbon: Vec<(Tick, Vec3)>,
    pub tuned_ribbon: Vec<(Tick, Vec3)>,
    /// Earliest tick where the tuned world's state hash differed from the original.
    pub first_divergent_tick: Option<Tick>,
}

/// Replays `recorded_inputs` from `ancestor` twice: once unmodified and once
/// after applying `apply_tuning` via `Sim::edit`, returning both ribbons and the
/// exact tick where the two histories first diverged.
pub fn retroactive_rerun(
    ancestor: &Checkpoint,
    recorded_inputs: &[BranchInput],
    horizon_ticks: u32,
    mut apply_tuning: impl FnMut(&mut World),
    mut sample_pos: impl FnMut(&Read<'_>) -> Option<Vec3>,
) -> Result<RetroactiveDiff, String> {
    let mut sorted = recorded_inputs.to_vec();
    sorted.sort_by_key(|b| b.offset_tick);

    let mut orig = ancestor.open();
    let mut tuned = ancestor.open();
    tuned.edit(&mut apply_tuning);

    let mut original_ribbon = Vec::with_capacity(horizon_ticks as usize);
    let mut tuned_ribbon = Vec::with_capacity(horizon_ticks as usize);
    let mut first_divergent_tick = None;
    let mut idx = 0usize;

    for step in 0..horizon_ticks {
        while idx < sorted.len() && sorted[idx].offset_tick <= step {
            orig.input(sorted[idx].event.clone())
                .map_err(|e| format!("orig input refused: {e}"))?;
            tuned
                .input(sorted[idx].event.clone())
                .map_err(|e| format!("tuned input refused: {e}"))?;
            idx += 1;
        }
        orig.step(1);
        tuned.step(1);
        if first_divergent_tick.is_none() && orig.hash() != tuned.hash() {
            first_divergent_tick = Some(orig.tick());
        }
        if let Some(p) = sample_pos(&orig.world()) {
            original_ribbon.push((orig.tick(), p));
        }
        if let Some(p) = sample_pos(&tuned.world()) {
            tuned_ribbon.push((tuned.tick(), p));
        }
    }

    Ok(RetroactiveDiff {
        original_ribbon,
        tuned_ribbon,
        first_divergent_tick,
    })
}

/// Earliest tick where one entity's observed saved state differed between two
/// parallel forks ("Butterfly View").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityDivergence {
    pub entity: Entity,
    pub first_tick: Tick,
}

/// Steps two forks opened from `base` tick-by-tick over `horizon_ticks` —
/// applying `perturb_b` to branch B — and records each entity's earliest tick
/// where `observe_entity` returned different canonical values.
///
/// Compares actual observed values rather than page-pointer inequality so moving
/// physics bodies that copy pages on both branches never produce false positives.
pub fn butterfly_divergence<V: PartialEq>(
    base: &Checkpoint,
    horizon_ticks: u32,
    mut perturb_b: impl FnMut(&mut Sim),
    mut observe_entities: impl FnMut(&Read<'_>) -> Vec<(Entity, V)>,
) -> Vec<EntityDivergence> {
    let mut a = base.open();
    let mut b = base.open();
    perturb_b(&mut b);

    let mut first_diff: BTreeMap<Entity, Tick> = BTreeMap::new();
    for _ in 0..horizon_ticks {
        a.step(1);
        b.step(1);
        let tick = a.tick();
        if a.hash() == b.hash() {
            continue;
        }
        let obs_a = observe_entities(&a.world());
        let obs_b = observe_entities(&b.world());
        let mut map_b: BTreeMap<Entity, V> = obs_b.into_iter().collect();
        for (entity, val_a) in obs_a {
            if first_diff.contains_key(&entity) {
                continue;
            }
            match map_b.remove(&entity) {
                Some(val_b) if val_b == val_a => {}
                _ => {
                    first_diff.insert(entity, tick);
                }
            }
        }
        for (entity, _) in map_b {
            first_diff.entry(entity).or_insert(tick);
        }
    }

    let mut out: Vec<EntityDivergence> = first_diff
        .into_iter()
        .map(|(entity, first_tick)| EntityDivergence { entity, first_tick })
        .collect();
    out.sort_by_key(|d| (d.first_tick.0, d.entity));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_core::{components, Data, Game, Identity, Input, Registration};

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    struct Mover {
        x: f32,
        vx: f32,
    }
    components! { saved: [Mover] }

    struct LineGame;
    impl Game for LineGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            w.spawn(Mover { x: 0.0, vx: 1.0 });
            w.spawn(Mover { x: 10.0, vx: 2.0 });
        }
        fn tick(w: &mut World, _: &Input, _: &()) {
            let dt = w.dt();
            for (_, mut m) in w.query::<&mut Mover>().iter() {
                m.x += m.vx * dt;
            }
        }
    }

    #[test]
    fn butterfly_ignores_identical_moving_bodies_and_pinpoints_perturbed_entity() {
        let mut sim = Sim::new::<LineGame>((), 1, Identity::default()).unwrap();
        let ckpt = sim.checkpoint();
        let entities: Vec<Entity> = sim
            .world()
            .query::<&Mover>()
            .iter()
            .map(|(e, _)| e)
            .collect();
        assert_eq!(entities.len(), 2);
        let first_e = entities[0];

        // Both entities move every tick (so both copy pages on both branches!),
        // yet only first_e's velocity is perturbed in branch B.
        let diffs = butterfly_divergence(
            &ckpt,
            10,
            |b| {
                b.edit(|w| {
                    w.insert(first_e, Mover { x: 0.0, vx: 3.0 });
                });
            },
            |r| {
                r.query::<&Mover>()
                    .iter()
                    .map(|(e, m)| (e, m.x.to_bits()))
                    .collect()
            },
        );
        assert_eq!(
            diffs.len(),
            1,
            "unperturbed moving body must not report divergence"
        );
        assert_eq!(diffs[0].entity, first_e);
        assert_eq!(diffs[0].first_tick, Tick(1));
    }

    #[test]
    fn retroactive_rerun_tracks_tuned_trajectory_and_divergence_tick() {
        let mut sim = Sim::new::<LineGame>((), 1, Identity::default()).unwrap();
        let ckpt = sim.checkpoint();
        let first_e = sim.world().query::<&Mover>().iter().next().unwrap().0;

        let diff = retroactive_rerun(
            &ckpt,
            &[],
            12,
            |w| {
                w.insert(first_e, Mover { x: 0.0, vx: 5.0 });
            },
            |r| r.get::<Mover>(first_e).map(|m| Vec3::new(m.x, 0.0, 0.0)),
        )
        .unwrap();
        assert_eq!(diff.first_divergent_tick, Some(Tick(1)));
        assert!(
            diff.tuned_ribbon.last().unwrap().1.x > diff.original_ribbon.last().unwrap().1.x * 4.0
        );
    }

    #[test]
    fn rollout_enforces_sample_budget_and_preserves_parent_hash() {
        let mut sim = Sim::new::<LineGame>((), 1, Identity::default()).unwrap();
        let before = sim.hash();
        let budget = ForesightBudget {
            branches: 2,
            horizon_ticks: 20,
            max_trace_samples: 10,
            ..ForesightBudget::default()
        };
        let report = rollout_branches(&mut sim, &[vec![], vec![], vec![]], budget, |r| {
            r.query::<&Mover>()
                .iter()
                .next()
                .map(|(_, m)| Vec3::new(m.x, 0.0, 0.0))
        })
        .unwrap();
        assert!(report.truncated);
        assert_eq!(report.total_samples, 10);
        assert_eq!(sim.hash(), before);
    }
}
