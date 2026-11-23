//! Typed refusals retain their code and plain arguments without formatting a sentence in delivery.
#![allow(unexpected_cfgs)]

#[cfg(any(
    exact_delivery_refusals,
    exact_steer_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
use exact_game_core::data::refusal::{raise_refusal, Argument, Refusal};

#[cfg(any(
    exact_delivery_refusals,
    exact_steer_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn raise(code: &'static str, arguments: Vec<Argument>) -> ! {
    #[cfg(exact_cap_seed_unwritten)]
    {
        let _ = (code, arguments);
        panic!();
    }
    #[cfg(not(exact_cap_seed_unwritten))]
    {
        #[cfg(exact_steer_seed_refusal)]
        let arguments = {
            let mut b = arguments;
            b.clear();
            b
        };
        raise_refusal(Refusal { code, arguments })
    }
}

#[rustfmt::skip]
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[cfg_attr(debug_assertions, track_caller)] pub(crate) fn $name($($arg: $ty),*) -> ! {
            let _ = ($(&$arg),*);
            #[cfg(not(any(exact_delivery_refusals, exact_steer_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions)))))]
            panic!($message);
            #[cfg(any(exact_delivery_refusals, exact_steer_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
            raise($code, vec![$($arg.into()),*]);
        } )*
    };
}

// The web build reads this declaration to emit the same templates and argument names.
refusals! {
    hz_zero(hz: u32) = "E0340": "steer: `hz` is {hz}; pass a positive tick rate such as `World::hz()`";
    non_finite_vec(name: &'static str, x: f32, y: f32, z: f32) = "E0341": "steer: `{name}` is non-finite (Vec3 {{ x: {x:?}, y: {y:?}, z: {z:?} }}); replace NaN or infinite components with finite numbers";
    negative_scalar(name: &'static str, x: f32) = "E0342": "steer: `{name}` is {x}; pass a finite value >= 0";
    non_finite_translation(name: &'static str, x: f32, y: f32, z: f32) = "E0343": "steer: `{name}.translation` is non-finite (Vec3 {{ x: {x:?}, y: {y:?}, z: {z:?} }}); replace NaN or infinite components with finite numbers";
    non_unit_rotation(name: &'static str, x: f32, y: f32, z: f32, w: f32) = "E0344": "steer: `{name}.rotation` is not a unit quaternion (Quat {{ x: {x:?}, y: {y:?}, z: {z:?}, w: {w:?} }}, tolerance 0.0001); normalize the rotation before steering";
    arrive_slow_radius(slow_radius: f32, reached: f32) = "E0345": "arrive: `slow_radius` ({slow_radius}) must be 0 or greater than `reached` ({reached}); set `slow_radius` above `reached` or to 0.0";
    follow_empty() = "E0346": "follow: `path` is empty (len 0); pass at least one waypoint";
    follow_idx(idx: usize, n: usize) = "E0347": "follow: `idx` ({idx}) is out of range for `path` of len {n}; pass an index below `path.len()`";
    follow_waypoint(i: usize, x: f32, y: f32, z: f32) = "E0348": "follow: `path[{i}]` is non-finite (Vec3 {{ x: {x:?}, y: {y:?}, z: {z:?} }}); replace NaN or infinite components with finite numbers";
    cand_vel(op: &'static str, i: usize, x: f32, y: f32, z: f32) = "E0349": "{op}: `steers[{i}].velocity` is non-finite (Vec3 {{ x: {x:?}, y: {y:?}, z: {z:?} }}); replace NaN or infinite components with finite numbers";
    cand_facing(op: &'static str, i: usize, x: f32, y: f32, z: f32, w: f32) = "E0350": "{op}: `steers[{i}].facing` is not a unit quaternion (Quat {{ x: {x:?}, y: {y:?}, z: {z:?}, w: {w:?} }}, tolerance 0.0001); normalize the candidate's facing";
    blend_weight(i: usize, w: f32) = "E0351": "blend_weighted: `steers[{i}].1` (weight) is {w}; pass a finite weight >= 0";
    priority_empty() = "E0352": "blend_priority: `steers` is empty (len 0); pass at least one candidate `Steer`";
    priority_speed(i: usize, spd: f64, max_s: f64) = "E0353": "blend_priority: `steers[{i}].velocity` speed ({spd}) exceeds `lim.max_speed()` ({max_s}); clamp the candidate's velocity to `max_speed`";
    priority_plane(i: usize, vn: f32, plane: &'static str) = "E0354": "blend_priority: `steers[{i}].velocity` normal component ({vn}) is non-zero for `{plane}`; project the candidate's velocity onto the plane of its limits";
    priority_tilt(i: usize, x: f32, y: f32, z: f32, w: f32, plane: &'static str) = "E0355": "blend_priority: `steers[{i}].facing` (Quat {{ x: {x:?}, y: {y:?}, z: {z:?}, w: {w:?} }}) tilts out of `{plane}`; flatten the candidate's facing onto the plane of its limits";
    school_len(ol: usize, ml: usize) = "E0356": "school_each: `out.len()` ({ol}) does not equal `movers.len()` ({ml}); resize `out` to match `movers.len()`";
    school_missing_pose(i: usize, index: u32, gen: u32) = "E0357": "school_each: `movers[{i}]` (Entity {{ index: {index}, generation: {gen} }}) has no `WorldPose`; spawn `Transform` and propagate poses before calling `school_each`";
}

#[rustfmt::skip]
#[track_caller]
pub(crate) fn bad_rot(n: &'static str, q: exact_game_math::Quat) -> ! { non_unit_rotation(n, q.x, q.y, q.z, q.w) }
#[rustfmt::skip]
#[track_caller]
pub(crate) fn bad_cand_facing(o: &'static str, i: usize, q: exact_game_math::Quat) -> ! { cand_facing(o, i, q.x, q.y, q.z, q.w) }
#[rustfmt::skip]
#[track_caller]
pub(crate) fn bad_priority_tilt(i: usize, q: exact_game_math::Quat, p: &'static str) -> ! { priority_tilt(i, q.x, q.y, q.z, q.w, p) }
