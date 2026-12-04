//! Multi-core deterministic parity tests for `rollout_branches_parallel` (LLP 1183.018 F3).
#![forbid(unsafe_code)]

use exact_game_cairn::{Args, CairnGame, Piece};
use exact_game_core::{Identity, InputEvent, InputKind, Player, Sim, Tick, WorldPose};
use exact_game_foresight::{
    rollout_branches, rollout_branches_parallel, BranchInput, ForesightBudget,
};

fn press_at(offset_tick: u32, base_tick: u64, action: &str) -> BranchInput {
    BranchInput {
        offset_tick,
        event: InputEvent {
            player: Player(0),
            at: Tick(base_tick + u64::from(offset_tick)),
            kind: InputKind::Pressed(action.into()),
        },
    }
}

#[test]
fn parallel_rollout_matches_serial() {
    let id = Identity {
        logic: 0xCA18_0018,
        content: 0x0001,
    };
    let mut sim = Sim::new::<CairnGame>(Args::default(), 7, id).unwrap();
    sim.step(2);
    let base_tick = sim.tick().0;

    let mut candidates = Vec::new();
    for turns in 0..8u32 {
        let mut schedule = Vec::new();
        for t in 0..turns {
            schedule.push(press_at(
                t,
                base_tick,
                if turns % 2 == 0 { "right" } else { "left" },
            ));
        }
        schedule.push(press_at(turns, base_tick, "throw"));
        candidates.push(schedule);
    }

    let sample_ball = |r: &exact_game_core::Read<'_>| {
        r.query::<(&Piece, &WorldPose)>()
            .iter()
            .find(|(_, (p, _))| matches!(p, Piece::Ball(_)))
            .map(|(_, (_, pose))| pose.0.translation)
    };

    let budget = ForesightBudget {
        branches: 8,
        horizon_ticks: 30,
        ..ForesightBudget::default()
    };

    let serial = rollout_branches(&mut sim, &candidates, budget, sample_ball).unwrap();
    let snapshot = sim.freeze();

    for threads in [1, 2, 4] {
        let parallel = rollout_branches_parallel::<CairnGame>(
            &snapshot,
            &candidates,
            budget,
            threads,
            &sample_ball,
        )
        .unwrap();
        assert_eq!(parallel.branches.len(), serial.branches.len());
        assert_eq!(parallel.total_samples, serial.total_samples);
        assert!(!parallel.truncated);
        for (p, s) in parallel.branches.iter().zip(&serial.branches) {
            assert_eq!(p.branch_index, s.branch_index);
            assert_eq!(p.end_hash, s.end_hash);
            assert_eq!(p.samples, s.samples);
        }
    }

    // Zero-branch handling.
    let empty =
        rollout_branches_parallel::<CairnGame>(&snapshot, &[], budget, 4, &sample_ball).unwrap();
    assert!(empty.branches.is_empty());
    assert!(!empty.truncated);

    // Exhausted budget is deterministic across thread counts 1, 2, and 4.
    let tight = ForesightBudget {
        branches: 8,
        horizon_ticks: 30,
        max_trace_samples: 12,
        ..ForesightBudget::default()
    };
    let tight_1 =
        rollout_branches_parallel::<CairnGame>(&snapshot, &candidates, tight, 1, &sample_ball)
            .unwrap();
    let tight_4 =
        rollout_branches_parallel::<CairnGame>(&snapshot, &candidates, tight, 4, &sample_ball)
            .unwrap();
    assert!(tight_1.truncated);
    assert_eq!(tight_1.branches, tight_4.branches);
    assert_eq!(tight_1.total_samples, tight_4.total_samples);
}
