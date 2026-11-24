use exact_game_core::*;
use exact_game_scenario::*;

#[derive(Clone, Copy, Default, Data)]
struct Args {
    paused: bool,
}
#[derive(Clone, Copy, Default, Data)]
struct State(u64);
components! { saved: [State], }

struct Game;
impl exact_game_core::Game for Game {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new().list(list()).pause("paused")
    }
    fn setup(w: &mut World, _: &Args) {
        w.spawn(State::default());
    }
    fn tick(w: &mut World, input: &Input, _: &Args) {
        w.query::<&mut State>().for_each(|mut state| {
            state.0 += 1 + u64::from(input.player(Player(0)).held("right"));
        });
    }
}

fn reached_loaded_outcome(w: &Read) -> ConditionValue {
    let value = w.query::<&State>().iter().next().unwrap().1 .0;
    ConditionValue::new(value >= 4, format!("state {value}"))
}

fn composition() -> Scenario {
    let start = Start::new(&Args::default(), 3, Identity::default())
        .player(PlayerStart::new(Player(0), &["right"]));
    Scenario::new("composed boundaries", start)
        .step(Step::advance(1))
        .step(Step::save_load())
        .step(Step::rollback_with(
            1,
            vec![RollbackInput::new(
                0,
                Player(0),
                InputKind::Pressed("right".into()),
            )],
        ))
        .step(Step::save_load())
        .step(Step::wait(
            Condition::new("loaded outcome", reached_loaded_outcome),
            1,
        ))
        .step(Step::record_replay())
}

#[test]
fn load_rollback_second_load_wait_and_replay_compose() {
    composition().run::<Game>().assert();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_boundary_composition_mutations_are_refused() {
    for fault in [
        ScenarioFault::SkipRollbackInput,
        ScenarioFault::AdvanceReplacementOnSecondLoad,
        ScenarioFault::IgnoreLoadedWaitOutcome,
        ScenarioFault::ObserveLoadedHistory,
    ] {
        let report = composition().inject(fault).run::<Game>();
        assert!(
            report
                .lines
                .iter()
                .any(|line| line.status == Status::Failed),
            "{fault:?}: {report}"
        );
    }
}

#[test]
fn rollback_that_meets_a_queued_pause_uses_the_exact_refusal() {
    let mut sim = Sim::new::<Game>(Args::default(), 3, Identity::default()).unwrap();
    sim.set_args(Args { paused: true });
    let report = Scenario::new("rollback into pause", Start::save(sim.save()))
        .step(Step::rollback(1))
        .run::<Game>();
    assert_eq!(report.lines[0].status, Status::Failed);
    assert_eq!(report.lines[0].seen, "world is paused at tick 0; resume it by setting the game's declared pause argument to false before advancing");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_vague_rollback_pause_refusal_is_refused() {
    let mut sim = Sim::new::<Game>(Args::default(), 3, Identity::default()).unwrap();
    sim.set_args(Args { paused: true });
    let report = Scenario::new("seeded rollback into pause", Start::save(sim.save()))
        .inject(ScenarioFault::VaguePauseRefusal)
        .step(Step::rollback(1))
        .run::<Game>();
    assert_ne!(report.lines[0].seen, "world is paused at tick 0; resume it by setting the game's declared pause argument to false before advancing");
}
