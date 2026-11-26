use exact_game_fx::definition::*;

fn division_check(div: impl Fn(u32, u32, u32, u32, bool) -> u32) {
    for ticks in [0u64, 1, 50, (1 << 32) + 7, (1 << 40) + 91, u64::MAX] {
        for phase in [0, 1, 128, 255] {
            for period in [1, 3, 256, 921600, (1 << 24) - 1] {
                let steps = (u128::from(ticks) << 8) | u128::from(phase);
                for quotient in [false, true] {
                    let want = if quotient {
                        steps / u128::from(period)
                    } else {
                        steps % u128::from(period)
                    } as u32;
                    assert_eq!(
                        div((ticks >> 32) as u32, ticks as u32, phase, period, quotient),
                        want,
                        "whole difference"
                    );
                }
            }
        }
    }
}

#[test]
fn law13_division_keeps_nine_bytes() {
    division_check(fx_div);
}

fn motion_check(motion: impl Fn(f32, f32, f32, f32, f32) -> f32) {
    // Midpoint integration is independent of the closed form; error < 0.0002.
    for drag in [0.0, 1.0e-6, 0.3, 4.0] {
        for age in [0.25, 1.0, 3.0] {
            let dt = f64::from(age) / 30000.0;
            let (mut x, mut v) = (0.0, 2.0);
            for _ in 0..30000 {
                let a = -1.5 - f64::from(drag) * v;
                x += (v + a * dt * 0.5) * dt;
                v += (-1.5 - f64::from(drag) * (v + a * dt * 0.5)) * dt;
            }
            assert!(
                (f64::from(motion(0.0, 2.0, -1.5, drag, age)) - x).abs() < 0.0002,
                "motion drag {drag} age {age}"
            );
        }
    }
}

#[test]
fn law5_motion_matches_integrated_forces() {
    motion_check(fx_motion);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "whole difference")]
fn seeded_low_word_clock_is_refused() {
    division_check(|_, lo, phase, p, q| fx_div(0, lo, phase, p, q));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "motion")]
fn seeded_direct_small_drag_is_refused() {
    motion_check(|o, v, g, d, t| {
        if d == 0.0 {
            return o + v * t + g * t * t / 2.0;
        }
        let a = (1.0 - exact_game_math::exp(-d * t)) / d;
        o + v * a + g * (t - a) / d
    });
}
