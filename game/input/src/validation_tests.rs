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
            EntryKind::Action(Control::Key("Space".into())),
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
