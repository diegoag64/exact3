//! Typed refusals retain their code and plain arguments without formatting a sentence in delivery.
#![allow(unexpected_cfgs)]

#[cfg(any(
    exact_delivery_refusals,
    exact_clips_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
use exact_game_core::data::refusal::{raise_refusal, Argument, Refusal};

#[cfg(any(
    exact_delivery_refusals,
    exact_clips_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn raise(code: &'static str, arguments: Vec<Argument>) -> ! {
    #[cfg(exact_clips_seed_refusal)]
    let arguments = {
        let mut b = arguments;
        b.clear();
        b
    };
    raise_refusal(Refusal { code, arguments })
}

#[rustfmt::skip]
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[cfg_attr(debug_assertions, track_caller)] #[allow(clippy::too_many_arguments)] pub(crate) fn $name($($arg: $ty),*) -> ! {
            let _ = ($(&$arg),*);
            #[cfg(not(any(exact_delivery_refusals, exact_clips_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions)))))]
            panic!($message);
            #[cfg(any(exact_delivery_refusals, exact_clips_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
            raise($code, vec![$($arg.into()),*]);
        } )*
    };
}

// The web build reads this declaration to emit the same templates and argument names.
refusals! {
    no_clip(id: u64, count: usize) = "E0380": "ClipId({id}) is of no clip in the library, which holds {count}; take an id from `Library::id` or `ClipId::of`";
    no_space(id: u64, count: usize) = "E0381": "SpaceId({id}) is of no blend space in the library, which holds {count}; take an id from `Library::space_id` or `SpaceId::of`";
    fade_missing(index: u32, gen: u32) = "E0382": "Entity {{ index: {index}, generation: {gen} }} has no `Playing` to fade from; insert one, or insert `to` itself";
    blend_fraction(fraction: u64, cycle: u64) = "E0383": "a blend at fraction {fraction:#x}, past one ({cycle:#x}); seek to at most one";
    play_phase(name: String, phase: u32, length: u32) = "E0384": "a run of `{name}` is at phase {phase:#x}, past the clip's {length} ticks; seek to at most its clip's length in 16.16 fixed point";
    missing_transform(index: u32, gen: u32, name: String) = "E0385": "Entity {{ index: {index}, generation: {gen} }} runs `{name}`, whose root channel moves its entity, and has no `Transform`: give it a `Transform`, or run a clip without a root";
    sample_empty() = "E0386": "a sample of no clip: give it a clip that weighs";
    channel_kind(channel: String, clip: String, held: &'static str, read: &'static str) = "E0387": "channel `{channel}` of clip `{clip}` holds a {held}, read as a {read}; read it as the kind it holds";
    space_weights(name: String, l0: f64, l1: f64, l2: f64, p0: f64, p1: f64) = "E0388": "blend space `{name}`: weights [{l0:?}, {l1:?}, {l2:?}] at [{p0:?}, {p1:?}]";
    blend_param(name: String, p0: f32, p1: f32) = "E0389": "blend space `{name}` at [{p0:?}, {p1:?}]: give it a finite parameter";
    advance_blend_param(index: u32, gen: u32, name: String, p0: f32, p1: f32) = "E0390": "Entity {{ index: {index}, generation: {gen} }}'s `Blending`: blend space `{name}` at [{p0:?}, {p1:?}]: give it a finite parameter";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_clips_refusals_preserve_text_and_values() {
        let e1 = std::panic::catch_unwind(sample_empty).expect_err("empty");
        let e2 =
            std::panic::catch_unwind(|| space_weights("loco".into(), 0.0, 0.0, 0.0, 1.5, -2.0))
                .expect_err("weights");
        #[cfg(not(any(exact_delivery_refusals, exact_clips_delivery_refusals)))]
        {
            assert_eq!(
                e1.downcast_ref::<&str>().copied().unwrap(),
                "a sample of no clip: give it a clip that weighs"
            );
            assert_eq!(
                e2.downcast_ref::<String>().unwrap(),
                "blend space `loco`: weights [0.0, 0.0, 0.0] at [1.5, -2.0]"
            );
        }
        #[cfg(any(exact_delivery_refusals, exact_clips_delivery_refusals))]
        {
            let r1 = e1.downcast_ref::<Refusal>().unwrap();
            assert_eq!(r1.code, "E0386");
            assert!(r1.arguments.is_empty());
            let r2 = e2.downcast_ref::<Refusal>().unwrap();
            assert_eq!(r2.code, "E0388");
            assert_eq!(
                r2.arguments,
                vec![
                    Argument::Owned("loco".into()),
                    Argument::Float64(0.0f64.to_bits()),
                    Argument::Float64(0.0f64.to_bits()),
                    Argument::Float64(0.0f64.to_bits()),
                    Argument::Float64(1.5f64.to_bits()),
                    Argument::Float64((-2.0f64).to_bits()),
                ]
            );
        }
    }
}
