//! Wharf's scenarios: a win, a crate lost to the water, and a stack that reaches
//! the line but wins only once it has come to rest and sleeps. Each seed is a rule
//! broken in the game, and the scenario that covers the rule refuses it.
use exact_game_core::*;
use exact_game_physics_2d::{Velocity2D, FLAG_ASLEEP};
use exact_game_scenario::{
    Condition, ConditionValue, Expect, PlayerStart, Scenario, Start, Status, Step,
};
use exact_game_wharf::{Args, Crate, Phase, Seeded, Wharf, WharfGame, IDENTITY};

fn run(read: &Read) -> Wharf {
    *read.resource::<Wharf>()
}

fn phase(read: &Read, want: Phase) -> ConditionValue {
    let run = run(read);
    ConditionValue::new(run.phase == want, format!("{run:?}"))
}

fn won(read: &Read) -> ConditionValue {
    phase(read, Phase::Won)
}

fn sank(read: &Read) -> ConditionValue {
    phase(read, Phase::Sank)
}

fn loading(read: &Read) -> ConditionValue {
    phase(read, Phase::Loading)
}

fn reached(read: &Read) -> ConditionValue {
    let run = run(read);
    ConditionValue::new(run.reached, format!("{run:?}"))
}

/// Crates awake, the carried one apart.
fn awake(read: &Read) -> usize {
    let held = run(read).held;
    let mut awake = 0;
    read.query::<(&Crate, &Velocity2D)>()
        .for_each_entity(|e, (_, v)| {
            awake += usize::from(Some(e) != held && v.flags & FLAG_ASLEEP == 0)
        });
    awake
}

fn moving_at_the_line(read: &Read) -> ConditionValue {
    let (run, awake) = (run(read), awake(read));
    ConditionValue::new(
        run.reached && awake > 0 && run.phase == Phase::Loading,
        format!("{awake} awake, {run:?}"),
    )
}

fn won_asleep(read: &Read) -> ConditionValue {
    let (run, awake) = (run(read), awake(read));
    ConditionValue::new(
        run.phase == Phase::Won && awake == 0 && run.dropped == 5,
        format!("{awake} awake, {run:?}"),
    )
}

fn start(seeded: Seeded) -> Start {
    let args = Args {
        seeded,
        ..Args::default()
    };
    Start::new(&args, 1, IDENTITY).player(PlayerStart::new(Player(0), &["left", "right", "drop"]))
}

/// Five crates, each dropped once the last has settled, straight over the pier.
fn stack(mut scenario: Scenario, crates: u8) -> Scenario {
    for _ in 0..crates {
        scenario = scenario
            .step(Step::press(Player(0), "drop"))
            .step(Step::advance(110));
    }
    scenario
}

/// The win: five crates rest at the line. The run survives a save, a rollback
/// and a replay on the way.
pub fn win(seeded: Seeded) -> Scenario {
    let scenario = stack(
        Scenario::new("five crates rest at the line", start(seeded)),
        3,
    )
    .step(Step::save_load())
    .step(Step::rollback(12))
    .expect(Expect::world(Condition::new("still loading", loading)));
    stack(scenario, 2)
        .step(Step::wait(Condition::new("won", won), 300))
        .step(Step::record_replay())
        .expect(Expect::world(Condition::new(
            "won with five asleep",
            won_asleep,
        )))
}

/// The loss: the crane runs past the pier's end and drops its crate into the water.
pub fn sinking(seeded: Seeded) -> Scenario {
    Scenario::new("a crate dropped off the pier sinks", start(seeded))
        .step(Step::hold(Player(0), "right", 60))
        .expect(Expect::world(Condition::new("loading", loading)))
        .step(Step::press(Player(0), "drop"))
        .step(Step::wait(Condition::new("sank", sank), 240))
        .expect(Expect::world(Condition::new("sank", sank)))
}

/// Rest decides: the fifth crate crosses the line while the stack still moves,
/// and the run is won only after every crate sleeps.
pub fn resting(seeded: Seeded) -> Scenario {
    let scenario = stack(
        Scenario::new("the line wins once the stack sleeps", start(seeded)),
        4,
    )
    .step(Step::press(Player(0), "drop"))
    .step(Step::wait(Condition::new("the line reached", reached), 120))
    .expect(Expect::world(Condition::new(
        "moving at the line, not won",
        moving_at_the_line,
    )));
    scenario
        .step(Step::wait(Condition::new("won", won), 300))
        .expect(Expect::world(Condition::new(
            "won with five asleep",
            won_asleep,
        )))
}

#[test]
fn the_scenarios_pass() {
    for scenario in [
        win(Seeded::None),
        sinking(Seeded::None),
        resting(Seeded::None),
    ] {
        scenario.run::<WharfGame>().assert();
    }
}

/// The first line the scenario did not pass, and what it saw there.
fn first_failure(scenario: Scenario) -> (String, String) {
    let report = scenario.run::<WharfGame>();
    let line = report.lines().iter().find(|l| l.status != Status::Passed);
    let line = line.expect("the seed must fail a line");
    (line.text.clone(), line.seen.clone())
}

#[test]
fn seeded_winning_awake_is_refused_by_the_resting_scenario() {
    // The line's ray finds the first crate as it falls past, and the seed wins then.
    let (line, seen) = first_failure(resting(Seeded::WinsAwake));
    assert!(line.contains("the line reached"), "{line}: {seen}");
    assert!(
        seen.contains("phase: Won") && seen.contains("dropped: 1,"),
        "{seen}"
    );
}

#[test]
fn seeded_unwatched_water_is_refused_by_the_sinking_scenario() {
    let (line, seen) = first_failure(sinking(Seeded::WaterUnwatched));
    assert!(line.contains("sank"), "{line}: {seen}");
    assert!(
        seen.contains("phase: Loading") && seen.contains("dropped: 1,"),
        "{seen}"
    );
}

#[test]
fn seeded_reading_the_step_report_is_refused_by_the_win_scenario() {
    // The rollback's line (the step after the save and load) is the one refused,
    // and what it saw is the run's `blocked` count diverging, the field the seed
    // writes from the report.
    let (line, seen) = first_failure(win(Seeded::ReadsStepReport));
    assert_eq!(
        line, "checkpoint, run 12 with 0 dated inputs, restore, run 12",
        "{seen}"
    );
    assert!(
        seen.contains("diverged at tick")
            && seen.contains("first difference: resource `Wharf`, field `blocked`"),
        "{line}: {seen}"
    );
}

/// The crane carried right for 20 ticks with `right` held, and on the 21st, still
/// held, the crate dropped: the dropped crate's x and the trolley's after that
/// tick, and both 40 ticks on, as the crate falls.
fn drop_while_moving(seeded: Seeded) -> [(f32, f32); 2] {
    let args = Args {
        seeded,
        ..Args::default()
    };
    let mut sim = Sim::new::<WharfGame>(args, 1, IDENTITY).unwrap();
    let send = |sim: &mut Sim, kind: InputKind| {
        let at = sim.tick();
        let player = Player(0);
        sim.input(InputEvent { at, player, kind }).unwrap();
    };
    send(&mut sim, InputKind::Pressed("right".into()));
    sim.step(20);
    let held = sim
        .world()
        .resource::<Wharf>()
        .held
        .expect("a crate on the hook");
    send(&mut sim, InputKind::Pressed("drop".into()));
    let mut found = [(0., 0.); 2];
    for (i, ticks) in [1, 40].into_iter().enumerate() {
        sim.step(ticks);
        let w = sim.world();
        let x = w.require::<Transform>(held).0.translation.x;
        found[i] = (x, w.resource::<Wharf>().crane_x);
    }
    found
}

/// A drop on a tick the crane moves lets the crate go from the pose the trolley
/// shows: the crate falls under the trolley, which stood still for the drop.
#[test]
fn a_drop_while_moving_leaves_from_where_the_trolley_is() {
    let [(at_drop, trolley), (later, _)] = drop_while_moving(Seeded::None);
    assert_eq!(at_drop, trolley, "the crate and the trolley at the drop");
    assert_eq!(later, trolley, "the crate falls straight down");
}

/// Seed: releasing from the pose before the move leaves the crate a step behind.
#[test]
fn seeded_releasing_behind_is_refused() {
    let [(at_drop, trolley), _] = drop_while_moving(Seeded::ReleasesBehind);
    assert_ne!(
        at_drop, trolley,
        "the seed's crate leaves from where it hung"
    );
    let behind = trolley - at_drop - exact_game_wharf::SPEED;
    assert!(
        behind.abs() < 1e-4,
        "one step behind: {at_drop} under {trolley}"
    );
}
