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
