mod common;
use common::script::{Aim, Focus};
use common::*;
use exact_game_camera::*;
use exact_game_core::math::Vec2;
use exact_game_core::Lens;
use std::panic::{catch_unwind, AssertUnwindSafe};
fn invalid(mut lens: Lens, value: Vec2) -> Lens {
    match &mut lens {
        Lens::Orthographic { shift, .. } | Lens::Perspective { shift, .. } => *shift = value,
        _ => unreachable!(),
    }
    lens
}
#[test]
fn every_lens_entry_refuses_nonfinite_shift_by_name() {
    let (_, hero) = new_stage();
    for lens in [Lens::orthographic(10.), Lens::perspective(1., 0.1)] {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for shift in [Vec2::new(value, 0.), Vec2::new(0., value)] {
                for entry in 0..4 {
                    let result = catch_unwind(AssertUnwindSafe(|| match entry {
                        0 => {
                            lens.with_shift(shift);
                        }
                        1 => {
                            Follow::new(hero, invalid(lens, shift));
                        }
                        2 => {
                            Orbit::new::<Aim>(hero, invalid(lens, shift), |a| (a.yaw, a.pitch));
                        }
                        _ => {
                            Frame::new::<Focus>(invalid(lens, shift));
                        }
                    }));
                    let error = result.expect_err("nonfinite lens shift was accepted");
                    let message = error
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| error.downcast_ref::<&str>().copied())
                        .unwrap();
                    assert!(
                        message.contains("shift") && message.contains("finite"),
                        "{message}"
                    );
                }
            }
        }
    }
}
