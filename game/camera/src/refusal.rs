//! Typed refusals retain their code and plain arguments without formatting a sentence in delivery.
#![allow(unexpected_cfgs)]

use exact_game_core::data::refusal::Fragment;
#[cfg(any(
    exact_delivery_refusals,
    exact_camera_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
use exact_game_core::data::refusal::{raise_refusal, Argument, Refusal};
use exact_game_core::Lens;

#[cfg(any(
    exact_delivery_refusals,
    exact_camera_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn raise(code: &'static str, arguments: Vec<Argument>) -> ! {
    #[cfg(exact_camera_seed_refusal)]
    let arguments = {
        let mut b = arguments;
        b.clear();
        b
    };
    raise_refusal(Refusal { code, arguments })
}

#[rustfmt::skip]
macro_rules! fragments {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( fn $name($($arg: $ty),*) -> Fragment {
            let _ = ($(&$arg),*);
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            { Fragment::new(format!($message), $code, vec![$($arg.into()),*]) }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { Fragment::delivery($code, vec![$($arg.into()),*]) }
        } )*
    };
}

#[rustfmt::skip]
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[cfg_attr(debug_assertions, track_caller)] pub(crate) fn $name($($arg: $ty),*) -> ! {
            let _ = ($(&$arg),*);
            #[cfg(not(any(exact_delivery_refusals, exact_camera_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions)))))]
            panic!($message);
            #[cfg(any(exact_delivery_refusals, exact_camera_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
            raise($code, vec![$($arg.into()),*]);
        } )*
    };
}

// The web build reads these declarations to emit the same templates and argument names.
fragments! {
    lens_ortho(height: f32, sx: f32, sy: f32) = "E0430": "Orthographic {{ height: {height:?}, shift: Vec2 {{ x: {sx:?}, y: {sy:?} }} }}";
    lens_persp(fov_y: f32, near: f32, sx: f32, sy: f32) = "E0431": "Perspective {{ fov_y: {fov_y:?}, near: {near:?}, shift: Vec2 {{ x: {sx:?}, y: {sy:?} }} }}";
    lens_other(text: String) = "E0432": "{text}";
}

refusals! {
    not_finite(what: &'static str) = "E0360": "{what} must be finite";
    not_ge0(what: &'static str) = "E0361": "{what} must be >= 0";
    not_pos(what: &'static str, v: f32) = "E0362": "{what} must be > 0, got {v}";
    zero_quat(what: &'static str) = "E0363": "{what} must be non-zero";
    zero_dir() = "E0364": "direction must be non-zero";
    parallel_up() = "E0365": "direction is parallel to up";
    bounds_invalid() = "E0366": "invalid bounds";
    bounds_rot() = "E0367": "bounds require camera rotation in the XY plane (roll about Z only)";
    dead_zone() = "E0368": "dead zone fractions must be in 0.0..=1.0";
    bounds_ortho() = "E0369": "bounds require orthographic lens";
    director_empty() = "E0370": "director requires at least one rig";
    director_choice(choice: usize, len: usize) = "E0371": "director choice {choice} out of range ({len})";
    frame_margin() = "E0372": "margin must be in 0.0..0.5";
    frame_limits() = "E0373": "frame limits must satisfy min <= max";
    frame_lens_inner(lens: Fragment) = "E0374": "unsupported lens: {lens}";
    orbit_pitch() = "E0375": "invalid pitch limits";
    orbit_recover() = "E0376": "recover must be >= shorten";
    shake_freq() = "E0377": "shake frequency must be <= 65536";
}

#[track_caller]
pub(crate) fn frame_lens(lens: Lens) -> ! {
    let part = match lens {
        Lens::Orthographic { height, shift, .. } => lens_ortho(height, shift.x, shift.y),
        Lens::Perspective {
            fov_y, near, shift, ..
        } => lens_persp(fov_y, near, shift.x, shift.y),
        _ => {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            let text = format!("{lens:?}");
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            let text = String::from("unknown");
            lens_other(text)
        }
    };
    frame_lens_inner(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_lens_preserves_debug_lens_value() {
        let lens = Lens::orthographic(12.0);
        let err = std::panic::catch_unwind(|| frame_lens(lens)).expect_err("lens refusal");
        #[cfg(not(any(exact_delivery_refusals, exact_camera_delivery_refusals)))]
        {
            let msg = err.downcast_ref::<String>().expect("string");
            assert_eq!(msg, &format!("unsupported lens: {lens:?}"));
        }
        #[cfg(any(exact_delivery_refusals, exact_camera_delivery_refusals))]
        {
            let r = err.downcast_ref::<Refusal>().expect("Refusal");
            assert_eq!(r.code, "E0374");
            assert_eq!(
                r.arguments,
                vec![Argument::Nested(Box::new(Refusal {
                    code: "E0430",
                    arguments: vec![
                        Argument::Float(12.0f32.to_bits()),
                        Argument::Float(0.0f32.to_bits()),
                        Argument::Float(0.0f32.to_bits()),
                    ],
                }))]
            );
        }
    }
}
