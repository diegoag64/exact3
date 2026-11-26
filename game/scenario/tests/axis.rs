//! An axis step sets an axis and runs one tick, and the axis holds until another
//! sets it: in a scenario's run and in its portable drive alike.

use exact_game_core::*;
use exact_game_scenario::*;

/// Where the player has walked, in hundredths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Walked(pub [i32; 2]);

components! { resources: [Walked], }

struct Walk;

impl Game for Walk {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Walked::default());
    }
    fn tick(w: &mut World, input: &Input, _: &()) {
        let [x, y] = input.player(Player(0)).axis("move");
        let walked = &mut w.resource_mut::<Walked>().0;
        walked[0] += (x * 100.0) as i32;
        walked[1] += (y * 100.0) as i32;
    }
}

fn walked(read: &Read<'_>) -> ConditionValue {
    let at = read.resource::<Walked>().0;
    ConditionValue::new(at == [150, -75], format!("{at:?}"))
}

fn scenario(value: [f32; 2]) -> Scenario {
    Scenario::new("walk", Start::new(&(), 3, Identity::default()))
        .step(Step::axis(Player(0), "move", value))
        .step(Step::advance(2))
        .step(Step::axis(Player(0), "move", [0.0, 0.0]))
        .step(Step::advance(2))
        .expect(Expect::world(Condition::new(
            String::from("walked"),
            walked,
        )))
        .expect(Expect::pin(Pin::default()))
}

fn passed(report: &Report) -> bool {
    report
        .lines
        .iter()
        .all(|line| line.status == Status::Passed)
}

#[test]
fn an_axis_step_holds_its_value_in_the_run_and_the_drive() {
    let scenario = scenario([0.5, -0.25]);
    let report = scenario.run::<Walk>();
    assert!(passed(&report), "{report}");
    let hashes = drive::<Walk>(&scenario.drive().unwrap().encode()).unwrap();
    let pin = &report.pins[0];
    assert_eq!(
        (hashes[0].tick, hashes[0].world),
        (pin.tick, pin.world),
        "the drive reaches the run's pin"
    );
}

#[test]
fn seeded_an_axis_step_with_another_value_is_refused() {
    assert!(!passed(&scenario([0.5, -0.5]).run::<Walk>()));
}
