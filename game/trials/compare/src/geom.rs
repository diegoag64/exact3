//! The pose arithmetic both ports share, written as exact2's vector library
//! computes it (a normalization multiplies by the reciprocal of the length), so
//! the two engines' results differ only where their libraries do.

use exact_game_core::math::{sin_cos, Pose, Quat, Vec3};

/// A pose at a point, unturned and unscaled.
pub fn at(x: f32, y: f32, z: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, z),
        ..Pose::IDENTITY
    }
}

/// The vector at length one.
pub fn normalize(v: Vec3) -> Vec3 {
    v * (1.0 / v.length())
}

/// The vector at length one, or `fallback` when it has no direction.
pub fn normalize_or(v: Vec3, fallback: Vec3) -> Vec3 {
    let reciprocal = 1.0 / v.length();
    match reciprocal.is_finite() && reciprocal > 0.0 {
        true => v * reciprocal,
        false => fallback,
    }
}

/// The pose turned so that its negative z axis points at `target`, with `up`
/// choosing the roll.
pub fn looking_at(mut pose: Pose, target: Vec3, up: Vec3) -> Pose {
    let forward = normalize(target - pose.translation);
    let right = normalize(forward.cross(up));
    assert!(
        right.length().is_finite() && forward.length().is_finite(),
        "the look direction and up span a plane"
    );
    pose.rotation = Quat::from_columns(right, right.cross(forward), -forward);
    pose
}

/// A turn about one axis, by an angle in radians.
fn about(axis: usize, angle: f32) -> Quat {
    let (s, c) = sin_cos(angle * 0.5);
    let mut v = [0.0; 3];
    v[axis] = s;
    Quat {
        x: v[0],
        y: v[1],
        z: v[2],
        w: c,
    }
}

pub fn rotation_x(angle: f32) -> Quat {
    about(0, angle)
}

pub fn rotation_y(angle: f32) -> Quat {
    about(1, angle)
}

pub fn rotation_z(angle: f32) -> Quat {
    about(2, angle)
}
