#![forbid(unsafe_code)]
use crate::common;
use common::*;
use exact_game_core::*;
#[test]
fn scenario_runs_jumps_and_stops_at_the_wall() {
    let report = scenario(Some(PIN)).run::<Level>();
    assert_eq!(
        report.summary.failed + report.summary.refused,
        0,
        "{:?}",
        report.lines
    );
    let sim = Sim::load::<Level>(&report.stopping_save).unwrap();
    let position = actor_position(&sim);
    eprintln!("tile fixture hash={:#018x} end={position:?}", sim.hash());
    assert!(position.x > 54.0 && position.x < 55.0, "{position:?}");
    assert!(position.y > 1.7 && position.y < 1.9, "{position:?}");
    assert_eq!(sim.hash(), report.pins[0].world);
}
