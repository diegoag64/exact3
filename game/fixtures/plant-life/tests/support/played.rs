//! The played session as a scenario: from an empty garden to an expanded one, with
//! a save and load and a rollback of late input in its middle, recorded and
//! replayed at its end, and its last world hash pinned.

use exact_game_core::{data, InputKind, Player, Read};
use exact_game_plant_life::play::{self, Play};
use exact_game_plant_life::*;
use exact_game_scenario::{
    Condition, ConditionValue, Expect, Pin, PlayerStart, RollbackInput, Scenario, Start, Step,
};

/// The world hash the played session ends at, on every architecture.
pub const PINNED: u64 = 0xc264_7201_266a_abb3;

/// Play as scenario steps.
pub fn steps(play: &[Play]) -> Vec<Step> {
    play.iter()
        .map(|step| match *step {
            Play::Tap(action) => Step::press(Player(0), action),
            Play::Hold(action, ticks) => Step::hold(Player(0), action, ticks),
            Play::Send(command) => Step::message(Player(0), COMMAND, data::encode(&command)),
            Play::Wait(ticks) => Step::advance(ticks),
        })
        .collect()
}

fn expanded(r: &Read<'_>) -> ConditionValue {
    let size = r.resource::<Plots>().size;
    ConditionValue::new(size == 8, size.to_string())
}

fn delivered(r: &Read<'_>) -> ConditionValue {
    let orders = r.resource::<Farm>().orders;
    ConditionValue::new(orders == 5, orders.to_string())
}

/// The played session under `args`.
pub fn played(args: Args) -> Scenario {
    let start =
        Start::new(&args, 7, IDENTITY).player(PlayerStart::from_bindings(Player(0), &bindings()));
    let session = play::session();
    // The middle: after the strawberries are delivered.
    let middle = session
        .iter()
        .position(|p| *p == Play::Hold("west", play::ONE_PLOT))
        .expect("the walk to the barrel");
    let mut scenario = Scenario::new("a garden from empty to expanded", start);
    for step in steps(&session[..middle]) {
        scenario = scenario.step(step);
    }
    // The regrowth watered late: the rollback runs the ticks without the press,
    // then again with it arriving at its tick, and holds the second to an
    // uninterrupted run.
    let late = vec![
        RollbackInput::new(20, Player(0), InputKind::Pressed("water".into())),
        RollbackInput::new(20, Player(0), InputKind::Released("water".into())),
    ];
    scenario = scenario
        .step(Step::save_load())
        .step(Step::rollback_with(45, late));
    for step in steps(&session[middle..]) {
        scenario = scenario.step(step);
    }
    let scenario = scenario
        .step(Step::record_replay())
        .expect(Expect::world(Condition::new(
            "every order is delivered",
            delivered,
        )))
        .expect(Expect::world(Condition::new(
            "the garden is expanded",
            expanded,
        )))
        .expect(Expect::pin(Pin {
            world: (PINNED != 0).then_some(PINNED),
            emitted: None,
            state: None,
        }));
    #[cfg(debug_assertions)]
    let scenario = scenario.prove_scratch();
    scenario
}
