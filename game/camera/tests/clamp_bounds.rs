//! Unconditional ordered-bound checks on float clamps in both development and release.

use exact_game_camera::{Bounds, Follow, Rig, RigTick};
use exact_game_core::data::refusal::{clamp_f32, clamp_f64};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::{
    Game, Identity, Input, Lens, Rect, Registration, Settings, Sim, Size, Tick, Transform, World,
};
use std::panic::{catch_unwind, AssertUnwindSafe};

struct EmptyGame;
impl Game for EmptyGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn check_clamp_refusal(f: impl FnOnce()) -> Result<(), String> {
    let err = catch_unwind(AssertUnwindSafe(f))
        .err()
        .ok_or("NaN or inverted clamp bound silently succeeded")?;
    let text = err
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| err.downcast_ref::<&str>().copied())
        .unwrap_or("");
    if !text.starts_with("min > max, or either was NaN.") {
        return Err(format!("unexpected clamp panic: {text:?}"));
    }
    Ok(())
}

#[test]
fn follow_with_nan_bounds_refuses_in_both_profiles() {
    let mut sim = Sim::new::<EmptyGame>((), 1, Identity::default()).unwrap();
    let target = sim.edit(|w| {
        let e = w.spawn(Transform(Pose::IDENTITY));
        w.propagate();
        e
    });
    let at = RigTick::new(
        Tick(1),
        Size {
            width: 100.0,
            height: 100.0,
        },
        Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
        Settings::default(),
    );
    check_clamp_refusal(|| {
        let mut rig = Follow::new(target, Lens::orthographic(1.0)).bounds(Bounds {
            min: Vec2::new(f32::NAN, 0.0),
            max: Vec2::new(1.0, 1.0),
        });
        let _ = rig.step(&sim.world(), &at);
    })
    .unwrap();
    check_clamp_refusal(|| {
        let mut rig = Follow::new(target, Lens::orthographic(1.0)).bounds(Bounds {
            min: Vec2::new(0.0, 0.0),
            max: Vec2::new(1.0, f32::NAN),
        });
        let _ = rig.step(&sim.world(), &at);
    })
    .unwrap();
}

#[test]
fn clamp_f32_and_clamp_f64_refuse_nan_and_inverted_bounds_in_both_profiles() {
    for (lo, hi) in [(f32::NAN, 1.0), (0.0, f32::NAN), (2.0, 1.0)] {
        check_clamp_refusal(|| {
            let _ = clamp_f32(0.5, lo, hi);
        })
        .unwrap();
    }
    for (lo, hi) in [(f64::NAN, 1.0), (0.0, f64::NAN), (2.0, 1.0)] {
        check_clamp_refusal(|| {
            let _ = clamp_f64(0.5, lo, hi);
        })
        .unwrap();
    }
    assert_eq!(clamp_f32(0.5, 0.0, 1.0), 0.5);
    assert_eq!(clamp_f32(-1.0, 0.0, 1.0), 0.0);
    assert_eq!(clamp_f32(2.0, 0.0, 1.0), 1.0);
    assert!(clamp_f32(f32::NAN, 0.0, 1.0).is_nan());
}

#[test]
fn seeded_unchecked_clamp_is_refused() {
    #[allow(clippy::manual_clamp)]
    fn unchecked(x: f32, lo: f32, hi: f32) -> f32 {
        if x < lo {
            lo
        } else if x > hi {
            hi
        } else {
            x
        }
    }
    assert!(check_clamp_refusal(|| {
        let _ = unchecked(0.5, f32::NAN, 1.0);
    })
    .unwrap_err()
    .contains("silently succeeded"));
}
