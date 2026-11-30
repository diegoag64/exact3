#![cfg(debug_assertions)]
use exact_game_core::*;
#[derive(Clone, PartialEq)]
struct Timed {
    alpha: Track<f32>,
    scale: Track<f32>,
}
#[derive(Clone, PartialEq)]
struct Still;
components! { looks: [Still], tracks: [Timed(alpha, scale)] }
#[test]
fn a_declared_look_ends_at_its_last_track_and_an_unending_one_stays_awake() {
    let track = |start, ticks| Track {
        value: 0.0,
        target: 1.0,
        start: Tick(start),
        phase: Phase::ZERO,
        ticks,
        curve: Curve::Linear,
    };
    let value = Timed {
        alpha: track(2, 3),
        scale: track(1, 9),
    };
    assert_eq!(value.until(), Some(Tick(10)));
    assert_eq!(Still.until(), None);
    assert_eq!(
        Timed {
            alpha: track(u64::MAX, 1),
            ..value
        }
        .until(),
        None
    );
}

#[test]
fn track_deadline_and_ends_account_for_nonzero_phase_and_overflow() {
    let half = Phase::from_bits(32_768);
    let retargeted = Track::constant(0.0).retarget(Tick(10), half, 1.0, 5);
    assert_eq!(retargeted.ends(), Tick(16));
    assert_eq!(retargeted.deadline(), Some(Tick(16)));
    assert_eq!(retargeted.at(Tick(15), 0.0), 0.9);
    assert_eq!(retargeted.at(Tick(15), 0.5), 1.0);
    let timed = Timed {
        alpha: retargeted,
        scale: Track::constant(1.0),
    };
    assert_eq!(timed.until(), Some(Tick(16)));

    let zero_ticks = Track {
        value: 0.0,
        target: 1.0,
        start: Tick(10),
        phase: half,
        ticks: 0,
        curve: Curve::Linear,
    };
    assert_eq!(zero_ticks.ends(), Tick(11));
    assert_eq!(zero_ticks.deadline(), Some(Tick(11)));

    let edge = Track {
        value: 0.0,
        target: 1.0,
        start: Tick(u64::MAX - 1),
        phase: Phase::from_bits(1),
        ticks: 1,
        curve: Curve::Linear,
    };
    assert_eq!(edge.deadline(), None);
    assert_eq!(edge.ends(), Tick(u64::MAX));
}
