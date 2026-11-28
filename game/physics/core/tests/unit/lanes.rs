//! The lane maximum and minimum against `f32::max` and `f32::min`, the operations
//! the scalar rows use, over every pair from a table of special values whose second
//! operand is a number, as at every call site.
use super::*;
use core::hint::black_box;

const SPECIAL: [f32; 16] = [
    0.,
    -0.,
    1e-45,
    -1e-45,
    1.1754942e-38,
    1.,
    -1.,
    0.5,
    f32::MAX,
    -f32::MAX,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NAN,
    -f32::NAN,
    3e38,
    -3e38,
];

/// The same value, or zeros of either sign, or NaN on both sides: D3 allows the
/// sign of a zero to differ, and nothing else.
fn agrees(lane: f32, scalar: f32) -> bool {
    lane.to_bits() == scalar.to_bits()
        || (lane == 0. && scalar == 0.)
        || (lane.is_nan() && scalar.is_nan())
}

/// The pairs at which `lane` disagrees with `scalar`.
fn disagreements(lane: impl Fn(F, F) -> F, scalar: impl Fn(f32, f32) -> f32) -> usize {
    let mut count = 0;
    for a in SPECIAL {
        for b in SPECIAL.into_iter().filter(|b| !b.is_nan()) {
            let wide = lane(F::splat(black_box(a)), F::splat(black_box(b)));
            let one = scalar(black_box(a), black_box(b));
            count += wide.0.iter().filter(|&&x| !agrees(x, one)).count();
        }
    }
    count
}

#[test]
fn lane_extrema_drop_a_nan_as_the_scalar_operations_do() {
    assert_eq!(disagreements(up, f32::max), 0);
    assert_eq!(disagreements(low, f32::min), 0);
}

#[test]
fn seeded_extrema_that_keep_a_nan_are_refused() {
    // Selecting the second operand only when it is greater keeps a NaN first one.
    let kept = |a: F, b: F| select(b.gt(a), b, a);
    assert!(disagreements(kept, f32::max) > 0);
    let kept = |a: F, b: F| select(a.gt(b), b, a);
    assert!(disagreements(kept, f32::min) > 0);
}

#[test]
fn guarded_division_leaves_unused_lanes_zero() {
    let m = mask(|k| k % 2 == 0);
    let q = F([1., 0., 6., 0.]).div_on(m, F([2., 0., 3., 0.]));
    assert_eq!(
        q.0.map(f32::to_bits),
        [0.5f32, 0., 2., 0.].map(f32::to_bits)
    );
}
