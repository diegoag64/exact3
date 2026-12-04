//! End-to-end LLP 1183.016 Demo Reel verification on the 3D rigid-body `Cairn`
//! physics game: precognition branch rollouts, butterfly divergence across
//! toppled stones, retained-pose hitstop, and playable `exAc` PNG moments.
#![forbid(unsafe_code)]

use exact_game_cairn::{Args, CairnGame, Piece};
use exact_game_core::math::Vec3;
use exact_game_core::{Identity, InputEvent, InputKind, Player, Sim, Tick, WorldPose};
use exact_game_foresight::{
    butterfly_divergence, decode_playable_png, encode_playable_png, rollout_branches, BranchInput,
    ForesightBudget, HitstopPoseTracker, PlayableMoment,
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
fn cairn_precognition_butterfly_hitstop_and_playable_png_demo_reel() {
    let id = Identity {
        logic: 0xCA18_0001,
        content: 0x0001,
    };
    let mut sim = Sim::new::<CairnGame>(Args::default(), 7, id).unwrap();
    sim.step(2);
    let base_tick = sim.tick().0;
    let base_hash = sim.hash();

    // 1. Precognition Lens: compare straight throw vs turned throw on real 3D physics.
    let straight = vec![press_at(0, base_tick, "throw")];
    let turned = vec![
        press_at(0, base_tick, "right"),
        press_at(1, base_tick, "right"),
        press_at(2, base_tick, "right"),
        press_at(3, base_tick, "right"),
        press_at(4, base_tick, "throw"),
    ];
    let report = rollout_branches(
        &mut sim,
        &[straight.clone(), turned],
        ForesightBudget {
            branches: 2,
            horizon_ticks: 45,
            ..ForesightBudget::default()
        },
        |r| {
            r.query::<(&Piece, &WorldPose)>()
                .iter()
                .find(|(_, (p, _))| matches!(p, Piece::Ball(_)))
                .map(|(_, (_, pose))| pose.0.translation)
        },
    )
    .unwrap();
    assert_eq!(report.branches.len(), 2);
    assert!(
        !report.branches[0].samples.is_empty(),
        "straight throw must spawn a live ball trace"
    );
    assert_ne!(
        report.branches[0].end_hash, report.branches[1].end_hash,
        "straight and turned throws must diverge"
    );
    // Parent simulation hash is bit-identical after foresight rollouts.
    assert_eq!(sim.hash(), base_hash);

    // 2. Butterfly View: compare unmodified standing cairn vs straight throw;
    //    stones must only report divergence once the thrown ball actually reaches them.
    let ckpt = sim.checkpoint();
    let stone_diffs = butterfly_divergence(
        &ckpt,
        60,
        |b| {
            b.input(straight[0].event.clone()).unwrap();
        },
        |r| {
            r.query::<(&Piece, &WorldPose)>()
                .iter()
                .filter(|(_, (p, _))| matches!(p, Piece::Stone(_)))
                .map(|(e, (_, pose))| {
                    let t = pose.0.translation;
                    (e, [t.x.to_bits(), t.y.to_bits(), t.z.to_bits()])
                })
                .collect()
        },
    );
    assert!(
        !stone_diffs.is_empty(),
        "straight throw should perturb at least one stone on the plinth"
    );
    assert!(
        stone_diffs[0].first_tick.0 > base_tick + 5,
        "stone divergence must start after ball flight, not on tick 1: {:?}",
        stone_diffs[0]
    );

    // 3. Playable PNG Moment: launch ball, snapshot mid-flight into a PNG, unfreeze, verify hash.
    sim.input(straight[0].event.clone()).unwrap();
    sim.step(12);
    let moment = PlayableMoment {
        identity: id,
        tick: sim.tick(),
        save_bytes: sim.save(),
    };
    let png = encode_playable_png(2, 2, &[200u8; 16], &moment).unwrap();
    let decoded = decode_playable_png(&png, Some(id)).unwrap();
    let mut unfrozen = Sim::load::<CairnGame>(&decoded.save_bytes).unwrap();

    // 4. Retained-Pose Hitstop: hold the ball's displayed pose for 4 advancing ticks
    //    while sim and unfrozen advance to bit-identical post-impact hashes.
    let ball_pose = sim
        .world()
        .query::<(&Piece, &WorldPose)>()
        .iter()
        .find(|(_, (p, _))| matches!(p, Piece::Ball(_)))
        .map(|(_, (_, p))| p.0)
        .expect("ball in flight");
    let mut hitstop = HitstopPoseTracker::new();
    hitstop.trigger(ball_pose, 4, 0.02, 0.4);

    for _ in 0..4 {
        sim.step(1);
        unfrozen.step(1);
        let live_ball = sim
            .world()
            .query::<(&Piece, &WorldPose)>()
            .iter()
            .find(|(_, (p, _))| matches!(p, Piece::Ball(_)))
            .map(|(_, (_, p))| p.0)
            .unwrap_or(ball_pose);
        let (shown, duck) = hitstop.sample_frame(live_ball);
        assert!(
            (shown.translation - ball_pose.translation).length() < 0.05,
            "hitstop must hold impact pose across advancing physics ticks"
        );
        assert!((0.4..=1.0).contains(&duck));
    }
    sim.step(30);
    unfrozen.step(30);
    assert_eq!(
        sim.hash(),
        unfrozen.hash(),
        "unfrozen PNG moment must match live Cairn run bit-for-bit after impact"
    );
    let _ = Vec3::ZERO;
}
