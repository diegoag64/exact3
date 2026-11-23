use exact_game_core::{data, Identity, InputEvent, InputKind, Player, Tick, Transform};
#[cfg(debug_assertions)]
use exact_game_lantern_field::Round;
use exact_game_lantern_field::{
    bindings, scenarios, scenarios_seeded, start, Args, Keeper, LanternField, Seeded,
};
use exact_game_replay::{Recorder, Replay};
use exact_game_scenario::Status;
use exact_game_web::Session;

#[test]
fn acceptance_scenarios_pass_and_each_seed_is_refused() {
    let scenarios = scenarios();
    assert_eq!(scenarios.len(), 6, "the six required drives must exist");
    for scenario in &scenarios {
        scenario.run::<LanternField>().assert();
    }

    let seeds = [
        Seeded::LanternNeverBurns,
        Seeded::KeeperCannotRelight,
        Seeded::MothIgnoresBell,
        Seeded::SaveDiverges,
        Seeded::ReplayDiverges,
        Seeded::ChanceOutsideWorld,
    ];
    for (index, seed) in seeds.into_iter().enumerate() {
        let report = scenarios_seeded(seed).remove(index).run::<LanternField>();
        assert!(
            report
                .lines
                .iter()
                .any(|line| matches!(line.status, Status::Failed | Status::Refused)),
            "seed {seed:?} was not refused: {:#?}",
            report.lines
        );
    }
}

#[test]
fn save_and_load_continue_to_the_uninterrupted_hash() {
    let mut uninterrupted = start(Args::default(), 77);
    uninterrupted.step(240);
    let save = uninterrupted.save();
    let mut loaded = exact_game_core::Sim::load::<LanternField>(&save).unwrap();
    uninterrupted.step(10_800);
    loaded.step(10_800);
    assert_eq!(uninterrupted.hash(), loaded.hash());
    assert_eq!(uninterrupted.emitted_digest(), loaded.emitted_digest());
}

#[test]
fn a_recorded_capsule_replays_to_the_same_hash() {
    let identity = Identity::default();
    let mut sim = start(Args::default(), 91);
    let mut recorder = Recorder::start(&sim, 30);
    sim.input(InputEvent {
        at: Tick(10),
        player: Player(0),
        kind: InputKind::Pressed("ring".into()),
    })
    .unwrap();
    for _ in 0..180 {
        sim.step(1);
        recorder.observe(&sim).unwrap();
    }
    let expected = sim.hash();
    let capsule = recorder.finish();
    let mut replay = Replay::open::<LanternField>(&capsule, identity).unwrap();
    replay.step_to(Tick(180)).unwrap();
    assert_eq!(replay.sim().hash(), expected);
}

#[test]
fn bindings_cover_keyboard_move_and_pointer_ring() {
    let table = bindings();
    assert!(table.to_text().contains("move"));
    assert!(table.to_text().contains("ring"));
}

#[test]
fn pause_stops_ticks_and_wall_stops_the_keeper() {
    let mut sim = start(Args::default(), 64);
    sim.set_args(Args {
        paused: true,
        ..Args::default()
    });
    sim.step(60);
    assert_eq!(sim.tick(), Tick(0));
    sim.set_args(Args::default());
    sim.input(InputEvent {
        at: Tick(0),
        player: Player(0),
        kind: InputKind::Pressed("right".into()),
    })
    .unwrap();
    sim.step(600);
    let world = sim.world();
    let keeper = world.query::<&Keeper>().iter().next().unwrap().0;
    assert!(world.require::<Transform>(keeper).0.translation.x < 18.0);
}

#[test]
fn web_boundary_reports_the_world_after_ten_seconds() {
    let mut session = Session::new(1, 1);
    session.bytes = data::encode(&Args::default());
    session.bytes.extend(55u64.to_le_bytes());
    assert_eq!(session.make::<LanternField>(), 0, "{}", session.message);
    assert_eq!(
        session.attach(0, 640.0, 360.0, 1.0),
        0,
        "{}",
        session.message
    );
    assert_eq!(session.advance(600), 0, "{}", session.message);
    assert_eq!(session.report(0, 1.0), 0, "{}", session.message);
    let picture = String::from_utf8(session.output.clone()).unwrap();
    assert!(picture.contains("\"tick\":600"), "{picture}");
    assert_eq!(session.state(), 0, "{}", session.message);
    let world = String::from_utf8(session.output.clone()).unwrap();
    assert!(world.contains("\"tick\":600"), "{world}");
}

#[cfg(debug_assertions)]
#[test]
fn tick_cost_is_bounded_at_two_field_sizes() {
    // Bound fixed before the run: six steering calls per moth and no more than
    // 64 spatial candidates per moth, at normal and eightfold field width.
    for field_scale in [1, 8] {
        let mut sim = start(
            Args {
                moths: 400,
                field_scale,
                ..Args::default()
            },
            12,
        );
        sim.step(2);
        let world = sim.world();
        let round = *world.resource::<Round>();
        assert!(cost_holds(&round), "{round:?}");

        let mut seeded_full_scan = round;
        seeded_full_scan.spatial_entries = 400 * 400;
        assert!(
            !cost_holds(&seeded_full_scan),
            "the retained full-swarm scan must be refused"
        );
    }
}

#[cfg(debug_assertions)]
fn cost_holds(round: &Round) -> bool {
    round.steering_calls == 2_400 && round.spatial_entries <= 25_600
}
