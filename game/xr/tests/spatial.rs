use exact_game_core::math::{Quat, Vec2, Vec3};
use exact_game_xr::*;

#[test]
fn fractional_steps_and_suspended_sessions() {
    let mut clock = Clock::default();
    assert_eq!(clock.steps(0, 120), 1);
    assert_eq!(
        (1..=72)
            .map(|i| clock.steps(i * 1_000_000_000 / 72, 120))
            .sum::<u64>(),
        120
    );
    assert_eq!(clock.steps(30_000_000_000, 120), 6);
}
#[test]
fn nearest_panel_owns_a_press_even_when_it_closes() {
    let panel = |z| Panel {
        pose: XrPose {
            position: Vec3::new(0., 0., z),
            ..Default::default()
        },
        size: Vec2::new(2., 1.),
    };
    let mut input = XrInput::default();
    let left = &mut input.hands[0];
    left.active = true;
    left.tracked = true;
    left.aim.position = Vec3::new(0.5, 0.25, 0.);
    left.buttons = XrButton::Trigger.bit() | XrButton::Squeeze.bit();
    left.trigger = 1.;
    let mut pointers = Pointers::default();
    let mut hits = vec![];
    let mut sample = input;
    pointers.route(
        &mut sample,
        &[panel(-2.), panel(-1.), panel(1.)],
        |h, i, p, down| hits.push((h, i, p, down)),
    );
    assert_eq!(hits, vec![(XrHand::Left, 1, Vec2::new(0.75, 0.25), true)]);
    assert_eq!(sample.hands[0].buttons, XrButton::Squeeze.bit());
    let mut held = input;
    pointers.route(&mut held, &[], |_, _, _, _| unreachable!());
    assert_eq!(held.hands[0].trigger, 0.);
    pointers.route(&mut XrInput::default(), &[], |_, _, _, _| unreachable!());
    pointers.route(&mut input, &[], |_, _, _, _| unreachable!());
    assert_eq!(input.hands[0].trigger, 1.);
}
#[test]
fn world_reference_round_trip_and_shortest_rotation() {
    let mut stage = XrStage::tabletop(Vec3::Y, 20., 2., 1., 0.5);
    stage.yaw = 1.2;
    let p = Vec3::new(1., 2., 3.);
    assert!(stage.to_world(stage.to_reference(p)).distance(p) < 1e-5);
    let arc = Quat::from_rotation_arc(Vec3::X, Vec3::Y);
    let half = Quat::IDENTITY.slerp(arc, 0.5);
    assert!((half * Vec3::X).distance((Vec3::X + Vec3::Y).normalize()) < 1e-5);
    assert!((Quat::from_rotation_arc(Vec3::X, -Vec3::X) * Vec3::X).distance(-Vec3::X) < 1e-5);
}

#[test]
fn stage_turn_stays_finite_and_takes_the_short_arc() {
    use core::f32::consts::PI;
    let stage = |yaw| XrStage {
        yaw,
        ..XrStage::default()
    };
    let halfway = |a, b| stage(a).lerp(&stage(b), 0.5).yaw;
    assert_eq!(halfway(1., f32::NAN), 1.);
    assert_eq!(halfway(f32::NAN, 1.), 1.);
    assert_eq!(halfway(f32::INFINITY, f32::NEG_INFINITY), 0.);
    assert!(halfway(-f32::MAX, f32::MAX).is_finite());
    assert!(halfway(0., 1e30).abs() <= PI * 0.5);
    assert!((halfway(PI - 0.1, -PI + 0.1) - PI).abs() < 1e-6);
    assert_eq!(halfway(0., -PI), -PI / 2.);
}
