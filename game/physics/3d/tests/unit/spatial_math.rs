use super::*;
use core::hint::black_box;
use exact_game_math::{Quat, Vec2};

#[test]
fn matrix_product_does_not_contract_multiply_add() {
    let a = black_box(1.0f32 + f32::EPSILON);
    let b = black_box(1.0f32 - f32::EPSILON);
    let c = black_box(-1.0f32);
    let v = mul_vec([a, 0., 0., 1., 0., 0.], Vec3::new(b, c, 0.));
    assert_eq!(v.x.to_bits(), 0);
}

#[test]
fn basis_ties_follow_axis_order_and_are_right_handed() {
    assert_eq!(tangent_2d(Vec2::X), Vec2::Y);
    assert_eq!(tangent_2d(Vec2::X).x.to_bits(), 0);
    assert_eq!(tangent_basis_3d(Vec3::X), (-Vec3::Z, Vec3::Y));
    assert_eq!(tangent_basis_3d(Vec3::Z), (-Vec3::Y, Vec3::X));
    for (normal, axis) in [
        (Vec3::ONE, Vec3::X),
        (Vec3::new(2., 1., 1.), Vec3::Y),
        (Vec3::new(-2., 3., -1.), Vec3::Z),
    ] {
        let n = normal.normalize_or_zero();
        let (t1, t2) = tangent_basis_3d(n);
        assert_eq!(t1, axis.cross(n).normalize_or_zero());
        assert_eq!(t2, n.cross(t1));
        assert!(t1.cross(t2).dot(n) > 0.999999);
    }
}

#[test]
fn quaternion_drift_uses_world_spin_and_canonical_half_turns() {
    let q = Quat {
        w: -0.,
        x: -1.,
        y: 0.,
        z: -0.,
    };
    let canonical = canonical_quat(q).unwrap();
    assert_eq!(
        [canonical.w, canonical.x, canonical.y, canonical.z].map(f32::to_bits),
        [0, 0x3f80_0000, 0, 0]
    );
    let drift = integrate_quat(q, Vec3::Y, 1.).unwrap();
    assert_eq!(
        [drift.w, drift.x, drift.y, drift.z].map(f32::to_bits),
        [0, 0x3f64_f92e, 0, 0xbee4_f92e]
    );
    assert_eq!(drift, integrate_quat(canonical, Vec3::Y, 1.).unwrap());
    for q in [
        Quat {
            w: 0.,
            x: -0.,
            y: -2.,
            z: 3.,
        },
        Quat {
            w: -0.,
            x: 0.,
            y: 0.,
            z: -1.,
        },
    ] {
        let c = canonical_quat(q).unwrap();
        assert!([c.w, c.x, c.y, c.z].into_iter().find(|&x| x != 0.).unwrap() > 0.);
    }
}

#[test]
fn nonfinite_and_zero_length_quaternion_drift_are_refused() {
    let error = Err(StepError::Invalid("quaternion"));
    assert_eq!(
        canonical_quat(Quat {
            w: f32::NAN,
            ..Quat::IDENTITY
        }),
        error
    );
    assert_eq!(
        integrate_quat(
            Quat {
                w: 0.,
                ..Quat::IDENTITY
            },
            Vec3::ZERO,
            1.
        ),
        error
    );
    assert_eq!(
        integrate_quat(Quat::IDENTITY, Vec3::X * f32::MAX, 1.),
        error
    );
}

#[test]
fn rotated_inverse_inertia_transforms_each_axis_and_preserves_isotropy() {
    let local = [2., 3., 5., -0.25, 0.5, 0.75];
    assert_eq!(world_inv_inertia(Quat::IDENTITY, local), local);
    let half_turn = Quat {
        w: 0.,
        x: 0.,
        y: 0.,
        z: 1.,
    };
    assert_eq!(
        world_inv_inertia(half_turn, local),
        [2., 3., 5., -0.25, -0.5, -0.75]
    );
    let q = Quat::from_axis_angle(Vec3::new(1., -2., 3.).normalize_or_zero(), 1.7);
    let world = world_inv_inertia(q, local);
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        assert!((mul_vec(world, q.rotate(axis)) - q.rotate(mul_vec(local, axis))).length() < 3e-6);
    }
    let iso = [3., 3., 3., 0., 0., 0.];
    for (a, b) in world_inv_inertia(q, iso).into_iter().zip(iso) {
        assert!((a - b).abs() < 2e-6);
    }
}

#[test]
fn coupled_friction_and_singular_fallbacks() {
    assert_eq!(solve_2x2_friction(2., 1., 3., 5., 5.), (2., 1.));
    assert_eq!(solve_2x2_friction(2., 2., 2., -4., 6.), (-2., 0.));
    assert_eq!(solve_2x2_friction(1., 2., 4., -4., 6.), (0., 1.5));
    assert_eq!(solve_2x2_friction(0., 0., 0., 1., 1.), (0., 0.));
    // Numerator first: the reciprocal of this block's determinant, 2^132, is not finite.
    let k = f32::from_bits(61 << 23);
    assert_eq!(solve_2x2_friction(k, 0., k, k, 2. * k), (1., 2.));
    // Seed: the reciprocal-first form gives a NaN coefficient on the same block.
    let r = std::hint::black_box(k * k).recip();
    assert!(r.is_infinite() && (-0f32 * r).is_nan());
    assert_eq!(
        solve_2x2_friction(1., f32::from_bits(1f32.to_bits() - 1), 1., 1., 2.),
        (1., 0.)
    );
}
