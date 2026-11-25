use super::bindings::{Entry, EntryKind};
use super::*;
use exact_game_core::Player;

fn axis_check(seed: bool) {
    for scale in [1024.0001, -1024.0001, 1e37, f32::MAX] {
        let cfg = AxisConfig {
            dead_zone: 0.0,
            scale,
        };
        assert!(
            cfg.validate_limit(if seed { f32::MAX } else { 1024.0 })
                .is_err(),
            "scale outside safe range accepted"
        );
    }
    for scale in [-1024.0, -1.0, 1.0, 1024.0] {
        assert!(AxisConfig::new(0.0, scale).is_ok());
    }
}
#[test]
fn safe_axis_scale_range() {
    axis_check(false);
}
#[test]
fn seeded_unbounded_finite_scale_is_refused() {
    assert!(std::panic::catch_unwind(|| axis_check(true)).is_err());
}
fn target_check(seed: bool) {
    for name in ["jump#alt", "jump\nalt", " jump", "jump "] {
        let mut b = Bindings::new();
        let e = Entry(
            Player(0),
            name.into(),
            EntryKind::Action(super::control::key_number("Space").unwrap()),
        );
        assert!(
            b.insert_checked(e, !seed).is_err(),
            "unrepresentable target accepted"
        );
    }
}
#[test]
fn target_names_are_representable() {
    target_check(false);
}
#[test]
fn seeded_unchecked_target_is_refused() {
    assert!(std::panic::catch_unwind(|| target_check(true)).is_err());
}
fn finite_check(seed: bool) {
    for v in [f32::MAX, -f32::MAX, 65536.0, -65536.0] {
        let q = super::hub::quantize_checked(v, !seed);
        assert!(q.is_finite(), "quantization overflowed for finite input");
        assert_eq!(q.to_bits(), v.to_bits());
    }
}
#[test]
fn finite_quantization_does_not_overflow() {
    finite_check(false);
}
#[test]
fn seeded_overflowing_quantization_is_refused() {
    assert!(std::panic::catch_unwind(|| finite_check(true)).is_err());
}

#[test]
fn unknown_controls_name_the_nearest_standard_controls() {
    let mut bindings = Bindings::new();
    let key = bindings
        .bind_action(Player(0), "ring", "KeySpace")
        .unwrap_err()
        .to_string();
    assert!(key.contains("`Space`"), "{key}");

    let arrow = bindings
        .bind_action(Player(0), "left", "Left")
        .unwrap_err()
        .to_string();
    assert!(arrow.contains("`ArrowLeft`"), "{arrow}");
    assert!(Control::ALL.split_whitespace().any(|name| name == "Space"));
    assert!(Control::ALL
        .split_whitespace()
        .any(|name| name == "GamepadLeftStick"));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unhelpful_unknown_control_is_refused() {
    let refused = std::panic::catch_unwind(|| {
        let error = BindingError::UnknownControl("KeySpace".into())
            .seeded_without_suggestion()
            .to_string();
        assert!(
            error.contains("`Space`"),
            "an unknown control without its nearest valid name was accepted: {error}"
        );
    });
    assert!(refused.is_err());
}

#[test]
fn every_declared_control_and_only_declared_controls_are_accepted() {
    for name in Control::ALL.split_whitespace() {
        assert!(super::control::is_known_control(name), "{name}");
        let mut near = name.to_owned();
        near.insert(near.len() / 2, '+');
        assert!(!super::control::is_known_control(&near), "{near}");
    }
    assert!(!super::control::is_known_control("F+1"));
}

#[test]
fn suggestions_fold_prefix_case_and_bound_the_name_before_search() {
    for (given, expected) in [("left", "ArrowLeft"), ("keyspace", "Space")] {
        let text = BindingError::UnknownControl(given.into()).to_string();
        assert!(text.contains(expected), "{text}");
    }
    let empty = BindingError::UnknownControl(String::new()).to_string();
    assert!(!empty.contains("use one of"), "{empty}");
    let long = BindingError::UnknownControl("x".repeat(1_000_000)).to_string();
    assert!(
        long.contains("at most 128 bytes"),
        "{}",
        &long[..long.len().min(200)]
    );
}

#[cfg(exact_input_delivery_refusals)]
#[test]
fn delivery_unknown_control_keeps_only_its_code_and_raw_name() {
    use exact_game_core::data::refusal::{Argument, Refusal};
    let payload =
        std::panic::catch_unwind(|| BindingError::UnknownControl("KeySpace".into()).to_string())
            .unwrap_err();
    let refusal = payload.downcast_ref::<Refusal>().unwrap();
    assert_eq!(refusal.code, "E0402");
    assert_eq!(refusal.arguments, [Argument::Owned("KeySpace".into())]);
}
